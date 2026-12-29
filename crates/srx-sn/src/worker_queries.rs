//! Pure query helpers for `srx-sn worker --stdio` (`references`, `signature_help`,
//! `completion`, and `code_actions`) (`ADR-0009`).

use crate::frontend::Module;
use crate::inspect;
use crate::mcp::Json;
use std::collections::BTreeSet;

const MAX_REFERENCES: usize = 512;
const MAX_COMPLETIONS: usize = 128;
const MAX_CODE_ACTIONS: usize = 64;
const MAX_FOLDING_RANGES: usize = 512;
const MAX_LINKED_RANGES: usize = 64;
const MAX_SIG_LOOKBACK_BYTES: usize = 512;
const MAX_BRACE_STACK_DEPTH: usize = 4_096;
const MAX_PAREN_STACK_DEPTH: usize = 256;

const RESERVED_IDENTIFIERS: &[&str] = &[
    "pub",
    "fn",
    "let",
    "mut",
    "struct",
    "enum",
    "interface",
    "impl",
    "use",
    "const",
    "extern",
    "match",
    "if",
    "else",
    "while",
    "for",
    "in",
    "return",
    "break",
    "continue",
    "true",
    "false",
    "requires",
    "ensures",
    "async",
    "await",
    "unsafe",
    "macro",
    "dyn",
    "yield",
    "goto",
    "setjmp",
    "Unit",
    "Bool",
    "U8",
    "U16",
    "U32",
    "U64",
    "I8",
    "I16",
    "I32",
    "I64",
    "F32",
    "F64",
    "Str",
    "Bytes",
    "Option",
    "Result",
    "Handle",
    "Secret",
    "LockGuard",
    "Some",
    "None",
    "Ok",
    "Err",
];

fn is_renameable_ident(sym: &str) -> bool {
    let mut chars = sym.bytes();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !chars.all(is_ident_byte) {
        return false;
    }
    !RESERVED_IDENTIFIERS.contains(&sym)
}

fn extract_prev_ident(line: &str, before: usize) -> Option<(&str, usize)> {
    let bytes = line.as_bytes();
    let mut end = before;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    if start == end {
        None
    } else {
        line.get(start..end).map(|w| (w, start))
    }
}

fn is_occurrence_write(line: &str, col1: usize, end_col1: usize) -> bool {
    if col1 == 0 || end_col1 <= col1 {
        return false;
    }
    let start = col1 - 1;
    let end = end_col1 - 1;
    if end > line.len() || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
        return false;
    }
    if let Some((prev_word, prev_start)) = extract_prev_ident(line, start) {
        if matches!(
            prev_word,
            "fn" | "struct" | "enum" | "interface" | "const" | "let"
        ) {
            return true;
        }
        if prev_word == "mut"
            && let Some((kw, _)) = extract_prev_ident(line, prev_start)
            && kw == "let"
        {
            return true;
        }
    }
    let after = line[end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
    if after.starts_with('=') && !after.starts_with("==") && !after.starts_with("=>") {
        return true;
    }
    matches!(
        after,
        s if s.starts_with("+=")
            || s.starts_with("-=")
            || s.starts_with("*=")
            || s.starts_with("/=")
            || s.starts_with("%=")
            || s.starts_with("&=")
            || s.starts_with("|=")
            || s.starts_with("^=")
            || s.starts_with("<<=")
            || s.starts_with(">>=")
    )
}

/// Returns read/write document highlights for `sym` (kind 2 = Read, 3 = Write).
pub(crate) fn query_document_highlights(path: &str, text: &str, sym: Option<&str>) -> Vec<Json> {
    let Some(target) = sym.filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    query_references(path, text, Some(target))
        .into_iter()
        .take(MAX_REFERENCES)
        .filter_map(|loc| {
            let line1 = loc.get("line").and_then(Json::as_i64)?;
            let col1 = loc.get("col").and_then(Json::as_i64)?;
            let end_col1 = loc.get("end_col").and_then(Json::as_i64)?;
            let col1_u = usize::try_from(col1).ok()?;
            let end_col1_u = usize::try_from(end_col1).ok()?;
            let line_text = usize::try_from(line1.saturating_sub(1))
                .ok()
                .and_then(|idx| lines.get(idx).copied())
                .unwrap_or("");
            let kind = if is_occurrence_write(line_text, col1_u, end_col1_u) {
                3
            } else {
                2
            };
            Some(Json::obj([
                ("line", Json::Number(line1)),
                ("col", Json::Number(col1)),
                ("end_col", Json::Number(end_col1)),
                ("kind", Json::Number(kind)),
            ]))
        })
        .collect()
}

/// Returns 0-based brace-block and contiguous `//` comment folding ranges.
pub(crate) fn query_folding_ranges(text: &str) -> Vec<Json> {
    let mut out = Vec::new();
    let mut brace_stack: Vec<usize> = Vec::new();
    let mut comment_start: Option<usize> = None;
    let mut comment_end: usize = 0;

    for (line_idx, raw_line) in text.lines().enumerate() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("//") {
            if comment_start.is_none() {
                comment_start = Some(line_idx);
            }
            comment_end = line_idx;
        } else if let Some(cs) = comment_start.take()
            && comment_end > cs
            && out.len() < MAX_FOLDING_RANGES
        {
            out.push(Json::obj([
                ("start_line", Json::Number(cs as i64)),
                ("end_line", Json::Number(comment_end as i64)),
                ("kind", Json::s("comment")),
            ]));
        }

        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        let mut in_str = false;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
            }
            if b == b'{' {
                if brace_stack.len() < MAX_BRACE_STACK_DEPTH {
                    brace_stack.push(line_idx);
                }
            } else if b == b'}'
                && let Some(start_line) = brace_stack.pop()
                && line_idx > start_line
                && out.len() < MAX_FOLDING_RANGES
            {
                out.push(Json::obj([
                    ("start_line", Json::Number(start_line as i64)),
                    ("end_line", Json::Number(line_idx as i64)),
                    ("kind", Json::s("region")),
                ]));
            }
            i += 1;
        }
    }
    if let Some(cs) = comment_start
        && comment_end > cs
        && out.len() < MAX_FOLDING_RANGES
    {
        out.push(Json::obj([
            ("start_line", Json::Number(cs as i64)),
            ("end_line", Json::Number(comment_end as i64)),
            ("kind", Json::s("comment")),
        ]));
    }
    out
}

/// Returns linked editing ranges for a renameable identifier, or `null`.
pub(crate) fn query_linked_editing(path: &str, text: &str, sym: Option<&str>) -> Json {
    let Some(target) = sym.filter(|s| is_renameable_ident(s)) else {
        return Json::Null;
    };
    let ranges: Vec<Json> = query_references(path, text, Some(target))
        .into_iter()
        .take(MAX_LINKED_RANGES)
        .filter_map(|loc| {
            let line = loc.get("line").and_then(Json::as_i64)?;
            let col = loc.get("col").and_then(Json::as_i64)?;
            let end_col = loc.get("end_col").and_then(Json::as_i64)?;
            Some(Json::obj([
                ("line", Json::Number(line)),
                ("col", Json::Number(col)),
                ("end_col", Json::Number(end_col)),
            ]))
        })
        .collect();
    if ranges.is_empty() {
        return Json::Null;
    }
    Json::obj([
        ("ranges", Json::Array(ranges)),
        ("word_pattern", Json::s("[A-Za-z_][A-Za-z0-9_]*")),
    ])
}

/// Validates whether the identifier at `(line0, col0)` can be renamed.
pub(crate) fn query_prepare_rename(
    line0: usize,
    sym: Option<&str>,
    word_span: Option<(usize, usize)>,
) -> Json {
    let (Some(target), Some((start, end))) = (sym, word_span) else {
        return Json::obj([("valid", Json::Bool(false))]);
    };
    if start >= end || !is_renameable_ident(target) {
        return Json::obj([("valid", Json::Bool(false))]);
    }
    Json::obj([
        ("valid", Json::Bool(true)),
        ("placeholder", Json::s(scrub(target))),
        ("line", Json::Number(line0.saturating_add(1) as i64)),
        ("col", Json::Number(start.saturating_add(1) as i64)),
        ("end_col", Json::Number(end.saturating_add(1) as i64)),
    ])
}

/// Returns validated rename target metadata and identifier-boundary occurrences.
pub(crate) fn query_rename(path: &str, text: &str, sym: Option<&str>) -> Json {
    let Some(target) = sym.filter(|s| is_renameable_ident(s)) else {
        return Json::obj([
            ("valid", Json::Bool(false)),
            ("locations", Json::Array(Vec::new())),
        ]);
    };
    let locations = query_references(path, text, Some(target));
    Json::obj([
        ("valid", Json::Bool(true)),
        ("symbol", Json::s(scrub(target))),
        ("locations", Json::Array(locations)),
    ])
}

const EFFECTS: &[&str] = &[
    "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer",
];

const KEYWORDS_AND_TYPES: &[&str] = &[
    "Unit", "Bool", "U8", "U16", "U32", "U64", "I8", "I16", "I32", "I64", "Option", "Result",
    "Handle", "Secret", "pub", "fn", "let", "struct", "enum", "match", "while", "return",
    "requires", "ensures",
];

fn scrub(s: &str) -> String {
    inspect::scrub_secret_text(s)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn line_col_to_byte(text: &str, line0: usize, col0: usize) -> usize {
    let mut offset = 0usize;
    for (cur_line, part) in text.split_inclusive('\n').enumerate() {
        if cur_line == line0 {
            let line_body = part.trim_end_matches(['\r', '\n']);
            let mut b = col0.min(line_body.len());
            while b > 0 && !line_body.is_char_boundary(b) {
                b -= 1;
            }
            return offset.saturating_add(b);
        }
        offset = offset.saturating_add(part.len());
    }
    text.len()
}

fn byte_to_line_col1(text: &str, target: usize) -> (usize, usize) {
    let mut clamped = target.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let mut line = 1usize;
    let mut col = 1usize;
    for b in text.bytes().take(clamped) {
        if b == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Finds exact identifier-boundary occurrences of `sym` outside comments and strings.
pub(crate) fn query_references(path: &str, text: &str, sym: Option<&str>) -> Vec<Json> {
    let Some(target) = sym.filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    if !target.bytes().all(is_ident_byte) {
        return Vec::new();
    }
    let tbytes = target.as_bytes();
    let tlen = tbytes.len();
    let scrubbed_path = scrub(path);
    let mut out = Vec::new();

    for (line_idx, raw_line) in text.lines().enumerate() {
        let bytes = raw_line.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut in_str = false;
        while i < len {
            let b = bytes[i];
            if in_str {
                if b == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                break;
            }
            if is_ident_byte(b) {
                let start = i;
                while i < len && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if i - start == tlen && &bytes[start..i] == tbytes {
                    let col1 = start + 1;
                    out.push(Json::obj([
                        ("path", Json::s(scrubbed_path.clone())),
                        ("line", Json::Number((line_idx + 1) as i64)),
                        ("col", Json::Number(col1 as i64)),
                        ("end_col", Json::Number((col1 + tlen) as i64)),
                    ]));
                    if out.len() >= MAX_REFERENCES {
                        return out;
                    }
                }
                continue;
            }
            i += 1;
        }
    }
    out
}

/// Resolves enclosing call signature help and active parameter index at `(line0, col0)`.
pub(crate) fn query_signature_help(
    text: &str,
    line0: usize,
    col0: usize,
    ast: Option<&Module>,
) -> Json {
    let Some(m) = ast else {
        return Json::Null;
    };
    let cursor = line_col_to_byte(text, line0, col0);
    if cursor == 0 {
        return Json::Null;
    }
    let approx_start = cursor.saturating_sub(MAX_SIG_LOOKBACK_BYTES);
    let min_scan_start = cursor.saturating_sub(MAX_SIG_LOOKBACK_BYTES * 2);
    let bytes = text.as_bytes();
    let mut scan_start = approx_start;
    while scan_start > min_scan_start && bytes[scan_start - 1] != b'\n' {
        scan_start -= 1;
    }
    while scan_start > 0 && !text.is_char_boundary(scan_start) {
        scan_start -= 1;
    }

    let mut i = scan_start;
    let mut in_str = false;
    let mut paren_stack: Vec<(usize, usize)> = Vec::new();
    let mut overflow_depth = 0usize;
    while i < cursor {
        let b = bytes[i];
        if in_str {
            if b == b'\\' && i + 1 < cursor {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < cursor && bytes[i + 1] == b'/' {
            while i < cursor && bytes[i] != b'\n' {
                i += 1;
            }
            if i >= cursor {
                return Json::Null;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        match b {
            b'(' => {
                if paren_stack.len() < MAX_PAREN_STACK_DEPTH {
                    paren_stack.push((i, 0));
                } else {
                    overflow_depth = overflow_depth.saturating_add(1);
                }
            }
            b',' if overflow_depth == 0 => {
                if let Some(top) = paren_stack.last_mut() {
                    top.1 = top.1.saturating_add(1);
                }
            }
            b')' => {
                if overflow_depth > 0 {
                    overflow_depth -= 1;
                } else {
                    let _ = paren_stack.pop();
                }
            }
            _ => {}
        }
        i += 1;
    }

    let Some((mut end_ident, commas)) = paren_stack.last().copied() else {
        return Json::Null;
    };
    while end_ident > 0 && bytes[end_ident - 1].is_ascii_whitespace() {
        end_ident -= 1;
    }
    let mut start_ident = end_ident;
    while start_ident > 0 && is_ident_byte(bytes[start_ident - 1]) {
        start_ident -= 1;
    }
    if start_ident == end_ident {
        return Json::Null;
    }
    let callee = &text[start_ident..end_ident];

    if let Some(f) = m.functions.iter().find(|f| f.name == callee) {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| scrub(&format!("{}: {}", p.name, p.ty)))
            .collect();
        let active = if params.is_empty() {
            0
        } else {
            commas.min(params.len().saturating_sub(1))
        };
        let label = scrub(&format!(
            "fn {}({}) -> {}",
            f.name,
            params.join(", "),
            f.ret_ty
        ));
        let param_json = params.into_iter().map(Json::s).collect();
        return Json::obj([
            ("label", Json::s(label)),
            ("parameters", Json::Array(param_json)),
            ("active_parameter", Json::Number(active as i64)),
        ]);
    }
    if let Some(ex) = m.externs.iter().find(|x| x.name == callee) {
        let params: Vec<String> = ex
            .params
            .iter()
            .map(|p| scrub(&format!("{}: {}", p.name, p.ty)))
            .collect();
        let active = if params.is_empty() {
            0
        } else {
            commas.min(params.len().saturating_sub(1))
        };
        let label = scrub(&format!(
            "extern fn {}({}) -> {}",
            ex.name,
            params.join(", "),
            ex.ret_ty
        ));
        let param_json = params.into_iter().map(Json::s).collect();
        return Json::obj([
            ("label", Json::s(label)),
            ("parameters", Json::Array(param_json)),
            ("active_parameter", Json::Number(active as i64)),
        ]);
    }
    Json::Null
}

/// Returns deterministic prefix-filtered completion items at `(line0, col0)`.
pub(crate) fn query_completion(
    text: &str,
    line0: usize,
    col0: usize,
    ast: Option<&Module>,
) -> Vec<Json> {
    let prefix = text
        .split_inclusive('\n')
        .nth(line0)
        .map(|part| {
            let line = part.trim_end_matches(['\r', '\n']);
            let bytes = line.as_bytes();
            let mut end = col0.min(bytes.len());
            while end > 0 && !line.is_char_boundary(end) {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && is_ident_byte(bytes[start - 1]) {
                start -= 1;
            }
            &line[start..end]
        })
        .unwrap_or("");

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    let mut push = |name: &str, kind: i64, detail: &str| {
        if out.len() >= MAX_COMPLETIONS
            || !name.starts_with(prefix)
            || !seen.insert(name.to_owned())
        {
            return;
        }
        out.push(Json::obj([
            ("label", Json::s(scrub(name))),
            ("kind", Json::Number(kind)),
            ("detail", Json::s(scrub(detail))),
        ]));
    };

    if let Some(m) = ast {
        for f in &m.functions {
            push(&f.name, 3, "fn");
        }
        for ex in &m.externs {
            push(&ex.name, 3, "extern fn");
        }
        for s in &m.structs {
            push(&s.name, 22, "struct");
        }
        for en in &m.enums {
            push(&en.name, 13, "enum");
        }
        for iface in &m.interfaces {
            push(&iface.name, 8, "interface");
        }
        for c in &m.consts {
            push(&c.name, 21, "const");
        }
    }
    for eff in EFFECTS {
        push(eff, 14, "effect");
    }
    for kw in KEYWORDS_AND_TYPES {
        push(kw, 14, "keyword");
    }
    out
}

/// Returns mechanical quickfix code actions for `text`.
pub(crate) fn query_code_actions(text: &str) -> Vec<Json> {
    let mut out = Vec::new();
    let push_edit = |out: &mut Vec<Json>,
                     code: &str,
                     title: &str,
                     is_preferred: bool,
                     line1: usize,
                     start_byte: usize,
                     end_byte: usize,
                     replacement: &str| {
        if out.len() >= MAX_CODE_ACTIONS {
            return;
        }
        if start_byte > end_byte
            || end_byte > text.len()
            || !text.is_char_boundary(start_byte)
            || !text.is_char_boundary(end_byte)
        {
            return;
        }
        let (sl1, sc1) = byte_to_line_col1(text, start_byte);
        let (el1, ec1) = byte_to_line_col1(text, end_byte);
        out.push(Json::obj([
            ("code", Json::s(scrub(code))),
            ("title", Json::s(scrub(title))),
            ("kind", Json::s("quickfix")),
            ("is_preferred", Json::Bool(is_preferred)),
            ("line", Json::Number(line1.max(1) as i64)),
            ("start_line", Json::Number(sl1 as i64)),
            ("start_col", Json::Number(sc1 as i64)),
            ("end_line", Json::Number(el1 as i64)),
            ("end_col", Json::Number(ec1 as i64)),
            ("replacement", Json::s(scrub(replacement))),
        ]));
    };

    for item in inspect::build_preparse_mechanical_repairs(text) {
        if let Some(edit) = item.edits.first() {
            let title = format!("[{}] {} (mechanical)", item.code, item.action);
            push_edit(
                &mut out,
                &item.code,
                &title,
                item.fix_kind.auto_fixable(),
                item.line,
                edit.start_byte,
                edit.end_byte,
                &edit.replacement,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend;

    #[test]
    fn references_skips_comments_and_strings() {
        let src = "\
// target in comment
pub fn target(x: U32) -> U32 ! {} {
    let s: Str = \"target\"
    target_other(x) + x
}
pub fn call() -> U32 ! {} {
    target(1)
}
";
        let refs = query_references("a.sn", src, Some("target"));
        assert_eq!(refs.len(), 2, "expected 2 refs, got {refs:?}");
        assert_eq!(refs[0].get("line").and_then(Json::as_i64), Some(2));
        assert_eq!(refs[1].get("line").and_then(Json::as_i64), Some(7));
    }

    #[test]
    fn signature_help_tracks_active_parameter_and_nested_calls() -> Result<(), String> {
        let src = "\
pub fn add_pair(a: U32, b: U32) -> U32 ! {} { a + b }
pub fn caller(x: U32) -> U32 ! {} { add_pair(x, add_pair(1, 2)) }
";
        let ast = frontend::parse_module("sig.sn", src).map_err(|d| format!("{d:?}"))?;
        let s0 = query_signature_help(src, 1, 45, Some(&ast));
        assert_eq!(
            s0.get("active_parameter").and_then(Json::as_i64),
            Some(0),
            "got {s0:?}"
        );
        let s1 = query_signature_help(src, 1, 49, Some(&ast));
        assert_eq!(
            s1.get("active_parameter").and_then(Json::as_i64),
            Some(1),
            "got {s1:?}"
        );
        let label = s1
            .get("label")
            .and_then(Json::as_str)
            .ok_or("missing label")?;
        assert!(label.contains("add_pair"), "unexpected label: {label}");
        Ok(())
    }

    #[test]
    fn completion_filters_by_prefix_and_includes_effects() -> Result<(), String> {
        let src =
            "pub fn add_pair(a: U32, b: U32) -> U32 ! {} { a + b }\nstruct AddState { n: U32 }\n";
        let ast = frontend::parse_module("comp.sn", src).map_err(|d| format!("{d:?}"))?;
        let items = query_completion("add_", 0, 4, Some(&ast));
        assert!(
            items
                .iter()
                .any(|i| i.get("label").and_then(Json::as_str) == Some("add_pair")),
            "missing add_pair: {items:?}"
        );
        let eff_items = query_completion("Pqc", 0, 3, Some(&ast));
        assert!(
            eff_items.len() >= 2,
            "expected PqcKem/PqcSign: {eff_items:?}"
        );
        Ok(())
    }

    #[test]
    fn code_actions_returns_mechanical_fix_for_let_mut() {
        let src = "pub fn bad(x: U64) -> U64 ! {} {\n    let mut y: U64 = x\n    y\n}\n";
        let actions = query_code_actions(src);
        assert!(!actions.is_empty(), "expected mechanical quickfix action");
        assert_eq!(
            actions[0].get("kind").and_then(Json::as_str),
            Some("quickfix")
        );
        assert_eq!(actions[0].get("start_line").and_then(Json::as_i64), Some(2));
        assert_eq!(
            actions[0].get("replacement").and_then(Json::as_str),
            Some("let ")
        );
    }

    #[test]
    fn highlights_classify_write_and_read_and_folding_finds_blocks_and_comments() {
        let src = "// line 1\n// line 2\npub fn helper(x: U32) -> U32 ! {} {\n    let y: U32 = x\n    y = x\n    y\n}\n";
        let hl = query_document_highlights("a.sn", src, Some("y"));
        assert_eq!(hl.len(), 3);
        assert_eq!(hl[0].get("kind").and_then(Json::as_i64), Some(3));
        assert_eq!(hl[1].get("kind").and_then(Json::as_i64), Some(3));
        assert_eq!(hl[2].get("kind").and_then(Json::as_i64), Some(2));

        let folds = query_folding_ranges(src);
        assert!(folds.iter().any(|f| {
            f.get("kind").and_then(Json::as_str) == Some("comment")
                && f.get("start_line").and_then(Json::as_i64) == Some(0)
                && f.get("end_line").and_then(Json::as_i64) == Some(1)
        }));
        assert!(folds.iter().any(|f| {
            f.get("kind").and_then(Json::as_str) == Some("region")
                && f.get("start_line").and_then(Json::as_i64) == Some(2)
                && f.get("end_line").and_then(Json::as_i64) == Some(6)
        }));
    }

    #[test]
    fn linked_editing_prepare_rename_and_rename_reject_keywords_and_types() {
        let src = "pub fn target(x: U32) -> U32 ! {} {\n    target(x)\n}\n";
        assert!(!is_renameable_ident("pub"));
        assert!(!is_renameable_ident("fn"));
        assert!(!is_renameable_ident("U32"));
        assert!(!is_renameable_ident("123bad"));
        assert!(is_renameable_ident("target"));

        assert_eq!(query_linked_editing("a.sn", src, Some("fn")), Json::Null);
        let linked = query_linked_editing("a.sn", src, Some("target"));
        let linked_len = match linked.get("ranges") {
            Some(Json::Array(arr)) => Some(arr.len()),
            _ => None,
        };
        assert_eq!(linked_len, Some(2));

        let bad_prep = query_prepare_rename(0, Some("pub"), Some((0, 3)));
        assert_eq!(bad_prep.get("valid").and_then(Json::as_bool), Some(false));
        let ok_prep = query_prepare_rename(0, Some("target"), Some((7, 13)));
        assert_eq!(ok_prep.get("valid").and_then(Json::as_bool), Some(true));
        assert_eq!(
            ok_prep.get("placeholder").and_then(Json::as_str),
            Some("target")
        );
        assert_eq!(ok_prep.get("col").and_then(Json::as_i64), Some(8));
        assert_eq!(ok_prep.get("end_col").and_then(Json::as_i64), Some(14));

        let bad_ren = query_rename("a.sn", src, Some("U32"));
        assert_eq!(bad_ren.get("valid").and_then(Json::as_bool), Some(false));
        let ok_ren = query_rename("a.sn", src, Some("target"));
        assert_eq!(ok_ren.get("valid").and_then(Json::as_bool), Some(true));
        let ren_len = match ok_ren.get("locations") {
            Some(Json::Array(arr)) => Some(arr.len()),
            _ => None,
        };
        assert_eq!(ren_len, Some(2));
    }

    #[test]
    fn highlights_signature_help_rename_refs_and_folding_edge_cases() -> Result<(), String> {
        let src_hl = "pub fn f(x: U32) -> U32 ! {} {\n    let y: U32 = y + 1\n    y += 1\n    let a: U32 = 1; let y: U32 = 2\n    foo_fn y\n}\n";
        let hl = query_document_highlights("a.sn", src_hl, Some("y"));
        assert_eq!(hl.len(), 5, "unexpected highlights: {hl:?}");
        assert_eq!(hl[0].get("kind").and_then(Json::as_i64), Some(3));
        assert_eq!(hl[1].get("kind").and_then(Json::as_i64), Some(2));
        assert_eq!(hl[2].get("kind").and_then(Json::as_i64), Some(3));
        assert_eq!(hl[3].get("kind").and_then(Json::as_i64), Some(3));
        assert_eq!(hl[4].get("kind").and_then(Json::as_i64), Some(2));

        let src_sig = "\
pub fn add_pair(a: U32, b: U32) -> U32 ! {} { a + b }
pub fn caller(x: U32) -> U32 ! {} {
    add_pair( // ignore \" ( ) , in comment
        x,
        2
    )
}
";
        let ast = frontend::parse_module("sig2.sn", src_sig).map_err(|d| format!("{d:?}"))?;
        let sig_ok = query_signature_help(src_sig, 4, 8, Some(&ast));
        assert_eq!(
            sig_ok.get("active_parameter").and_then(Json::as_i64),
            Some(1),
            "got {sig_ok:?}"
        );
        let sig_comment = query_signature_help(src_sig, 2, 20, Some(&ast));
        assert_eq!(sig_comment, Json::Null);

        assert_eq!(
            query_prepare_rename(0, Some("target"), Some((5, 5)))
                .get("valid")
                .and_then(Json::as_bool),
            Some(false)
        );
        assert_eq!(
            query_prepare_rename(0, Some("target"), Some((6, 4)))
                .get("valid")
                .and_then(Json::as_bool),
            Some(false)
        );
        assert!(query_references("a.sn", src_hl, Some("bad-name")).is_empty());

        let mut nested = String::new();
        for _ in 0..(MAX_BRACE_STACK_DEPTH + 100) {
            nested.push_str("{\n");
        }
        for _ in 0..(MAX_BRACE_STACK_DEPTH + 100) {
            nested.push_str("}\n");
        }
        let folds = query_folding_ranges(&nested);
        assert!(folds.len() <= MAX_FOLDING_RANGES);
        Ok(())
    }
}
