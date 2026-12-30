//! Pure-`std` document text, URI decoding, and LSP legend helpers shared by
//! both `analysis.rs` (`in-process-oracle`) and `analysis_worker.rs`.

use crate::text_pos::PositionEncoding;

/// Maximum `context.only` code action kind filters processed per request.
pub const MAX_CODE_ACTION_KINDS: usize = 32;

/// Maximum positions accepted by a single `textDocument/selectionRange` request.
pub const MAX_SELECTION_RANGE_POSITIONS: usize = 256;

/// LSP `semanticTokens` legend token types for Shulni (`.sn`).
pub const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "keyword",
    "type",
    "function",
    "decorator",
    "enumMember",
    "string",
    "number",
    "comment",
    "operator",
];

/// LSP `semanticTokens` legend modifiers for Shulni (`.sn`).
pub const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &["declaration", "readonly"];

/// Converts a `file://` URI into a local path string with `%XX` decoding.
pub fn uri_to_path(uri: &str) -> String {
    let raw = if uri
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("file://"))
    {
        let rest = &uri[7..];
        if rest
            .as_bytes()
            .get(..10)
            .is_some_and(|head| head.eq_ignore_ascii_case(b"localhost/"))
        {
            &rest[9..]
        } else if rest.starts_with('/') {
            rest
        } else {
            return String::new();
        }
    } else {
        uri
    };
    let (prefix, body) = if let Some(after) = raw.strip_prefix("//?/") {
        ("//?/", after)
    } else {
        ("", raw)
    };
    let without_suffix = body
        .split_once(['?', '#'])
        .map_or(body, |(before, _)| before);
    let Some(decoded) = percent_decode_checked(without_suffix) else {
        return String::new();
    };
    if !prefix.is_empty() {
        return format!("{prefix}{decoded}");
    }
    if let Some(win) = decoded.strip_prefix('/')
        && win.len() >= 2
        && win.as_bytes()[0].is_ascii_alphabetic()
        && win.as_bytes()[1] == b':'
    {
        win.to_owned()
    } else {
        decoded
    }
}

fn percent_decode_checked(input: &str) -> Option<String> {
    if input.contains('\0') {
        return None;
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(h), Some(l)) = (hex_val(hi), hex_val(lo))
        {
            let byte = (h << 4) | l;
            if byte == 0 {
                return None;
            }
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Computes the full-document 0-based LSP end position `(end_line, end_char)` in `encoding` units.
pub fn document_end_position(text: &str, encoding: PositionEncoding) -> (u32, u32) {
    let lines: Vec<&str> = text.split('\n').collect();
    let end_line = lines.len().saturating_sub(1);
    let end_char = lines
        .last()
        .map(|l| encoding.units(l.trim_end_matches('\r')))
        .unwrap_or(0);
    (
        u32::try_from(end_line).unwrap_or(u32::MAX),
        u32::try_from(end_char).unwrap_or(u32::MAX),
    )
}

/// Applies one LSP incremental or full text change event to `text`.
///
/// The range columns are in `encoding` units.
pub fn apply_text_change(
    text: &str,
    range: Option<(usize, usize, usize, usize)>,
    new_text: &str,
    encoding: PositionEncoding,
) -> String {
    let Some((sl, sc, el, ec)) = range else {
        return new_text.to_owned();
    };
    let start_off = line_col_to_byte_offset(text, sl, sc, encoding);
    let end_off = line_col_to_byte_offset(text, el, ec, encoding).max(start_off);
    let mut out = String::with_capacity(text.len().saturating_add(new_text.len()));
    if let Some(prefix) = text.get(..start_off) {
        out.push_str(prefix);
    }
    out.push_str(new_text);
    if let Some(suffix) = text.get(end_off..) {
        out.push_str(suffix);
    }
    out
}

/// Returns the byte offset in `text` of LSP position `(target_line, target_col)`.
///
/// `target_col` is in `encoding` units. A column after the line end gives the line end.
pub(crate) fn line_col_to_byte_offset(
    text: &str,
    target_line: usize,
    target_col: usize,
    encoding: PositionEncoding,
) -> usize {
    let mut line_start = 0usize;
    for _ in 0..target_line {
        match text[line_start..].find('\n') {
            Some(nl) => line_start += nl + 1,
            None => return text.len(),
        }
    }
    let rest = &text[line_start..];
    let line = rest.find('\n').map_or(rest, |nl| &rest[..nl]);
    line_start + encoding.byte_offset(line.trim_end_matches('\r'), target_col)
}

#[cfg(test)]
mod tests {
    use super::{document_end_position, uri_to_path};
    use crate::text_pos::PositionEncoding;

    #[test]
    fn document_end_position_counts_lines_and_code_units() {
        assert_eq!(document_end_position("", PositionEncoding::Utf16), (0, 0));
        assert_eq!(
            document_end_position("a\r\nb😀", PositionEncoding::Utf16),
            (1, 3)
        );
        assert_eq!(
            document_end_position("a\r\nb😀", PositionEncoding::Utf8),
            (1, 5)
        );
    }

    #[test]
    fn uri_to_path_accepts_local_file_uris_and_rejects_remote_or_invalid_utf8() {
        assert_eq!(
            uri_to_path("file:///tmp/hello%20world.sn"),
            "/tmp/hello world.sn"
        );
        assert_eq!(uri_to_path("file://localhost/tmp/a.sn"), "/tmp/a.sn");
        assert_eq!(uri_to_path("FILE:///tmp/a.sn"), "/tmp/a.sn");
        assert_eq!(uri_to_path("file:///C:/repo/a.sn"), "C:/repo/a.sn");
        assert_eq!(uri_to_path("file:////?/C:/repo/a.sn"), "//?/C:/repo/a.sn");

        for bad in [
            "file://evil.example/share/a.sn",
            "file://127.0.0.1/etc/passwd",
            "FILE://host/a.sn",
            "file:///tmp/%FF%FE.sn",
            "file:///tmp/%C0%AF.sn",
            "file:///tmp/a%00b.sn",
        ] {
            assert_eq!(uri_to_path(bad), "", "expected rejection for {bad}");
        }
    }
}
