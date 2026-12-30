//! LSP `Content-Length` framed JSON-RPC transport over `BufRead` / `Write`.

use std::io::{BufRead, Read, Write};

/// Hard message size cap (`8 MiB`) to fail closed against malformed LSP frames.
pub const MAX_LSP_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

/// Hard per-header-line byte cap (`8 KiB`) to prevent OOM on unterminated header lines.
pub const MAX_LSP_HEADER_LINE_BYTES: usize = 8 * 1024;

/// Hard maximum header lines per LSP frame to prevent unbounded header floods.
pub const MAX_LSP_HEADER_COUNT: usize = 64;

fn read_header_line_bounded<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut raw = Vec::new();
    let limit = (MAX_LSP_HEADER_LINE_BYTES as u64).saturating_add(1);
    let bytes_read = reader
        .by_ref()
        .take(limit)
        .read_until(b'\n', &mut raw)
        .map_err(|e| format!("LSP header read failed: {e}"))?;
    if bytes_read == 0 {
        return Ok(None);
    }
    if raw.len() > MAX_LSP_HEADER_LINE_BYTES {
        return Err(format!(
            "LSP header line exceeds maximum {MAX_LSP_HEADER_LINE_BYTES} bytes."
        ));
    }
    if !raw.ends_with(b"\n") {
        return Err("Unexpected EOF before LSP header line terminator.".to_owned());
    }
    String::from_utf8(raw)
        .map(Some)
        .map_err(|_| "LSP header line is not valid UTF-8.".to_owned())
}

/// Reads one `Content-Length`-framed UTF-8 message from `reader`.
///
/// Returns `Ok(None)` cleanly on EOF before any header line.
pub fn read_message<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut content_length: Option<usize> = None;
    let mut saw_any_header = false;
    let mut header_count: usize = 0;

    loop {
        let Some(line) = read_header_line_bounded(reader)? else {
            if !saw_any_header {
                return Ok(None);
            }
            return Err("Unexpected EOF while reading LSP headers.".to_owned());
        };
        let without_lf = line.strip_suffix('\n').unwrap_or(&line);
        let trimmed = without_lf.strip_suffix('\r').unwrap_or(without_lf);
        if trimmed.is_empty() {
            break;
        }
        saw_any_header = true;
        header_count = header_count.saturating_add(1);
        if header_count > MAX_LSP_HEADER_COUNT {
            return Err(format!(
                "LSP header count exceeds maximum {MAX_LSP_HEADER_COUNT}."
            ));
        }
        let Some((name, val)) = trimmed.split_once(':') else {
            return Err("Malformed LSP header line missing ':'.".to_owned());
        };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("Invalid LSP header name.".to_owned());
        }
        if val
            .chars()
            .any(|c| (c.is_control() && c != '\t') || crate::scrub::is_disallowed_invisible(c))
        {
            return Err("Control or invisible character in LSP header value.".to_owned());
        }
        if name.eq_ignore_ascii_case("content-length") {
            if content_length.is_some() {
                return Err("Duplicate Content-Length header.".to_owned());
            }
            let val_trimmed = val.trim();
            if val_trimmed.is_empty()
                || !val_trimmed.bytes().all(|b| b.is_ascii_digit())
                || (val_trimmed.len() > 1 && val_trimmed.starts_with('0'))
            {
                return Err("Invalid Content-Length header.".to_owned());
            }
            let len = val_trimmed
                .parse::<usize>()
                .map_err(|_| "Invalid Content-Length header.".to_owned())?;
            if len == 0 {
                return Err("Content-Length must be greater than zero.".to_owned());
            }
            if len > MAX_LSP_MESSAGE_BYTES {
                return Err(format!(
                    "Content-Length {len} exceeds maximum {MAX_LSP_MESSAGE_BYTES}."
                ));
            }
            content_length = Some(len);
        }
    }

    let len = content_length.ok_or_else(|| "Missing Content-Length header.".to_owned())?;
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("LSP payload read failed: {e}"))?;
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| "LSP payload is not valid UTF-8.".to_owned())
}

/// Writes one `Content-Length`-framed UTF-8 message to `writer` and flushes.
pub fn write_message<W: Write>(writer: &mut W, payload: &str) -> Result<(), String> {
    if payload.is_empty() {
        return Err("Outgoing LSP message must not be empty.".to_owned());
    }
    if payload.len() > MAX_LSP_MESSAGE_BYTES {
        return Err(format!(
            "Outgoing LSP message {} bytes exceeds maximum {MAX_LSP_MESSAGE_BYTES}.",
            payload.len()
        ));
    }
    write!(
        writer,
        "Content-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    )
    .map_err(|e| format!("LSP write failed: {e}"))?;
    writer.flush().map_err(|e| format!("LSP flush failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{MAX_LSP_HEADER_COUNT, MAX_LSP_HEADER_LINE_BYTES, read_message, write_message};
    use std::io::Cursor;

    #[test]
    fn reads_valid_framed_message_and_clean_eof() {
        let mut cursor = Cursor::new(b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: 2\r\n\r\n{}");
        assert_eq!(read_message(&mut cursor), Ok(Some("{}".to_owned())));
        assert_eq!(read_message(&mut cursor), Ok(None));
    }

    #[test]
    fn rejects_oversized_header_line() {
        let mut raw = vec![b'A'; MAX_LSP_HEADER_LINE_BYTES + 16];
        raw.extend_from_slice(b"\r\n\r\n");
        let mut cursor = Cursor::new(raw);
        let err = read_message(&mut cursor).err().unwrap_or_default();
        assert!(
            err.contains("header line exceeds maximum"),
            "unexpected: {err}"
        );
    }

    #[test]
    fn rejects_excessive_header_count() {
        let mut raw = String::new();
        for i in 0..=MAX_LSP_HEADER_COUNT {
            raw.push_str(&format!("X-Extra-{i}: 1\r\n"));
        }
        raw.push_str("Content-Length: 2\r\n\r\n{}");
        let mut cursor = Cursor::new(raw.into_bytes());
        let err = read_message(&mut cursor).err().unwrap_or_default();
        assert!(
            err.contains("header count exceeds maximum"),
            "unexpected: {err}"
        );
    }

    #[test]
    fn rejects_duplicate_content_length_headers() {
        let raw = b"Content-Length: 2\r\nContent-Length: 4\r\n\r\n{}";
        let mut cursor = Cursor::new(raw.as_slice());
        let err = read_message(&mut cursor).err().unwrap_or_default();
        assert!(
            err.contains("Duplicate Content-Length"),
            "unexpected: {err}"
        );
    }

    #[test]
    fn rejects_signed_content_length_malformed_headers_and_empty_write() {
        for bad in [
            b"Content-Length: +2\r\n\r\n{}".as_slice(),
            b"Content-Length: 02\r\n\r\n{}".as_slice(),
            b"Content-Length: 00\r\n\r\n{}".as_slice(),
            b"NotAHeader\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
            b"Bad Name: 1\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
            b"X-Val: a\rb\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
            b"Content-Length: 2".as_slice(),
        ] {
            let mut cursor = Cursor::new(bad);
            assert!(
                read_message(&mut cursor).is_err(),
                "expected error for {:?}",
                String::from_utf8_lossy(bad)
            );
        }

        let mut out = Vec::new();
        assert!(write_message(&mut out, "").is_err());
    }

    #[test]
    fn rejects_c1_bidi_and_vs_in_header_values_and_sanitizes_content_length_error() {
        for bad in [
            "X-Val: a\u{009B}31m\r\nContent-Length: 2\r\n\r\n{}".to_owned(),
            "X-Val: a\u{202E}b\r\nContent-Length: 2\r\n\r\n{}".to_owned(),
            "X-Val: a\u{FE00}b\r\nContent-Length: 2\r\n\r\n{}".to_owned(),
        ] {
            let mut cursor = Cursor::new(bad.into_bytes());
            assert!(read_message(&mut cursor).is_err());
        }

        let mut cursor = Cursor::new(b"Content-Length: secret_bad_val\r\n\r\n{}".as_slice());
        let err = read_message(&mut cursor).err().unwrap_or_default();
        assert!(err.contains("Invalid Content-Length header."));
        assert!(!err.contains("secret_bad_val"));
    }
}
