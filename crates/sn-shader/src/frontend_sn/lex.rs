//! Pre-check and lexer for the Phase-2 `.sn` pure-effect shader kernel frontend.

use super::{verify_bounded_err, verify_err};
use crate::types::{
    DiagnosticCode, MAX_NESTING_DEPTH, MAX_SOURCE_BYTES, ShaderError, is_disallowed_unicode,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TokKind {
    Ident(String),
    Int(String),
    Float(String),
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    ColonColon,
    Semi,
    Dot,
    DotDot,
    Arrow,
    Bang,
    Eq,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    PlusEq,
    Minus,
    MinusEq,
    Star,
    StarEq,
    Slash,
    SlashEq,
    Percent,
    AmpAmp,
    PipePipe,
    Eof,
}

#[derive(Clone, Debug)]
pub(super) struct Tok {
    pub(super) kind: TokKind,
    pub(super) line: u32,
    pub(super) col: u32,
}

pub(super) fn precheck_sn(file: &str, source: &str) -> Result<(), ShaderError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(verify_bounded_err(
            file,
            1,
            1,
            DiagnosticCode::Size,
            MAX_SOURCE_BYTES,
            source.len(),
            "source exceeds maximum byte limit",
        ));
    }
    let mut line = 1u32;
    let mut col = 1u32;
    let mut depth = 0usize;
    let mut in_line_comment = false;
    let mut block_depth = 0usize;
    let mut prev = None;
    let mut chars = source.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\n' {
            in_line_comment = false;
            if prev != Some('\r') {
                line = line.saturating_add(1);
            }
            col = 1;
            prev = Some(ch);
            continue;
        }
        if ch == '\r' {
            in_line_comment = false;
            line = line.saturating_add(1);
            col = 1;
            prev = Some(ch);
            continue;
        }
        if ch != '\t' && is_disallowed_unicode(ch) {
            return Err(verify_err(
                file,
                line,
                col,
                DiagnosticCode::Bidi,
                "disallowed control or invisible Unicode character",
            ));
        }
        if in_line_comment {
            col = col.saturating_add(1);
            prev = Some(ch);
            continue;
        }
        if block_depth > 0 {
            if ch == '/' && chars.peek() == Some(&'*') {
                let _ = chars.next();
                block_depth = block_depth.saturating_add(1);
                if block_depth > MAX_NESTING_DEPTH {
                    return Err(verify_bounded_err(
                        file,
                        line,
                        col,
                        DiagnosticCode::Depth,
                        MAX_NESTING_DEPTH,
                        block_depth,
                        "block comment nesting exceeds limit",
                    ));
                }
                col = col.saturating_add(2);
            } else if ch == '*' && chars.peek() == Some(&'/') {
                let _ = chars.next();
                block_depth -= 1;
                col = col.saturating_add(2);
            } else {
                col = col.saturating_add(1);
            }
            prev = Some(ch);
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'/') {
            let _ = chars.next();
            in_line_comment = true;
            col = col.saturating_add(2);
            prev = Some('/');
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            let _ = chars.next();
            block_depth = 1;
            col = col.saturating_add(2);
            prev = Some('*');
            continue;
        }
        match ch {
            '(' | '[' | '{' => {
                depth = depth.saturating_add(1);
                if depth > MAX_NESTING_DEPTH {
                    return Err(verify_bounded_err(
                        file,
                        line,
                        col,
                        DiagnosticCode::Depth,
                        MAX_NESTING_DEPTH,
                        depth,
                        "bracket nesting exceeds limit",
                    ));
                }
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        col = col.saturating_add(1);
        prev = Some(ch);
    }
    if block_depth > 0 {
        return Err(verify_err(
            file,
            line,
            col,
            DiagnosticCode::Parse,
            "unterminated block comment",
        ));
    }
    Ok(())
}

pub(super) fn lex(file: &str, source: &str) -> Result<Vec<Tok>, ShaderError> {
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;
    let mut tokens = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' {
            i += 1;
            col = col.saturating_add(1);
            continue;
        }
        if b == b'\r' {
            i += if bytes.get(i + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
            line = line.saturating_add(1);
            col = 1;
            continue;
        }
        if b == b'\n' {
            i += 1;
            line = line.saturating_add(1);
            col = 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            col = col.saturating_add(2);
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                    col = col.saturating_add(2);
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    col = col.saturating_add(2);
                } else if bytes[i] == b'\n' {
                    i += 1;
                    line = line.saturating_add(1);
                    col = 1;
                } else if bytes[i] == b'\r' {
                    i += if bytes.get(i + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    line = line.saturating_add(1);
                    col = 1;
                } else {
                    i += 1;
                    col = col.saturating_add(1);
                }
            }
            continue;
        }

        let start_col = col;
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let text = source[start..i].to_owned();
            col = col.saturating_add((i - start) as u32);
            tokens.push(Tok {
                kind: TokKind::Ident(text),
                line,
                col: start_col,
            });
            continue;
        }

        if b.is_ascii_digit() {
            let (kind, next_i) = lex_number(source, bytes, i);
            col = col.saturating_add((next_i - i) as u32);
            i = next_i;
            tokens.push(Tok {
                kind,
                line,
                col: start_col,
            });
            continue;
        }

        let next = bytes.get(i + 1).copied();
        let (kind, len) = match (b, next) {
            (b':', Some(b':')) => (TokKind::ColonColon, 2),
            (b'.', Some(b'.')) => (TokKind::DotDot, 2),
            (b'-', Some(b'>')) => (TokKind::Arrow, 2),
            (b'=', Some(b'=')) => (TokKind::EqEq, 2),
            (b'!', Some(b'=')) => (TokKind::BangEq, 2),
            (b'<', Some(b'=')) => (TokKind::Le, 2),
            (b'>', Some(b'=')) => (TokKind::Ge, 2),
            (b'+', Some(b'=')) => (TokKind::PlusEq, 2),
            (b'-', Some(b'=')) => (TokKind::MinusEq, 2),
            (b'*', Some(b'=')) => (TokKind::StarEq, 2),
            (b'/', Some(b'=')) => (TokKind::SlashEq, 2),
            (b'&', Some(b'&')) => (TokKind::AmpAmp, 2),
            (b'|', Some(b'|')) => (TokKind::PipePipe, 2),
            (b'{', _) => (TokKind::LBrace, 1),
            (b'}', _) => (TokKind::RBrace, 1),
            (b'(', _) => (TokKind::LParen, 1),
            (b')', _) => (TokKind::RParen, 1),
            (b'[', _) => (TokKind::LBracket, 1),
            (b']', _) => (TokKind::RBracket, 1),
            (b',', _) => (TokKind::Comma, 1),
            (b':', _) => (TokKind::Colon, 1),
            (b';', _) => (TokKind::Semi, 1),
            (b'.', _) => (TokKind::Dot, 1),
            (b'!', _) => (TokKind::Bang, 1),
            (b'=', _) => (TokKind::Eq, 1),
            (b'<', _) => (TokKind::Lt, 1),
            (b'>', _) => (TokKind::Gt, 1),
            (b'+', _) => (TokKind::Plus, 1),
            (b'-', _) => (TokKind::Minus, 1),
            (b'*', _) => (TokKind::Star, 1),
            (b'/', _) => (TokKind::Slash, 1),
            (b'%', _) => (TokKind::Percent, 1),
            _ => {
                let ch = source[i..].chars().next().unwrap_or('?');
                return Err(verify_err(
                    file,
                    line,
                    start_col,
                    DiagnosticCode::Parse,
                    format!("unexpected character '{ch}' in .sn shader"),
                ));
            }
        };
        i += len;
        col = col.saturating_add(len as u32);
        tokens.push(Tok {
            kind,
            line,
            col: start_col,
        });
    }

    tokens.push(Tok {
        kind: TokKind::Eof,
        line,
        col,
    });
    Ok(tokens)
}

fn lex_number(source: &str, bytes: &[u8], start: usize) -> (TokKind, usize) {
    let mut i = start;
    let mut is_float = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        is_float = true;
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut e = i + 1;
        if matches!(bytes.get(e), Some(b'+' | b'-')) {
            e += 1;
        }
        if bytes.get(e).is_some_and(u8::is_ascii_digit) {
            is_float = true;
            i = e;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    if is_float {
        let mut text = source[start..i].to_owned();
        if source[i..].starts_with("f32") {
            i += 3;
            text.push('f');
        } else if bytes.get(i) == Some(&b'f') {
            i += 1;
            text.push('f');
        }
        (TokKind::Float(text), i)
    } else if matches!(bytes.get(i), Some(b'u' | b'i')) {
        let suffix = bytes[i] as char;
        let text = format!("{}{suffix}", &source[start..i]);
        (TokKind::Int(text), i + 1)
    } else {
        (TokKind::Int(source[start..i].to_owned()), i)
    }
}
