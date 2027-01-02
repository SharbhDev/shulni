//! Zero-dependency pure-Rust repository automation for Shulni (`sn` / `.sn`).

pub mod agent_edit;
pub mod agents;
pub mod agents_core;
pub mod bench;
pub mod bench_asset_gen;
pub mod bench_devloop;
pub mod bench_llg;
pub mod cc_driver;
pub mod changelog;
pub mod compiler;
pub mod compiler_ddc;
pub mod compiler_native;
mod compiler_native_blake3;
mod compiler_native_budget;
mod compiler_native_cas;
mod compiler_native_cas_scan;
mod compiler_native_core_cli;
mod compiler_native_depot;
mod compiler_native_fix;
mod compiler_native_frontier;
mod compiler_native_fs;
mod compiler_native_graph;
mod compiler_native_graph_store;
mod compiler_native_graph_store_codec;
mod compiler_native_guide;
mod compiler_native_inspect;
mod compiler_native_map_trap;
mod compiler_native_mcp;
mod compiler_native_mcp_tools;
mod compiler_native_pkg;
mod compiler_native_repomap;
mod compiler_native_scrub;
mod compiler_native_sha256;
mod compiler_native_wasm;
mod compiler_native_wasm_emit;
mod compiler_native_worker;
mod compiler_native_worker_queries;
mod compiler_native_worker_queries_ext1;
mod compiler_native_worker_queries_ext2;
pub mod compiler_seed;
pub mod compiler_seed_scale;
pub mod docs;
pub mod flow;
pub mod g2;
pub mod gates;
pub mod hook;
pub mod learn;
pub mod learn_core;
pub mod oracle_soak;
pub mod plan;
pub mod push;
pub mod refcheck;
pub mod refcheck_core;
pub mod release;
pub mod sha256;
pub mod site;
pub mod sn_diff;
pub mod sram_receipt;
pub mod studio_wasm;
pub mod verify;
pub mod verify_worker;
pub mod version;

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_VERSION_FILE_BYTES: u64 = 64 * 1024;
const MAX_WALK_DEPTH: usize = 64;
const MAX_WALK_ENTRIES: usize = 32_768;

pub const fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

const TELEMETRY_REDACTED_TAG: &str = "[REDACTED:K-INV-12]";
const SECRET_CANARY_PREFIXES: &[&str] = &[
    "SRX-PQC-SK1:",
    "SRX-PQC-WRAP1:",
    "SRX-SECRET:",
    "AKIA",
    "ASIA",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "sk-ant-",
    "sk-proj-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "sk_live_",
    "rk_live_",
    "-----BEGIN ",
];

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    for (idx, _) in haystack.char_indices() {
        if starts_with_ignore_ascii_case(&haystack[idx..], needle) {
            return Some(idx);
        }
    }
    None
}

fn skip_csi_sequence_inner(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    preserve_prefix_chars: bool,
) {
    let mut had_params_or_interm = false;
    while let Some(&c) = chars.peek() {
        if ('0'..='?').contains(&c) {
            had_params_or_interm = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    while let Some(&c) = chars.peek() {
        if ('!'..='/').contains(&c) {
            had_params_or_interm = true;
            let _ = chars.next();
        } else {
            break;
        }
    }
    if (!preserve_prefix_chars || had_params_or_interm)
        && let Some(&c) = chars.peek()
        && ('@'..='~').contains(&c)
    {
        let _ = chars.next();
    }
}

fn skip_st_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, allow_bel: bool) {
    while let Some(next) = chars.next() {
        if (allow_bel && next == '\x07') || next == '\u{009C}' {
            break;
        }
        if next == '\x1b' && chars.peek().copied() == Some('\\') {
            let _ = chars.next();
            break;
        }
    }
}

fn strip_terminal_escapes_inner(input: &str, preserve_prefix_chars: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
                }
                Some(']') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, true);
                }
                Some('P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_st_sequence(&mut chars, false);
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    while let Some(&next) = chars.peek() {
                        if ('!'..='/').contains(&next) {
                            let _ = chars.next();
                        } else {
                            break;
                        }
                    }
                    if !preserve_prefix_chars
                        && let Some(&next) = chars.peek()
                        && ('0'..='~').contains(&next)
                    {
                        let _ = chars.next();
                    }
                }
                Some('0'..='~') if !preserve_prefix_chars => {
                    let _ = chars.next();
                }
                _ => {}
            },
            '\u{009B}' => {
                skip_csi_sequence_inner(&mut chars, preserve_prefix_chars);
            }
            '\u{009D}' => {
                skip_st_sequence(&mut chars, true);
            }
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_st_sequence(&mut chars, false);
            }
            '\r' => {}
            _ if (c.is_control() && !matches!(c, '\n' | '\t')) || is_invisible_or_bidi(c) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Strips 7-bit ANSI and 8-bit C1 terminal escape sequences, `\r`, non-whitespace controls,
/// and BiDi/invisible formatting characters while preserving `\n` and `\t`.
pub fn strip_terminal_escapes(input: &str) -> String {
    strip_terminal_escapes_inner(input, false)
}

fn count_secret_prefixes(text: &str) -> usize {
    let mut count = 0usize;
    let mut cursor = 0usize;
    while cursor < text.len() {
        let rest = &text[cursor..];
        if let Some((_, prefix_len)) =
            match_secret_prefix(rest, is_bearer_word_boundary(text, cursor))
        {
            count += 1;
            cursor += prefix_len;
        } else if let Some(ch) = rest.chars().next() {
            cursor += ch.len_utf8();
        } else {
            break;
        }
    }
    count
}

fn is_bearer_word_boundary(raw: &str, cursor: usize) -> bool {
    cursor == 0
        || !matches!(
            raw.as_bytes()[cursor - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
        )
}

fn match_secret_prefix(rest: &str, allow_bearer: bool) -> Option<(&'static str, usize)> {
    if allow_bearer && starts_with_ignore_ascii_case(rest, "Bearer") {
        let after = &rest["Bearer".len()..];
        let ws_len = after
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if ws_len > 0 {
            return Some(("Bearer ", "Bearer".len() + ws_len));
        }
    }
    SECRET_CANARY_PREFIXES
        .iter()
        .copied()
        .filter(|prefix| *prefix != "Bearer ")
        .find(|prefix| starts_with_ignore_ascii_case(rest, prefix))
        .map(|prefix| (prefix, prefix.len()))
}

fn skip_csi_bytes(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (b'0'..=b'?').contains(&bytes[i]) {
        i += 1;
    }
    while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
        i += 1;
    }
    if i < bytes.len() && (b'@'..=b'~').contains(&bytes[i]) {
        i += 1;
    }
    i
}

fn skip_st_bytes(bytes: &[u8], mut i: usize, allow_bel: bool) -> usize {
    while i < bytes.len() {
        if allow_bel && bytes[i] == 0x07 {
            return i + 1;
        }
        if bytes[i] == 0xC2 && bytes.get(i + 1) == Some(&0x9C) {
            return i + 2;
        }
        if bytes[i] == 0x1B && bytes.get(i + 1) == Some(&b'\\') {
            return i + 2;
        }
        i += 1;
    }
    i
}

fn skip_escape_in_secret_token(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first().copied() == Some(0xC2) {
        return match bytes.get(1).copied() {
            Some(0x9B) => Some(skip_csi_bytes(bytes, 2)),
            Some(0x9D) => Some(skip_st_bytes(bytes, 2, true)),
            Some(0x90 | 0x98 | 0x9E | 0x9F) => Some(skip_st_bytes(bytes, 2, false)),
            _ => None,
        };
    }
    if bytes.first().copied() != Some(0x1B) {
        return None;
    }
    let next = match bytes.get(1).copied() {
        Some(b'[') => skip_csi_bytes(bytes, 2),
        Some(b']') => skip_st_bytes(bytes, 2, true),
        Some(b'P' | b'X' | b'^' | b'_') => skip_st_bytes(bytes, 2, false),
        Some(b'(' | b')' | b'*' | b'+' | b'#' | b'%') => {
            let mut i = 2usize;
            while i < bytes.len() && (b'!'..=b'/').contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() && (b'0'..=b'~').contains(&bytes[i]) {
                i += 1;
            }
            i
        }
        Some(b'0'..=b'~') => 2,
        _ => 1,
    };
    Some(next)
}

fn find_secret_token_end(after_prefix: &str) -> usize {
    let mut i = 0usize;
    while i < after_prefix.len() {
        if let Some(esc_len) = skip_escape_in_secret_token(&after_prefix[i..]) {
            i += esc_len;
            continue;
        }
        let Some(ch) = after_prefix[i..].chars().next() else {
            break;
        };
        if ch.is_whitespace()
            || matches!(
                ch,
                ',' | ';' | ')' | ']' | '}' | '\'' | '"' | '\n' | '\r' | '\t'
            )
        {
            return i;
        }
        i += ch.len_utf8();
    }
    after_prefix.len()
}

fn redact_secrets_impl(input: &str, strip_plain: bool, max_bytes: Option<usize>) -> (String, bool) {
    let cap = max_bytes.map_or(input.len(), |m| input.len().min(m));
    let mut out = String::with_capacity(cap);
    let mut truncated = false;
    let mut cursor = 0usize;
    while cursor < input.len() {
        let rest = &input[cursor..];
        if let Some((prefix, prefix_len)) =
            match_secret_prefix(rest, is_bearer_word_boundary(input, cursor))
        {
            let after_prefix = &rest[prefix_len..];
            let skip = if prefix == "-----BEGIN " {
                if let Some(end_idx) = find_ignore_ascii_case(after_prefix, "-----END ") {
                    let tail = &after_prefix[end_idx + "-----END ".len()..];
                    if let Some(close_dashes) = tail.find("-----") {
                        prefix_len + end_idx + "-----END ".len() + close_dashes + 5
                    } else {
                        rest.len()
                    }
                } else {
                    rest.len()
                }
            } else if prefix == "Bearer " {
                let mut esc_lead = 0usize;
                while let Some(step) = skip_escape_in_secret_token(&after_prefix[esc_lead..]) {
                    esc_lead += step;
                }
                if matches!(
                    match_secret_prefix(&after_prefix[esc_lead..], true),
                    Some(("Bearer " | "-----BEGIN ", _))
                ) {
                    prefix_len + esc_lead
                } else {
                    prefix_len + find_secret_token_end(after_prefix)
                }
            } else {
                prefix_len + find_secret_token_end(after_prefix)
            };
            if let Some(limit) = max_bytes
                && out.len().saturating_add(TELEMETRY_REDACTED_TAG.len()) > limit
            {
                truncated = true;
                break;
            }
            out.push_str(TELEMETRY_REDACTED_TAG);
            cursor += skip;
        } else if let Some(ch) = rest.chars().next() {
            if strip_plain {
                let mut next_secret = rest.len();
                let mut pos = ch.len_utf8();
                while pos < rest.len() {
                    if match_secret_prefix(
                        &rest[pos..],
                        is_bearer_word_boundary(input, cursor + pos),
                    )
                    .is_some()
                    {
                        next_secret = pos;
                        break;
                    }
                    let Some(c) = rest[pos..].chars().next() else {
                        break;
                    };
                    pos += c.len_utf8();
                }
                let plain = &rest[..next_secret];
                let strict = strip_terminal_escapes(plain);
                if plain.contains('\x1b') || plain.contains('\u{009B}') {
                    let soft = strip_terminal_escapes_inner(plain, true);
                    if count_secret_prefixes(&soft) > count_secret_prefixes(&strict) {
                        out.push_str(&soft);
                    } else {
                        out.push_str(&strict);
                    }
                } else {
                    out.push_str(&strict);
                }
                cursor += next_secret;
            } else {
                if let Some(limit) = max_bytes
                    && out.len().saturating_add(ch.len_utf8()) > limit
                {
                    truncated = true;
                    break;
                }
                out.push(ch);
                cursor += ch.len_utf8();
            }
        } else {
            break;
        }
    }
    (out, truncated)
}

fn strip_non_escape_invisibles(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if is_invisible_or_bidi(ch) {
            continue;
        }
        if ch.is_control()
            && !matches!(ch, '\n' | '\t' | '\x1b' | '\x07')
            && !('\u{0080}'..='\u{009F}').contains(&ch)
        {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strips terminal escapes first (blocking escape/C1/CR/invisible-split secrets), redacts
/// `K-INV-12` secret spans without clipping CSI/ESC-prefixed secrets, and truncates safely
/// at a UTF-8 boundary to `max_bytes`.
pub fn scrub_terminal_text(raw: &str, max_bytes: usize, append_ellipsis: bool) -> String {
    let max_scan = max_bytes.saturating_mul(8).max(4_096);
    let mut scan_end = raw.len().min(max_scan);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scan_truncated = raw.len() > scan_end;
    let normalized = strip_non_escape_invisibles(&raw[..scan_end]);
    let (pass1, _) = redact_secrets_impl(&normalized, true, None);
    let (mut out, cap_truncated) = redact_secrets_impl(&pass1, false, Some(max_bytes));
    if append_ellipsis && (scan_truncated || cap_truncated) {
        out.push_str(" ... [truncated]");
    }
    out
}

pub(crate) fn is_control_or_invisible(c: char) -> bool {
    c.is_control() || is_invisible_or_bidi(c)
}

pub(crate) fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if is_invisible_or_bidi(c) => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

#[cfg(unix)]
pub(crate) const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

pub(crate) fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(crate) fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

pub(crate) fn read_regular_bytes_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(format!("path '{}' changed during open", path.display()));
        }
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    Ok(buf)
}

pub(crate) fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let buf = read_regular_bytes_capped(path, max_bytes)?;
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8: {e}"))
}

pub(crate) fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let expected = match path.as_os_str().to_str() {
            Some("/tmp") => "private/tmp",
            Some("/var") => "private/var",
            Some("/etc") => "private/etc",
            _ => return false,
        };
        matches!(
            fs::read_link(path).ok().and_then(|t| t.to_str().map(str::to_owned)),
            Some(target) if target == expected || target == format!("/{expected}")
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

pub(crate) fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(format!(
                    "path '{}' must be a regular non-symlink file",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed inspecting '{}': {e}", path.display())),
    }
}

pub(crate) fn reject_symlink_ancestors(dir: &Path) -> Result<(), String> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty()
            || ancestor.parent().is_none()
            || is_system_root_symlink(ancestor)
        {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(format!(
                        "directory ancestor '{}' must be a regular non-symlink directory",
                        ancestor.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("failed inspecting '{}': {e}", ancestor.display())),
        }
    }
    Ok(())
}

pub(crate) fn ensure_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_ancestors(cur)?;
                let dir_ok = if is_system_root_symlink(cur) {
                    fs::metadata(cur)
                        .map_err(|e| format!("failed inspecting '{}': {e}", cur.display()))?
                        .file_type()
                        .is_dir()
                } else {
                    is_real_dir(cur)
                };
                if !dir_ok {
                    return Err(format!(
                        "directory '{}' must be a regular non-symlink directory",
                        cur.display()
                    ));
                }
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => {
                return Err(format!("failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(format!("failed creating '{}': {err}", sub.display()));
            }
        }
        reject_symlink_ancestors(&sub)?;
        if !is_real_dir(&sub) {
            return Err(format!(
                "directory '{}' must be a regular non-symlink directory",
                sub.display()
            ));
        }
    }
    reject_symlink_ancestors(dir)?;
    let final_ok = if is_system_root_symlink(dir) {
        fs::metadata(dir)
            .map_err(|e| format!("failed inspecting '{}': {e}", dir.display()))?
            .file_type()
            .is_dir()
    } else {
        is_real_dir(dir)
    };
    if !final_ok {
        return Err(format!(
            "directory '{}' must be a regular non-symlink directory",
            dir.display()
        ));
    }
    Ok(())
}

pub(crate) fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_ancestors(parent)?;
    let parent_ok = if is_system_root_symlink(parent) {
        fs::metadata(parent).is_ok_and(|m| m.file_type().is_dir())
    } else {
        is_real_dir(parent)
    };
    if !parent_ok {
        return Err(format!(
            "parent directory '{}' must be a regular non-symlink directory",
            parent.display()
        ));
    }
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("xtask");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{fname}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "failed creating temp file '{}': {e}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "failed allocating unique temp file for '{}'",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let fmeta = file
            .metadata()
            .map_err(|e| format!("failed stating temp file '{}': {e}", tmp.display()))?;
        if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
            return Err(format!(
                "temp file '{}' is not a regular file",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("failed writing temp file '{}': {e}", tmp.display()))
    })();
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = reject_symlink_ancestors(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed replacing '{}': {e}", path.display()));
    }
    Ok(())
}

/// Normalize a path string to POSIX forward slashes for cross-OS checks.
pub fn to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Read the repository `VERSION` string.
pub fn read_version(repo_root: &Path) -> Result<String, String> {
    let raw = read_regular_utf8_capped(&repo_root.join("VERSION"), MAX_VERSION_FILE_BYTES)
        .map_err(|e| format!("Failed reading VERSION: {e}"))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("VERSION file is empty.".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Locate the repository root from the current directory or `CARGO_MANIFEST_DIR`.
pub fn detect_repo_root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("Failed reading cwd: {e}"))?;
    let mut cur = cwd.as_path();
    loop {
        if cur.join("VERSION").is_file() && cur.join(".srx/gates.yaml").is_file() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    if let Some(manifest) = std::env::var_os("CARGO_MANIFEST_DIR") {
        let m = PathBuf::from(manifest);
        if let Some(root) = m.parent().and_then(Path::parent)
            && root.join("VERSION").is_file()
        {
            return Ok(root.to_path_buf());
        }
    }
    Err("Could not locate Shulni repository root (missing VERSION and .srx/gates.yaml).".to_owned())
}

/// Collect files with a given extension recursively in deterministic sorted order.
pub fn collect_files_with_ext(dir: &Path, ext: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    reject_symlink_ancestors(dir)?;
    let dir_meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("Failed inspecting dir '{}': {e}", dir.display())),
    };
    if is_symlink_or_reparse(&dir_meta) {
        return Err(format!("Refusing symlink directory '{}'", dir.display()));
    }
    if !dir_meta.file_type().is_dir() {
        return Ok(out);
    }
    let mut visited = 0usize;
    walk_ext(dir, ext, 0, &mut visited, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_ext(
    dir: &Path,
    ext: &str,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > MAX_WALK_DEPTH {
        return Err(format!(
            "Directory recursion exceeded {MAX_WALK_DEPTH} levels at '{}'",
            dir.display()
        ));
    }
    let mut entries = Vec::new();
    for entry in
        fs::read_dir(dir).map_err(|e| format!("Failed reading dir '{}': {e}", dir.display()))?
    {
        if *visited >= MAX_WALK_ENTRIES {
            return Err(format!(
                "Directory scan exceeded {MAX_WALK_ENTRIES} entries at '{}'",
                dir.display()
            ));
        }
        *visited += 1;
        entries.push(entry.map_err(|e| format!("Failed iterating dir '{}': {e}", dir.display()))?);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Failed reading metadata '{}': {e}", path.display()))?;
        if is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.file_type().is_dir() {
            let name = entry.file_name();
            if name == "target" || name == ".git" || name == "drafts" {
                continue;
            }
            walk_ext(&path, ext, depth + 1, visited, out)?;
        } else if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some(ext)
        {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod lib_hardening_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-xtask-lib-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_version_and_collect_files_enforce_caps() {
        let dir = unique_temp_dir("ok");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("VERSION"), "0.1.0\n");
        let _ = fs::write(dir.join("a.md"), "# hi\n");
        assert_eq!(read_version(&dir).ok().as_deref(), Some("0.1.0"));
        assert_eq!(collect_files_with_ext(&dir, "md").map(|v| v.len()), Ok(1));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.txt");
            let _ = fs::write(&outside, "9.9.9\n");
            let _ = fs::remove_file(dir.join("VERSION"));
            let _ = symlink(&outside, dir.join("VERSION"));
            assert!(read_version(&dir).is_err());

            let _ = symlink(&outside, dir.join("sym.md"));
            assert_eq!(collect_files_with_ext(&dir, "md").map(|v| v.len()), Ok(1));

            let real_sub = dir.join("real_sub");
            let _ = fs::create_dir_all(real_sub.join("inner"));
            let _ = fs::write(real_sub.join("inner/doc.md"), "# doc\n");
            let link_sub = dir.join("link_sub");
            let _ = symlink(&real_sub, &link_sub);
            assert!(collect_files_with_ext(&link_sub, "md").is_err());
            assert!(collect_files_with_ext(&link_sub.join("inner"), "md").is_err());
            assert_eq!(
                collect_files_with_ext(&real_sub.join("missing"), "md"),
                Ok(Vec::new())
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn unix_o_nofollow_rejects_symlink_at_open_syscall() -> Result<(), String> {
        use std::os::unix::fs::{OpenOptionsExt, symlink};

        let dir = unique_temp_dir("nofollow");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let regular = dir.join("regular.txt");
        let link = dir.join("link.txt");
        fs::write(&regular, "ok").map_err(|e| e.to_string())?;
        symlink(&regular, &link).map_err(|e| e.to_string())?;

        let mut opts = OpenOptions::new();
        opts.read(true)
            .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        let ok_res = opts.open(&regular);
        let err_res = opts.open(&link);
        let _ = fs::remove_dir_all(&dir);

        if let Err(err) = ok_res {
            return Err(format!("regular file open failed: {err}"));
        }
        if err_res.is_ok() {
            return Err("O_NOFOLLOW allowed opening a symlink".to_owned());
        }
        Ok(())
    }

    #[test]
    fn scrub_terminal_text_strips_escapes_vs_and_redacts_split_secrets() {
        let dirty = concat!(
            "\x1b[31merr\x1b[0m \x1b]0;title\x07 \x1bPdcs\x1b\\",
            "\u{009B}2J \u{009D}0;t\u{009C} \u{202E}bidi \u{200B}zw ",
            "\u{FE0F}vs \u{E0100}ivs ",
            "SRX-PQC-\u{FE0F}SK1:vs_canary ",
            "SRX-PQC-\rSK1:cr_canary ",
            "Bea\u{E0100}rer jwt_canary ",
            "SRX-SECRET:sec_canary",
        );
        let clean = scrub_terminal_text(dirty, 512, false);
        for forbidden in [
            "\x1b",
            "\u{009B}",
            "\u{009D}",
            "\u{009C}",
            "\r",
            "\u{202E}",
            "\u{200B}",
            "\u{FE0F}",
            "\u{E0100}",
            "vs_canary",
            "cr_canary",
            "jwt_canary",
            "sec_canary",
        ] {
            assert!(
                !clean.contains(forbidden),
                "unexpected {forbidden:?} in {clean:?}"
            );
        }
        assert_eq!(clean.matches(TELEMETRY_REDACTED_TAG).count(), 4);

        let multibyte = "é".repeat(40);
        let trunc = scrub_terminal_text(&multibyte, 11, true);
        assert!(trunc.ends_with(" ... [truncated]"), "{trunc:?}");
        assert!(trunc.starts_with(&"é".repeat(5)), "{trunc:?}");

        let bearer_dirty = "Bearer   tok_space Bearer\ttok_tab Bea\u{FE0F}rer\ttok_vs";
        let bearer_clean = scrub_terminal_text(bearer_dirty, 256, false);
        for forbidden in ["tok_space", "tok_tab", "tok_vs", "\u{FE0F}"] {
            assert!(
                !bearer_clean.contains(forbidden),
                "unexpected {forbidden:?} in {bearer_clean:?}"
            );
        }
        assert_eq!(bearer_clean.matches(TELEMETRY_REDACTED_TAG).count(), 3);
    }

    #[test]
    fn write_atomic_nofollow_writes_regular_and_rejects_symlinks_and_ancestors()
    -> Result<(), String> {
        let dir = unique_temp_dir("atomic");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let target = dir.join("out.txt");
        write_atomic_nofollow(&target, b"hello")?;
        assert_eq!(read_regular_utf8_capped(&target, 64)?, "hello");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_file = dir.join("link.txt");
            symlink(&target, &link_file).map_err(|e| e.to_string())?;
            assert!(write_atomic_nofollow(&link_file, b"nope").is_err());

            let real_sub = dir.join("real_sub");
            fs::create_dir_all(&real_sub).map_err(|e| e.to_string())?;
            write_atomic_nofollow(&real_sub.join("inside.txt"), b"secret")?;
            let existing_sub = real_sub.join("existing_sub");
            fs::create_dir_all(&existing_sub).map_err(|e| e.to_string())?;
            let link_dir = dir.join("link_dir");
            symlink(&real_sub, &link_dir).map_err(|e| e.to_string())?;
            assert!(write_atomic_nofollow(&link_dir.join("out.txt"), b"nope").is_err());
            assert!(write_atomic_nofollow(&link_dir.join("nested/out.txt"), b"nope").is_err());
            assert!(read_regular_utf8_capped(&link_dir.join("inside.txt"), 64).is_err());
            assert!(ensure_safe_dir_nofollow(&link_dir.join("existing_sub")).is_err());
            assert!(ensure_safe_dir_nofollow(&link_dir.join("existing_sub/new_sub")).is_err());
            assert!(!existing_sub.join("new_sub").exists());
        }
        let nested_real = dir.join("a/b/c");
        ensure_safe_dir_nofollow(&nested_real)?;
        assert!(is_real_dir(&nested_real));
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn workspace_o_nofollow_definitions_are_linux_arm64_safe() -> Result<(), String> {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let crates_dir = manifest_dir
            .parent()
            .ok_or_else(|| "missing crates/ parent dir".to_owned())?;
        let mut def_count = 0usize;
        let mut crate_dirs: Vec<PathBuf> = Vec::new();
        for entry in fs::read_dir(crates_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let src = entry.path().join("src");
            if src.is_dir() {
                crate_dirs.push(src);
            }
        }
        crate_dirs.sort();
        for src_dir in crate_dirs {
            let rs_files = collect_files_with_ext(&src_dir, "rs")?;
            for path in rs_files {
                let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let prod = text.split("#[cfg(test)]").next().unwrap_or(&text);
                if path.ends_with("crates/sn-xtask/src/lib.rs") && !prod.contains("0o100000") {
                    return Err("sn-xtask/src/lib.rs missing 0o100000".to_owned());
                }
                let defines_nofollow =
                    prod.contains("fn unix_o_nofollow(") || prod.contains("const UNIX_O_NOFOLLOW:");
                if !defines_nofollow {
                    continue;
                }
                def_count += 1;
                // Unknown unix targets must fail closed at compile time, never fall back to `0`.
                // The `*_core.rs` files are cross-repo parity copies with locked SHA-256 digests
                // owned by Sharbh; they adopt the fallback when the upstream copies change.
                let parity_locked = ["agents_core.rs", "learn_core.rs", "refcheck_core.rs"]
                    .iter()
                    .any(|name| path.ends_with(name));
                if !parity_locked
                    && (!prod.contains("compile_error!(\"unsupported unix target")
                        || prod.contains("\n        0\n    }\n}"))
                {
                    return Err(format!(
                        "{} lacks a compile_error! fallback for unknown unix O_NOFOLLOW targets",
                        path.display()
                    ));
                }
                if prod.contains("0x1_0000")
                    || prod.contains("0x10000")
                    || prod.contains("0o200000")
                {
                    return Err(format!(
                        "{} uses Linux ARM64 O_DIRECT instead of O_NOFOLLOW",
                        path.display()
                    ));
                }
                if !prod.contains("0o100000")
                    || !prod.contains("0o400000")
                    || !prod.contains("target_arch = \"aarch64\"")
                {
                    return Err(format!(
                        "{} is missing canonical Linux ARM64/generic O_NOFOLLOW flags",
                        path.display()
                    ));
                }
            }
        }
        if def_count < 9 {
            return Err(format!(
                "expected at least 9 canonical O_NOFOLLOW definitions, found {def_count}"
            ));
        }
        Ok(())
    }

    #[test]
    fn json_escape_encodes_rfc8259_controls_bidi_and_tags() {
        let escaped = json_escape(
            "a\"\\\n\r\t\x00\x1b\u{007F}\u{0085}\u{2028}\u{202E}\u{FE00}\u{E0001}\u{E0100}b",
        );
        assert_eq!(
            escaped,
            "a\\\"\\\\\\n\\r\\t\\u0000\\u001b\\u007f\\u0085\\u2028\\u202e\\ufe00\\udb40\\udc01\\udb40\\udd00b"
        );
        assert!(is_invisible_or_bidi('\u{FE0F}'));
        assert!(is_invisible_or_bidi('\u{E0100}'));
        assert_eq!(
            scrub_terminal_text("tok=sk_\u{FE0F}live_vs16", 128, false),
            "tok=[REDACTED:K-INV-12]"
        );
        for sample in [
            "Bearer  xtask_sp",
            "Bearer\txtask_tab",
            "bearer \t xtask_mix",
        ] {
            assert_eq!(
                scrub_terminal_text(sample, 128, false),
                "[REDACTED:K-INV-12]",
                "expected redaction for {sample:?}"
            );
        }
    }

    #[test]
    fn scrub_terminal_text_handles_malformed_csi_nf_bare_esc_cf_and_prefix_clipping() {
        assert_eq!(
            strip_terminal_escapes("\x1b(B\x1b#8\x1b%G\x1b\n\x1b ok\x1b\x1b[31m!"),
            "\n ok!"
        );
        assert_eq!(
            strip_terminal_escapes(
                "a\u{0600}b\u{06DD}c\u{070F}d\u{0890}e\u{08E2}f\u{180B}g\u{1BCA0}h\u{1D173}i"
            ),
            "abcdefghi"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[31\nsk_live_csi_newline", 256, false),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\u{009B}31 sk_live_c1_space", 256, false),
            " [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("SRX-PQC-\x1b(BSK1:nf_secret", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b\nsk_live_bare_esc", 256, false),
            "\n[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\u{009B}SRX-PQC-SK1:csi_canary", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[AKIA1234567890ABCDEF", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1bSRX-PQC-SK1:esc_canary", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("a\u{009B}SRX-PQC-SK1:tok1 ghp_\x1b[31mtok2", 256, false),
            "a[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("auth_bearer Bearer secret_jwt", 256, false),
            "auth_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("tok_cli_bearer Bearer  multi_tok", 256, false),
            "tok_cli_bearer [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[Bearer tok_csi", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\x1b[31mBearer tok_sgr", 256, false),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("hdr=Bearer tok_eq", 256, false),
            "hdr=[REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text(
                "SRX-PQC-\rSK1:cr_cli_secret Bea\x1b[31mrer tok_cli_bearer Bearer  multi_cli_tok Bearer\ttab_cli_tok",
                256,
                false
            ),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("\u{009B}Bearer csi_bearer_tok", 256, false),
            "[REDACTED:K-INV-12]"
        );
    }

    fn extract_quoted_slice_items(src: &str, marker: &str, terminator: &str) -> Vec<String> {
        let Some(start_idx) = src.find(marker) else {
            panic!("missing marker {marker:?}");
        };
        let rest = &src[start_idx + marker.len()..];
        let Some(end_idx) = rest.find(terminator) else {
            panic!("missing terminator {terminator:?} after {marker:?}");
        };
        let body = &rest[..end_idx];
        let mut items = Vec::new();
        let mut chars = body.chars();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                let mut val = String::new();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    val.push(c);
                }
                items.push(val);
            }
        }
        items
    }

    #[test]
    fn sn_asset_gen_tables_match_c11_and_bridge_canon() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let c11 = fs::read_to_string(root.join("crates/srx-sn/src/c11.rs"))
            .unwrap_or_else(|e| panic!("failed reading c11.rs: {e}"));
        let tables = fs::read_to_string(root.join("crates/sn-asset-gen/src/tables.rs"))
            .unwrap_or_else(|e| panic!("failed reading sn-asset-gen/src/tables.rs: {e}"));
        let bridge = fs::read_to_string(root.join("crates/sn-bridge/src/schema.rs"))
            .unwrap_or_else(|e| panic!("failed reading sn-bridge/src/schema.rs: {e}"));

        let c11_kw =
            extract_quoted_slice_items(&c11, "pub const ISO_C_KEYWORDS: &[&str] = &[", "];");
        let ag_kw =
            extract_quoted_slice_items(&tables, "pub const ISO_C_KEYWORDS: &[&str] = &[", "];");
        assert_eq!(c11_kw.len(), 109, "expected 109 ISO C11/C23/C++23 keywords");
        assert_eq!(
            ag_kw, c11_kw,
            "sn-asset-gen ISO_C_KEYWORDS drifted from crates/srx-sn/src/c11.rs"
        );

        let bridge_kw = extract_quoted_slice_items(
            &bridge,
            "fn is_reserved_codegen_ident(s: &str) -> bool {",
            ")",
        );
        for kw in &c11_kw {
            assert!(
                bridge_kw.contains(kw),
                "sn-bridge is_reserved_codegen_ident missing ISO_C_KEYWORD {kw:?}"
            );
        }

        let c11_secrets = extract_quoted_slice_items(
            &c11,
            "const SECRET_DIAGNOSTIC_PREFIXES: &[&str] = &[",
            "];",
        );
        let ag_secrets = extract_quoted_slice_items(
            &tables,
            "pub const SECRET_DIAGNOSTIC_PREFIXES: &[&str] = &[",
            "];",
        );
        assert_eq!(
            c11_secrets.len(),
            21,
            "expected 21 K-INV-12 secret prefixes"
        );
        assert_eq!(
            ag_secrets, c11_secrets,
            "sn-asset-gen SECRET_DIAGNOSTIC_PREFIXES drifted from crates/srx-sn/src/c11.rs"
        );
    }

    #[cfg(unix)]
    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_dir_and_symlink() -> Result<(), String> {
        let tmp = crate::bench::TempDirGuard::create("xtask-reparse")?;
        let file = tmp.path().join("reg.txt");
        let link = tmp.path().join("link.txt");
        fs::write(&file, b"ok").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&file, &link).map_err(|e| e.to_string())?;
        assert!(!is_symlink_or_reparse(
            &fs::symlink_metadata(tmp.path()).map_err(|e| e.to_string())?
        ));
        assert!(!is_symlink_or_reparse(
            &fs::symlink_metadata(&file).map_err(|e| e.to_string())?
        ));
        assert!(is_symlink_or_reparse(
            &fs::symlink_metadata(&link).map_err(|e| e.to_string())?
        ));
        Ok(())
    }

    #[test]
    fn scrub_terminal_text_closes_esc_osc_dcs_apc_invisible_secret_bypasses() {
        assert_eq!(
            scrub_terminal_text(
                "\x1b[31merr \x1bSRX-PQC-\u{200B}SK1:esc_inv_canary",
                256,
                false
            ),
            "err [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text(
                "\x1b[31merr \x1b(BSRX-PQC-\u{200B}SK1:nf_inv_canary",
                256,
                false
            ),
            "err [REDACTED:K-INV-12]"
        );
        for sample in [
            "SRX-PQC-\x1b]0;SK1:unterminated_osc_canary",
            "\x1b_SRX-PQC-\x1b[31mSK1:apc_canary\x1b\\",
            "gh\x1bPp_dcs_canary",
        ] {
            let out = scrub_terminal_text(sample, 256, false);
            assert!(
                !out.contains("canary"),
                "leaked canary for {sample:?}: {out:?}"
            );
        }
        for sample in [
            "\x1b]0;sk_\u{200B}live_osc_canary\x07",
            "\u{009D}0;Bearer\u{200B} c1_osc_bearer_canary\u{009C}",
            "\u{009F}sk_\u{3164}live_c1_apc_canary\u{009C}",
        ] {
            let out = scrub_terminal_text(sample, 256, false);
            assert!(
                !out.contains("canary") && out.contains("[REDACTED:K-INV-12]"),
                "failed to redact {sample:?}: {out:?}"
            );
        }
        for sample in [
            "\x1b[31merr \x1bSRX-\x1b[31mSECRET:esc_csi_canary",
            "\x1b[31merr \x1b[SRX-PQC-\x1b[31mSK1:csi_split_canary",
            "\x1b[31merr \u{009B}SRX-PQC-\x1b[31mSK1:c1_csi_split_canary",
            "\x1b[31merr \x1bghp_\x1b[31m1234567890_canary",
            "\x1b[31merr \x1bBearer \x1b[31mjwt_esc_csi_canary",
            "\x1b[31merr \x1b[Bearer \x1b[31mjwt_csi_split_canary",
        ] {
            let out = scrub_terminal_text(sample, 256, false);
            assert_eq!(
                out, "err [REDACTED:K-INV-12]",
                "expected full redaction for {sample:?}, got {out:?}"
            );
        }
        assert_eq!(
            scrub_terminal_text(
                "ghp_\x1b[31mfirst_canary \x1bSRX-\x1b[31mSECRET:second_canary",
                256,
                false
            ),
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        assert_eq!(
            scrub_terminal_text("err \x1b7ok ghp_\x1b[31mbenign_esc_canary", 256, false),
            "err ok [REDACTED:K-INV-12]"
        );
    }

    #[test]
    fn closes_embedded_escape_and_escaped_chained_bearer_bypasses() {
        for (raw, expected) in [
            ("err: ghp_abc\x1b[31;1mdef999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\u{009B}31;1mdef999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \x1b[31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: Bearer \u{009B}31;1mtok_xyz888",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\x1b]0;title\x07def999",
                "err: [REDACTED:K-INV-12]",
            ),
            (
                "err: ghp_abc\u{009D}0;title\u{009C}def999",
                "err: [REDACTED:K-INV-12]",
            ),
            ("err: ghp_abc\x1b)0def999", "err: [REDACTED:K-INV-12]"),
            (
                "err: ghp_abc\x1b[31;1mdef999; tail",
                "err: [REDACTED:K-INV-12]; tail",
            ),
            ("err: ghp_abc\x1b[31 next", "err: [REDACTED:K-INV-12] next"),
            ("\u{009B}31 sk_live_c1_space", " [REDACTED:K-INV-12]"),
        ] {
            assert_eq!(
                scrub_terminal_text(raw, 256, false),
                expected,
                "mismatch for {raw:?}"
            );
        }

        for (sample, leak) in [
            (
                "Authorization: Bearer \x1b[31;1mBearer real_secret",
                "real_secret",
            ),
            (
                "Authorization: Bearer \x1b[31;1m-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
                "MIIE",
            ),
        ] {
            let out = scrub_terminal_text(sample, 256, false);
            assert!(
                out.contains("[REDACTED:K-INV-12]") && !out.contains(leak),
                "leaked {leak:?} in {out:?}"
            );
        }
    }

    #[test]
    fn closes_nf_escape_final_byte_swallowing_bypasses() {
        for sample in [
            "\x1b(sk_\x1b[31mlive_nf_secret",
            "\x1b(SRX-PQC-\x1b[31mSK1:nf_secret",
            "gh\x1b)0p_nf_mid",
        ] {
            assert_eq!(
                scrub_terminal_text(sample, 256, false),
                "[REDACTED:K-INV-12]",
                "mismatch for {sample:?}"
            );
        }
        assert!(
            !scrub_terminal_text("\x1b]0;\x1b(sk_\x1b[31mlive_osc_nf_secret\x07", 256, false)
                .contains("nf_")
        );
        assert_eq!(
            scrub_terminal_text("plain \x1b(Btext\x1b[0m", 256, false),
            "plain text"
        );
    }

    #[test]
    fn is_system_root_symlink_verifies_targets_strictly() {
        assert!(!is_system_root_symlink(Path::new("/private/tmp")));
        assert!(!is_system_root_symlink(Path::new("tmp")));
        #[cfg(target_os = "macos")]
        {
            let expected = matches!(
                fs::read_link("/tmp")
                    .ok()
                    .and_then(|t| t.to_str().map(str::to_owned)),
                Some(t) if t == "private/tmp" || t == "/private/tmp"
            );
            assert_eq!(is_system_root_symlink(Path::new("/tmp")), expected);
        }
    }
}
