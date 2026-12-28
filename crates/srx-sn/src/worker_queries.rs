//! Pure query helpers for `srx-sn worker --stdio` (`references`, `signature_help`,
//! `completion`, and `code_actions`) (`ADR-0009`).

use crate::frontend::Module;
use crate::inspect;
use crate::mcp::Json;
use std::collections::BTreeSet;

const MAX_REFERENCES: usize = 512;
const MAX_COMPLETIONS: usize = 128;
const MAX_CODE_ACTIONS: usize = 64;
const MAX_SIG_LOOKBACK_BYTES: usize = 512;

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
    let start = cursor.saturating_sub(MAX_SIG_LOOKBACK_BYTES);
    let bytes = text.as_bytes();
    let mut i = cursor;
    let mut depth = 0usize;
    let mut commas = 0usize;
    let mut open_pos: Option<usize> = None;
    let mut in_str = false;

    while i > start {
        i -= 1;
        let b = bytes[i];
        if b == b'"' {
            let mut backslashes = 0usize;
            let mut k = i;
            while k > start && bytes[k - 1] == b'\\' {
                backslashes += 1;
                k -= 1;
            }
            if backslashes.is_multiple_of(2) {
                in_str = !in_str;
            }
            continue;
        }
        if in_str {
            continue;
        }
        match b {
            b')' => depth += 1,
            b'(' => {
                if depth == 0 {
                    open_pos = Some(i);
                    break;
                }
                depth -= 1;
            }
            b',' if depth == 0 => commas += 1,
            _ => {}
        }
    }

    let Some(mut end_ident) = open_pos else {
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
        .lines()
        .nth(line0)
        .map(|line| {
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
            ("replacement", Json::s(replacement.to_owned())),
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
}
