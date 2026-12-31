//! Linear-time line and column helpers for LSP position conversion.
//!
//! The analysis works on UTF-8 byte offsets. These helpers convert a byte offset in a
//! line to the LSP `character` unit of the session, and back.

/// Local 1-based source span decoupled from `srx_sn::frontend::Span` (`ADR-0009`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

/// Unit of the LSP `Position.character` field for one session (LSP 3.17 `PositionEncodingKind`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PositionEncoding {
    /// `"utf-8"`: a column counts UTF-8 code units (bytes).
    Utf8,
    /// `"utf-16"`: a column counts UTF-16 code units. This is the LSP default.
    #[default]
    Utf16,
}

impl PositionEncoding {
    /// Selects `utf-8` when the client lists it in `general.positionEncodings`, else `utf-16`.
    ///
    /// LSP 3.17 makes `utf-16` mandatory, so it is the fallback for every other list.
    pub fn negotiate<'a>(offered: impl IntoIterator<Item = &'a str>) -> Self {
        if offered.into_iter().any(|kind| kind == "utf-8") {
            Self::Utf8
        } else {
            Self::Utf16
        }
    }

    /// Returns the LSP `PositionEncodingKind` string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16 => "utf-16",
        }
    }

    /// Returns the length of `s` in code units of this encoding.
    pub fn units(self, s: &str) -> usize {
        match self {
            Self::Utf8 => s.len(),
            Self::Utf16 => s.encode_utf16().count(),
        }
    }

    /// Returns the byte offset in `line` of the LSP column `character`.
    ///
    /// A column after the line end gives the line end, as LSP 3.17 specifies. A column
    /// inside a character gives the start of that character.
    pub fn byte_offset(self, line: &str, character: usize) -> usize {
        match self {
            Self::Utf8 => floor_char_boundary(line, character),
            Self::Utf16 => {
                let mut units = 0usize;
                for (byte, ch) in line.char_indices() {
                    units += ch.len_utf16();
                    if units > character {
                        return byte;
                    }
                }
                line.len()
            }
        }
    }
}

/// Returns the largest char boundary of `s` that is not after `byte`.
fn floor_char_boundary(s: &str, byte: usize) -> usize {
    let mut b = byte.min(s.len());
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    b
}

/// Lines of one document, split once in `O(n)`, for span to LSP range conversion.
///
/// Use one index for all spans of a document. A span on an ASCII line costs `O(1)`.
#[derive(Debug)]
pub struct LineIndex<'a> {
    lines: Vec<(&'a str, bool)>,
    encoding: PositionEncoding,
}

impl<'a> LineIndex<'a> {
    /// Builds the index for `text`. Lines split on `\n`; a trailing `\r` is not part of a line.
    pub fn new(text: &'a str, encoding: PositionEncoding) -> Self {
        Self {
            lines: text
                .split('\n')
                .map(|l| {
                    let line = l.trim_end_matches('\r');
                    (line, line.is_ascii())
                })
                .collect(),
            encoding,
        }
    }

    fn line(&self, line0: usize) -> &'a str {
        self.lines.get(line0).map_or("", |&(l, _)| l)
    }

    /// Returns the LSP column of byte offset `byte` in 0-based line `line0`.
    ///
    /// An offset after the line end gives the line end column.
    pub fn column(&self, line0: usize, byte: usize) -> u32 {
        let Some(&(line, ascii)) = self.lines.get(line0) else {
            return 0;
        };
        let byte = floor_char_boundary(line, byte);
        let units = if ascii {
            byte
        } else {
            self.encoding.units(&line[..byte])
        };
        u32::try_from(units).unwrap_or(u32::MAX)
    }

    /// Converts a 1-based [`TextSpan`] into a 0-based LSP range
    /// `(start_line, start_col, end_line, end_col)`.
    ///
    /// `span.col` is a 1-based byte column, as the `srx-sn` lexer counts it.
    pub fn range(&self, span: impl Into<TextSpan>) -> (u32, u32, u32, u32) {
        let span = span.into();
        let max_line = self.lines.len().saturating_sub(1);
        let start_line = span.line.saturating_sub(1).min(max_line);
        let end_line = span.end_line.max(span.line).saturating_sub(1).min(max_line);
        let line = self.line(start_line);
        let start = floor_char_boundary(line, span.col.saturating_sub(1));
        let end = if end_line == start_line {
            let raw_span_len = span.end_byte.saturating_sub(span.start_byte);
            if raw_span_len > 0 {
                start.saturating_add(raw_span_len)
            } else {
                start + line[start..].chars().next().map_or(0, char::len_utf8)
            }
        } else {
            self.line(end_line).len()
        };
        let start_col = self.column(start_line, start);
        let end_col = self.column(end_line, end);
        (
            u32::try_from(start_line).unwrap_or(u32::MAX),
            start_col,
            u32::try_from(end_line).unwrap_or(u32::MAX),
            end_col.max(start_col),
        )
    }
}

/// Incremental LSP column counter for one line.
///
/// Each call encodes only the bytes after the previous offset, so a scan that
/// asks for increasing offsets costs `O(line length)` in total.
#[derive(Debug, Default)]
pub struct ColumnCursor {
    encoding: PositionEncoding,
    byte: usize,
    units: usize,
}

impl ColumnCursor {
    /// Creates a cursor at the line start that counts columns in `encoding`.
    pub fn new(encoding: PositionEncoding) -> Self {
        Self {
            encoding,
            byte: 0,
            units: 0,
        }
    }

    /// Returns the LSP column of byte offset `byte` in `line`.
    ///
    /// Out-of-bounds or mid-character byte offsets are clamped down to the nearest
    /// valid UTF-8 char boundary so cursor state never desynchronizes. An offset before
    /// the previous one restarts the count from the line start.
    pub fn column(&mut self, line: &str, byte: usize) -> u32 {
        let target = floor_char_boundary(line, byte);
        if target < self.byte {
            *self = Self::new(self.encoding);
        }
        self.units += line
            .get(self.byte..target)
            .map_or(0, |seg| self.encoding.units(seg));
        self.byte = target;
        u32::try_from(self.units).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::{ColumnCursor, LineIndex, PositionEncoding, TextSpan};

    const ENCODINGS: [PositionEncoding; 2] = [PositionEncoding::Utf8, PositionEncoding::Utf16];

    fn units(enc: PositionEncoding, line: &str, byte: usize) -> u32 {
        let mut b = byte.min(line.len());
        while !line.is_char_boundary(b) {
            b -= 1;
        }
        u32::try_from(enc.units(&line[..b])).unwrap_or(0)
    }

    fn naive_range(text: &str, enc: PositionEncoding, span: TextSpan) -> (u32, u32, u32, u32) {
        let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
        let max_line = lines.len().saturating_sub(1);
        let start_line = span.line.saturating_sub(1).min(max_line);
        let end_line = span.end_line.max(span.line).saturating_sub(1).min(max_line);
        let line = lines[start_line];
        let mut start = span.col.saturating_sub(1).min(line.len());
        while !line.is_char_boundary(start) {
            start -= 1;
        }
        let end = if end_line == start_line {
            let raw = span.end_byte.saturating_sub(span.start_byte);
            if raw > 0 {
                start + raw
            } else {
                start + line[start..].chars().next().map_or(0, char::len_utf8)
            }
        } else {
            lines[end_line].len()
        };
        let sc = units(enc, line, start);
        let ec = units(enc, lines[end_line], end);
        (
            u32::try_from(start_line).unwrap_or(0),
            sc,
            u32::try_from(end_line).unwrap_or(0),
            ec.max(sc),
        )
    }

    fn span(line: usize, col: usize, end_line: usize, len: usize) -> TextSpan {
        TextSpan {
            line,
            col,
            end_line,
            start_byte: 0,
            end_byte: len,
        }
    }

    #[test]
    fn line_index_range_matches_per_span_conversion_for_every_line_and_column() {
        let text = "fn a() {\r\n  é😀 x\n\n\tlet y = 1;\r\nend";
        for enc in ENCODINGS {
            let index = LineIndex::new(text, enc);
            for line in 0..=7 {
                for col in 0..=14 {
                    for end_line in [0, line, line + 1, 9] {
                        for len in [0, 1, 3, 40] {
                            let sp = span(line, col, end_line, len);
                            assert_eq!(
                                index.range(sp),
                                naive_range(text, enc, sp),
                                "{enc:?} {sp:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn line_index_range_counts_byte_columns_after_non_ascii_text() {
        // Given: `x` at byte column 9 after "é😀" (2 + 4 bytes, 1 + 2 UTF-16 units).
        let text = "let s = \"é😀\"; x";
        let sp = TextSpan {
            line: 1,
            col: 18,
            end_line: 1,
            start_byte: 17,
            end_byte: 18,
        };

        // Then: the column is 17 in UTF-8 and 14 in UTF-16.
        let utf8 = LineIndex::new(text, PositionEncoding::Utf8).range(sp);
        let utf16 = LineIndex::new(text, PositionEncoding::Utf16).range(sp);
        assert_eq!(utf8, (0, 17, 0, 18));
        assert_eq!(utf16, (0, 14, 0, 15));
    }

    #[test]
    fn byte_offset_inverts_units_at_every_char_boundary() {
        let line = "a😀é b\u{10348}c  z";
        for enc in ENCODINGS {
            for (byte, _) in line.char_indices().chain([(line.len(), ' ')]) {
                let col = enc.units(&line[..byte]);
                assert_eq!(enc.byte_offset(line, col), byte, "{enc:?} byte {byte}");
            }
            assert_eq!(enc.byte_offset(line, 1000), line.len());
        }
        // A UTF-16 column inside the surrogate pair of 😀 gives the start of 😀.
        assert_eq!(PositionEncoding::Utf16.byte_offset(line, 2), 1);
        // A UTF-8 column inside 😀 gives the start of 😀.
        assert_eq!(PositionEncoding::Utf8.byte_offset(line, 3), 1);
    }

    #[test]
    fn negotiate_prefers_utf8_and_falls_back_to_utf16() {
        assert_eq!(
            PositionEncoding::negotiate(["utf-16", "utf-8"]),
            PositionEncoding::Utf8
        );
        assert_eq!(
            PositionEncoding::negotiate(["utf-32", "utf-16"]),
            PositionEncoding::Utf16
        );
        assert_eq!(PositionEncoding::negotiate([]), PositionEncoding::Utf16);
    }

    #[test]
    fn column_cursor_matches_prefix_encoding_at_every_char_boundary() {
        let line = "a😀é b\u{10348}c  z";
        for enc in ENCODINGS {
            let mut cursor = ColumnCursor::new(enc);
            for (byte, _) in line.char_indices().chain([(line.len(), ' ')]) {
                let expected = u32::try_from(enc.units(&line[..byte])).unwrap_or(0);
                assert_eq!(cursor.column(line, byte), expected, "{enc:?} byte {byte}");
            }
        }
    }

    #[test]
    fn column_cursor_restarts_when_offset_moves_backward() {
        let line = "😀😀x";
        let mut cursor = ColumnCursor::new(PositionEncoding::Utf16);
        assert_eq!(cursor.column(line, 8), 4);
        assert_eq!(cursor.column(line, 4), 2);
        assert_eq!(cursor.column(line, 9), 5);
    }

    #[test]
    fn column_cursor_clamps_non_boundary_and_out_of_bounds_offsets() {
        let line = "é😀x";
        for enc in ENCODINGS {
            let mut cur = ColumnCursor::new(enc);
            assert_eq!(cur.column(line, 1), units(enc, line, 1));
            assert_eq!(cur.column(line, 2), units(enc, line, 2));
            assert_eq!(cur.column(line, 4), units(enc, line, 4));
            assert_eq!(cur.column(line, 6), units(enc, line, 6));
            assert_eq!(cur.column(line, 999), units(enc, line, 999));
            assert_eq!(cur.column(line, 6), units(enc, line, 6));
        }
    }
}
