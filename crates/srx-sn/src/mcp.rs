//! Thin pure-Rust `stdio` MCP server for `srx-sn` (`srx-sn mcp`).
//!
//! Zero external crates, auto-detects newline-delimited JSON-RPC 2.0 and
//! `Content-Length` framing (`8 MiB` cap), scrubs every payload against `K-INV-12`,
//! and emits plain-English human-approval summaries for authority-widening deltas.

use crate::CompileConfig;
use crate::cas;
use crate::check_source_with_config;
use crate::fn_handles_from_source;
use crate::frontend::{Diagnostic, FixKind};
use crate::guide;
use crate::inspect;
use crate::ir;
use crate::repomap;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Read as _, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Maximum incoming/outgoing MCP message payload size (`8 MiB`).
pub const MAX_MCP_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_MCP_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_MCP_HEADER_COUNT: usize = 64;
const MAX_JSON_DEPTH: usize = 64;
const MAX_JSON_NODES: usize = 250_000;
const MAX_MCP_SOURCE_BYTES: usize = 16 * 1024 * 1024;
const MAX_MCP_PATH_BYTES: usize = 4_096;
const MAX_SEARCH_QUERY_BYTES: usize = 1024;
const MAX_ERROR_TOKEN_BYTES: usize = 128;
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn check_safe_ancestors_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
                continue;
            }
            match fs::symlink_metadata(ancestor) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                        return Err(format!(
                            "Refusing to traverse symlink or non-directory ancestor '{}'.",
                            ancestor.display()
                        ));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => {
                    return Err(format!(
                        "Failed inspecting ancestor '{}': {err}",
                        ancestor.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn read_regular_utf8_capped(path: &Path, max_bytes: usize) -> Result<String, String> {
    check_safe_ancestors_nofollow(path)?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if pre.file_type().is_symlink() || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            path.display()
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                path.display()
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeded {max_bytes} byte cap while reading.",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("File '{}' is not valid UTF-8: {e}", path.display()))
}

fn check_target_not_symlink(path: &Path) -> Result<(), String> {
    check_safe_ancestors_nofollow(path)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "Refusing to overwrite symlink or non-regular path '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed inspecting '{}': {err}", path.display())),
    }
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    check_target_not_symlink(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{base}.mcpfix.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Failed creating temp fix '{}': {err}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp fix for '{}'.",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("Failed stating temp fix '{}': {e}", tmp.display()))?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "Temp fix '{}' is not a regular file.",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing temp fix '{}': {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing temp fix '{}': {e}", tmp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_target_not_symlink(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed replacing '{}': {err}", path.display()));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Framing {
    Newline,
    ContentLength,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(i64),
    Str(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    #[cfg(test)]
    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub(crate) fn obj(entries: impl IntoIterator<Item = (&'static str, Json)>) -> Self {
        let mut map = BTreeMap::new();
        for (k, v) in entries {
            map.insert(k.to_owned(), v);
        }
        Self::Object(map)
    }

    pub(crate) fn s(val: impl Into<String>) -> Self {
        Self::Str(val.into())
    }
}

pub(crate) fn write_json(val: &Json, out: &mut String) {
    match val {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(n) => {
            let _ = write!(out, "{n}");
        }
        Json::Str(s) => write_json_str(s, out),
        Json::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Json::Object(map) => {
            out.push('{');
            for (idx, (k, v)) in map.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_json_str(k, out);
                out.push(':');
                write_json(v, out);
            }
            out.push('}');
        }
    }
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    out.push_str(&inspect::json_escape(s));
    out.push('"');
}

fn to_json_string(val: &Json) -> String {
    let mut out = String::new();
    write_json(val, &mut out);
    out
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON nesting depth exceeded maximum.".to_owned());
        }
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_JSON_NODES {
            return Err(format!(
                "JSON node count exceeded maximum ({MAX_JSON_NODES})."
            ));
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err("Unexpected end of JSON input.".to_owned());
        };
        match b {
            b'n' => {
                self.expect_lit(b"null")?;
                Ok(Json::Null)
            }
            b't' => {
                self.expect_lit(b"true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.expect_lit(b"false")?;
                Ok(Json::Bool(false))
            }
            b'"' => Ok(Json::Str(self.parse_string()?)),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => Ok(Json::Number(self.parse_number()?)),
            other => Err(format!(
                "Unexpected byte 0x{other:02x} at position {}.",
                self.pos
            )),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
        let end = self.pos.saturating_add(lit.len());
        if self.bytes.get(self.pos..end) == Some(lit) {
            self.pos = end;
            Ok(())
        } else {
            Err(format!("Invalid JSON literal at position {}.", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<i64, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        if self.peek() == Some(b'0') {
            self.pos += 1;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!(
                    "Leading zero not permitted in JSON number at position {}.",
                    self.pos
                ));
            }
        } else {
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
        }
        if self.pos == digits_start {
            return Err(format!("Expected digit at position {}.", self.pos));
        }
        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err(
                "Floating-point numbers are not supported in MCP integer fields.".to_owned(),
            );
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| "Invalid number slice.".to_owned())?;
        let text = std::str::from_utf8(slice).map_err(|_| "Invalid UTF-8 in number.")?;
        text.parse::<i64>()
            .map_err(|_| format!("Integer out of range: '{text}'."))
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self
                .bump()
                .ok_or_else(|| "Truncated \\u escape in JSON string.".to_owned())?;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(format!("Invalid hex digit 0x{b:02x} in \\u escape.")),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("Expected '\"' starting JSON string.".to_owned());
        }
        let mut out = String::new();
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self
                        .bump()
                        .ok_or_else(|| "Truncated escape in JSON string.".to_owned())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                let next_end = self.pos.checked_add(2).ok_or_else(|| {
                                    "Missing low surrogate in JSON string.".to_owned()
                                })?;
                                if self.bytes.get(self.pos..next_end) != Some(b"\\u") {
                                    return Err("Missing low surrogate in JSON string.".to_owned());
                                }
                                self.pos = next_end;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("Invalid low surrogate in JSON string.".to_owned());
                                }
                                let ch = char::decode_utf16([code, low])
                                    .next()
                                    .ok_or_else(|| "Invalid surrogate scalar.".to_owned())?
                                    .map_err(|_| "Invalid surrogate scalar.".to_owned())?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(u32::from(code)).ok_or_else(|| {
                                    format!("Invalid unicode escape \\u{code:04x}.")
                                })?;
                                out.push(ch);
                            }
                        }
                        other => {
                            return Err(format!("Invalid escape '\\{}' in JSON.", other as char));
                        }
                    }
                }
                c if c < 0x20 => {
                    return Err("Unescaped control character in JSON string.".to_owned());
                }
                _ => {
                    let start = self.pos;
                    while let Some(next) = self.peek() {
                        if next == b'"' || next == b'\\' || next < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    let slice = self
                        .bytes
                        .get(start..self.pos)
                        .ok_or_else(|| "Invalid string slice.".to_owned())?;
                    let chunk =
                        std::str::from_utf8(slice).map_err(|_| "Invalid UTF-8 in JSON string.")?;
                    out.push_str(chunk);
                }
            }
        }
        Err("Unterminated JSON string.".to_owned())
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => return Ok(Json::Array(items)),
                _ => return Err(format!("Expected ',' or ']' at position {}.", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json, String> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!("Expected ':' at position {}.", self.pos));
            }
            let val = self.parse_value(depth)?;
            if map.contains_key(&key) {
                return Err(format!(
                    "Duplicate JSON object key '{}'.",
                    sanitize_error_token(&key)
                ));
            }
            map.insert(key, val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => return Ok(Json::Object(map)),
                _ => return Err(format!("Expected ',' or '}}' at position {}.", self.pos)),
            }
        }
    }
}

pub(crate) fn parse_json(input: &str) -> Result<Json, String> {
    if input.len() > MAX_MCP_MESSAGE_BYTES {
        return Err("Incoming MCP JSON exceeds 8 MiB limit.".to_owned());
    }
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
        nodes: 0,
    };
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("Trailing input at byte {}.", parser.pos));
    }
    Ok(val)
}

fn read_line_capped<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("MCP read failed: {e}"))?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len().saturating_add(take) > max_bytes {
                return Err(format!("Incoming MCP line exceeds {max_bytes} byte limit."));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            break;
        }
        let chunk_len = avail.len();
        if buf.len().saturating_add(chunk_len) > max_bytes {
            return Err(format!("Incoming MCP line exceeds {max_bytes} byte limit."));
        }
        buf.extend_from_slice(avail);
        reader.consume(chunk_len);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| "Incoming MCP line is not valid UTF-8.".to_owned())
}

pub(crate) fn read_message<R: BufRead>(
    reader: &mut R,
) -> Result<Option<(Framing, String)>, String> {
    loop {
        let Some(line) = read_line_capped(reader, MAX_MCP_MESSAGE_BYTES)? else {
            return Ok(None);
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            return Ok(Some((Framing::Newline, trimmed.to_owned())));
        }
        if line.len() > MAX_MCP_HEADER_LINE_BYTES {
            return Err(format!(
                "MCP header line exceeds maximum {MAX_MCP_HEADER_LINE_BYTES} bytes."
            ));
        }
        // Otherwise treat as Content-Length framed header block.
        let mut content_length: Option<usize> = None;
        let mut header_count = 0usize;
        let mut current = line;
        loop {
            let hdr = current.trim_end_matches(['\r', '\n']);
            if hdr.is_empty() {
                break;
            }
            header_count = header_count.saturating_add(1);
            if header_count > MAX_MCP_HEADER_COUNT {
                return Err(format!(
                    "MCP header count exceeds maximum {MAX_MCP_HEADER_COUNT}."
                ));
            }
            let Some((name, val)) = hdr.split_once(':') else {
                return Err("Malformed MCP header line: missing ':'.".to_owned());
            };
            let trimmed_name = name.trim();
            if trimmed_name.is_empty()
                || !trimmed_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err("Malformed MCP header name.".to_owned());
            }
            if trimmed_name.eq_ignore_ascii_case("content-length") {
                if content_length.is_some() {
                    return Err("Duplicate Content-Length header.".to_owned());
                }
                let trimmed_val = val.trim();
                if trimmed_val.is_empty() || !trimmed_val.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(format!(
                        "Invalid Content-Length header '{}'.",
                        sanitize_error_token(trimmed_val)
                    ));
                }
                let len = trimmed_val.parse::<usize>().map_err(|_| {
                    format!(
                        "Invalid Content-Length header '{}'.",
                        sanitize_error_token(trimmed_val)
                    )
                })?;
                if len == 0 || len > MAX_MCP_MESSAGE_BYTES {
                    return Err(format!("Content-Length {len} out of allowed bounds."));
                }
                content_length = Some(len);
            }
            let Some(next_line) = read_line_capped(reader, MAX_MCP_HEADER_LINE_BYTES)? else {
                return Err("Unexpected EOF while reading MCP headers.".to_owned());
            };
            current = next_line;
        }
        let len = content_length.ok_or_else(|| "Missing Content-Length header.".to_owned())?;
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|e| format!("MCP payload read failed: {e}"))?;
        let payload =
            String::from_utf8(buf).map_err(|_| "MCP payload is not valid UTF-8.".to_owned())?;
        return Ok(Some((Framing::ContentLength, payload)));
    }
}

pub(crate) fn write_message<W: Write>(
    writer: &mut W,
    framing: Framing,
    payload: &str,
) -> Result<(), String> {
    if payload.len() > MAX_MCP_MESSAGE_BYTES {
        return Err("Outgoing MCP message exceeds 8 MiB limit.".to_owned());
    }
    match framing {
        Framing::Newline => {
            writeln!(writer, "{payload}").map_err(|e| format!("MCP write failed: {e}"))?;
        }
        Framing::ContentLength => {
            write!(
                writer,
                "Content-Length: {}\r\n\r\n{}",
                payload.len(),
                payload
            )
            .map_err(|e| format!("MCP write failed: {e}"))?;
        }
    }
    writer.flush().map_err(|e| format!("MCP flush failed: {e}"))
}

fn jsonrpc_ok(id: Json, result: Json) -> Json {
    Json::obj([("jsonrpc", Json::s("2.0")), ("id", id), ("result", result)])
}

fn jsonrpc_err(id: Json, code: i64, message: &str) -> Json {
    let safe = inspect::scrub_secret_text(message);
    Json::obj([
        ("jsonrpc", Json::s("2.0")),
        ("id", id),
        (
            "error",
            Json::obj([("code", Json::Number(code)), ("message", Json::s(safe))]),
        ),
    ])
}

fn tool_text_result(text: &str, is_error: bool) -> Json {
    let safe = inspect::scrub_secret_text(text);
    Json::obj([
        (
            "content",
            Json::Array(vec![Json::obj([
                ("type", Json::s("text")),
                ("text", Json::s(safe)),
            ])]),
        ),
        ("isError", Json::Bool(is_error)),
    ])
}

/// Formats a plain-English human-approval summary for diagnostics with
/// `requires_human_approval == true`.
pub fn format_approval_summary(diags: &[(&Diagnostic, &str)]) -> Option<String> {
    let mut lines = Vec::new();
    for (d, handle) in diags {
        if !d.fix_kind.requires_human_approval() {
            continue;
        }
        let reason = match d.fix_kind {
            FixKind::SignatureWidening => "Function signature changed",
            FixKind::CapabilityChange => "Effect capability changed",
            FixKind::ContractChange => "Contract or @no_trap guarantee changed",
            FixKind::PqcUnsafe => "Post-quantum secret safety violation",
            _ => "Approval required",
        };
        let msg = inspect::scrub_secret_text(&d.message);
        let delta = inspect::scrub_secret_text(&d.delta);
        if delta.is_empty() {
            lines.push(format!("- {handle} [{reason}]: {msg}"));
        } else {
            lines.push(format!("- {handle} [{reason}]: {msg} (delta: {delta})"));
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(format!(
            "Human approval required for {} change(s):\n{}",
            lines.len(),
            lines.join("\n")
        ))
    }
}

fn tools_list_payload() -> Json {
    let schema_obj = |props: Vec<(&'static str, Json)>, req: Vec<&'static str>| {
        Json::obj([
            ("type", Json::s("object")),
            ("properties", Json::obj(props)),
            (
                "required",
                Json::Array(req.into_iter().map(Json::s).collect()),
            ),
        ])
    };
    let int_prop = || Json::obj([("type", Json::s("integer"))]);
    let str_prop = || Json::obj([("type", Json::s("string"))]);
    let bool_prop = || Json::obj([("type", Json::s("boolean"))]);
    let str_arr_prop = || Json::obj([("type", Json::s("array")), ("items", str_prop())]);

    let tools = vec![
        Json::obj([
            ("name", Json::s("shulni_stdlib_index")),
            (
                "description",
                Json::s("Return the compact G15 Shulni stdlib index (<= 2,000 tokens)."),
            ),
            (
                "inputSchema",
                schema_obj(vec![("max_tokens", int_prop())], vec![]),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_repo_map")),
            (
                "description",
                Json::s("Return a deterministic integer-ranked project repo map."),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("path", str_prop()),
                        ("seeds", str_arr_prop()),
                        ("max_tokens", int_prop()),
                    ],
                    vec!["path"],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_cas_index")),
            (
                "description",
                Json::s("Index a .sn file into edit-CAS v3 @fn:k leases."),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("file", str_prop()),
                        ("cache_dir", str_prop()),
                        ("epoch", int_prop()),
                    ],
                    vec!["file"],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_cas_patch")),
            (
                "description",
                Json::s(
                    "Preview a locked @fn:k edit-CAS patch by default; pass commit:true and matching reviewed_digest to write.",
                ),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("file", str_prop()),
                        ("handle", str_prop()),
                        ("new_content", str_prop()),
                        ("cache_dir", str_prop()),
                        ("epoch", int_prop()),
                        ("lock_contracts", bool_prop()),
                        ("expect_body_hash", str_prop()),
                        ("expect_sig_hash", str_prop()),
                        ("expect_file_hash", str_prop()),
                        ("commit", bool_prop()),
                        ("reviewed_digest", str_prop()),
                    ],
                    vec!["file", "handle", "new_content"],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_check")),
            (
                "description",
                Json::s("Run Tier 0 Check with capped JSONL diagnostics and approval summaries."),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("file", str_prop()),
                        ("profile", str_prop()),
                        ("max_diagnostics", int_prop()),
                    ],
                    vec!["file"],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_fix")),
            (
                "description",
                Json::s(
                    "Preview FixKind::Mechanical edits by default; pass commit:true and matching reviewed_digest to write.",
                ),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("file", str_prop()),
                        ("dry_run", bool_prop()),
                        ("commit", bool_prop()),
                        ("reviewed_digest", str_prop()),
                    ],
                    vec!["file"],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_frontier_encode")),
            (
                "description",
                Json::s("Encode a SyncFrontierWaterline TOML payload into Base45 QR frames."),
            ),
            (
                "inputSchema",
                schema_obj(vec![("waterline_toml", str_prop())], vec!["waterline_toml"]),
            ),
        ]),
        Json::obj([
            ("name", Json::s("shulni_frontier_decode")),
            (
                "description",
                Json::s(
                    "Decode Base45 QR frames into a validated canonical SyncFrontierWaterline TOML payload.",
                ),
            ),
            (
                "inputSchema",
                schema_obj(vec![("frames", str_arr_prop())], vec!["frames"]),
            ),
        ]),
        Json::obj([
            ("name", Json::s("search")),
            (
                "description",
                Json::s(
                    "Discover the eight live Shulni MCP tools by query and category (all, read, write).",
                ),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![("query", str_prop()), ("category", str_prop())],
                    vec![],
                ),
            ),
        ]),
        Json::obj([
            ("name", Json::s("execute")),
            (
                "description",
                Json::s(
                    "Execute one of the eight live Shulni MCP tools through the unified facade.",
                ),
            ),
            (
                "inputSchema",
                schema_obj(
                    vec![
                        ("tool", str_prop()),
                        ("arguments", Json::obj([("type", Json::s("object"))])),
                    ],
                    vec!["tool"],
                ),
            ),
        ]),
    ];
    Json::obj([("tools", Json::Array(tools))])
}

fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || crate::backend_common::is_bidi_or_invisible(c))
}

fn validate_mcp_path(key: &str, val: &str) -> Result<(), String> {
    if val.is_empty() || val.len() > MAX_MCP_PATH_BYTES || has_control_or_invisible(val) {
        return Err(format!(
            "Invalid '{key}' argument: empty, too long, or contains control/invisible characters."
        ));
    }
    Ok(())
}

pub(crate) fn sanitize_error_token(raw: &str) -> String {
    const MAX_SCAN_BYTES: usize = 4_096;
    let mut scan_end = raw.len().min(MAX_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = inspect::scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    let cleaned: String = scrubbed
        .chars()
        .map(|c| {
            if c.is_control() || crate::backend_common::is_bidi_or_invisible(c) {
                '?'
            } else {
                c
            }
        })
        .collect();
    let mut end = cleaned.len().min(MAX_ERROR_TOKEN_BYTES);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_owned()
}

fn opt_str_arg<'a>(args: &'a Json, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(format!("Invalid '{key}' argument: expected string.")),
    }
}

fn opt_bool_arg(args: &Json, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Json::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("Invalid '{key}' argument: expected boolean.")),
    }
}

fn opt_nonneg_u64_arg(args: &Json, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Json::Number(n)) => u64::try_from(*n)
            .map(Some)
            .map_err(|_| format!("Invalid '{key}' argument: expected non-negative integer.")),
        Some(_) => Err(format!(
            "Invalid '{key}' argument: expected non-negative integer."
        )),
    }
}

fn opt_nonneg_usize_arg(args: &Json, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Json::Number(n)) => usize::try_from(*n)
            .map(Some)
            .map_err(|_| format!("Invalid '{key}' argument: expected non-negative integer.")),
        Some(_) => Err(format!(
            "Invalid '{key}' argument: expected non-negative integer."
        )),
    }
}

fn opt_str_list_arg(args: &Json, key: &str) -> Result<Vec<PathBuf>, String> {
    match args.get(key) {
        None => Ok(Vec::new()),
        Some(Json::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return Err(format!(
                        "Invalid '{key}' argument: expected array of strings."
                    ));
                };
                validate_mcp_path(key, s)?;
                out.push(PathBuf::from(s));
            }
            Ok(out)
        }
        Some(_) => Err(format!(
            "Invalid '{key}' argument: expected array of strings."
        )),
    }
}

fn call_tool(name: &str, args: &Json, default_cache_dir: &Path) -> Json {
    match name {
        "shulni_stdlib_index" => {
            let max_tokens = match opt_nonneg_usize_arg(args, "max_tokens") {
                Ok(v) => v.unwrap_or(guide::MAX_STDLIB_INDEX_TOKENS),
                Err(e) => return tool_text_result(&e, true),
            };
            let idx = guide::render_stdlib_index();
            match guide::validate_stdlib_index(&idx, max_tokens) {
                Ok(_) => tool_text_result(&idx, false),
                Err(e) => tool_text_result(&e, true),
            }
        }
        "shulni_repo_map" => {
            let Some(path) = args.get("path").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'path'.", true);
            };
            if let Err(e) = validate_mcp_path("path", path) {
                return tool_text_result(&e, true);
            }
            let seeds = match opt_str_list_arg(args, "seeds") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let max_tokens = match opt_nonneg_usize_arg(args, "max_tokens") {
                Ok(v) => v.unwrap_or(repomap::DEFAULT_REPO_MAP_MAX_TOKENS),
                Err(e) => return tool_text_result(&e, true),
            };
            match repomap::build_repo_map(&[PathBuf::from(path)], &seeds) {
                Ok(map) => {
                    tool_text_result(&repomap::render_repo_map_text(&map, max_tokens), false)
                }
                Err(e) => tool_text_result(&e, true),
            }
        }
        "shulni_cas_index" => {
            let Some(file) = args.get("file").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'file'.", true);
            };
            if let Err(e) = validate_mcp_path("file", file) {
                return tool_text_result(&e, true);
            }
            let cache_dir = match opt_str_arg(args, "cache_dir") {
                Ok(Some(v)) => {
                    if let Err(e) = validate_mcp_path("cache_dir", v) {
                        return tool_text_result(&e, true);
                    }
                    PathBuf::from(v)
                }
                Ok(None) => default_cache_dir.to_path_buf(),
                Err(e) => return tool_text_result(&e, true),
            };
            let epoch = match opt_nonneg_u64_arg(args, "epoch") {
                Ok(v) => v.unwrap_or(0),
                Err(e) => return tool_text_result(&e, true),
            };
            let src = match read_regular_utf8_capped(Path::new(file), MAX_MCP_SOURCE_BYTES) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&format!("Failed reading '{file}': {e}"), true),
            };
            let config = CompileConfig {
                cache_dir: Some(cache_dir.clone()),
                ..CompileConfig::default()
            };
            let module = match check_source_with_config(file, &src, &config) {
                Ok(m) => m,
                Err(errs) => {
                    let pairs: Vec<(&Diagnostic, &str)> =
                        errs.iter().map(|d| (d, "@file")).collect();
                    let lines =
                        cas::cap_diagnostics_jsonl(&pairs, epoch, 0, cas::DiagCapConfig::default());
                    return tool_text_result(&lines.join("\n"), true);
                }
            };
            let sidecar = cas::build_sidecar(&module, epoch);
            if let Err(e) = cas::write_sidecar(&cache_dir, &sidecar, cas::MAX_CACHE_BYTES) {
                return tool_text_result(&e, true);
            }
            tool_text_result(&cas::render_sidecar_yaml(&sidecar), false)
        }
        "shulni_cas_patch" => {
            let Some(file) = args.get("file").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'file'.", true);
            };
            if let Err(e) = validate_mcp_path("file", file) {
                return tool_text_result(&e, true);
            }
            let Some(handle) = args.get("handle").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'handle'.", true);
            };
            if handle.is_empty() || has_control_or_invisible(handle) {
                return tool_text_result(
                    "Invalid 'handle' argument: empty or contains control/invisible characters.",
                    true,
                );
            }
            let Some(new_content) = args.get("new_content").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'new_content'.", true);
            };
            let cache_dir = match opt_str_arg(args, "cache_dir") {
                Ok(Some(v)) => {
                    if let Err(e) = validate_mcp_path("cache_dir", v) {
                        return tool_text_result(&e, true);
                    }
                    PathBuf::from(v)
                }
                Ok(None) => default_cache_dir.to_path_buf(),
                Err(e) => return tool_text_result(&e, true),
            };
            let epoch = match opt_nonneg_u64_arg(args, "epoch") {
                Ok(v) => v.unwrap_or(0),
                Err(e) => return tool_text_result(&e, true),
            };
            let lock_contracts = match opt_bool_arg(args, "lock_contracts") {
                Ok(v) => v.unwrap_or(true),
                Err(e) => return tool_text_result(&e, true),
            };
            let expect_body_hash = match opt_str_arg(args, "expect_body_hash") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let expect_sig_hash = match opt_str_arg(args, "expect_sig_hash") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let expect_file_hash = match opt_str_arg(args, "expect_file_hash") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let target = PathBuf::from(file);
            let sidecar = match cas::load_lease_sidecar(&cache_dir, epoch, &target) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&format!("{e:?}"), true),
            };
            let Some(lease) = sidecar.functions.iter().find(|f| f.handle == handle) else {
                return tool_text_result(
                    &format!(
                        "Handle '{}' not found in epoch {epoch}.",
                        sanitize_error_token(handle)
                    ),
                    true,
                );
            };
            let op = cas::PatchOp {
                target_file: target.clone(),
                handle: handle.to_owned(),
                expect_body_hash: expect_body_hash
                    .map_or_else(|| lease.body_hash.clone(), str::to_owned),
                expect_sig_hash: expect_sig_hash
                    .map_or_else(|| lease.sig_hash.clone(), str::to_owned),
                expect_file_hash: expect_file_hash
                    .map_or_else(|| sidecar.file_hash.clone(), str::to_owned),
                start_byte: None,
                end_byte: None,
                new_content: new_content.to_owned(),
            };
            let commit = match opt_bool_arg(args, "commit") {
                Ok(v) => v.unwrap_or(false),
                Err(e) => return tool_text_result(&e, true),
            };
            let reviewed_digest = match opt_str_arg(args, "reviewed_digest") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let base_digest = sidecar.file_hash.clone();
            let mut sidecars = BTreeMap::new();
            sidecars.insert(target.clone(), sidecar);
            let merged = match cas::preview_batch_patch_with_config(
                &sidecars,
                std::slice::from_ref(&op),
                lock_contracts,
                &CompileConfig::default(),
            ) {
                Ok(map) => match map.get(&target) {
                    Some(src) => src.clone(),
                    None => {
                        return tool_text_result(
                            "Patch preview produced no candidate output.",
                            true,
                        );
                    }
                },
                Err(cas::CasError::ContractLocked(violations)) => {
                    let pairs: Vec<(&Diagnostic, &str)> = violations
                        .iter()
                        .map(|v| (&v.diag, v.handle.as_str()))
                        .collect();
                    let jsonl =
                        cas::cap_diagnostics_jsonl(&pairs, epoch, 0, cas::DiagCapConfig::default())
                            .join("\n");
                    let summary = format_approval_summary(&pairs).unwrap_or_default();
                    let combined = format!("{summary}\n{jsonl}");
                    return tool_text_result(&combined, true);
                }
                Err(cas::CasError::CandidateCheckFailed(errs)) => {
                    let pairs: Vec<(&Diagnostic, &str)> =
                        errs.iter().map(|d| (d, handle)).collect();
                    let jsonl =
                        cas::cap_diagnostics_jsonl(&pairs, epoch, 0, cas::DiagCapConfig::default())
                            .join("\n");
                    let body = if let Some(summary) = format_approval_summary(&pairs) {
                        format!("{summary}\n{jsonl}")
                    } else {
                        jsonl
                    };
                    return tool_text_result(&body, true);
                }
                Err(other) => return tool_text_result(&format!("{other:?}"), true),
            };
            let candidate_digest = crate::sha256::sha256_hex(merged.as_bytes());
            if !commit {
                return tool_text_result(
                    &to_json_string(&Json::obj([
                        ("status", Json::s("preview")),
                        ("committed", Json::Bool(false)),
                        ("file", Json::s(inspect::scrub_secret_text(file))),
                        ("handle", Json::s(handle)),
                        ("base_digest", Json::s(base_digest)),
                        ("reviewed_digest", Json::s(candidate_digest)),
                        ("preview_source", Json::s(merged)),
                    ])),
                    false,
                );
            }
            if reviewed_digest != Some(candidate_digest.as_str()) {
                return tool_text_result(
                    "Reviewed digest mismatch: run shulni_cas_patch preview first and pass matching 'reviewed_digest' to commit.",
                    true,
                );
            }
            match cas::apply_batch_patch_with_config(
                &cache_dir,
                &sidecars,
                &[op],
                lock_contracts,
                &CompileConfig::default(),
            ) {
                Ok(()) => tool_text_result(
                    &to_json_string(&Json::obj([
                        ("status", Json::s("patched")),
                        ("committed", Json::Bool(true)),
                        ("file", Json::s(inspect::scrub_secret_text(file))),
                        ("handle", Json::s(handle)),
                        ("reviewed_digest", Json::s(candidate_digest)),
                    ])),
                    false,
                ),
                Err(cas::CasError::ContractLocked(violations)) => {
                    let pairs: Vec<(&Diagnostic, &str)> = violations
                        .iter()
                        .map(|v| (&v.diag, v.handle.as_str()))
                        .collect();
                    let jsonl =
                        cas::cap_diagnostics_jsonl(&pairs, epoch, 0, cas::DiagCapConfig::default())
                            .join("\n");
                    let summary = format_approval_summary(&pairs).unwrap_or_default();
                    let combined = format!("{summary}\n{jsonl}");
                    tool_text_result(&combined, true)
                }
                Err(cas::CasError::CandidateCheckFailed(errs)) => {
                    let pairs: Vec<(&Diagnostic, &str)> =
                        errs.iter().map(|d| (d, handle)).collect();
                    let jsonl =
                        cas::cap_diagnostics_jsonl(&pairs, epoch, 0, cas::DiagCapConfig::default())
                            .join("\n");
                    let body = if let Some(summary) = format_approval_summary(&pairs) {
                        format!("{summary}\n{jsonl}")
                    } else {
                        jsonl
                    };
                    tool_text_result(&body, true)
                }
                Err(other) => tool_text_result(&format!("{other:?}"), true),
            }
        }
        "shulni_check" => {
            let Some(file) = args.get("file").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'file'.", true);
            };
            if let Err(e) = validate_mcp_path("file", file) {
                return tool_text_result(&e, true);
            }
            let profile = match args.get("profile") {
                None => ir::TargetProfile::HOST,
                Some(Json::Str(s)) => match s.as_str() {
                    "host" | "HostOsSlab" => ir::TargetProfile::HOST,
                    "rp2350" | "mcu" | "McuRp2350" | "McuStaticVault" => {
                        ir::TargetProfile::MCU_RP2350
                    }
                    _ => {
                        return tool_text_result(
                            "Invalid 'profile' argument: expected 'host' or 'rp2350'.",
                            true,
                        );
                    }
                },
                Some(_) => {
                    return tool_text_result(
                        "Invalid 'profile' argument: expected 'host' or 'rp2350'.",
                        true,
                    );
                }
            };
            let max_diagnostics = match opt_nonneg_usize_arg(args, "max_diagnostics") {
                Ok(v) => v.unwrap_or(cas::DEFAULT_MAX_DIAGNOSTICS),
                Err(e) => return tool_text_result(&e, true),
            };
            let src = match read_regular_utf8_capped(Path::new(file), MAX_MCP_SOURCE_BYTES) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&format!("Failed reading '{file}': {e}"), true),
            };
            let start = Instant::now();
            let config = CompileConfig {
                target_profile: profile,
                ..CompileConfig::default()
            };
            match check_source_with_config(file, &src, &config) {
                Ok(module) => tool_text_result(
                    &to_json_string(&Json::obj([
                        ("status", Json::s("ok")),
                        ("file", Json::s(inspect::scrub_secret_text(file))),
                        (
                            "warnings",
                            Json::Number(i64::try_from(module.warnings.len()).unwrap_or(i64::MAX)),
                        ),
                    ])),
                    false,
                ),
                Err(errs) => {
                    let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
                    let handles = fn_handles_from_source(file, &src);
                    let pairs: Vec<(&Diagnostic, &str)> = errs
                        .iter()
                        .map(|d| {
                            let h = handles
                                .get(&d.fn_name)
                                .map(String::as_str)
                                .unwrap_or("@file");
                            (d, h)
                        })
                        .collect();
                    let cap = cas::DiagCapConfig {
                        max_diagnostics,
                        max_bytes: cas::DEFAULT_MAX_DIAG_BYTES,
                    };
                    let jsonl = cas::cap_diagnostics_jsonl(&pairs, 0, ms, cap).join("\n");
                    let body = if let Some(summary) = format_approval_summary(&pairs) {
                        format!("{summary}\n{jsonl}")
                    } else {
                        jsonl
                    };
                    tool_text_result(&body, true)
                }
            }
        }
        "shulni_fix" => {
            let Some(file) = args.get("file").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'file'.", true);
            };
            if let Err(e) = validate_mcp_path("file", file) {
                return tool_text_result(&e, true);
            }
            let dry_run = match opt_bool_arg(args, "dry_run") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let commit = match opt_bool_arg(args, "commit") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let reviewed_digest = match opt_str_arg(args, "reviewed_digest") {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            if commit == Some(true) && dry_run == Some(true) {
                return tool_text_result(
                    "Conflicting arguments: 'commit: true' cannot be combined with 'dry_run: true'.",
                    true,
                );
            }
            let should_commit = commit.unwrap_or(false);
            let src = match read_regular_utf8_capped(Path::new(file), MAX_MCP_SOURCE_BYTES) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&format!("Failed reading '{file}': {e}"), true),
            };
            let (updated, applied, skipped) = match inspect::apply_mechanical_fixes(file, &src) {
                Ok(v) => v,
                Err(e) => return tool_text_result(&e, true),
            };
            let changed = updated != src;
            let base_digest = crate::sha256::sha256_hex(src.as_bytes());
            let candidate_digest = crate::sha256::sha256_hex(updated.as_bytes());
            if !should_commit {
                return tool_text_result(
                    &to_json_string(&Json::obj([
                        ("status", Json::s("preview")),
                        ("committed", Json::Bool(false)),
                        ("dry_run", Json::Bool(true)),
                        ("file", Json::s(inspect::scrub_secret_text(file))),
                        (
                            "applied",
                            Json::Number(i64::try_from(applied).unwrap_or(i64::MAX)),
                        ),
                        (
                            "skipped",
                            Json::Number(i64::try_from(skipped).unwrap_or(i64::MAX)),
                        ),
                        ("changed", Json::Bool(changed)),
                        ("base_digest", Json::s(base_digest)),
                        ("reviewed_digest", Json::s(candidate_digest)),
                        ("preview_source", Json::s(updated)),
                    ])),
                    false,
                );
            }
            if reviewed_digest != Some(candidate_digest.as_str()) {
                return tool_text_result(
                    "Reviewed digest mismatch: run shulni_fix preview first and pass matching 'reviewed_digest' to commit.",
                    true,
                );
            }
            if changed && let Err(e) = write_atomic_nofollow(Path::new(file), updated.as_bytes()) {
                return tool_text_result(&e, true);
            }
            tool_text_result(
                &to_json_string(&Json::obj([
                    ("status", Json::s("committed")),
                    ("committed", Json::Bool(true)),
                    ("dry_run", Json::Bool(false)),
                    ("file", Json::s(inspect::scrub_secret_text(file))),
                    (
                        "applied",
                        Json::Number(i64::try_from(applied).unwrap_or(i64::MAX)),
                    ),
                    (
                        "skipped",
                        Json::Number(i64::try_from(skipped).unwrap_or(i64::MAX)),
                    ),
                    ("changed", Json::Bool(changed)),
                    ("reviewed_digest", Json::s(candidate_digest)),
                ])),
                false,
            )
        }
        "search" => {
            let query = match opt_str_arg(args, "query") {
                Ok(v) => v.unwrap_or(""),
                Err(e) => return tool_text_result(&e, true),
            };
            if query.len() > MAX_SEARCH_QUERY_BYTES || has_control_or_invisible(query) {
                return tool_text_result(
                    "Invalid 'query' argument: exceeds length cap or contains control/invisible characters.",
                    true,
                );
            }
            let category = match opt_str_arg(args, "category") {
                Ok(v) => v.unwrap_or("all"),
                Err(e) => return tool_text_result(&e, true),
            };
            if !matches!(category, "all" | "read" | "write") {
                return tool_text_result(
                    "Invalid 'category' argument: expected 'all', 'read', or 'write'.",
                    true,
                );
            }
            let q = query.to_ascii_lowercase();
            let catalog: &[(&str, &str, &str, &[&str])] = &[
                (
                    "shulni_stdlib_index",
                    "read",
                    "Return the compact G15 Shulni stdlib index (<= 2,000 tokens).",
                    &["max_tokens"],
                ),
                (
                    "shulni_repo_map",
                    "read",
                    "Return a deterministic integer-ranked project repo map.",
                    &["path", "seeds", "max_tokens"],
                ),
                (
                    "shulni_cas_index",
                    "read",
                    "Index a .sn file into edit-CAS v3 @fn:k leases.",
                    &["file", "cache_dir", "epoch"],
                ),
                (
                    "shulni_cas_patch",
                    "write",
                    "Preview a locked @fn:k edit-CAS patch by default; pass commit:true and matching reviewed_digest to write.",
                    &[
                        "file",
                        "handle",
                        "new_content",
                        "cache_dir",
                        "epoch",
                        "lock_contracts",
                        "expect_body_hash",
                        "expect_sig_hash",
                        "expect_file_hash",
                        "commit",
                        "reviewed_digest",
                    ],
                ),
                (
                    "shulni_check",
                    "read",
                    "Run Tier 0 Check with capped JSONL diagnostics and approval summaries.",
                    &["file", "profile", "max_diagnostics"],
                ),
                (
                    "shulni_fix",
                    "write",
                    "Preview FixKind::Mechanical edits by default; pass commit:true and matching reviewed_digest to write.",
                    &["file", "dry_run", "commit", "reviewed_digest"],
                ),
                (
                    "shulni_frontier_encode",
                    "read",
                    "Encode a SyncFrontierWaterline TOML payload into Base45 QR frames.",
                    &["waterline_toml"],
                ),
                (
                    "shulni_frontier_decode",
                    "read",
                    "Decode Base45 QR frames into a validated canonical SyncFrontierWaterline TOML payload.",
                    &["frames"],
                ),
            ];
            let mut matched = Vec::new();
            for &(name, cat, desc, arg_names) in catalog {
                if category != "all" && category != cat {
                    continue;
                }
                if !q.is_empty() {
                    let hit = name.to_ascii_lowercase().contains(&q)
                        || desc.to_ascii_lowercase().contains(&q)
                        || arg_names
                            .iter()
                            .any(|a| a.to_ascii_lowercase().contains(&q));
                    if !hit {
                        continue;
                    }
                }
                matched.push(Json::obj([
                    ("name", Json::s(name)),
                    ("category", Json::s(cat)),
                    ("description", Json::s(desc)),
                    (
                        "arguments",
                        Json::Array(arg_names.iter().map(|a| Json::s(*a)).collect()),
                    ),
                ]));
            }
            tool_text_result(
                &to_json_string(&Json::obj([
                    ("tools", Json::Array(matched)),
                    (
                        "workflow",
                        Json::Array(vec![
                            Json::s("Call search to pick one of the eight live Shulni tools."),
                            Json::s(
                                "Call execute on write tools with default preview mode to inspect preview_source and reviewed_digest.",
                            ),
                            Json::s(
                                "Call execute with commit:true and matching reviewed_digest to write atomically.",
                            ),
                        ]),
                    ),
                ])),
                false,
            )
        }
        "execute" => {
            let Some(tool_name) = args.get("tool").and_then(Json::as_str) else {
                return tool_text_result("Missing required string argument 'tool'.", true);
            };
            if !matches!(
                tool_name,
                "shulni_stdlib_index"
                    | "shulni_repo_map"
                    | "shulni_cas_index"
                    | "shulni_cas_patch"
                    | "shulni_check"
                    | "shulni_fix"
                    | "shulni_frontier_encode"
                    | "shulni_frontier_decode"
            ) {
                return tool_text_result(
                    &format!(
                        "Disallowed or unknown tool '{}' for execute facade (expected one of the eight live shulni_* tools).",
                        sanitize_error_token(tool_name)
                    ),
                    true,
                );
            }
            let empty_args = Json::obj([]);
            let inner_args = match args.get("arguments") {
                None => &empty_args,
                Some(v @ Json::Object(_)) => v,
                Some(_) => {
                    return tool_text_result(
                        "Invalid 'arguments' field: expected JSON object.",
                        true,
                    );
                }
            };
            call_tool(tool_name, inner_args, default_cache_dir)
        }
        "shulni_frontier_encode" => {
            let Some(raw) = args.get("waterline_toml").and_then(Json::as_str) else {
                return tool_text_result(
                    "Missing required string argument 'waterline_toml'.",
                    true,
                );
            };
            if raw.trim().is_empty()
                || raw.len() > crate::depot::SN_FRONTIER_WATERLINE_MAX_TOML_BYTES
            {
                return tool_text_result(
                    "Invalid 'waterline_toml': must be non-empty and within byte cap.",
                    true,
                );
            }
            let waterline = match crate::depot::SnSyncFrontierWaterline::from_waterline_toml(raw) {
                Ok(w) => w,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let frames = match waterline.encode_qr_frames() {
                Ok(f) => f,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let frame_count = frames.len();
            let frame_count_u8 = match u8::try_from(frame_count) {
                Ok(n) => n,
                Err(_) => {
                    return tool_text_result("Frontier QR frame count exceeds u8 range.", true);
                }
            };
            let summary_line = match waterline.summary_line(frame_count_u8, false, true) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let created_i64 = match i64::try_from(waterline.created_unix_secs) {
                Ok(n) => n,
                Err(_) => {
                    return tool_text_result("created_unix_secs exceeds JSON integer range.", true);
                }
            };
            let signed = waterline.signature_hex.is_some();
            tool_text_result(
                &to_json_string(&Json::obj([
                    ("workspace_id", Json::s(waterline.workspace_id)),
                    ("repo_head_oid_hex", Json::s(waterline.repo_head_oid_hex)),
                    (
                        "crdt_frontier_blake3_hex",
                        Json::s(waterline.crdt_frontier_blake3_hex),
                    ),
                    ("created_unix_secs", Json::Number(created_i64)),
                    ("frame_count", Json::Number(i64::from(frame_count_u8))),
                    ("signed", Json::Bool(signed)),
                    ("summary_line", Json::s(summary_line)),
                    (
                        "frames",
                        Json::Array(frames.into_iter().map(Json::s).collect()),
                    ),
                ])),
                false,
            )
        }
        "shulni_frontier_decode" => {
            let Some(Json::Array(items)) = args.get("frames") else {
                return tool_text_result("Missing required array argument 'frames'.", true);
            };
            if items.is_empty()
                || items.len() > usize::from(crate::depot::SN_FRONTIER_QR_MAX_FRAMES)
            {
                return tool_text_result("Invalid 'frames': count must be within 1..=8.", true);
            }
            let mut owned = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return tool_text_result(
                        "Invalid 'frames': each entry must be a string.",
                        true,
                    );
                };
                if s.is_empty() || s.len() > crate::depot::SN_FRONTIER_QR_MAX_BASE45_CHARS {
                    return tool_text_result(
                        "Invalid 'frames': entry exceeds Base45 QR frame limit.",
                        true,
                    );
                }
                if s.chars()
                    .any(|c| c.is_control() || crate::backend_common::is_bidi_or_invisible(c))
                {
                    return tool_text_result(
                        "Invalid 'frames': entry contains disallowed control or invisible characters.",
                        true,
                    );
                }
                owned.push(s.to_owned());
            }
            let waterline = match crate::depot::SnSyncFrontierWaterline::decode_qr_frames(&owned) {
                Ok(w) => w,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let toml = match waterline.to_waterline_toml() {
                Ok(t) => t,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let frame_count_u8 = match u8::try_from(owned.len()) {
                Ok(n) => n,
                Err(_) => return tool_text_result("frame_count exceeds u8 range.", true),
            };
            let summary_line = match waterline.summary_line(frame_count_u8, false, true) {
                Ok(s) => s,
                Err(e) => return tool_text_result(&e.to_string(), true),
            };
            let created_i64 = match i64::try_from(waterline.created_unix_secs) {
                Ok(n) => n,
                Err(_) => {
                    return tool_text_result("created_unix_secs exceeds JSON integer range.", true);
                }
            };
            let signed = waterline.signature_hex.is_some();
            tool_text_result(
                &to_json_string(&Json::obj([
                    ("workspace_id", Json::s(waterline.workspace_id)),
                    ("repo_head_oid_hex", Json::s(waterline.repo_head_oid_hex)),
                    (
                        "crdt_frontier_blake3_hex",
                        Json::s(waterline.crdt_frontier_blake3_hex),
                    ),
                    ("created_unix_secs", Json::Number(created_i64)),
                    ("frame_count", Json::Number(i64::from(frame_count_u8))),
                    ("signed", Json::Bool(signed)),
                    ("summary_line", Json::s(summary_line)),
                    ("waterline_toml", Json::s(toml)),
                ])),
                false,
            )
        }
        other => tool_text_result(
            &format!("Unknown tool '{}'.", sanitize_error_token(other)),
            true,
        ),
    }
}

fn handle_request(req: &Json, default_cache_dir: &Path) -> Option<Json> {
    if !matches!(req, Json::Object(_)) {
        return Some(jsonrpc_err(
            Json::Null,
            -32600,
            "Invalid Request: expected JSON object.",
        ));
    }
    let id = match req.get("id") {
        None => None,
        Some(v @ (Json::Null | Json::Number(_) | Json::Str(_))) => Some(v.clone()),
        Some(_) => {
            return Some(jsonrpc_err(
                Json::Null,
                -32600,
                "Invalid Request: 'id' must be a string, number, or null.",
            ));
        }
    };
    if req.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        return Some(jsonrpc_err(
            id.unwrap_or(Json::Null),
            -32600,
            "Invalid Request: 'jsonrpc' must be \"2.0\".",
        ));
    }
    let Some(method) = req
        .get("method")
        .and_then(Json::as_str)
        .filter(|m| !m.is_empty())
    else {
        return Some(jsonrpc_err(
            id.unwrap_or(Json::Null),
            -32600,
            "Invalid Request: missing string 'method'.",
        ));
    };

    // Notifications omit `id` and expect no reply.
    let id = id?;

    let resp = match method {
        "initialize" => jsonrpc_ok(
            id,
            Json::obj([
                ("protocolVersion", Json::s(MCP_PROTOCOL_VERSION)),
                ("capabilities", Json::obj([("tools", Json::obj([]))])),
                (
                    "serverInfo",
                    Json::obj([
                        ("name", Json::s("srx-sn")),
                        ("version", Json::s(env!("CARGO_PKG_VERSION"))),
                    ]),
                ),
            ]),
        ),
        "ping" => jsonrpc_ok(id, Json::obj([])),
        "tools/list" => jsonrpc_ok(id, tools_list_payload()),
        "tools/call" => {
            let Some(params @ Json::Object(_)) = req.get("params") else {
                return Some(jsonrpc_err(
                    id,
                    -32602,
                    "Invalid params: expected JSON object.",
                ));
            };
            let Some(tool_name) = params
                .get("name")
                .and_then(Json::as_str)
                .filter(|n| !n.is_empty())
            else {
                return Some(jsonrpc_err(
                    id,
                    -32602,
                    "Invalid params: missing non-empty string 'name'.",
                ));
            };
            let empty_args = Json::obj([]);
            let args = match params.get("arguments") {
                None => &empty_args,
                Some(v @ Json::Object(_)) => v,
                Some(_) => {
                    return Some(jsonrpc_err(
                        id,
                        -32602,
                        "Invalid params: 'arguments' must be a JSON object.",
                    ));
                }
            };
            let result = call_tool(tool_name, args, default_cache_dir);
            jsonrpc_ok(id, result)
        }
        other => jsonrpc_err(
            id,
            -32601,
            &format!("Method not found: '{}'.", sanitize_error_token(other)),
        ),
    };
    Some(resp)
}

fn cap_outgoing_mcp_message(id: Option<&Json>, outgoing: String) -> Option<String> {
    if outgoing.len() <= MAX_MCP_MESSAGE_BYTES {
        return Some(outgoing);
    }
    let msg = format!(
        "Response of {} bytes exceeds the {} byte MCP message limit.",
        outgoing.len(),
        MAX_MCP_MESSAGE_BYTES
    );
    let err = to_json_string(&jsonrpc_err(
        id.cloned().unwrap_or(Json::Null),
        -32603,
        &msg,
    ));
    if err.len() <= MAX_MCP_MESSAGE_BYTES {
        return Some(err);
    }
    let null_err = to_json_string(&jsonrpc_err(Json::Null, -32603, &msg));
    (null_err.len() <= MAX_MCP_MESSAGE_BYTES).then_some(null_err)
}

/// Runs the pure-Rust MCP JSON-RPC 2.0 server loop over `reader` and `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    default_cache_dir: &Path,
) -> Result<(), String> {
    while let Some((framing, raw)) = read_message(reader)? {
        let msg = match parse_json(&raw) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = to_json_string(&jsonrpc_err(Json::Null, -32700, &e));
                if let Some(bounded) = cap_outgoing_mcp_message(None, err_resp) {
                    write_message(writer, framing, &bounded)?;
                }
                continue;
            }
        };
        if let Some(reply) = handle_request(&msg, default_cache_dir) {
            let encoded = to_json_string(&reply);
            if let Some(bounded) = cap_outgoing_mcp_message(msg.get("id"), encoded) {
                write_message(writer, framing, &bounded)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("srx-sn-mcp-{label}-{}-{nanos}", std::process::id()))
    }

    fn run_stdio(input: &str, cache_dir: &Path) -> Result<String, String> {
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();
        serve_stdio(&mut reader, &mut out, cache_dir)?;
        String::from_utf8(out).map_err(|e| e.to_string())
    }

    #[test]
    fn mcp_lifecycle_tools_and_approval_summary() -> Result<(), String> {
        let dir = unique_dir("life");
        let cache = dir.join("cache");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let file = dir.join("mod.sn");
        let src = "@no_trap\npub fn safe_add(a: U64, b: U64) -> U64 ! {} { wrap_add(a, b) }\n";
        fs::write(&file, src).map_err(|e| e.to_string())?;
        let file_esc = file.display().to_string().replace('\\', "\\\\");
        let cache_esc = cache.display().to_string().replace('\\', "\\\\");

        let mut script = String::new();
        script.push_str("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n");
        script.push_str("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n");
        script.push_str("{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n");
        let _ = writeln!(
            script,
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_stdlib_index\",\"arguments\":{{}}}}}}"
        );
        let _ = writeln!(
            script,
            "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":\"{file_esc}\",\"cache_dir\":\"{cache_esc}\",\"epoch\":1}}}}}}"
        );
        let _ = writeln!(
            script,
            "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_patch\",\"arguments\":{{\"file\":\"{file_esc}\",\"cache_dir\":\"{cache_esc}\",\"epoch\":1,\"handle\":\"@fn:0\",\"lock_contracts\":true,\"new_content\":\"pub fn safe_add(a: U64, b: U64) -> U64 ! {{}} {{ a + b }}\"}}}}}}"
        );
        let _ = writeln!(
            script,
            "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":\"{file_esc}\"}}}}}}"
        );
        let _ = writeln!(
            script,
            "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":\"{file_esc}\",\"dry_run\":true}}}}}}"
        );
        script.push_str("{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"ping\"}\n");

        let output = run_stdio(&script, &cache)?;
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 8, "got: {output}");
        assert!(lines[0].contains("2024-11-05"));
        assert!(lines[1].contains("shulni_repo_map"));
        assert!(lines[1].contains("\"search\""));
        assert!(lines[1].contains("\"execute\""));
        assert!(lines[2].contains("schema_version: 1"));
        assert!(lines[3].contains("schema_version: 3"));
        assert!(lines[4].contains("Human approval required"));
        assert!(lines[4].contains("\"isError\":true"));
        assert!(lines[5].contains("\\\"status\\\":\\\"ok\\\""));
        assert!(lines[6].contains("\\\"dry_run\\\":true"));
        assert!(lines[7].contains("\"result\":{}"));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_supports_content_length_framing_and_scrubs_secrets() -> Result<(), String> {
        let dir = unique_dir("cl");
        let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"SRX-PQC-SK1:canary\",\"arguments\":{}}}";
        let framed = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let output = run_stdio(&framed, &dir)?;
        assert!(output.starts_with("Content-Length: "));
        assert!(output.contains("[REDACTED:K-INV-12]"));
        assert!(!output.contains("canary"));
        Ok(())
    }

    #[test]
    fn mcp_handles_malformed_json_gracefully() -> Result<(), String> {
        let dir = unique_dir("bad");
        let output = run_stdio("{not json\n", &dir)?;
        assert!(output.contains("-32700"));
        Ok(())
    }

    #[test]
    fn mcp_rejects_oversized_excessive_and_duplicate_headers() {
        let long_hdr = format!(
            "X-Pad: {}\r\n\r\n",
            "a".repeat(MAX_MCP_HEADER_LINE_BYTES + 16)
        );
        let mut cursor = Cursor::new(long_hdr.into_bytes());
        assert!(read_message(&mut cursor).is_err());

        let mut many_hdrs = String::new();
        for i in 0..=MAX_MCP_HEADER_COUNT {
            let _ = writeln!(many_hdrs, "X-H-{i}: 1\r");
        }
        many_hdrs.push_str("Content-Length: 2\r\n\r\n{}");
        let mut cursor = Cursor::new(many_hdrs.into_bytes());
        assert!(read_message(&mut cursor).is_err());

        let dup_cl = b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}";
        let mut cursor = Cursor::new(dup_cl.as_slice());
        assert!(read_message(&mut cursor).is_err());
    }

    #[test]
    fn mcp_json_parser_rejects_leading_zeros_and_excess_nodes() {
        assert!(parse_json("01").is_err());
        assert!(parse_json("-00").is_err());
        assert!(parse_json("0").is_ok());

        let mut huge = String::with_capacity((MAX_JSON_NODES + 2) * 2);
        huge.push('[');
        for i in 0..=MAX_JSON_NODES {
            if i > 0 {
                huge.push(',');
            }
            huge.push('0');
        }
        huge.push(']');
        assert!(parse_json(&huge).is_err());
    }

    #[test]
    fn mcp_validates_request_shape_arguments_and_profile() -> Result<(), String> {
        let dir = unique_dir("validate");
        let non_obj = run_stdio("[]\n", &dir)?;
        assert!(non_obj.contains("-32600"), "got: {non_obj}");

        let bad_method = run_stdio("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":123}\n", &dir)?;
        assert!(bad_method.contains("-32600"), "got: {bad_method}");

        let bad_args = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_check\",\"arguments\":[]}}\n",
            &dir,
        )?;
        assert!(bad_args.contains("-32602"), "got: {bad_args}");

        let bad_profile = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_check\",\"arguments\":{\"file\":\"a.sn\",\"profile\":\"bogus\"}}}\n",
            &dir,
        )?;
        assert!(
            bad_profile.contains("\"isError\":true"),
            "got: {bad_profile}"
        );
        assert!(
            bad_profile.contains("Invalid 'profile'"),
            "got: {bad_profile}"
        );
        Ok(())
    }

    #[test]
    fn mcp_escapes_special_chars_in_tool_json_payloads() -> Result<(), String> {
        let dir = unique_dir("escape");
        #[cfg(windows)]
        let sub = dir.join("dir_with_sub\\chars");
        #[cfg(not(windows))]
        let sub = dir.join("dir\"with\\chars");
        fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
        let file = sub.join("m.sn");
        fs::write(&file, "pub fn ok() -> U32 ! {} { 1 }\n").map_err(|e| e.to_string())?;
        let file_json = to_json_string(&Json::s(file.display().to_string()));

        let req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":{file_json}}}}}}}\n"
        );
        let out = run_stdio(&req, &dir)?;
        let resp = parse_json(out.trim())?;
        let inner = resp
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(|o| o.get("text"))
            .and_then(Json::as_str)
            .ok_or_else(|| format!("missing text content: {out}"))?;
        let inner_json = parse_json(inner)?;
        assert_eq!(inner_json.get("status").and_then(Json::as_str), Some("ok"));
        assert_eq!(
            inner_json.get("file").and_then(Json::as_str),
            Some(file.display().to_string().as_str())
        );

        let fix_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"dry_run\":true}}}}}}\n"
        );
        let fix_out = run_stdio(&fix_req, &dir)?;
        let fix_resp = parse_json(fix_out.trim())?;
        let fix_inner = fix_resp
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(|o| o.get("text"))
            .and_then(Json::as_str)
            .ok_or_else(|| format!("missing fix text content: {fix_out}"))?;
        let fix_json = parse_json(fix_inner)?;
        assert_eq!(
            fix_json.get("file").and_then(Json::as_str),
            Some(file.display().to_string().as_str())
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn mcp_rejects_symlink_in_check_and_fix() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_dir("symlink");
        let real_dir = dir.join("real");
        let nested_dir = real_dir.join("nested");
        fs::create_dir_all(&nested_dir).map_err(|e| e.to_string())?;
        let outside = real_dir.join("outside.sn");
        let nested_outside = nested_dir.join("outside.sn");
        let orig = "pub fn demo(x: U32) -> U32 ! {} { let mut y: U32 = x + 1; y }\n";
        fs::write(&outside, orig).map_err(|e| e.to_string())?;
        fs::write(&nested_outside, orig).map_err(|e| e.to_string())?;
        let link = real_dir.join("link.sn");
        symlink(&outside, &link).map_err(|e| e.to_string())?;
        let link_dir = dir.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

        for path in [
            link,
            link_dir.join("outside.sn"),
            link_dir.join("nested/outside.sn"),
        ] {
            let path_json = to_json_string(&Json::s(path.display().to_string()));
            let check_req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":{path_json}}}}}}}\n"
            );
            let check_out = run_stdio(&check_req, &dir)?;
            assert!(check_out.contains("\"isError\":true"), "got: {check_out}");
            assert!(check_out.contains("symlink"), "got: {check_out}");

            let fix_req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{path_json},\"commit\":true}}}}}}\n"
            );
            let fix_out = run_stdio(&fix_req, &dir)?;
            assert!(fix_out.contains("\"isError\":true"), "got: {fix_out}");
        }
        assert_eq!(
            fs::read_to_string(&outside).map_err(|e| e.to_string())?,
            orig
        );
        assert_eq!(
            fs::read_to_string(&nested_outside).map_err(|e| e.to_string())?,
            orig
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_escapes_del_c1_bidi_and_unicode_tags_in_responses() -> Result<(), String> {
        let dir = unique_dir("invisible");
        let payload = "a\u{007F}b\u{0085}c\u{202E}d\u{2028}e\u{E0001}f";
        let encoded = to_json_string(&Json::s(payload));
        assert!(encoded.contains("\\u007f"), "got: {encoded}");
        assert!(encoded.contains("\\u0085"), "got: {encoded}");
        assert!(encoded.contains("\\u202e"), "got: {encoded}");
        assert!(encoded.contains("\\u2028"), "got: {encoded}");
        assert!(encoded.contains("\\udb40\\udc01"), "got: {encoded}");
        assert!(!encoded.contains('\u{007F}'));
        assert!(!encoded.contains('\u{0085}'));
        assert!(!encoded.contains('\u{202E}'));
        assert!(!encoded.contains('\u{2028}'));
        assert!(!encoded.contains('\u{E0001}'));

        let serialized_resp = to_json_string(&jsonrpc_ok(
            Json::Number(1),
            tool_text_result(payload, false),
        ));
        assert!(
            !serialized_resp.contains('\u{202E}'),
            "raw BiDi in resp: {serialized_resp}"
        );
        assert!(
            !serialized_resp.contains('\u{E0001}'),
            "raw Tag in resp: {serialized_resp}"
        );
        assert!(
            serialized_resp.contains("\\u202e"),
            "missing escaped BiDi: {serialized_resp}"
        );
        assert!(
            serialized_resp.contains("\\udb40\\udc01"),
            "missing escaped Tag: {serialized_resp}"
        );

        let req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"{payload}\",\"arguments\":{{}}}}}}\n"
        );
        let out = run_stdio(&req, &dir)?;
        assert!(out.contains("Unknown tool 'abcdef'."), "got: {out}");
        assert!(!out.contains('\u{202E}'), "raw BiDi in output: {out}");
        assert!(!out.contains('\u{E0001}'), "raw Tag in output: {out}");
        assert!(
            !out.contains("\\u202e"),
            "echoed BiDi escape in output: {out}"
        );
        assert!(
            !out.contains("\\udb40\\udc01"),
            "echoed Tag escape in output: {out}"
        );

        let rocket = parse_json("\"\\ud83d\\ude80\"")?;
        assert_eq!(rocket.as_str(), Some("🚀"));
        Ok(())
    }

    fn extract_tool_json(resp_line: &str) -> Result<Json, String> {
        let outer = parse_json(resp_line)?;
        let text = outer
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(|c| c.get("text"))
            .and_then(Json::as_str)
            .ok_or_else(|| format!("missing tool content text in {resp_line}"))?;
        parse_json(text)
    }

    #[test]
    fn mcp_preview_by_default_reviewed_digest_commit_and_search_execute_facade()
    -> Result<(), String> {
        let dir = unique_dir("preview-facade");
        let cache = dir.join("cas");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let file = dir.join("demo.sn");
        let orig = "pub fn add(x: U32) -> U32 ! {} {\n    let mut y: U32 = x + 1;\n    y\n}\n";
        fs::write(&file, orig).map_err(|e| e.to_string())?;
        let file_json = to_json_string(&Json::s(file.display().to_string()));
        let cache_json = to_json_string(&Json::s(cache.display().to_string()));

        // 1. search filters by category and rejects invalid category.
        let s_write = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"search\",\"arguments\":{\"category\":\"write\"}}}\n",
            &cache,
        )?;
        let sw_json = extract_tool_json(&s_write)?;
        let sw_tools = sw_json
            .get("tools")
            .and_then(Json::as_array)
            .ok_or("missing search tools")?;
        assert_eq!(sw_tools.len(), 2);
        let s_bad = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"search\",\"arguments\":{\"category\":\"bogus\"}}}\n",
            &cache,
        )?;
        assert!(s_bad.contains("\"isError\":true"));

        // 2. execute rejects recursive search/execute calls.
        for disallowed in ["search", "execute", "unknown_tool"] {
            let req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"{disallowed}\"}}}}}}\n"
            );
            let out = run_stdio(&req, &cache)?;
            assert!(
                out.contains("\"isError\":true"),
                "expected block for {disallowed}: {out}"
            );
        }

        // 3. shulni_fix defaults to preview, leaves disk unchanged, rejects bad digest, commits on match.
        let fix_prev_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json}}}}}}}\n"
        );
        let fix_prev = extract_tool_json(&run_stdio(&fix_prev_req, &cache)?)?;
        assert_eq!(
            fix_prev.get("status").and_then(Json::as_str),
            Some("preview")
        );
        assert_eq!(
            fix_prev.get("committed").and_then(Json::as_bool),
            Some(false)
        );
        let fix_digest = fix_prev
            .get("reviewed_digest")
            .and_then(Json::as_str)
            .ok_or("missing fix reviewed_digest")?
            .to_owned();
        assert_eq!(fs::read_to_string(&file).map_err(|e| e.to_string())?, orig);

        let fix_bad_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"commit\":true,\"reviewed_digest\":\"deadbeef\"}}}}}}\n"
        );
        assert!(run_stdio(&fix_bad_req, &cache)?.contains("\"isError\":true"));
        assert_eq!(fs::read_to_string(&file).map_err(|e| e.to_string())?, orig);

        let fix_commit_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"commit\":true,\"reviewed_digest\":\"{fix_digest}\"}}}}}}\n"
        );
        let fix_commit = extract_tool_json(&run_stdio(&fix_commit_req, &cache)?)?;
        assert_eq!(
            fix_commit.get("committed").and_then(Json::as_bool),
            Some(true)
        );
        let after_fix = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        assert!(!after_fix.contains("let mut"));

        // 4. execute routes shulni_cas_index + shulni_cas_patch (preview -> mismatch -> commit).
        let idx_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"shulni_cas_index\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":{cache_json},\"epoch\":1}}}}}}}}\n"
        );
        assert!(run_stdio(&idx_req, &cache)?.contains("\"isError\":false"));

        let new_fn = "pub fn add(x: U32) -> U32 ! {} {\n    let y: U32 = x + 2;\n    y\n}";
        let new_fn_json = to_json_string(&Json::s(new_fn));
        let patch_prev_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"shulni_cas_patch\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":{cache_json},\"epoch\":1,\"handle\":\"@fn:0\",\"new_content\":{new_fn_json}}}}}}}}}\n"
        );
        let patch_prev = extract_tool_json(&run_stdio(&patch_prev_req, &cache)?)?;
        assert_eq!(
            patch_prev.get("status").and_then(Json::as_str),
            Some("preview")
        );
        assert_eq!(
            patch_prev.get("committed").and_then(Json::as_bool),
            Some(false)
        );
        let patch_digest = patch_prev
            .get("reviewed_digest")
            .and_then(Json::as_str)
            .ok_or("missing patch reviewed_digest")?
            .to_owned();
        assert_eq!(
            fs::read_to_string(&file).map_err(|e| e.to_string())?,
            after_fix
        );

        let patch_bad_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"shulni_cas_patch\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":{cache_json},\"epoch\":1,\"handle\":\"@fn:0\",\"new_content\":{new_fn_json},\"commit\":true,\"reviewed_digest\":\"0000\"}}}}}}}}\n"
        );
        assert!(run_stdio(&patch_bad_req, &cache)?.contains("\"isError\":true"));
        assert_eq!(
            fs::read_to_string(&file).map_err(|e| e.to_string())?,
            after_fix
        );

        let patch_ok_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"shulni_cas_patch\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":{cache_json},\"epoch\":1,\"handle\":\"@fn:0\",\"new_content\":{new_fn_json},\"commit\":true,\"reviewed_digest\":\"{patch_digest}\"}}}}}}}}\n"
        );
        let patch_ok = extract_tool_json(&run_stdio(&patch_ok_req, &cache)?)?;
        assert_eq!(
            patch_ok.get("status").and_then(Json::as_str),
            Some("patched")
        );
        assert_eq!(
            patch_ok.get("committed").and_then(Json::as_bool),
            Some(true)
        );
        let final_src = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        assert!(final_src.contains("x + 2"), "got: {final_src}");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_rejects_duplicate_keys_invalid_headers_and_bad_jsonrpc_envelopes() -> Result<(), String>
    {
        let dir = unique_dir("envelopes");
        assert!(parse_json("{\"a\":1,\"a\":2}").is_err());

        for bad_hdr in [
            "NoColonHere\r\n\r\n{}",
            "Bad Name: 1\r\nContent-Length: 2\r\n\r\n{}",
            "Content-Length: +2\r\n\r\n{}",
        ] {
            let mut cursor = Cursor::new(bad_hdr.as_bytes());
            assert!(
                read_message(&mut cursor).is_err(),
                "expected error for header: {bad_hdr:?}"
            );
        }

        let bad_ver = run_stdio("{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}\n", &dir)?;
        assert!(bad_ver.contains("-32600"), "got: {bad_ver}");

        let missing_ver = run_stdio("{\"id\":1,\"method\":\"ping\"}\n", &dir)?;
        assert!(missing_ver.contains("-32600"), "got: {missing_ver}");

        let bad_id_bool = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":true,\"method\":\"ping\"}\n",
            &dir,
        )?;
        assert!(bad_id_bool.contains("-32600"), "got: {bad_id_bool}");

        let bad_id_obj = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}\n",
            &dir,
        )?;
        assert!(bad_id_obj.contains("-32600"), "got: {bad_id_obj}");

        let bad_params = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":[]}\n",
            &dir,
        )?;
        assert!(bad_params.contains("-32602"), "got: {bad_params}");

        let missing_name = run_stdio(
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{}}\n",
            &dir,
        )?;
        assert!(missing_name.contains("-32602"), "got: {missing_name}");
        Ok(())
    }

    #[test]
    fn mcp_fails_closed_on_mistyped_and_negative_tool_arguments() -> Result<(), String> {
        let dir = unique_dir("typed-args");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("fixme.sn");
        let orig = "pub fn demo(x: U32) -> U32 ! {} { let mut y: U32 = x + 1; y }\n";
        fs::write(&file, orig).map_err(|e| e.to_string())?;
        let file_json = to_json_string(&Json::s(file.display().to_string()));

        let bad_calls = [
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"dry_run\":\"true\"}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_check\",\"arguments\":{{\"file\":{file_json},\"max_diagnostics\":-1}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":{file_json},\"epoch\":-1}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":7}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_patch\",\"arguments\":{{\"file\":{file_json},\"handle\":\"@fn:0\",\"new_content\":\"x\",\"lock_contracts\":\"false\"}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_repo_map\",\"arguments\":{{\"path\":{file_json},\"seeds\":[123]}}}}}}\n"
            ),
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_stdlib_index\",\"arguments\":{\"max_tokens\":\"abc\"}}}\n".to_owned(),
        ];

        for req in bad_calls {
            let out = run_stdio(&req, &dir)?;
            assert!(
                out.contains("\"isError\":true"),
                "expected isError=true for {req}: got {out}"
            );
        }
        assert_eq!(fs::read_to_string(&file).map_err(|e| e.to_string())?, orig);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_fix_commit_requires_digest_even_when_unchanged_and_validates_paths_and_search()
    -> Result<(), String> {
        let dir = unique_dir("fix-digest-paths");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("clean.sn");
        fs::write(&file, "pub fn ok() -> U32 ! {} {\n    1\n}\n").map_err(|e| e.to_string())?;
        let file_json = to_json_string(&Json::s(file.display().to_string()));

        // Preview on an already-clean file (changed == false).
        let prev_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json}}}}}}}\n"
        );
        let prev = extract_tool_json(&run_stdio(&prev_req, &dir)?)?;
        assert_eq!(prev.get("changed").and_then(Json::as_bool), Some(false));
        let digest = prev
            .get("reviewed_digest")
            .and_then(Json::as_str)
            .ok_or_else(|| "missing reviewed_digest".to_owned())?
            .to_owned();

        // commit:true without or with wrong reviewed_digest must fail even when changed == false.
        let missing_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"commit\":true}}}}}}\n"
        );
        assert!(run_stdio(&missing_req, &dir)?.contains("\"isError\":true"));

        let bad_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"commit\":true,\"reviewed_digest\":\"bad\"}}}}}}\n"
        );
        assert!(run_stdio(&bad_req, &dir)?.contains("\"isError\":true"));

        // Matching reviewed_digest succeeds.
        let ok_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_fix\",\"arguments\":{{\"file\":{file_json},\"commit\":true,\"reviewed_digest\":\"{digest}\"}}}}}}\n"
        );
        let ok_resp = extract_tool_json(&run_stdio(&ok_req, &dir)?)?;
        assert_eq!(ok_resp.get("committed").and_then(Json::as_bool), Some(true));

        // search rejects oversized and control/BiDi queries.
        let big_q = "a".repeat(MAX_SEARCH_QUERY_BYTES + 1);
        let search_big = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"search\",\"arguments\":{{\"query\":\"{big_q}\"}}}}}}\n"
        );
        assert!(run_stdio(&search_big, &dir)?.contains("\"isError\":true"));

        for bad_q in ["bad\\u001b[31m", "bad\\u202equery"] {
            let req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{{\"name\":\"search\",\"arguments\":{{\"query\":\"{bad_q}\"}}}}}}\n"
            );
            assert!(run_stdio(&req, &dir)?.contains("\"isError\":true"));
        }

        // execute rejects ANSI/BiDi unknown tool without echoing raw escape or BiDi chars.
        let exec_bad = "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{\"name\":\"execute\",\"arguments\":{\"tool\":\"x\\u001b[31m\\u202ey\"}}}\n";
        let exec_out = run_stdio(exec_bad, &dir)?;
        assert!(exec_out.contains("\"isError\":true"), "got: {exec_out}");
        assert!(!exec_out.contains("\\u001b"), "raw ESC echoed: {exec_out}");
        assert!(!exec_out.contains("\\u202e"), "raw BiDi echoed: {exec_out}");
        assert!(
            !exec_out.contains('\x1b'),
            "raw ESC byte echoed: {exec_out}"
        );
        assert!(
            !exec_out.contains('\u{202E}'),
            "raw BiDi char echoed: {exec_out}"
        );

        // Tools reject empty and control/BiDi paths, cache_dir, seeds, and handles.
        let bad_calls = [
            "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_check\",\"arguments\":{\"file\":\"\"}}}\n".to_owned(),
            "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_check\",\"arguments\":{\"file\":\"a\\u202eb.sn\"}}}\n".to_owned(),
            "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_fix\",\"arguments\":{\"file\":\"a\\u001bb.sn\"}}}\n".to_owned(),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_index\",\"arguments\":{{\"file\":{file_json},\"cache_dir\":\"bad\\u202ecache\"}}}}}}\n"
            ),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":12,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_cas_patch\",\"arguments\":{{\"file\":{file_json},\"handle\":\"@fn:0\\u202e\",\"new_content\":\"x\"}}}}}}\n"
            ),
            "{\"jsonrpc\":\"2.0\",\"id\":13,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_repo_map\",\"arguments\":{\"path\":\"a\\u0000b\"}}}\n".to_owned(),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":14,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_repo_map\",\"arguments\":{{\"path\":{file_json},\"seeds\":[\"ok\",\"bad\\u202eseed\"]}}}}}}\n"
            ),
        ];
        for req in bad_calls {
            let out = run_stdio(&req, &dir)?;
            assert!(
                out.contains("\"isError\":true"),
                "expected isError=true for {req}: got {out}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_optical_frontier_encode_decode_search_execute_and_fail_closed() -> Result<(), String> {
        let dir = unique_dir("optical-frontier");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let head = "a".repeat(40);
        let crdt = "b".repeat(64);
        let sig = "c".repeat(crate::depot::SN_DEPOT_COMPSIG_BYTES * 2);
        let waterline_toml = format!(
            "version = 1\nworkspace_id = \"ws-mcp-26\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\nsignature_hex = \"{sig}\"\n"
        );
        let toml_json = to_json_string(&Json::s(&waterline_toml));

        // search discovers both frontier tools.
        let search_req = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"search\",\"arguments\":{\"query\":\"frontier\"}}}\n";
        let search_out = run_stdio(search_req, &dir)?;
        assert!(
            search_out.contains("shulni_frontier_encode"),
            "{search_out}"
        );
        assert!(
            search_out.contains("shulni_frontier_decode"),
            "{search_out}"
        );

        // Direct encode produces 3 QR frames for G17.5 waterline.
        let enc_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_frontier_encode\",\"arguments\":{{\"waterline_toml\":{toml_json}}}}}}}\n"
        );
        let enc_json = extract_tool_json(&run_stdio(&enc_req, &dir)?)?;
        assert_eq!(
            enc_json.get("workspace_id").and_then(Json::as_str),
            Some("ws-mcp-26")
        );
        assert_eq!(enc_json.get("signed"), Some(&Json::Bool(true)));
        assert_eq!(
            enc_json.get("summary_line").and_then(Json::as_str),
            Some("[QR:3/3 SIG:UNVERIFIED AIRGAP] ws-mcp-26 @ aaaaaaaaaaaa")
        );
        assert_eq!(enc_json.get("frame_count").and_then(Json::as_i64), Some(3));
        let mut frames = match enc_json.get("frames") {
            Some(Json::Array(arr)) => arr
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            _ => return Err("missing frames array".to_owned()),
        };
        assert_eq!(frames.len(), 3);
        frames.reverse();
        let frames_json = to_json_string(&Json::Array(frames.iter().map(Json::s).collect()));

        // Out-of-order decode via execute facade returns aligned JSON with canonical TOML.
        let dec_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"execute\",\"arguments\":{{\"tool\":\"shulni_frontier_decode\",\"arguments\":{{\"frames\":{frames_json}}}}}}}}}\n"
        );
        let dec_resp = parse_json(&run_stdio(&dec_req, &dir)?)?;
        let dec_text = dec_resp
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(|c| match c {
                Json::Array(items) => items.first(),
                _ => None,
            })
            .and_then(|i| i.get("text"))
            .and_then(Json::as_str)
            .ok_or_else(|| "missing decoded JSON text".to_owned())?;
        let dec_payload = parse_json(dec_text)?;
        assert_eq!(
            dec_payload.get("waterline_toml").and_then(Json::as_str),
            Some(waterline_toml.as_str())
        );
        assert_eq!(dec_payload.get("signed"), Some(&Json::Bool(true)));
        assert_eq!(dec_payload.get("frame_count"), Some(&Json::Number(3)));
        assert!(
            dec_payload
                .get("summary_line")
                .and_then(Json::as_str)
                .is_some_and(|s| s.starts_with("[QR:3/3 SIG:UNVERIFIED AIRGAP] "))
        );

        // Fail closed on tampered frame and oversized TOML.
        let bad_frame = "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"shulni_frontier_decode\",\"arguments\":{\"frames\":[\"SRX-FRONTIER-V1:1/1:ZZZ\"]}}}\n";
        assert!(run_stdio(bad_frame, &dir)?.contains("\"isError\":true"));

        let huge_toml = "x".repeat(crate::depot::SN_FRONTIER_WATERLINE_MAX_TOML_BYTES + 1);
        let huge_req = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_frontier_encode\",\"arguments\":{{\"waterline_toml\":{}}}}}}}\n",
            to_json_string(&Json::s(huge_toml))
        );
        assert!(run_stdio(&huge_req, &dir)?.contains("\"isError\":true"));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_frontier_decode_rejects_control_and_invisible_frame_chars() -> Result<(), String> {
        let dir =
            std::env::temp_dir().join(format!("srx-sn-mcp-frontier-ctrl-{}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for bad in [
            "SRX-FRONTIER-V1:1/1:AA\x1b[31m",
            "SRX-FRONTIER-V1:1/1:AA\0",
            "SRX-FRONTIER-V1:1/1:AA\u{202E}",
            "SRX-FRONTIER-V1:1/1:AA\u{E0001}",
        ] {
            let req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"shulni_frontier_decode\",\"arguments\":{{\"frames\":[{}]}}}}}}\n",
                to_json_string(&Json::s(bad))
            );
            let out = run_stdio(&req, &dir)?;
            assert!(
                out.contains("\"isError\":true"),
                "expected error for {bad:?}: {out}"
            );
            assert!(!out.contains("\\u001b"), "ESC echoed in {out}");
            assert!(!out.contains("\\u0000"), "NUL echoed in {out}");
            assert!(!out.contains("\\u202e"), "RLO echoed in {out}");
            assert!(!out.contains("\\udb40"), "tag echoed in {out}");
        }
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn mcp_sanitizes_errors_bounds_paths_and_caps_outgoing_messages() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("srx-sn-mcp-err-cap-{}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        // Unknown tool & unknown method sanitize ANSI/BiDi/K-INV-12 secrets.
        let bad_tool_req = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"SRX-PQC-\\u001b[31mSK1:tool_canary\\u202e\",\"arguments\":{}}}\n";
        let tool_out = run_stdio(bad_tool_req, &dir)?;
        assert!(tool_out.contains("[REDACTED:K-INV-12]"), "got: {tool_out}");
        assert!(!tool_out.contains("tool_canary"), "got: {tool_out}");
        assert!(!tool_out.contains("\\u001b"), "got: {tool_out}");
        assert!(!tool_out.contains("\\u202e"), "got: {tool_out}");

        let bad_method_req = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"SRX-PQC-\\u001b[31mSK1:meth_canary\\u202e\"}\n";
        let meth_out = run_stdio(bad_method_req, &dir)?;
        assert!(meth_out.contains("[REDACTED:K-INV-12]"), "got: {meth_out}");
        assert!(!meth_out.contains("meth_canary"), "got: {meth_out}");
        assert!(!meth_out.contains("\\u001b"), "got: {meth_out}");
        assert!(!meth_out.contains("\\u202e"), "got: {meth_out}");

        // Duplicate JSON key error sanitizes secret/control chars.
        let dup_err = parse_json(
            "{\"SRX-PQC-\\u001b[31mSK1:dup_canary\\u202e\":1,\"SRX-PQC-\\u001b[31mSK1:dup_canary\\u202e\":2}",
        )
        .err()
        .ok_or("expected duplicate key error")?;
        assert!(dup_err.contains("[REDACTED:K-INV-12]"), "got: {dup_err}");
        assert!(!dup_err.contains("dup_canary"), "got: {dup_err}");
        assert!(!dup_err.contains('\x1b'), "got: {dup_err}");
        assert!(!dup_err.contains('\u{202E}'), "got: {dup_err}");

        // Invalid Content-Length header error sanitizes secret/control chars.
        let bad_hdr = b"Content-Length: SRX-PQC-\x1b[31mSK1:hdr_canary\r\n\r\n";
        let mut cur = Cursor::new(&bad_hdr[..]);
        let hdr_err = read_message(&mut cur)
            .err()
            .ok_or("expected invalid Content-Length error")?;
        assert!(hdr_err.contains("[REDACTED:K-INV-12]"), "got: {hdr_err}");
        assert!(!hdr_err.contains("hdr_canary"), "got: {hdr_err}");
        assert!(!hdr_err.contains('\x1b'), "got: {hdr_err}");

        for sample in [
            "\u{009B}SRX-PQC-SK1:mcp_csi",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:mcp_esc",
        ] {
            assert_eq!(sanitize_error_token(sample), "[REDACTED:K-INV-12]");
        }

        // Path length cap.
        let ok_path = "a".repeat(MAX_MCP_PATH_BYTES);
        let over_path = "a".repeat(MAX_MCP_PATH_BYTES + 1);
        assert!(validate_mcp_path("file", &ok_path).is_ok());
        assert!(validate_mcp_path("file", &over_path).is_err());

        // Outgoing message cap converts oversized response (and oversized id) to bounded -32603.
        let big = "x".repeat(MAX_MCP_MESSAGE_BYTES + 1);
        let capped = cap_outgoing_mcp_message(Some(&Json::Number(7)), big.clone())
            .ok_or("expected bounded error response")?;
        assert!(capped.len() <= MAX_MCP_MESSAGE_BYTES);
        assert!(capped.contains("-32603"), "got: {capped}");
        assert!(capped.contains("\"id\":7"), "got: {capped}");

        let huge_id = Json::s("i".repeat(MAX_MCP_MESSAGE_BYTES));
        let capped_null = cap_outgoing_mcp_message(Some(&huge_id), big)
            .ok_or("expected null-id bounded error response")?;
        assert!(capped_null.len() <= MAX_MCP_MESSAGE_BYTES);
        assert!(capped_null.contains("-32603"), "got: {capped_null}");
        assert!(capped_null.contains("\"id\":null"), "got: {capped_null}");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
