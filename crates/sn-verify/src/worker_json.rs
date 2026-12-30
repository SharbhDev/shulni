//! Bounded pure-`std` RFC 8259 JSON parser for the `sn-verify` stdio worker protocol.
//!
//! Zero external crates, `#![forbid(unsafe_code)]`, zero `unwrap`/`expect`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

pub(crate) const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_JSON_DEPTH: usize = 32;
pub(crate) const MAX_JSON_NODES: usize = 65_536;
pub(crate) const MAX_JSON_STRING_BYTES: usize = 1_048_576;

pub(crate) fn bounded_error_token(raw: &str, max_chars: usize) -> String {
    let mut scan_end = raw.len().min(512);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let scrubbed = crate::sanitize_diagnostic_text(&raw[..scan_end]);
    scrubbed.chars().take(max_chars).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JsonVal {
    Null,
    Bool(bool),
    U64(u64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(BTreeMap<String, JsonVal>),
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            nodes: 0,
        }
    }

    fn bump_node(&mut self) -> Result<(), String> {
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or_else(|| "JSON node counter overflow".to_owned())?;
        if self.nodes > MAX_JSON_NODES {
            return Err(format!("JSON exceeds maximum node cap ({MAX_JSON_NODES})"));
        }
        Ok(())
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn consume(&mut self, expected: u8) -> Result<(), String> {
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            Some(b) => Err(format!(
                "expected '{}' at byte {}, got 0x{b:02x}",
                expected as char, self.pos
            )),
            None => Err(format!("unexpected EOF waiting for '{}'", expected as char)),
        }
    }

    fn consume_lit(&mut self, lit: &[u8]) -> Result<(), String> {
        let end = self
            .pos
            .checked_add(lit.len())
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| "unexpected EOF in JSON literal".to_owned())?;
        if &self.bytes[self.pos..end] != lit {
            return Err(format!("invalid JSON literal at byte {}", self.pos));
        }
        self.pos = end;
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let end = self
            .pos
            .checked_add(4)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| "truncated \\uXXXX escape in JSON string".to_owned())?;
        let mut val: u16 = 0;
        for &b in &self.bytes[self.pos..end] {
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err("invalid hex digit in \\uXXXX escape".to_owned()),
            };
            val = (val << 4) | digit;
        }
        self.pos = end;
        Ok(val)
    }

    fn push_str_bytes(out: &mut String, s: &str) -> Result<(), String> {
        if out.len().saturating_add(s.len()) > MAX_JSON_STRING_BYTES {
            return Err(format!(
                "JSON string exceeds {MAX_JSON_STRING_BYTES} byte cap"
            ));
        }
        out.push_str(s);
        Ok(())
    }

    fn push_str_char(out: &mut String, ch: char) -> Result<(), String> {
        if out.len().saturating_add(ch.len_utf8()) > MAX_JSON_STRING_BYTES {
            return Err(format!(
                "JSON string exceeds {MAX_JSON_STRING_BYTES} byte cap"
            ));
        }
        out.push(ch);
        Ok(())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.consume(b'"')?;
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(&esc) = self.bytes.get(self.pos) else {
                    return Err("unterminated escape in JSON string".to_owned());
                };
                self.pos += 1;
                match esc {
                    b'"' => Self::push_str_char(&mut out, '"')?,
                    b'\\' => Self::push_str_char(&mut out, '\\')?,
                    b'/' => Self::push_str_char(&mut out, '/')?,
                    b'b' => Self::push_str_char(&mut out, '\u{0008}')?,
                    b'f' => Self::push_str_char(&mut out, '\u{000C}')?,
                    b'n' => Self::push_str_char(&mut out, '\n')?,
                    b'r' => Self::push_str_char(&mut out, '\r')?,
                    b't' => Self::push_str_char(&mut out, '\t')?,
                    b'u' => {
                        let first = self.parse_hex4()?;
                        let ch = if (0xD800..=0xDBFF).contains(&first) {
                            self.consume(b'\\')?;
                            self.consume(b'u')?;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("unpaired high UTF-16 surrogate in JSON".to_owned());
                            }
                            let cp = 0x10000_u32
                                + (u32::from(first - 0xD800) << 10)
                                + u32::from(low - 0xDC00);
                            char::from_u32(cp).ok_or_else(|| {
                                "invalid Unicode scalar in surrogate pair".to_owned()
                            })?
                        } else if (0xDC00..=0xDFFF).contains(&first) {
                            return Err("unpaired low UTF-16 surrogate in JSON".to_owned());
                        } else {
                            char::from_u32(u32::from(first))
                                .ok_or_else(|| "invalid Unicode scalar in \\uXXXX".to_owned())?
                        };
                        Self::push_str_char(&mut out, ch)?;
                    }
                    _ if (0x20..=0x7E).contains(&esc) => {
                        return Err(format!("invalid escape '\\{}' in JSON string", esc as char));
                    }
                    _ => {
                        return Err(format!("invalid escape byte 0x{esc:02x} in JSON string"));
                    }
                }
                continue;
            }
            if b < 0x20 {
                return Err(format!(
                    "unescaped control byte 0x{b:02x} in JSON string at byte {}",
                    self.pos
                ));
            }
            let start = self.pos;
            while let Some(&c) = self.bytes.get(self.pos) {
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            let slice = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|_| "invalid UTF-8 sequence in JSON string".to_owned())?;
            Self::push_str_bytes(&mut out, slice)?;
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_u64(&mut self) -> Result<u64, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            return Err("negative numbers are not supported in worker JSON".to_owned());
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!("expected unsigned integer at byte {}", self.pos));
        }
        let digits = &self.bytes[start..self.pos];
        if digits.len() > 1 && digits[0] == b'0' {
            return Err("leading zeros are not valid JSON numbers".to_owned());
        }
        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err("floating-point numbers are not supported in worker JSON".to_owned());
        }
        let text = std::str::from_utf8(digits)
            .map_err(|_| "invalid ASCII digits in JSON number".to_owned())?;
        text.parse::<u64>()
            .map_err(|_| "JSON integer overflows u64".to_owned())
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, String> {
        if depth > MAX_JSON_DEPTH {
            return Err(format!("JSON nesting exceeds max depth ({MAX_JSON_DEPTH})"));
        }
        self.bump_node()?;
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.consume_lit(b"null")?;
                Ok(JsonVal::Null)
            }
            Some(b't') => {
                self.consume_lit(b"true")?;
                Ok(JsonVal::Bool(true))
            }
            Some(b'f') => {
                self.consume_lit(b"false")?;
                Ok(JsonVal::Bool(false))
            }
            Some(b'"') => Ok(JsonVal::Str(self.parse_string()?)),
            Some(b'[') => {
                self.consume(b'[')?;
                self.skip_ws();
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(items));
                }
                loop {
                    items.push(self.parse_value(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(JsonVal::Arr(items));
                        }
                        _ => return Err("expected ',' or ']' in JSON array".to_owned()),
                    }
                }
            }
            Some(b'{') => {
                self.consume(b'{')?;
                self.skip_ws();
                let mut map = BTreeMap::new();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(map));
                }
                loop {
                    self.skip_ws();
                    let key = self.parse_string()?;
                    self.skip_ws();
                    self.consume(b':')?;
                    let val = self.parse_value(depth + 1)?;
                    if map.insert(key.clone(), val).is_some() {
                        return Err(format!(
                            "duplicate JSON object key '{}'",
                            bounded_error_token(&key, 64)
                        ));
                    }
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(JsonVal::Obj(map));
                        }
                        _ => return Err("expected ',' or '}' in JSON object".to_owned()),
                    }
                }
            }
            Some(b'0'..=b'9' | b'-') => Ok(JsonVal::U64(self.parse_u64()?)),
            Some(b) => Err(format!(
                "unexpected byte 0x{b:02x} in JSON at byte {}",
                self.pos
            )),
            None => Err("unexpected EOF while parsing JSON value".to_owned()),
        }
    }
}

pub(crate) fn parse_json(input: &str) -> Result<JsonVal, String> {
    if input.len() > MAX_JSON_BYTES {
        return Err(format!("JSON input exceeds {MAX_JSON_BYTES} byte cap"));
    }
    let mut parser = Parser::new(input);
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "trailing non-whitespace content in JSON at byte {}",
            parser.pos
        ));
    }
    Ok(val)
}

pub(crate) fn expect_obj<'a>(
    val: &'a JsonVal,
    ctx: &str,
) -> Result<&'a BTreeMap<String, JsonVal>, String> {
    match val {
        JsonVal::Obj(map) => Ok(map),
        _ => Err(format!("expected JSON object for {ctx}")),
    }
}

pub(crate) fn get_str<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<&'a str, String> {
    match obj.get(key) {
        Some(JsonVal::Str(s)) => Ok(s.as_str()),
        Some(_) => Err(format!("expected string for JSON field '{key}'")),
        None => Err(format!("missing JSON field '{key}'")),
    }
}

pub(crate) fn get_opt_str<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<Option<&'a str>, String> {
    match obj.get(key) {
        None | Some(JsonVal::Null) => Ok(None),
        Some(JsonVal::Str(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(format!("expected string or null for JSON field '{key}'")),
    }
}

pub(crate) fn get_bool(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<bool, String> {
    match obj.get(key) {
        Some(JsonVal::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("expected boolean for JSON field '{key}'")),
        None => Err(format!("missing JSON field '{key}'")),
    }
}

pub(crate) fn get_u64(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<u64, String> {
    match obj.get(key) {
        Some(JsonVal::U64(n)) => Ok(*n),
        Some(_) => Err(format!("expected u64 for JSON field '{key}'")),
        None => Err(format!("missing JSON field '{key}'")),
    }
}

pub(crate) fn get_usize(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<usize, String> {
    let n = get_u64(obj, key)?;
    usize::try_from(n).map_err(|_| format!("JSON field '{key}' overflows usize"))
}

pub(crate) fn get_arr<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<&'a [JsonVal], String> {
    match obj.get(key) {
        Some(JsonVal::Arr(arr)) => Ok(arr.as_slice()),
        Some(_) => Err(format!("expected array for JSON field '{key}'")),
        None => Err(format!("missing JSON field '{key}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_objects_escapes_and_surrogate_pairs() -> Result<(), String> {
        let raw = r#"{"a":42,"b":true,"c":null,"d":["\n\t\"\\\/\b\f","\u0041\uD83D\uDE00"]}"#;
        let val = parse_json(raw)?;
        let obj = expect_obj(&val, "root")?;
        assert_eq!(get_u64(obj, "a")?, 42);
        assert!(get_bool(obj, "b")?);
        assert_eq!(get_opt_str(obj, "c")?, None);
        let arr = get_arr(obj, "d")?;
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0], JsonVal::Str("\n\t\"\\/\u{0008}\u{000C}".to_owned()));
        assert_eq!(arr[1], JsonVal::Str("A\u{1F600}".to_owned()));
        Ok(())
    }

    #[test]
    fn rejects_malformed_duplicate_deep_control_trailing_and_overflow() {
        assert!(parse_json(r#"{"a":1,"a":2}"#).is_err());
        assert!(parse_json(r#"{"a":1} trailing"#).is_err());
        assert!(parse_json("{\"a\":\"x\x01y\"}").is_err());
        assert!(parse_json(r#"{"a":18446744073709551616}"#).is_err());
        assert!(parse_json(r#"{"a":-1}"#).is_err());
        assert!(parse_json(r#"{"a":01}"#).is_err());
        assert!(parse_json(r#"{"a":1.5}"#).is_err());
        assert!(parse_json(r#"{"a":"\uD800"}"#).is_err());
        assert!(parse_json(r#"{"a":"\uDC00"}"#).is_err());

        let deep = format!(
            "{}1{}",
            "[".repeat(MAX_JSON_DEPTH + 1),
            "]".repeat(MAX_JSON_DEPTH + 1)
        );
        assert!(parse_json(&deep).is_err());

        let dup_secret = parse_json(
            "{\"\\u001b[31mSRX-PQC-SK1:dup_canary\":1,\"\\u001b[31mSRX-PQC-SK1:dup_canary\":2}",
        );
        let err = dup_secret.err().unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "err={err}");
        assert!(!err.contains("dup_canary"), "err={err}");
        assert!(!err.contains('\x1b'), "err={err}");

        let esc_ctrl = parse_json("\"\\\x1b\"").err().unwrap_or_default();
        assert!(esc_ctrl.contains("0x1b"), "err={esc_ctrl}");
        assert!(!esc_ctrl.contains('\x1b'), "err={esc_ctrl}");
    }

    #[test]
    fn bounds_and_scrubs_duplicate_key_overflow_and_escape_errors() {
        let dup_secret =
            r#"{"SRX-PQC-SK1:dup_secret\u001b[31m":1,"SRX-PQC-SK1:dup_secret\u001b[31m":2}"#;
        let err_dup = match parse_json(dup_secret) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_dup.contains("[REDACTED:K-INV-12]"), "{err_dup}");
        assert!(!err_dup.contains("dup_secret"), "{err_dup}");
        assert!(!err_dup.contains('\x1b'), "{err_dup}");

        let long_key = "k".repeat(500);
        let dup_long = format!("{{\"{long_key}\":1,\"{long_key}\":2}}");
        let err_long = match parse_json(&dup_long) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_long.len() < 160, "error too long: {}", err_long.len());

        let big_int = format!("{{\"n\":{}}}", "9".repeat(1_000));
        let err_int = match parse_json(&big_int) {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(err_int.len() < 100, "error too long: {}", err_int.len());

        let err_esc = match parse_json("{\"a\":\"\\\x1b\"}") {
            Ok(v) => panic!("expected error, got {v:?}"),
            Err(e) => e,
        };
        assert!(!err_esc.contains('\x1b'), "{err_esc}");
        assert!(err_esc.contains("0x1b"), "{err_esc}");
    }
}
