//! Extended query helpers for `srx-sn worker --stdio` (`semantic_tokens`, `inlay_hints`,
//! `code_lens`, `moniker`, `type_hierarchy`, `organize_imports`, and `document_links`) (`ADR-0009`).

use crate::frontend::{Expr, FnDecl, Module, Span, Stmt, Ty};
use crate::inspect;
use crate::mcp::Json;
use std::collections::{BTreeMap, BTreeSet};

const MAX_SEMANTIC_TOKEN_INTS: usize = 20_480;
const MAX_INLAY_HINTS: usize = 256;
const MAX_CODE_LENSES: usize = 256;
const MAX_DOCUMENT_LINKS: usize = 256;
const MAX_TYPE_HIERARCHY_ITEMS: usize = 64;
const MAX_AST_WALK_DEPTH: usize = 64;

const SEM_KEYWORDS: &[&str] = &[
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
    "as",
];

const SEM_PRIMITIVE_TYPES: &[&str] = &[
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
];

fn scrub(s: &str) -> String {
    inspect::scrub_secret_text(s)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn base_ty_name(ty: &Ty) -> Option<&str> {
    match ty {
        Ty::Named(n) | Ty::Generic(n, _) => n.rsplit("::").next(),
        Ty::Ref { inner, .. } => base_ty_name(inner),
        Ty::Array(_, _) | Ty::ArrayParam(_, _) | Ty::ConstInt(_) => None,
    }
}

struct SemCursor {
    out: Vec<i64>,
    prev_line: usize,
    prev_col: usize,
}

impl SemCursor {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            prev_line: 0,
            prev_col: 0,
        }
    }

    fn push(&mut self, line0: usize, col0: usize, len: usize, tok_type: i64, tok_mods: i64) {
        if len == 0 || self.out.len().saturating_add(5) > MAX_SEMANTIC_TOKEN_INTS {
            return;
        }
        let delta_line = line0.saturating_sub(self.prev_line);
        let delta_start = if delta_line == 0 {
            col0.saturating_sub(self.prev_col)
        } else {
            col0
        };
        self.out.push(delta_line as i64);
        self.out.push(delta_start as i64);
        self.out.push(len as i64);
        self.out.push(tok_type);
        self.out.push(tok_mods);
        self.prev_line = line0;
        self.prev_col = col0;
    }
}

/// Emits LSP 5-integer relative semantic tokens matching `SEMANTIC_TOKEN_TYPES`.
/// Indices: 0=keyword, 1=type, 2=function, 3=decorator, 4=enumMember,
/// 5=string, 6=number, 7=comment, 8=operator.
pub(crate) fn query_semantic_tokens(text: &str) -> Vec<i64> {
    let mut cursor = SemCursor::new();

    for (line0, raw_line) in text.lines().enumerate() {
        let bytes = raw_line.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut prev_word: &str = "";
        let mut after_double_colon = false;

        while i < len {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                cursor.push(line0, i, len - i, 7, 0);
                break;
            }
            if b == b'"' {
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                cursor.push(line0, start, i - start, 5, 0);
                prev_word = "";
                after_double_colon = false;
                continue;
            }
            if b == b'@'
                && i + 1 < len
                && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
            {
                let start = i;
                i += 1;
                while i < len && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                cursor.push(line0, start, i - start, 3, 0);
                prev_word = "";
                after_double_colon = false;
                continue;
            }
            if b.is_ascii_digit() {
                let start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric()
                        || bytes[i] == b'_'
                        || (bytes[i] == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit()))
                {
                    i += 1;
                }
                cursor.push(line0, start, i - start, 6, 0);
                prev_word = "";
                after_double_colon = false;
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                while i < len && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                let word = &raw_line[start..i];
                let mut next_non_ws = i;
                while next_non_ws < len && bytes[next_non_ws].is_ascii_whitespace() {
                    next_non_ws += 1;
                }
                let next_ch = bytes.get(next_non_ws).copied();

                let (tok_type, tok_mods) = if SEM_KEYWORDS.contains(&word) {
                    (Some(0), 0)
                } else if prev_word == "fn" {
                    (Some(2), 1)
                } else if matches!(prev_word, "struct" | "enum" | "interface") {
                    (Some(1), 1)
                } else if prev_word == "const" {
                    (Some(4), 3)
                } else if after_double_colon {
                    (Some(4), 0)
                } else if SEM_PRIMITIVE_TYPES.contains(&word)
                    || word.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                {
                    (Some(1), 0)
                } else if next_ch == Some(b'(') {
                    (Some(2), 0)
                } else {
                    (None, 0)
                };
                if let Some(tt) = tok_type {
                    cursor.push(line0, start, i - start, tt, tok_mods);
                }
                prev_word = word;
                after_double_colon = false;
                continue;
            }
            if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
                after_double_colon = true;
                i += 2;
                continue;
            }
            if matches!(b, b'-' | b'=' | b'!' | b'<' | b'>')
                && i + 1 < len
                && matches!(bytes[i + 1], b'>' | b'=')
            {
                cursor.push(line0, i, 2, 8, 0);
                i += 2;
                prev_word = "";
                after_double_colon = false;
                continue;
            }
            if b == b'!' {
                cursor.push(line0, i, 1, 8, 0);
            }
            i += 1;
            prev_word = "";
            after_double_colon = false;
        }
        if cursor.out.len() >= MAX_SEMANTIC_TOKEN_INTS {
            break;
        }
    }
    cursor.out
}

fn collect_inlay_hints_expr(
    expr: &Expr,
    fn_params: &BTreeMap<&str, &FnDecl>,
    out: &mut Vec<Json>,
    depth: usize,
) {
    if depth >= MAX_AST_WALK_DEPTH || out.len() >= MAX_INLAY_HINTS {
        return;
    }
    match expr {
        Expr::Call { callee, args, .. } => {
            if let Some(target) = fn_params.get(callee.as_str()) {
                for (arg, param) in args.iter().zip(target.params.iter()) {
                    if out.len() >= MAX_INLAY_HINTS {
                        return;
                    }
                    let sp = arg.span();
                    out.push(Json::obj([
                        ("line", Json::Number(sp.line.max(1) as i64)),
                        ("col", Json::Number(sp.col.max(1) as i64)),
                        ("label", Json::s(format!("{}:", scrub(&param.name)))),
                        ("name", Json::s(scrub(&target.name))),
                        ("kind", Json::Number(2)),
                    ]));
                }
            }
            for arg in args {
                collect_inlay_hints_expr(arg, fn_params, out, depth + 1);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_inlay_hints_expr(receiver, fn_params, out, depth + 1);
            for arg in args {
                collect_inlay_hints_expr(arg, fn_params, out, depth + 1);
            }
        }
        Expr::Field { target: base, .. }
        | Expr::Unary { expr: base, .. }
        | Expr::Borrow { target: base, .. }
        | Expr::Try(base, _) => {
            collect_inlay_hints_expr(base, fn_params, out, depth + 1);
        }
        Expr::Index {
            target: base,
            index,
            ..
        }
        | Expr::Bin {
            lhs: base,
            rhs: index,
            ..
        } => {
            collect_inlay_hints_expr(base, fn_params, out, depth + 1);
            collect_inlay_hints_expr(index, fn_params, out, depth + 1);
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_inlay_hints_expr(cond, fn_params, out, depth + 1);
            collect_inlay_hints_stmts(then_body, fn_params, out, depth + 1);
            collect_inlay_hints_stmts(else_body, fn_params, out, depth + 1);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_inlay_hints_expr(scrutinee, fn_params, out, depth + 1);
            for arm in arms {
                collect_inlay_hints_expr(&arm.expr, fn_params, out, depth + 1);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_inlay_hints_expr(v, fn_params, out, depth + 1);
            }
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_inlay_hints_expr(e, fn_params, out, depth + 1);
            }
        }
        Expr::ArrayRepeat { value, .. } => {
            collect_inlay_hints_expr(value, fn_params, out, depth + 1);
        }
        Expr::Loop { body, .. } => {
            collect_inlay_hints_stmts(body, fn_params, out, depth + 1);
        }
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
    }
}

fn collect_inlay_hints_stmts(
    stmts: &[Stmt],
    fn_params: &BTreeMap<&str, &FnDecl>,
    out: &mut Vec<Json>,
    depth: usize,
) {
    if depth >= MAX_AST_WALK_DEPTH || out.len() >= MAX_INLAY_HINTS {
        return;
    }
    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                collect_inlay_hints_expr(value, fn_params, out, depth + 1);
            }
            Stmt::IndexAssign { index, value, .. } => {
                collect_inlay_hints_expr(index, fn_params, out, depth + 1);
                collect_inlay_hints_expr(value, fn_params, out, depth + 1);
            }
            Stmt::While { cond, body, .. } => {
                collect_inlay_hints_expr(cond, fn_params, out, depth + 1);
                collect_inlay_hints_stmts(body, fn_params, out, depth + 1);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_inlay_hints_expr(start, fn_params, out, depth + 1);
                collect_inlay_hints_expr(end, fn_params, out, depth + 1);
                collect_inlay_hints_stmts(body, fn_params, out, depth + 1);
            }
            Stmt::Return {
                value: Some(val), ..
            } => {
                collect_inlay_hints_expr(val, fn_params, out, depth + 1);
            }
            Stmt::Expr(e) => {
                collect_inlay_hints_expr(e, fn_params, out, depth + 1);
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
        if out.len() >= MAX_INLAY_HINTS {
            return;
        }
    }
}

/// Emits parameter name hints and function effect/`@no_trap` summary hints.
pub(crate) fn query_inlay_hints(text: &str, ast: Option<&Module>) -> Vec<Json> {
    let Some(m) = ast else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let fn_params: BTreeMap<&str, &FnDecl> =
        m.functions.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut out = Vec::new();

    for f in &m.functions {
        if out.len() >= MAX_INLAY_HINTS {
            break;
        }
        let mut tags = Vec::new();
        if f.attrs.is_no_trap {
            tags.push("@no_trap".to_owned());
        }
        if let Some(effs) = &f.effects
            && !effs.is_empty()
        {
            let joined = effs
                .iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            tags.push(format!("! {{{joined}}}"));
        }
        if !tags.is_empty() {
            let line1 = f.span.line.max(1);
            let col1 = lines
                .get(line1.saturating_sub(1))
                .map(|l| l.len().saturating_add(1))
                .unwrap_or(1);
            out.push(Json::obj([
                ("line", Json::Number(line1 as i64)),
                ("col", Json::Number(col1 as i64)),
                ("label", Json::s(format!("  {}", tags.join(" ")))),
                ("name", Json::s(scrub(&f.name))),
                ("kind", Json::Number(1)),
            ]));
        }
        collect_inlay_hints_stmts(&f.body, &fn_params, &mut out, 0);
    }
    out
}

/// Emits reference-count code lenses for top-level functions in `ast` in a single O(N) pass.
pub(crate) fn query_code_lens(_path: &str, text: &str, ast: Option<&Module>) -> Vec<Json> {
    let Some(m) = ast else {
        return Vec::new();
    };
    let funcs: Vec<&FnDecl> = m.functions.iter().take(MAX_CODE_LENSES).collect();
    if funcs.is_empty() {
        return Vec::new();
    }
    let mut counts: BTreeMap<&str, usize> =
        funcs.iter().map(|f| (f.name.as_str(), 0usize)).collect();

    for raw_line in text.lines() {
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
                let word = &raw_line[start..i];
                if let Some(cnt) = counts.get_mut(word) {
                    *cnt = cnt.saturating_add(1);
                }
                continue;
            }
            i += 1;
        }
    }

    let mut out = Vec::with_capacity(funcs.len());
    for f in funcs {
        let occs = counts.get(f.name.as_str()).copied().unwrap_or(0);
        let refs = occs.saturating_sub(1);
        let title = if refs == 1 {
            "1 reference".to_owned()
        } else {
            format!("{refs} references")
        };
        let col1 = f.span.col.max(1);
        out.push(Json::obj([
            ("line", Json::Number(f.span.line.max(1) as i64)),
            ("col", Json::Number(col1 as i64)),
            (
                "end_col",
                Json::Number(col1.saturating_add(f.name.len()) as i64),
            ),
            ("name", Json::s(scrub(&f.name))),
            ("kind", Json::s("callers")),
            ("title", Json::s(title)),
            ("command", Json::s("shulni.showReferences")),
        ]));
    }
    out
}

/// Emits a workspace-scoped Shulni moniker for a declared top-level symbol.
pub(crate) fn query_moniker(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Vec<Json> {
    let (Some(target), Some(m)) = (sym.filter(|s| !s.is_empty()), ast) else {
        return Vec::new();
    };
    let is_pub = if let Some(f) = m.functions.iter().find(|f| f.name == target) {
        f.is_pub
    } else if let Some(s) = m.structs.iter().find(|s| s.name == target) {
        s.is_pub
    } else if let Some(e) = m.enums.iter().find(|e| e.name == target) {
        e.is_pub
    } else if let Some(i) = m.interfaces.iter().find(|i| i.name == target) {
        i.is_pub
    } else if let Some(c) = m.consts.iter().find(|c| c.name == target) {
        c.is_pub
    } else if m.externs.iter().any(|ex| ex.name == target) {
        false
    } else {
        return Vec::new();
    };
    let kind = if is_pub { "export" } else { "local" };
    let identifier = scrub(&format!("{path}::{target}"));
    vec![Json::obj([
        ("scheme", Json::s("shulni")),
        ("identifier", Json::s(identifier)),
        ("unique", Json::s("workspace")),
        ("kind", Json::s(kind)),
    ])]
}

fn type_hierarchy_item_json(name: &str, kind: i64, path: &str, span: Span) -> Json {
    let col1 = span.col.max(1);
    Json::obj([
        ("name", Json::s(scrub(name))),
        ("kind", Json::Number(kind)),
        ("path", Json::s(scrub(path))),
        ("line", Json::Number(span.line.max(1) as i64)),
        ("col", Json::Number(col1 as i64)),
        (
            "end_col",
            Json::Number(col1.saturating_add(name.len()) as i64),
        ),
    ])
}

fn find_type_decl(m: &Module, name: &str) -> Option<(i64, Span)> {
    if let Some(i) = m.interfaces.iter().find(|i| i.name == name) {
        return Some((11, i.span));
    }
    if let Some(s) = m.structs.iter().find(|s| s.name == name) {
        return Some((23, s.span));
    }
    if let Some(e) = m.enums.iter().find(|e| e.name == name) {
        return Some((10, e.span));
    }
    None
}

/// Resolves LSP type hierarchy item, supertypes (implemented interfaces), and subtypes.
pub(crate) fn query_type_hierarchy(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Json {
    let (Some(target), Some(m)) = (sym.filter(|s| !s.is_empty()), ast) else {
        return Json::obj([
            ("item", Json::Null),
            ("supertypes", Json::Array(Vec::new())),
            ("subtypes", Json::Array(Vec::new())),
        ]);
    };
    let Some((kind, span)) = find_type_decl(m, target) else {
        return Json::obj([
            ("item", Json::Null),
            ("supertypes", Json::Array(Vec::new())),
            ("subtypes", Json::Array(Vec::new())),
        ]);
    };
    let item = type_hierarchy_item_json(target, kind, path, span);
    let mut supertypes = Vec::new();
    let mut subtypes = Vec::new();
    let mut seen_super = BTreeSet::new();
    let mut seen_sub = BTreeSet::new();

    for imp in &m.impls {
        let Some(target_name) = base_ty_name(&imp.target_ty) else {
            continue;
        };
        if kind != 11
            && target_name == target
            && seen_super.insert(imp.interface_name.as_str())
            && supertypes.len() < MAX_TYPE_HIERARCHY_ITEMS
        {
            let (skind, sspan) = find_type_decl(m, &imp.interface_name).unwrap_or((11, imp.span));
            supertypes.push(type_hierarchy_item_json(
                &imp.interface_name,
                skind,
                path,
                sspan,
            ));
        }
        if kind == 11
            && imp.interface_name == target
            && seen_sub.insert(target_name)
            && subtypes.len() < MAX_TYPE_HIERARCHY_ITEMS
        {
            let (dkind, dspan) = find_type_decl(m, target_name).unwrap_or((23, imp.span));
            subtypes.push(type_hierarchy_item_json(target_name, dkind, path, dspan));
        }
    }

    Json::obj([
        ("item", item),
        ("supertypes", Json::Array(supertypes)),
        ("subtypes", Json::Array(subtypes)),
    ])
}

/// Returns a canonical sorted `use`-block edit when the block is clean and unsorted, else `Json::Null`.
pub(crate) fn query_organize_imports(text: &str, ast: Option<&Module>) -> Json {
    let Some(m) = ast else {
        return Json::Null;
    };
    if m.uses.is_empty() {
        return Json::Null;
    }
    let lines: Vec<&str> = text.lines().collect();
    let Some(min_line0) = m.uses.iter().map(|u| u.span.line.saturating_sub(1)).min() else {
        return Json::Null;
    };
    let Some(max_line0) = m.uses.iter().map(|u| u.span.line.saturating_sub(1)).max() else {
        return Json::Null;
    };
    if max_line0 >= lines.len() {
        return Json::Null;
    }
    let mut non_empty_lines = 0usize;
    for &line in &lines[min_line0..=max_line0] {
        let trimmed = line.trim();
        if line.contains("//") || line.contains(';') {
            return Json::Null;
        }
        if !trimmed.is_empty() {
            if !trimmed.starts_with("use ") && !trimmed.starts_with("pub use ") {
                return Json::Null;
            }
            non_empty_lines += 1;
        }
    }
    if non_empty_lines != m.uses.len() {
        return Json::Null;
    }
    let mut uses = m.uses.clone();
    uses.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.alias.cmp(&b.alias))
            .then_with(|| a.is_pub.cmp(&b.is_pub))
    });
    let mut rendered: Vec<String> = uses
        .into_iter()
        .map(|u| {
            let mut s = String::new();
            if u.is_pub {
                s.push_str("pub ");
            }
            s.push_str("use ");
            s.push_str(&u.path.join("::"));
            if let Some(alias) = u.alias {
                s.push_str(" as ");
                s.push_str(&alias);
            }
            s
        })
        .collect();
    rendered.dedup();
    let canonical = rendered.join("\n");
    let existing = lines[min_line0..=max_line0].join("\n");
    if canonical == existing {
        return Json::Null;
    }
    Json::obj([
        ("start_line", Json::Number(min_line0 as i64)),
        ("start_col", Json::Number(0)),
        ("end_line", Json::Number(max_line0 as i64)),
        ("end_col", Json::Number(lines[max_line0].len() as i64)),
        ("new_text", Json::s(scrub(&canonical))),
    ])
}

/// Emits module link entries for multi-segment `use` imports in `ast`.
pub(crate) fn query_document_links(_text: &str, ast: Option<&Module>) -> Vec<Json> {
    let Some(m) = ast else {
        return Vec::new();
    };
    let mut links = Vec::new();
    for u in &m.uses {
        if links.len() >= MAX_DOCUMENT_LINKS {
            break;
        }
        if u.path.len() < 2 {
            continue;
        }
        let joined = u.path.join("::");
        let line1 = u.span.line.max(1);
        let col1 = u.span.col.max(1);
        let end_col1 = col1.saturating_add(joined.len());
        links.push(Json::obj([
            ("module", Json::s(scrub(&joined))),
            ("line", Json::Number(line1 as i64)),
            ("col", Json::Number(col1 as i64)),
            ("end_col", Json::Number(end_col1 as i64)),
        ]));
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend;

    #[test]
    fn semantic_tokens_encodes_relative_five_tuples() {
        let src = "// header\npub fn add(a: U32) -> U32 ! {} {\n    a\n}\n";
        let toks = query_semantic_tokens(src);
        assert!(!toks.is_empty());
        assert_eq!(toks.len() % 5, 0);
        // First token is the comment on line 0, col 0, length 9, type 7.
        assert_eq!(&toks[0..5], &[0, 0, 9, 7, 0]);
        // Second token is `pub` on line 1, col 0, length 3, type 0.
        assert_eq!(&toks[5..10], &[1, 0, 3, 0, 0]);
    }

    #[test]
    fn inlay_hints_code_lens_moniker_and_type_hierarchy_work() -> Result<(), String> {
        let src = "interface Drawable {\n    fn draw(self: Self) -> U32 ! {}\n}\nstruct Widget {\n    id: U32,\n}\nimpl Drawable for Widget {\n    fn draw(self: Widget) -> U32 ! {} { self.id }\n}\n@no_trap\npub fn helper(count: U32) -> U32 ! {Io} { count }\npub fn render(w: Widget) -> U32 ! {Io} { helper(w.id) }\n";
        let ast = frontend::parse_module("ui.sn", src).map_err(|d| format!("{d:?}"))?;

        let hints = query_inlay_hints(src, Some(&ast));
        assert!(
            hints
                .iter()
                .any(|h| matches!(h.get("label"), Some(Json::Str(s)) if s.contains("@no_trap"))),
            "missing @no_trap inlay hint: {hints:?}"
        );
        assert!(
            hints
                .iter()
                .any(|h| matches!(h.get("label"), Some(Json::Str(s)) if s == "count:")),
            "missing param inlay hint: {hints:?}"
        );

        let lenses = query_code_lens("ui.sn", src, Some(&ast));
        assert!(
            lenses
                .iter()
                .any(|l| matches!(l.get("title"), Some(Json::Str(s)) if s == "1 reference")),
            "expected 1 reference code lens for helper: {lenses:?}"
        );

        let mon_pub = query_moniker("ui.sn", Some("render"), Some(&ast));
        assert_eq!(mon_pub.len(), 1);
        assert_eq!(mon_pub[0].get("kind"), Some(&Json::s("export")));
        assert_eq!(mon_pub[0].get("scheme"), Some(&Json::s("shulni")));

        let th_widget = query_type_hierarchy("ui.sn", Some("Widget"), Some(&ast));
        let super_len = match th_widget.get("supertypes") {
            Some(Json::Array(arr)) => arr.len(),
            _ => 0,
        };
        assert_eq!(super_len, 1);

        let th_iface = query_type_hierarchy("ui.sn", Some("Drawable"), Some(&ast));
        let sub_len = match th_iface.get("subtypes") {
            Some(Json::Array(arr)) => arr.len(),
            _ => 0,
        };
        assert_eq!(sub_len, 1);
        Ok(())
    }

    #[test]
    fn code_lens_ignores_strings_and_comments_and_counts_calls() -> Result<(), String> {
        let src = "// target target\npub fn target(x: U32) -> U32 ! {} { x }\npub fn caller() -> U32 ! {} {\n    let _msg: Str = \"target \\\" target\";\n    target(1) + target(2)\n}\n";
        let ast = frontend::parse_module("lens.sn", src).map_err(|d| format!("{d:?}"))?;
        let lenses = query_code_lens("lens.sn", src, Some(&ast));
        assert_eq!(lenses.len(), 2);
        assert_eq!(lenses[0].get("title"), Some(&Json::s("2 references")));
        assert_eq!(lenses[1].get("title"), Some(&Json::s("0 references")));
        Ok(())
    }

    #[test]
    fn organize_imports_and_document_links_work() -> Result<(), String> {
        let unsorted = "use pkg::zebra::z\nuse pkg::alpha::a\npub fn main() -> U32 ! {} { 0 }\n";
        let ast_unsorted =
            frontend::parse_module("org.sn", unsorted).map_err(|d| format!("{d:?}"))?;
        let edit = query_organize_imports(unsorted, Some(&ast_unsorted));
        assert_eq!(
            edit.get("new_text"),
            Some(&Json::s("use pkg::alpha::a\nuse pkg::zebra::z"))
        );

        let sorted = "use pkg::alpha::a\nuse pkg::zebra::z\npub fn main() -> U32 ! {} { 0 }\n";
        let ast_sorted = frontend::parse_module("org.sn", sorted).map_err(|d| format!("{d:?}"))?;
        assert_eq!(
            query_organize_imports(sorted, Some(&ast_sorted)),
            Json::Null
        );

        let interleaved = "use pkg::zebra::z\n// keep comment\nuse pkg::alpha::a\npub fn main() -> U32 ! {} { 0 }\n";
        let ast_inter =
            frontend::parse_module("org.sn", interleaved).map_err(|d| format!("{d:?}"))?;
        assert_eq!(
            query_organize_imports(interleaved, Some(&ast_inter)),
            Json::Null
        );

        let inline = "use pkg::zebra::z // keep inline\nuse pkg::alpha::a\npub fn main() -> U32 ! {} { 0 }\n";
        let ast_inline =
            frontend::parse_module("org_inline.sn", inline).map_err(|d| format!("{d:?}"))?;
        assert_eq!(
            query_organize_imports(inline, Some(&ast_inline)),
            Json::Null
        );

        let links = query_document_links(unsorted, Some(&ast_unsorted));
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].get("module"), Some(&Json::s("pkg::zebra::z")));
        assert_eq!(links[1].get("module"), Some(&Json::s("pkg::alpha::a")));
        Ok(())
    }

    #[test]
    fn semantic_tokens_splits_range_dots_and_organize_imports_skips_semicolon() -> Result<(), String>
    {
        let toks = query_semantic_tokens("0..10 3.14");
        let numbers: Vec<(i64, i64)> = toks
            .as_chunks::<5>()
            .0
            .iter()
            .filter(|t| t[3] == 6)
            .map(|t| (t[1], t[2]))
            .collect();
        // (delta_start, len): "0" at 0 len 1, "10" delta 3 len 2, "3.14" delta 3 len 4.
        assert_eq!(numbers, vec![(0, 1), (3, 2), (3, 4)]);

        let same_line = "use pkg::zebra::z\nuse pkg::alpha::a; pub fn keep() -> U32 ! {} { 1 }\n";
        let ast_same =
            frontend::parse_module("org_semi.sn", same_line).map_err(|d| format!("{d:?}"))?;
        assert_eq!(
            query_organize_imports(same_line, Some(&ast_same)),
            Json::Null
        );
        Ok(())
    }
}
