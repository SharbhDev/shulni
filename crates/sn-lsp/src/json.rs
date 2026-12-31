//! Minimal zero-dependency RFC 8259 JSON parser and deterministic serializer.

use std::collections::BTreeMap;
use std::fmt::Write as _;

const MAX_JSON_DEPTH: usize = 128;
const MAX_JSON_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_JSON_NODES: usize = 500_000;
const MAX_JSON_ERR_TOKEN_BYTES: usize = 128;

fn sanitize_err_token(raw: &str) -> String {
    let scrubbed = crate::scrub::scrub_and_strip_terminal_escapes(raw);
    if scrubbed.len() <= MAX_JSON_ERR_TOKEN_BYTES {
        return scrubbed;
    }
    let mut end = MAX_JSON_ERR_TOKEN_BYTES;
    while end > 0 && !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    scrubbed[..end].to_owned()
}

/// Owned JSON value tree with deterministic sorted object keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(i64),
    Str(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object().and_then(|map| map.get(key))
    }

    pub fn obj(entries: impl IntoIterator<Item = (&'static str, Json)>) -> Self {
        let mut map = BTreeMap::new();
        for (k, v) in entries {
            map.insert(k.to_owned(), v);
        }
        Self::Object(map)
    }

    pub fn s(val: impl Into<String>) -> Self {
        Self::Str(val.into())
    }
}

/// Parses an RFC 8259 JSON document into a [`Json`] value tree.
pub fn parse_json(input: &str) -> Result<Json, String> {
    if input.len() > MAX_JSON_INPUT_BYTES {
        return Err(format!(
            "JSON input exceeds {MAX_JSON_INPUT_BYTES} byte limit ({} bytes).",
            input.len()
        ));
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

/// Serializes a [`Json`] value deterministically with RFC 8259 escaping.
pub fn to_json_string(val: &Json) -> String {
    let mut out = String::new();
    write_json(val, &mut out);
    out
}

fn write_json(val: &Json, out: &mut String) {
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

fn is_escaped_special_unicode(ch: char) -> bool {
    matches!(ch, '\u{007F}'..='\u{009F}') || crate::scrub::is_disallowed_invisible(ch)
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if is_escaped_special_unicode(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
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
            return Err("JSON nesting depth exceeded maximum (128).".to_owned());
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
        } else {
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
        }
        if self.pos == digits_start {
            return Err(format!("Expected digit at position {}.", self.pos));
        }
        let int_end = self.pos;
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let frac_start = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(format!("Expected fraction digit at position {}.", self.pos));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(format!("Expected exponent digit at position {}.", self.pos));
            }
        }
        let int_slice = self
            .bytes
            .get(start..int_end)
            .ok_or_else(|| "Invalid number slice.".to_owned())?;
        let text = std::str::from_utf8(int_slice).map_err(|_| "Invalid UTF-8 in number.")?;
        if is_float {
            let full_slice = self
                .bytes
                .get(start..self.pos)
                .ok_or_else(|| "Invalid float slice.".to_owned())?;
            let full = std::str::from_utf8(full_slice).map_err(|_| "Invalid UTF-8 in float.")?;
            let parsed = full
                .parse::<f64>()
                .map_err(|_| format!("Invalid JSON number '{}'.", sanitize_err_token(full)))?;
            if !parsed.is_finite()
                || parsed < i64::MIN as f64
                || parsed >= 9_223_372_036_854_775_808.0
            {
                return Err(format!(
                    "JSON number out of i64 range: '{}'.",
                    sanitize_err_token(full)
                ));
            }
            Ok(parsed as i64)
        } else {
            text.parse::<i64>()
                .map_err(|_| format!("Integer out of i64 range: '{}'.", sanitize_err_token(text)))
        }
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
                                let scalar = 0x1_0000u32
                                    + ((u32::from(code) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                let ch = char::from_u32(scalar)
                                    .ok_or_else(|| "Invalid surrogate scalar.".to_owned())?;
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
                    sanitize_err_token(&key)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_caps_nodes_and_rejects_leading_zeros_and_non_finite_floats() {
        assert!(parse_json("01").is_err());
        assert!(parse_json("-01").is_err());
        assert!(parse_json("1e500").is_err());
        assert!(parse_json("-1e500").is_err());
        assert!(parse_json("1e20").is_err());
        assert_eq!(parse_json("0").ok(), Some(Json::Number(0)));
        assert_eq!(parse_json("1.5e2").ok(), Some(Json::Number(150)));

        let mut huge = String::with_capacity(MAX_JSON_NODES * 2 + 16);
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
    fn parse_json_rejects_duplicate_keys_and_serializer_escapes_line_separators() {
        assert!(parse_json(r#"{"method":"a","method":"b"}"#).is_err());
        assert!(parse_json(r#"{"outer":{"k":1,"k":2}}"#).is_err());

        let s = Json::s("a\u{7F}b\u{2028}c\u{2029}d");
        let encoded = to_json_string(&s);
        assert_eq!(encoded, r#""a\u007fb\u2028c\u2029d""#);
        assert_eq!(parse_json(&encoded).ok(), Some(s));
    }

    #[test]
    fn to_json_string_escapes_del_c1_bidi_and_tag_chars_and_roundtrips() {
        let raw = "a\u{007F}\u{0085}\u{009B}\u{061C}\u{200E}\u{2028}\u{202E}\u{2066}\u{3164}\u{FE00}\u{E0001}\u{E007F}\u{E0100}é😀z";
        let serialized = to_json_string(&Json::s(raw));
        assert!(serialized.contains("\\u007f"), "missing DEL: {serialized}");
        assert!(serialized.contains("\\u0085"), "missing C1: {serialized}");
        assert!(serialized.contains("\\u009b"), "missing CSI: {serialized}");
        assert!(serialized.contains("\\u061c"), "missing ALM: {serialized}");
        assert!(serialized.contains("\\u200e"), "missing LRM: {serialized}");
        assert!(serialized.contains("\\u2028"), "missing LS: {serialized}");
        assert!(serialized.contains("\\u202e"), "missing RLO: {serialized}");
        assert!(serialized.contains("\\u2066"), "missing LRI: {serialized}");
        assert!(
            serialized.contains("\\u3164"),
            "missing filler: {serialized}"
        );
        assert!(serialized.contains("\\ufe00"), "missing VS1: {serialized}");
        assert!(
            serialized.contains("\\udb40\\udc01"),
            "missing Tag surrogate pair: {serialized}"
        );
        assert!(
            serialized.contains("\\udb40\\udc7f"),
            "missing Tag end surrogate pair: {serialized}"
        );
        assert!(
            serialized.contains("\\udb40\\udd00"),
            "missing VS17 surrogate pair: {serialized}"
        );
        assert!(
            serialized.contains("é😀"),
            "normal Unicode should stay unescaped: {serialized}"
        );
        assert_eq!(parse_json(&serialized).ok(), Some(Json::s(raw)));
    }

    #[test]
    fn duplicate_key_and_number_errors_scrub_secrets_and_bound_reflection() {
        let k = r"\u001b[31mSRX-SECRET:json_dup_canary";
        let secret_dup = format!(r#"{{"{k}":1,"{k}":2}}"#);
        let err = parse_json(&secret_dup).err().unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(!err.contains("json_dup_canary"), "leaked secret: {err}");
        assert!(!err.contains('\x1b'), "leaked escape: {err:?}");

        let long_key = "k".repeat(512);
        let long_dup = format!(r#"{{"{long_key}":1,"{long_key}":2}}"#);
        let long_err = parse_json(&long_dup).err().unwrap_or_default();
        assert!(
            long_err.len() <= MAX_JSON_ERR_TOKEN_BYTES + 64,
            "error too long: {}",
            long_err.len()
        );

        let huge_int = "9".repeat(512);
        let int_err = parse_json(&huge_int).err().unwrap_or_default();
        assert!(
            int_err.len() <= MAX_JSON_ERR_TOKEN_BYTES + 64,
            "number error too long: {}",
            int_err.len()
        );
    }
}
