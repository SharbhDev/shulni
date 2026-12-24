//! Per-document `srx-sn` analysis backing LSP diagnostics, hover, symbols,
//! definitions, formatting, completion, and `fix-plan` code actions.

use crate::json::Json;
use crate::text_pos::{LineIndex, Utf16Cursor};
use crate::workspace::{self, WorkspaceScope};
use srx_sn::frontend::{self, Diagnostic, Effect, FixKind, Module, Span, Ty};
use srx_sn::guide;
use srx_sn::inspect::{self, RepairItem};
use srx_sn::ir::{ModuleIr, TargetProfile};
use srx_sn::pkg;
use srx_sn::{CompileConfig, check_source_with_config};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_ANALYSIS_FILE_BYTES: usize = 8 * 1024 * 1024;

#[cfg(target_os = "linux")]
const UNIX_O_NOFOLLOW: i32 = 0x20000;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NOFOLLOW: i32 = 0x0100;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NOFOLLOW: i32 = 0;

#[cfg(target_os = "linux")]
const UNIX_O_NONBLOCK: i32 = 0x800;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NONBLOCK: i32 = 0x0004;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NONBLOCK: i32 = 0;

fn read_regular_text_capped(path: &Path, max_bytes: usize) -> Option<String> {
    let pre = fs::symlink_metadata(path).ok()?;
    if pre.file_type().is_symlink() || !pre.file_type().is_file() || pre.len() > max_bytes as u64 {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    }
    let file = opts.open(path).ok()?;
    let post = file.metadata().ok()?;
    if !post.file_type().is_file() || post.len() > max_bytes as u64 {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return None;
        }
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap).read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

const KEYWORDS: &[&str] = &[
    "pub",
    "use",
    "as",
    "const",
    "struct",
    "enum",
    "interface",
    "impl",
    "for",
    "extern",
    "fn",
    "let",
    "mut",
    "if",
    "else",
    "match",
    "while",
    "in",
    "loop",
    "return",
    "break",
    "continue",
    "requires",
    "ensures",
    "true",
    "false",
];

const ITEM_ATTRIBUTES: &[&str] = &[
    "@allow_secret",
    "@crypto_leaf",
    "@no_trap",
    "@trusted_extern",
];

const PRIMITIVE_TYPES: &[&str] = &[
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
    "ArenaSlice",
    "LockGuard",
];

/// Analyzed state of one open `.sn` document.
#[derive(Clone, Debug)]
pub struct DocumentState {
    pub uri: String,
    pub path: String,
    pub version: i64,
    pub text: String,
    pub ast: Option<Module>,
    pub ir: Option<ModuleIr>,
    pub diagnostics: Vec<Diagnostic>,
    pub repair_items: Vec<RepairItem>,
}

/// Converts a `file://` URI into a local path string with `%XX` decoding.
pub fn uri_to_path(uri: &str) -> String {
    let raw = if let Some(rest) = uri.strip_prefix("file://") {
        if let Some(win) = rest.strip_prefix('/')
            && win.len() >= 2
            && win.as_bytes()[1] == b':'
        {
            win
        } else {
            rest
        }
    } else {
        uri
    };
    percent_decode(raw)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(h), Some(l)) = (hex_val(hi), hex_val(lo))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses and validates `text` using `srx-sn` under `profile`.
///
/// When `text` uses imports, lives inside a `sn.toml` package, and matches the file on disk,
/// analysis runs through `srx_sn::pkg::check_package_with_config` so multi-file dependencies
/// resolve with zero false single-file unresolved-import errors.
pub fn analyze_document(
    uri: &str,
    version: i64,
    text: String,
    profile: TargetProfile,
) -> DocumentState {
    analyze_document_with_depot(uri, version, text, profile, None)
}

/// Parses and validates `text` using `srx-sn` under `profile` and optional air-gapped `depot_dir`.
pub fn analyze_document_with_depot(
    uri: &str,
    version: i64,
    text: String,
    profile: TargetProfile,
    depot_dir: Option<&Path>,
) -> DocumentState {
    let path = uri_to_path(uri);
    let doc_path = Path::new(&path);
    let config = CompileConfig {
        target_profile: profile,
        depot_dir: depot_dir.map(Path::to_path_buf),
        ..CompileConfig::default()
    };
    let ast = frontend::parse_module(&path, &text).ok();
    let use_pkg = ast.as_ref().is_some_and(|m| !m.uses.is_empty())
        && read_regular_text_capped(doc_path, MAX_ANALYSIS_FILE_BYTES).as_deref()
            == Some(text.as_str());
    let pkg_manifest = if use_pkg {
        workspace::find_package_manifest(doc_path)
    } else {
        None
    };

    let (ir, diagnostics) = if let Some(manifest) = pkg_manifest {
        match pkg::check_package_with_config(&manifest, &config) {
            Ok((_, module_ir)) => (Some(module_ir), Vec::new()),
            Err(errs) => {
                let norm_doc = workspace::normalize_path(doc_path);
                let doc_name = doc_path.file_name().and_then(|n| n.to_str());
                let filtered: Vec<Diagnostic> = errs
                    .into_iter()
                    .filter(|d| {
                        if d.code.starts_with("DEPOT_") {
                            return true;
                        }
                        let d_path = Path::new(&d.file);
                        workspace::normalize_path(d_path) == norm_doc
                            || d.file == path
                            || d_path.file_name().and_then(|n| n.to_str()) == doc_name
                    })
                    .collect();
                (None, filtered)
            }
        }
    } else {
        match check_source_with_config(&path, &text, &config) {
            Ok(module_ir) => (Some(module_ir), Vec::new()),
            Err(errs) => (None, errs),
        }
    };
    let repair_items = if diagnostics.is_empty() {
        Vec::new()
    } else {
        inspect::build_fix_plan(&path, &text)
    };
    DocumentState {
        uri: uri.to_owned(),
        path,
        version,
        text,
        ast,
        ir,
        diagnostics,
        repair_items,
    }
}

/// Converts a 1-based `srx-sn` [`Span`] into a 0-based LSP range `(start_line, start_col, end_line, end_col)`.
///
/// This builds a [`LineIndex`] for one span. Build one index and call
/// [`LineIndex::range`] to convert many spans of the same text.
pub fn span_to_lsp_range(text: &str, span: Span) -> (u32, u32, u32, u32) {
    LineIndex::new(text).range(span)
}

fn lsp_range_json(start_line: u32, start_col: u32, end_line: u32, end_col: u32) -> Json {
    Json::obj([
        (
            "start",
            Json::obj([
                ("line", Json::Number(i64::from(start_line))),
                ("character", Json::Number(i64::from(start_col))),
            ]),
        ),
        (
            "end",
            Json::obj([
                ("line", Json::Number(i64::from(end_line))),
                ("character", Json::Number(i64::from(end_col))),
            ]),
        ),
    ])
}

/// Computes the full-document 0-based LSP end position `(end_line, end_char)`.
pub fn document_end_position(text: &str) -> (u32, u32) {
    let lines: Vec<&str> = text.split('\n').collect();
    let end_line = lines.len().saturating_sub(1);
    let end_char = lines
        .last()
        .map(|l| l.trim_end_matches('\r').chars().count())
        .unwrap_or(0);
    (
        u32::try_from(end_line).unwrap_or(0),
        u32::try_from(end_char).unwrap_or(0),
    )
}

/// Applies one LSP incremental or full text change event to `text`.
pub fn apply_text_change(
    text: &str,
    range: Option<(usize, usize, usize, usize)>,
    new_text: &str,
) -> String {
    let Some((sl, sc, el, ec)) = range else {
        return new_text.to_owned();
    };
    let start_off = line_col_to_byte_offset(text, sl, sc);
    let end_off = line_col_to_byte_offset(text, el, ec).max(start_off);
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

fn line_col_to_byte_offset(text: &str, target_line: usize, target_col: usize) -> usize {
    let mut line = 0usize;
    let mut col = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if line == target_line && col == target_col {
            return byte_idx;
        }
        if ch == '\n' {
            if line == target_line {
                return byte_idx;
            }
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    text.len()
}

/// Extracts the identifier word (`[A-Za-z0-9_]+`) covering `(line0, col0)`.
pub fn word_at_position(text: &str, line0: usize, col0: usize) -> Option<String> {
    let line = text.lines().nth(line0)?;
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let idx = if col0 < chars.len() && is_ident_char(chars[col0]) {
        col0
    } else if col0 > 0 && col0 <= chars.len() && is_ident_char(chars[col0 - 1]) {
        col0 - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_char(chars[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < chars.len() && is_ident_char(chars[end]) {
        end += 1;
    }
    Some(chars[start..end].iter().collect())
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn format_ty(ty: &Ty) -> String {
    match ty {
        Ty::Named(n) => n.clone(),
        Ty::Generic(n, args) => {
            let rendered: Vec<String> = args.iter().map(format_ty).collect();
            format!("{n}<{}>", rendered.join(", "))
        }
        Ty::Array(inner, len) => format!("[{}; {len}]", format_ty(inner)),
        Ty::ArrayParam(inner, param) => format!("[{}; {param}]", format_ty(inner)),
        Ty::ConstInt(n) => n.to_string(),
        Ty::Ref { is_mut, inner } => {
            if *is_mut {
                format!("&mut {}", format_ty(inner))
            } else {
                format!("&{}", format_ty(inner))
            }
        }
    }
}

fn format_effects(effects: &[Effect]) -> String {
    let mut names: Vec<&str> = effects.iter().map(|e| e.as_str()).collect();
    names.sort_unstable();
    format!("! {{{}}}", names.join(", "))
}

fn format_item_attrs(attrs: frontend::ItemAttrs) -> String {
    attrs
        .canonical_names()
        .into_iter()
        .map(|n| format!("@{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn count_contracts(contracts: &[frontend::Contract]) -> (usize, usize, usize) {
    let guards = contracts
        .iter()
        .filter(|c| !c.is_ensures && c.fallback.is_some())
        .count();
    let plain_requires = contracts
        .iter()
        .filter(|c| !c.is_ensures && c.fallback.is_none())
        .count();
    let ensures = contracts.iter().filter(|c| c.is_ensures).count();
    (guards, plain_requires, ensures)
}

/// Maximum compiler diagnostics published for one document.
pub const MAX_PUBLISHED_DIAGNOSTICS: usize = 1_000;

/// Renders LSP `Diagnostic[]` with `K-INV-12` secret scrubbing.
///
/// Publishes at most [`MAX_PUBLISHED_DIAGNOSTICS`] compiler diagnostics. When more
/// exist, one `LSP_DIAGNOSTICS_TRUNCATED` warning at the document start gives the count.
pub fn diagnostics_json(doc: &DocumentState) -> Json {
    let index = LineIndex::new(&doc.text);
    let mut items: Vec<Json> = doc
        .diagnostics
        .iter()
        .take(MAX_PUBLISHED_DIAGNOSTICS)
        .map(|d| {
            let (sl, sc, el, ec) = index.range(d.span);
            let scrubbed_msg = inspect::scrub_secret_text(&d.message);
            let mut full_msg = scrubbed_msg;
            if !d.delta.is_empty() {
                let _ = write!(full_msg, " ({})", inspect::scrub_secret_text(&d.delta));
            }
            Json::obj([
                ("range", lsp_range_json(sl, sc, el, ec)),
                ("severity", Json::Number(1)),
                ("code", Json::s(d.code.clone())),
                ("source", Json::s("srx-sn")),
                ("message", Json::s(full_msg)),
            ])
        })
        .collect();
    let hidden = doc
        .diagnostics
        .len()
        .saturating_sub(MAX_PUBLISHED_DIAGNOSTICS);
    if hidden > 0 {
        items.push(Json::obj([
            ("range", lsp_range_json(0, 0, 0, 0)),
            ("severity", Json::Number(2)),
            ("code", Json::s("LSP_DIAGNOSTICS_TRUNCATED")),
            ("source", Json::s("sn-lsp")),
            (
                "message",
                Json::s(format!(
                    "{hidden} more diagnostics are not shown. sn-lsp shows the first {MAX_PUBLISHED_DIAGNOSTICS}."
                )),
            ),
        ]));
    }
    Json::Array(items)
}

/// Renders LSP `DocumentSymbol[]` for all top-level items in `doc`.
pub fn document_symbols_json(doc: &DocumentState) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let index = LineIndex::new(&doc.text);
    let mut items = Vec::new();

    for s in &ast.structs {
        let (sl, sc, el, ec) = index.range(s.span);
        let detail = doc
            .ir
            .as_ref()
            .and_then(|ir| ir.structs.iter().find(|si| si.name == s.name))
            .map(|si| format!("{} B, align {} B", si.size, si.align))
            .unwrap_or_else(|| "struct".to_owned());
        items.push(Json::obj([
            ("name", Json::s(s.name.clone())),
            ("detail", Json::s(detail)),
            ("kind", Json::Number(23)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(s.name.len() as u32)),
            ),
        ]));
    }
    for en in &ast.enums {
        let (sl, sc, el, ec) = index.range(en.span);
        items.push(Json::obj([
            ("name", Json::s(en.name.clone())),
            (
                "detail",
                Json::s(format!("enum ({} variants)", en.variants.len())),
            ),
            ("kind", Json::Number(10)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(en.name.len() as u32)),
            ),
        ]));
    }
    for iface in &ast.interfaces {
        let (sl, sc, el, ec) = index.range(iface.span);
        items.push(Json::obj([
            ("name", Json::s(iface.name.clone())),
            ("detail", Json::s("interface")),
            ("kind", Json::Number(11)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(iface.name.len() as u32)),
            ),
        ]));
    }
    for c in &ast.consts {
        let (sl, sc, el, ec) = index.range(c.span);
        items.push(Json::obj([
            ("name", Json::s(c.name.clone())),
            ("detail", Json::s(format_ty(&c.ty))),
            ("kind", Json::Number(14)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(c.name.len() as u32)),
            ),
        ]));
    }
    for ex in &ast.externs {
        let (sl, sc, el, ec) = index.range(ex.span);
        let attrs = format_item_attrs(ex.attrs);
        let detail = if attrs.is_empty() {
            format!("extern fn {}", format_effects(&ex.effects))
        } else {
            format!("{attrs} extern fn {}", format_effects(&ex.effects))
        };
        items.push(Json::obj([
            ("name", Json::s(ex.name.clone())),
            ("detail", Json::s(detail)),
            ("kind", Json::Number(12)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(ex.name.len() as u32)),
            ),
        ]));
    }
    for f in &ast.functions {
        let (sl, sc, el, ec) = index.range(f.span);
        let eff_text = f
            .effects
            .as_deref()
            .map(format_effects)
            .unwrap_or_else(|| "! {?}".to_owned());
        let mut detail = doc
            .ir
            .as_ref()
            .and_then(|ir| ir.functions.iter().find(|fi| fi.name == f.name))
            .map(|fi| format!("{eff_text} | frame {} B", fi.frame_layout.frame_bytes))
            .unwrap_or(eff_text);
        let attrs = format_item_attrs(f.attrs);
        if !attrs.is_empty() {
            detail = format!("{attrs} {detail}");
        }
        let (guards, _, _) = count_contracts(&f.contracts);
        if guards > 0 {
            let noun = if guards == 1 { "guard" } else { "guards" };
            let _ = write!(detail, " | {guards} {noun}");
        }
        items.push(Json::obj([
            ("name", Json::s(f.name.clone())),
            ("detail", Json::s(detail)),
            ("kind", Json::Number(12)),
            ("range", lsp_range_json(sl, sc, el, ec)),
            (
                "selectionRange",
                lsp_range_json(sl, sc, sl, sc.saturating_add(f.name.len() as u32)),
            ),
        ]));
    }

    Json::Array(items)
}

/// Renders LSP `Hover | null` for the symbol at `(line0, col0)`.
pub fn hover_json(doc: &DocumentState, line0: usize, col0: usize) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Json::Null;
    };
    let Some(md) = build_hover_markdown(doc, &word) else {
        return Json::Null;
    };
    let scrubbed = inspect::scrub_secret_text(&md);
    Json::obj([(
        "contents",
        Json::obj([("kind", Json::s("markdown")), ("value", Json::s(scrubbed))]),
    )])
}

fn build_hover_markdown(doc: &DocumentState, word: &str) -> Option<String> {
    if let Some(ast) = &doc.ast {
        if let Some(f) = ast.functions.iter().find(|f| f.name == word) {
            let vis = if f.is_pub { "pub " } else { "" };
            let params: Vec<String> = f
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, format_ty(&p.ty)))
                .collect();
            let eff = f.effects.as_deref().map(format_effects).unwrap_or_default();
            let attr_names = f.attrs.canonical_names();
            let attr_prefix = if attr_names.is_empty() {
                String::new()
            } else {
                format!(
                    "{}\n",
                    attr_names
                        .into_iter()
                        .map(|n| format!("@{n}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            let mut out = format!(
                "```shulni\n{attr_prefix}{vis}fn {}({}) -> {} {eff}\n```",
                f.name,
                params.join(", "),
                format_ty(&f.ret_ty)
            );
            let (guards, _, _) = count_contracts(&f.contracts);
            if let Some(fi) = doc
                .ir
                .as_ref()
                .and_then(|ir| ir.functions.iter().find(|fi| fi.name == f.name))
            {
                let mode = if fi.has_yield {
                    "yielding"
                } else {
                    "non-yielding"
                };
                let _ = write!(
                    out,
                    "\n\n*Frame:* `{} B` ({mode}) | *Contracts:* `{}`",
                    fi.frame_layout.frame_bytes,
                    f.contracts.len()
                );
                if guards > 0 {
                    let _ = write!(out, " | *Seam Guards:* `{guards}` (`requires ... else`)");
                }
            } else if guards > 0 {
                let _ = write!(out, "\n\n*Seam Guards:* `{guards}` (`requires ... else`)");
            }
            return Some(out);
        }
        if let Some(s) = ast.structs.iter().find(|s| s.name == word) {
            let vis = if s.is_pub { "pub " } else { "" };
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|fld| format!("    {}: {},", fld.name, format_ty(&fld.ty)))
                .collect();
            let mut out = format!(
                "```shulni\n{vis}struct {} {{\n{}\n}}\n```",
                s.name,
                fields.join("\n")
            );
            if let Some(si) = doc
                .ir
                .as_ref()
                .and_then(|ir| ir.structs.iter().find(|si| si.name == s.name))
            {
                let _ = write!(
                    out,
                    "\n\n*Layout:* `{} B` (align `{} B`)",
                    si.size, si.align
                );
            }
            return Some(out);
        }
        if let Some(en) = ast.enums.iter().find(|en| en.name == word) {
            let vis = if en.is_pub { "pub " } else { "" };
            let variants: Vec<String> = en
                .variants
                .iter()
                .map(|v| match &v.payload {
                    Some(p) => format!("    {}({}),", v.name, format_ty(p)),
                    None => format!("    {},", v.name),
                })
                .collect();
            return Some(format!(
                "```shulni\n{vis}enum {} {{\n{}\n}}\n```",
                en.name,
                variants.join("\n")
            ));
        }
        if let Some(c) = ast.consts.iter().find(|c| c.name == word) {
            let vis = if c.is_pub { "pub " } else { "" };
            return Some(format!(
                "```shulni\n{vis}const {}: {}\n```",
                c.name,
                format_ty(&c.ty)
            ));
        }
        if let Some(ex) = ast.externs.iter().find(|ex| ex.name == word) {
            let params: Vec<String> = ex
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, format_ty(&p.ty)))
                .collect();
            let attr_names = ex.attrs.canonical_names();
            let attr_prefix = if attr_names.is_empty() {
                String::new()
            } else {
                format!(
                    "{}\n",
                    attr_names
                        .into_iter()
                        .map(|n| format!("@{n}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            let mut out = format!(
                "```shulni\n{attr_prefix}extern fn {}({}) -> {} {}\n```",
                ex.name,
                params.join(", "),
                format_ty(&ex.ret_ty),
                format_effects(&ex.effects)
            );
            if ex.attrs.is_trusted_extern {
                out.push_str(
                    "\n\n`@trusted_extern`: pairs with `@no_trap` to permit calls from `@no_trap` functions.",
                );
            }
            if ex.attrs.is_allow_secret {
                out.push_str(
                    "\n\n`@allow_secret`: permitted `Secret<T>` handle boundary (`SN-INV-01`).",
                );
            }
            return Some(out);
        }
        if let Some(iface) = ast.interfaces.iter().find(|i| i.name == word) {
            let vis = if iface.is_pub { "pub " } else { "" };
            return Some(format!(
                "```shulni\n{vis}interface {} ({} methods)\n```",
                iface.name,
                iface.methods.len()
            ));
        }
    }

    match word {
        "Io" | "Timer" | "Task" | "BlockFfi" => Some(format!(
            "Effect `{word}` (yielding): requires state-machine hoisting across suspension points (`G12`)."
        )),
        "Alloc" => Some(
            "Effect `Alloc` (pure): allowed on `HostOsSlab`, rejected on `McuStaticVault` (`RP2350`, `G5`, `SN_MEM_03`).".to_owned(),
        ),
        "Entropy" | "PqcKem" | "PqcSign" => Some(format!(
            "Effect `{word}` (pure capability): constant-time crypto stays in external `-fno-lto` archives (`ADR-0001`)."
        )),
        "Secret" => Some(
            "`Secret<T>` (`SN-INV-01`): affine opaque `u64` handle; bans `Clone`, `Debug`, `Eq`, indexing, and struct/enum storage.".to_owned(),
        ),
        "Handle" => Some(
            "`Handle<T>`: ABA-safe packed `(index, generation)` `u64` handle with `.index()`, `.generation()`, and `.is_valid()`.".to_owned(),
        ),
        "ArenaSlice" => Some(
            "`ArenaSlice`: `16 B` offset-only descriptor (`arena_id`, `offset`, `len`, `reserved`) safe across yield points (`G12`).".to_owned(),
        ),
        "no_trap" => Some(
            "`@no_trap`: compile-time linear `O(AST)` trap-freedom lint. Allows modular `+`/`-`/`*`, masked shifts, unsigned bounded indexing, `requires ... else <err>` guards, and `@trusted_extern` callees.".to_owned(),
        ),
        "trusted_extern" => Some(
            "`@trusted_extern`: pairs with `@no_trap` on an `extern fn` so `@no_trap` functions can call it; declarations must match across modules.".to_owned(),
        ),
        "crypto_leaf" => Some(
            "`@crypto_leaf`: constant-time crypto boundary excluded from `Backend Tier 1` ISO C11 and `Backend Tier 2` WASM (`C11_NO_CRYPTO` / `WASM_NO_CRYPTO`).".to_owned(),
        ),
        "allow_secret" => Some(
            "`@allow_secret`: permits an `extern fn` to accept opaque `Secret<T>` handles across an audited FFI boundary (`SN-INV-01`).".to_owned(),
        ),
        _ => None,
    }
}

/// Renders LSP `Location | null` for go-to-definition at `(line0, col0)`.
pub fn definition_json(doc: &DocumentState, line0: usize, col0: usize) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Json::Null;
    };
    let Some(ast) = &doc.ast else {
        return Json::Null;
    };

    if let Some(span) = find_local_decl_span(ast, &word) {
        let (sl, sc, el, ec) = span_to_lsp_range(&doc.text, span);
        return Json::obj([
            ("uri", Json::s(doc.uri.clone())),
            ("range", lsp_range_json(sl, sc, el, ec)),
        ]);
    }

    // Best-effort sibling module lookup for `use mod::item`.
    if let Some(parent) = Path::new(&doc.path).parent() {
        for u in &ast.uses {
            let local = u
                .alias
                .as_deref()
                .or_else(|| u.path.last().map(String::as_str));
            if local == Some(word.as_str())
                && u.path.len() >= 2
                && let Some(item_name) = u.path.last()
            {
                let mod_file = parent.join(format!("{}.sn", u.path[u.path.len() - 2]));
                if let Some(sibling_src) =
                    read_regular_text_capped(&mod_file, MAX_ANALYSIS_FILE_BYTES)
                    && let Ok(sibling_ast) =
                        frontend::parse_module(&mod_file.display().to_string(), &sibling_src)
                    && let Some(span) = find_local_decl_span(&sibling_ast, item_name)
                {
                    let (sl, sc, el, ec) = span_to_lsp_range(&sibling_src, span);
                    let target_uri = format!("file://{}", mod_file.display());
                    return Json::obj([
                        ("uri", Json::s(target_uri)),
                        ("range", lsp_range_json(sl, sc, el, ec)),
                    ]);
                }
            }
        }
    }

    Json::Null
}

fn find_local_decl_span(ast: &Module, name: &str) -> Option<Span> {
    ast.functions
        .iter()
        .find(|f| f.name == name)
        .map(|f| f.span)
        .or_else(|| ast.structs.iter().find(|s| s.name == name).map(|s| s.span))
        .or_else(|| ast.enums.iter().find(|e| e.name == name).map(|e| e.span))
        .or_else(|| {
            ast.interfaces
                .iter()
                .find(|i| i.name == name)
                .map(|i| i.span)
        })
        .or_else(|| ast.consts.iter().find(|c| c.name == name).map(|c| c.span))
        .or_else(|| ast.externs.iter().find(|e| e.name == name).map(|e| e.span))
}

/// Renders LSP `TextEdit[]` applying canonical `srx-sn` formatting.
pub fn formatting_json(doc: &DocumentState) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let formatted = frontend::format_module(ast);
    if formatted == doc.text {
        return Json::Array(Vec::new());
    }
    let (end_line, end_char) = document_end_position(&doc.text);
    Json::Array(vec![Json::obj([
        ("range", lsp_range_json(0, 0, end_line, end_char)),
        ("newText", Json::s(formatted)),
    ])])
}

/// Renders LSP `CodeAction[]` derived from `srx-sn` `fix-plan` repair items.
pub fn code_actions_json(doc: &DocumentState, req_start_line: u32, req_end_line: u32) -> Json {
    let mut actions = Vec::new();
    for item in &doc.repair_items {
        let item_line = u32::try_from(item.line.saturating_sub(1)).unwrap_or(0);
        if item_line < req_start_line || item_line > req_end_line.saturating_add(1) {
            continue;
        }
        let kind_label = match item.fix_kind {
            FixKind::Mechanical => "mechanical",
            FixKind::SignatureWidening => "signature-widening",
            FixKind::CapabilityChange => "capability-change",
            FixKind::SplitRequired => "split-required",
            FixKind::PqcUnsafe => "pqc-unsafe",
            FixKind::ContractChange => "contract-change",
            FixKind::StaleHandle => "stale-handle",
        };
        let title = format!(
            "[{}] {} ({})",
            item.code,
            inspect::scrub_secret_text(&item.action),
            kind_label
        );
        let mut entries = vec![
            ("title", Json::s(title)),
            ("kind", Json::s("quickfix")),
            (
                "diagnostics",
                Json::Array(vec![Json::obj([
                    (
                        "range",
                        lsp_range_json(
                            item_line,
                            u32::try_from(item.col.saturating_sub(1)).unwrap_or(0),
                            item_line,
                            u32::try_from(item.col).unwrap_or(1),
                        ),
                    ),
                    ("severity", Json::Number(1)),
                    ("code", Json::s(item.code.clone())),
                    ("source", Json::s("srx-sn")),
                    (
                        "message",
                        Json::s(inspect::scrub_secret_text(&item.message)),
                    ),
                ])]),
            ),
        ];
        if item.code == "SN_IR_01"
            && let Some((il, ic)) = missing_effect_insert_pos(&doc.text, item_line as usize)
        {
            let mut changes_map = std::collections::BTreeMap::new();
            changes_map.insert(
                doc.uri.clone(),
                Json::Array(vec![Json::obj([
                    ("range", lsp_range_json(il, ic, il, ic)),
                    ("newText", Json::s(" ! {}")),
                ])]),
            );
            entries.push(("edit", Json::obj([("changes", Json::Object(changes_map))])));
        }
        actions.push(Json::obj(entries));
    }
    Json::Array(actions)
}

fn missing_effect_insert_pos(text: &str, line0: usize) -> Option<(u32, u32)> {
    let line = text.lines().nth(line0)?;
    let brace_col = line.find('{')?;
    let trimmed_before = line.get(..brace_col)?.trim_end();
    if trimmed_before.contains('!') {
        return None;
    }
    let col = trimmed_before.chars().count();
    Some((
        u32::try_from(line0).unwrap_or(0),
        u32::try_from(col).unwrap_or(0),
    ))
}

/// Renders LSP `CompletionItem[]` for Shulni keywords, types, effects, and in-file symbols.
///
/// Strictly excludes every keyword in `guide::FORBIDDEN_KEYWORDS`.
pub fn completion_json(doc: &DocumentState) -> Json {
    let forbidden: BTreeSet<&str> = guide::FORBIDDEN_KEYWORDS.iter().copied().collect();
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();

    for &kw in KEYWORDS {
        if !forbidden.contains(kw) && seen.insert(kw.to_owned()) {
            items.push(Json::obj([
                ("label", Json::s(kw)),
                ("kind", Json::Number(14)),
                ("detail", Json::s("keyword")),
            ]));
        }
    }
    for &ty in PRIMITIVE_TYPES {
        if seen.insert(ty.to_owned()) {
            items.push(Json::obj([
                ("label", Json::s(ty)),
                ("kind", Json::Number(22)),
                ("detail", Json::s("type")),
            ]));
        }
    }
    for &eff in &guide::REQUIRED_EFFECTS {
        if seen.insert(eff.to_owned()) {
            items.push(Json::obj([
                ("label", Json::s(eff)),
                ("kind", Json::Number(13)),
                ("detail", Json::s("effect")),
            ]));
        }
    }
    for &attr in ITEM_ATTRIBUTES {
        if seen.insert(attr.to_owned()) {
            items.push(Json::obj([
                ("label", Json::s(attr)),
                ("kind", Json::Number(14)),
                ("detail", Json::s("attribute")),
            ]));
        }
    }

    if let Some(ast) = &doc.ast {
        for f in &ast.functions {
            if seen.insert(f.name.clone()) {
                items.push(Json::obj([
                    ("label", Json::s(f.name.clone())),
                    ("kind", Json::Number(3)),
                    ("detail", Json::s("fn")),
                ]));
            }
        }
        for s in &ast.structs {
            if seen.insert(s.name.clone()) {
                items.push(Json::obj([
                    ("label", Json::s(s.name.clone())),
                    ("kind", Json::Number(22)),
                    ("detail", Json::s("struct")),
                ]));
            }
        }
        for en in &ast.enums {
            if seen.insert(en.name.clone()) {
                items.push(Json::obj([
                    ("label", Json::s(en.name.clone())),
                    ("kind", Json::Number(13)),
                    ("detail", Json::s("enum")),
                ]));
            }
        }
        for c in &ast.consts {
            if seen.insert(c.name.clone()) {
                items.push(Json::obj([
                    ("label", Json::s(c.name.clone())),
                    ("kind", Json::Number(21)),
                    ("detail", Json::s("const")),
                ]));
            }
        }
    }

    Json::Array(items)
}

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

/// Maximum semantic tokens emitted per document request.
const MAX_SEMANTIC_TOKENS: usize = 16_384;

const TOK_KEYWORD: u32 = 0;
const TOK_TYPE: u32 = 1;
const TOK_FUNCTION: u32 = 2;
const TOK_DECORATOR: u32 = 3;
const TOK_ENUM_MEMBER: u32 = 4;
const TOK_STRING: u32 = 5;
const TOK_NUMBER: u32 = 6;
const TOK_COMMENT: u32 = 7;
const TOK_OPERATOR: u32 = 8;

/// Returns LSP `textDocument/semanticTokens/full` delta-encoded 5-tuple data.
pub fn semantic_tokens_full_json(doc: &DocumentState) -> Json {
    let keywords: BTreeSet<&str> = KEYWORDS.iter().copied().collect();
    let effects: BTreeSet<&str> = guide::REQUIRED_EFFECTS.iter().copied().collect();
    let prim_types: BTreeSet<&str> = PRIMITIVE_TYPES.iter().copied().collect();

    let mut buf = SemanticTokenBuf::default();

    for (line_idx, line) in doc.text.lines().enumerate() {
        if buf.is_full() {
            break;
        }
        let line_u32 = u32::try_from(line_idx).unwrap_or(u32::MAX);
        let bytes = line.as_bytes();
        let mut cols = Utf16Cursor::default();
        let mut i = 0usize;
        while i < bytes.len() && !buf.is_full() {
            let b = bytes[i];
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                let col_u16 = cols.column(line, i);
                let len_u16 = line[i..].encode_utf16().count() as u32;
                buf.emit(line_u32, col_u16, len_u16, TOK_COMMENT, 0);
                break;
            }
            if b == b'@'
                && bytes
                    .get(i + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let col_u16 = cols.column(line, start);
                let len_u16 = line[start..i].encode_utf16().count() as u32;
                buf.emit(line_u32, col_u16, len_u16, TOK_DECORATOR, 0);
                continue;
            }
            if b == b'"' {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    let cur = bytes[i];
                    if cur == b'\\' && i + 1 < bytes.len() {
                        let step = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                        i += 1 + step;
                        continue;
                    }
                    let step = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += step;
                    if cur == b'"' {
                        break;
                    }
                }
                let col_u16 = cols.column(line, start);
                let len_u16 = line[start..i].encode_utf16().count() as u32;
                buf.emit(line_u32, col_u16, len_u16, TOK_STRING, 0);
                continue;
            }
            if b.is_ascii_digit() {
                let start = i;
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
                {
                    i += 1;
                }
                let col_u16 = cols.column(line, start);
                let len_u16 = line[start..i].encode_utf16().count() as u32;
                buf.emit(line_u32, col_u16, len_u16, TOK_NUMBER, 0);
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                let col_u16 = cols.column(line, start);
                let len_u16 = line[start..i].encode_utf16().count() as u32;
                if keywords.contains(word) {
                    buf.emit(line_u32, col_u16, len_u16, TOK_KEYWORD, 0);
                } else if effects.contains(word) {
                    buf.emit(line_u32, col_u16, len_u16, TOK_ENUM_MEMBER, 0);
                } else if bytes.get(i) == Some(&b'(') {
                    buf.emit(line_u32, col_u16, len_u16, TOK_FUNCTION, 0);
                } else if prim_types.contains(word)
                    || word.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                {
                    buf.emit(line_u32, col_u16, len_u16, TOK_TYPE, 0);
                }
                continue;
            }
            if matches!(
                b,
                b'=' | b':' | b'+' | b'-' | b'*' | b'/' | b'!' | b'<' | b'>' | b'&' | b'|' | b'?'
            ) {
                let col_u16 = cols.column(line, i);
                buf.emit(line_u32, col_u16, 1, TOK_OPERATOR, 0);
                i += 1;
                continue;
            }
            let step = line[i..].chars().next().map_or(1, char::len_utf8);
            i += step;
        }
    }

    Json::obj([("data", Json::Array(buf.data))])
}

#[derive(Default)]
struct SemanticTokenBuf {
    data: Vec<Json>,
    count: usize,
    prev_line: u32,
    prev_col: u32,
}

impl SemanticTokenBuf {
    fn is_full(&self) -> bool {
        self.count >= MAX_SEMANTIC_TOKENS
    }

    fn emit(&mut self, line: u32, col_u16: u32, len_u16: u32, tok_type: u32, mods: u32) {
        if len_u16 == 0 || self.is_full() {
            return;
        }
        let delta_line = line.saturating_sub(self.prev_line);
        let delta_start = if delta_line == 0 {
            col_u16.saturating_sub(self.prev_col)
        } else {
            col_u16
        };
        self.data.push(Json::Number(i64::from(delta_line)));
        self.data.push(Json::Number(i64::from(delta_start)));
        self.data.push(Json::Number(i64::from(len_u16)));
        self.data.push(Json::Number(i64::from(tok_type)));
        self.data.push(Json::Number(i64::from(mods)));
        self.prev_line = line;
        self.prev_col = col_u16;
        self.count += 1;
    }
}

/// Returns LSP `textDocument/inlayHint` entries summarizing effect rows, `@crypto_leaf`, and contracts.
pub fn inlay_hints_json(doc: &DocumentState, start_line0: usize, end_line0: usize) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let lines: Vec<&str> = doc.text.lines().collect();
    let mut hints = Vec::new();
    for ex in &ast.externs {
        if ex.attrs.is_empty() {
            continue;
        }
        let sig_line0 = ex.span.line.saturating_sub(1);
        if sig_line0 < start_line0 || sig_line0 > end_line0 {
            continue;
        }
        let col_u16 = lines
            .get(sig_line0)
            .map_or(0, |l| l.encode_utf16().count() as i64);
        let label = format!(
            "{} · {}",
            ex.attrs
                .canonical_names()
                .into_iter()
                .map(|n| format!("@{n}"))
                .collect::<Vec<_>>()
                .join(" · "),
            format_effects(&ex.effects)
        );
        hints.push(Json::obj([
            (
                "position",
                Json::obj([
                    ("line", Json::Number(sig_line0 as i64)),
                    ("character", Json::Number(col_u16)),
                ]),
            ),
            ("label", Json::s(label)),
            ("kind", Json::Number(1)),
            ("paddingLeft", Json::Bool(true)),
        ]));
    }
    for f in &ast.functions {
        let sig_line0 = f.span.line.saturating_sub(1);
        if sig_line0 < start_line0 || sig_line0 > end_line0 {
            continue;
        }
        let col_u16 = lines
            .get(sig_line0)
            .map_or(0, |l| l.encode_utf16().count() as i64);
        let base_eff = if f.attrs.is_crypto_leaf {
            if f.attrs.is_no_trap {
                "@crypto_leaf · @no_trap · C11 excluded".to_owned()
            } else {
                "@crypto_leaf · C11 excluded".to_owned()
            }
        } else {
            let eff_core = match &f.effects {
                None => "! {} · pure".to_owned(),
                Some(effs) if effs.is_empty() => "! {} · pure".to_owned(),
                Some(effs) => {
                    let names: Vec<&str> = effs.iter().map(|e| e.as_str()).collect();
                    format!("! {{{}}}", names.join(", "))
                }
            };
            if f.attrs.is_no_trap {
                format!("@no_trap · {eff_core}")
            } else {
                eff_core
            }
        };
        let (guards, _, _) = count_contracts(&f.contracts);
        let label = if f.contracts.is_empty() {
            base_eff
        } else {
            let n = f.contracts.len();
            let noun = if n == 1 { "contract" } else { "contracts" };
            if guards > 0 {
                let g_noun = if guards == 1 { "guard" } else { "guards" };
                format!("{base_eff} · {n} {noun} ({guards} {g_noun})")
            } else {
                format!("{base_eff} · {n} {noun}")
            }
        };
        hints.push(Json::obj([
            (
                "position",
                Json::obj([
                    ("line", Json::Number(sig_line0 as i64)),
                    ("character", Json::Number(col_u16)),
                ]),
            ),
            ("label", Json::s(label)),
            ("kind", Json::Number(1)),
            ("paddingLeft", Json::Bool(true)),
        ]));
    }
    Json::Array(hints)
}

const MAX_WORKSPACE_SYMBOLS: usize = 256;

fn find_decl_in_scope(
    doc: &DocumentState,
    word: &str,
    scope: WorkspaceScope<'_>,
) -> Option<(PathBuf, String, Span)> {
    if let Some(ast) = &doc.ast {
        if let Some(span) = find_local_decl_span(ast, word) {
            return Some((
                workspace::normalize_path(Path::new(&doc.path)),
                doc.text.clone(),
                span,
            ));
        }
        let sources = workspace::collect_workspace_sources_with_depot(Some(doc), scope);
        // Priority 1: follow explicit `use pkg::mod::item` or `use mod::item` imports.
        for u in &ast.uses {
            let local = u
                .alias
                .as_deref()
                .or_else(|| u.path.last().map(String::as_str));
            if local == Some(word)
                && u.path.len() >= 2
                && let Some(item_name) = u.path.last()
            {
                let mod_stem = format!("{}.sn", u.path[u.path.len() - 2]);
                let pkg_hint = if u.path.len() >= 3 {
                    Some(u.path[u.path.len() - 3].replace('_', "-"))
                } else {
                    None
                };
                for (path, text) in &sources {
                    if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
                        continue;
                    }
                    if let Some(hint) = &pkg_hint {
                        let raw = path.display().to_string();
                        if !raw.contains(hint) && !raw.contains(&hint.replace('-', "_")) {
                            continue;
                        }
                    }
                    if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                        && let Some(span) = find_local_decl_span(&other_ast, item_name)
                    {
                        return Some((path.clone(), text.clone(), span));
                    }
                }
            }
        }
        // Priority 2: fallback scan across all workspace sources (incl. `pub use` re-exports).
        for (path, text) in &sources {
            if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                && let Some(span) = find_local_decl_span(&other_ast, word)
            {
                return Some((path.clone(), text.clone(), span));
            }
        }
    }
    None
}

/// Renders LSP `Location | null` for go-to-definition across the workspace and `sn.toml` deps.
pub fn definition_in_workspace_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
) -> Json {
    definition_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            depot_dir: None,
        },
        line0,
        col0,
    )
}

/// Renders LSP `Location | null` for go-to-definition across `scope` (including offline depot).
pub fn definition_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Json::Null;
    };
    let Some((target_path, target_text, span)) = find_decl_in_scope(doc, &word, scope) else {
        return Json::Null;
    };
    let (sl, sc, el, ec) = span_to_lsp_range(&target_text, span);
    let uri = if target_path == workspace::normalize_path(Path::new(&doc.path)) {
        doc.uri.clone()
    } else {
        workspace::path_to_file_uri(&target_path)
    };
    Json::obj([
        ("uri", Json::s(uri)),
        ("range", lsp_range_json(sl, sc, el, ec)),
    ])
}

/// Renders LSP `SymbolInformation[]` matching `query` across all workspace `.sn` files.
pub fn workspace_symbols_json(
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    query: &str,
) -> Json {
    workspace_symbols_in_scope_json(
        WorkspaceScope {
            open_docs,
            workspace_root,
            depot_dir: None,
        },
        query,
    )
}

/// Renders LSP `SymbolInformation[]` matching `query` across `scope` (including offline depot).
pub fn workspace_symbols_in_scope_json(scope: WorkspaceScope<'_>, query: &str) -> Json {
    let needle = query.to_ascii_lowercase();
    let sources = workspace::collect_workspace_sources_with_depot(None, scope);
    type WorkspaceSymHit = (String, String, i64, (u32, u32, u32, u32));
    let mut hits: Vec<WorkspaceSymHit> = Vec::new();
    for (path, text) in &sources {
        let Ok(ast) = frontend::parse_module(&path.display().to_string(), text) else {
            continue;
        };
        let uri = workspace::path_to_file_uri(path);
        let index = LineIndex::new(text);
        let mut push_sym = |name: &str, kind: i64, span: Span| {
            if needle.is_empty() || name.to_ascii_lowercase().contains(&needle) {
                hits.push((name.to_owned(), uri.clone(), kind, index.range(span)));
            }
        };
        for s in &ast.structs {
            push_sym(&s.name, 23, s.span);
        }
        for en in &ast.enums {
            push_sym(&en.name, 10, en.span);
        }
        for iface in &ast.interfaces {
            push_sym(&iface.name, 11, iface.span);
        }
        for c in &ast.consts {
            push_sym(&c.name, 14, c.span);
        }
        for ex in &ast.externs {
            push_sym(&ex.name, 12, ex.span);
        }
        for f in &ast.functions {
            push_sym(&f.name, 12, f.span);
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    hits.truncate(MAX_WORKSPACE_SYMBOLS);
    Json::Array(
        hits.into_iter()
            .map(|(name, uri, kind, (sl, sc, el, ec))| {
                Json::obj([
                    ("name", Json::s(name)),
                    ("kind", Json::Number(kind)),
                    (
                        "location",
                        Json::obj([
                            ("uri", Json::s(uri)),
                            ("range", lsp_range_json(sl, sc, el, ec)),
                        ]),
                    ),
                ])
            })
            .collect(),
    )
}

/// Maximum locations returned by `textDocument/references` and `textDocument/documentHighlight`,
/// and maximum edits in one `textDocument/rename`.
pub const MAX_OCCURRENCE_RESULTS: usize = 10_000;

/// Scans `text` for exact identifier occurrences matching `target`, skipping comments and strings.
fn find_ident_occurrences(text: &str, target: &str) -> Vec<(u32, u32, u32, u32)> {
    find_ident_occurrence_bytes(text, target)
        .into_iter()
        .map(|(range, _, _)| range)
        .collect()
}

/// LSP range `(start_line, start_col, end_line, end_col)` plus the `start..end` byte range.
type IdentOccurrence = ((u32, u32, u32, u32), usize, usize);

/// Like [`find_ident_occurrences`], and also returns the byte range of each occurrence in `text`.
fn find_ident_occurrence_bytes(text: &str, target: &str) -> Vec<IdentOccurrence> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 0u32;
    let mut col = 0u32;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            i += 1;
            col = col.saturating_add(1);
            while i < bytes.len() {
                let c = bytes[i];
                if c == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    col = col.saturating_add(2);
                    continue;
                }
                if c == b'\n' {
                    line = line.saturating_add(1);
                    col = 0;
                    i += 1;
                    continue;
                }
                i += 1;
                col = col.saturating_add(1);
                if c == b'"' {
                    break;
                }
            }
            continue;
        }
        if b == b'\n' {
            line = line.saturating_add(1);
            col = 0;
            i += 1;
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        if is_ident_char(ch) {
            let start = i;
            let start_col = col;
            while i < bytes.len() {
                let c = text[i..].chars().next().unwrap_or(' ');
                if !is_ident_char(c) {
                    break;
                }
                i += c.len_utf8();
                col = col.saturating_add(1);
            }
            if &text[start..i] == target {
                out.push(((line, start_col, line, col), start, i));
            }
            continue;
        }
        i += ch.len_utf8();
        col = col.saturating_add(1);
    }
    out
}

/// Renders LSP `Location[]` for all identifier references across workspace `.sn` files.
pub fn references_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
    include_declaration: bool,
) -> Json {
    references_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            depot_dir: None,
        },
        line0,
        col0,
        include_declaration,
    )
}

/// Renders LSP `Location[]` for all identifier references across `scope` (including offline depot).
pub fn references_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
    include_declaration: bool,
) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Json::Array(Vec::new());
    };
    let decl_loc = if include_declaration {
        None
    } else {
        find_decl_in_scope(doc, &word, scope).map(|(p, t, sp)| {
            let (sl, sc, _, _) = span_to_lsp_range(&t, sp);
            (p, sl, sc)
        })
    };
    let sources = workspace::collect_workspace_sources_with_depot(Some(doc), scope);
    let mut locs = Vec::new();
    for (path, text) in &sources {
        let uri = workspace::path_to_file_uri(path);
        let skipped_decl_line = decl_loc
            .as_ref()
            .filter(|(decl_path, _, _)| path == decl_path)
            .and_then(|&(_, decl_line, _)| {
                let line_str = text.split('\n').nth(decl_line as usize)?;
                ["fn", "struct", "enum", "interface", "const"]
                    .iter()
                    .any(|kw| line_str.contains(&format!("{kw} {word}")))
                    .then_some(decl_line)
            });
        for (sl, sc, el, ec) in find_ident_occurrences(text, &word) {
            if skipped_decl_line == Some(sl) {
                continue;
            }
            locs.push((uri.clone(), sl, sc, el, ec));
        }
    }
    locs.sort();
    locs.truncate(MAX_OCCURRENCE_RESULTS);
    Json::Array(
        locs.into_iter()
            .map(|(uri, sl, sc, el, ec)| {
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("range", lsp_range_json(sl, sc, el, ec)),
                ])
            })
            .collect(),
    )
}

/// Scans `text[..cursor]` forward to identify the enclosing call name and active parameter index.
fn enclosing_call(text: &str, line0: usize, col0: usize) -> Option<(String, u32)> {
    let cursor = line_col_to_byte_offset(text, line0, col0).min(text.len());
    let bytes = &text.as_bytes()[..cursor];
    let mut stack: Vec<(Option<String>, u32)> = Vec::new();
    let mut i = 0usize;
    let mut last_ident: Option<String> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                let done = bytes[i] == b'"';
                i += 1;
                if done {
                    break;
                }
            }
            last_ident = None;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if let Ok(name) = std::str::from_utf8(&bytes[start..i]) {
                last_ident = Some(name.to_owned());
            }
            continue;
        }
        match b {
            b'(' => {
                stack.push((last_ident.take(), 0));
            }
            b')' => {
                stack.pop();
                last_ident = None;
            }
            b',' => {
                if let Some((_, count)) = stack.last_mut() {
                    *count = count.saturating_add(1);
                }
                last_ident = None;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {}
            _ => {
                last_ident = None;
            }
        }
        i += 1;
    }
    stack
        .into_iter()
        .rev()
        .find_map(|(name, idx)| name.map(|n| (n, idx)))
}

struct CalleeSignature {
    label: String,
    param_labels: Vec<String>,
    doc_md: String,
}

fn find_callee_signature(
    doc: &DocumentState,
    callee: &str,
    scope: WorkspaceScope<'_>,
) -> Option<CalleeSignature> {
    let from_ast = |ast: &Module| -> Option<CalleeSignature> {
        if let Some(f) = ast.functions.iter().find(|f| f.name == callee) {
            let param_labels: Vec<String> = f
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, format_ty(&p.ty)))
                .collect();
            let eff = f.effects.as_deref().map(format_effects).unwrap_or_default();
            let attrs = format_item_attrs(f.attrs);
            let attr_prefix = if attrs.is_empty() {
                String::new()
            } else {
                format!("{attrs} ")
            };
            let label = format!(
                "{attr_prefix}fn {}({}) -> {} {eff}",
                f.name,
                param_labels.join(", "),
                format_ty(&f.ret_ty)
            );
            let mut doc_md = if eff.is_empty() {
                "Pure function".to_owned()
            } else {
                format!("Effects: `{eff}`")
            };
            if !f.contracts.is_empty() {
                let (guards, plain_req, ens) = count_contracts(&f.contracts);
                let req = guards + plain_req;
                let _ = write!(doc_md, " | Contracts: `{req}` requires, `{ens}` ensures");
                if guards > 0 {
                    let g_noun = if guards == 1 {
                        "seam guard"
                    } else {
                        "seam guards"
                    };
                    let _ = write!(doc_md, " (`{guards}` {g_noun})");
                }
            }
            return Some(CalleeSignature {
                label,
                param_labels,
                doc_md,
            });
        }
        if let Some(ex) = ast.externs.iter().find(|ex| ex.name == callee) {
            let param_labels: Vec<String> = ex
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, format_ty(&p.ty)))
                .collect();
            let eff = format_effects(&ex.effects);
            let attrs = format_item_attrs(ex.attrs);
            let attr_prefix = if attrs.is_empty() {
                String::new()
            } else {
                format!("{attrs} ")
            };
            let label = format!(
                "{attr_prefix}extern fn {}({}) -> {} {eff}",
                ex.name,
                param_labels.join(", "),
                format_ty(&ex.ret_ty)
            );
            let mut doc_md = format!("Extern effects: `{eff}`");
            if !attrs.is_empty() {
                let _ = write!(doc_md, " | Attributes: `{attrs}`");
            }
            return Some(CalleeSignature {
                label,
                param_labels,
                doc_md,
            });
        }
        None
    };

    if let Some(ast) = &doc.ast
        && let Some(sig) = from_ast(ast)
    {
        return Some(sig);
    }
    let sources = workspace::collect_workspace_sources_with_depot(Some(doc), scope);
    for (path, text) in &sources {
        if let Ok(ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(sig) = from_ast(&ast)
        {
            return Some(sig);
        }
    }
    None
}

/// Renders LSP `SignatureHelp | null` for the enclosing function call at `(line0, col0)`.
pub fn signature_help_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
) -> Json {
    signature_help_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            depot_dir: None,
        },
        line0,
        col0,
    )
}

/// Renders LSP `SignatureHelp | null` across `scope` (including offline depot).
pub fn signature_help_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some((callee, raw_param_idx)) = enclosing_call(&doc.text, line0, col0) else {
        return Json::Null;
    };
    let Some(sig) = find_callee_signature(doc, &callee, scope) else {
        return Json::Null;
    };
    let active_param = if sig.param_labels.is_empty() {
        0
    } else {
        raw_param_idx.min(u32::try_from(sig.param_labels.len() - 1).unwrap_or(0))
    };
    let scrubbed = inspect::scrub_secret_text(&sig.doc_md);
    let params_json: Vec<Json> = sig
        .param_labels
        .into_iter()
        .map(|lbl| Json::obj([("label", Json::s(lbl))]))
        .collect();
    Json::obj([
        (
            "signatures",
            Json::Array(vec![Json::obj([
                ("label", Json::s(sig.label)),
                (
                    "documentation",
                    Json::obj([("kind", Json::s("markdown")), ("value", Json::s(scrubbed))]),
                ),
                ("parameters", Json::Array(params_json)),
            ])]),
        ),
        ("activeSignature", Json::Number(0)),
        ("activeParameter", Json::Number(i64::from(active_param))),
    ])
}

/// Returns `true` when `name` is a valid, non-reserved Shulni identifier suitable for rename.
#[must_use]
pub fn is_valid_rename_ident(name: &str) -> bool {
    let bytes = name.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return false;
    }
    !KEYWORDS.contains(&name)
        && !guide::FORBIDDEN_KEYWORDS.contains(&name)
        && !PRIMITIVE_TYPES.contains(&name)
}

fn word_span_at_position(text: &str, line0: usize, col0: usize) -> Option<(String, u32, u32)> {
    let line = text.lines().nth(line0)?;
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let idx = if col0 < chars.len() && is_ident_char(chars[col0]) {
        col0
    } else if col0 > 0 && col0 <= chars.len() && is_ident_char(chars[col0 - 1]) {
        col0 - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_char(chars[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < chars.len() && is_ident_char(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    Some((word, u32::try_from(start).ok()?, u32::try_from(end).ok()?))
}

/// Reports whether the occurrence at bytes `start..end` of `text` declares or assigns the name.
///
/// Reads only the whitespace and keyword next to the occurrence on its own line, so the
/// cost does not grow with the line length.
fn is_write_occurrence(text: &str, start: usize, end: usize) -> bool {
    let is_line_space = |ch: char| ch.is_whitespace() && ch != '\n';
    let trimmed = text
        .get(..start)
        .unwrap_or("")
        .trim_end_matches(is_line_space);
    for kw in [
        "fn",
        "struct",
        "enum",
        "interface",
        "const",
        "let mut",
        "let",
    ] {
        if let Some(before) = trimmed.strip_suffix(kw)
            && before.chars().last().is_none_or(|ch| !is_ident_char(ch))
        {
            return true;
        }
    }
    let after = text
        .get(end..)
        .unwrap_or("")
        .trim_start_matches(|ch: char| ch.is_ascii_whitespace() && ch != '\n');
    after.starts_with('=') && !after.starts_with("==")
}

/// Renders LSP `DocumentHighlight[]` for all in-document occurrences of the symbol at `(line0, col0)`.
pub fn document_highlights_json(doc: &DocumentState, line0: usize, col0: usize) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Json::Array(Vec::new());
    };
    if !is_valid_rename_ident(&word) {
        return Json::Array(Vec::new());
    }
    let mut out = Vec::new();
    for ((sl, sc, el, ec), start, end) in find_ident_occurrence_bytes(&doc.text, &word)
        .into_iter()
        .take(MAX_OCCURRENCE_RESULTS)
    {
        let kind = if is_write_occurrence(&doc.text, start, end) {
            3i64 // Write
        } else {
            2i64 // Read
        };
        out.push(Json::obj([
            ("range", lsp_range_json(sl, sc, el, ec)),
            ("kind", Json::Number(kind)),
        ]));
    }
    Json::Array(out)
}

/// Renders LSP `FoldingRange[]` for multi-line comment blocks and brace regions.
pub fn folding_ranges_json(doc: &DocumentState) -> Json {
    let mut ranges: Vec<(u32, u32, &'static str)> = Vec::new();

    // Contiguous comment blocks.
    let mut comment_start: Option<u32> = None;
    let mut comment_end: u32 = 0;
    for (idx, line) in doc.text.lines().enumerate() {
        let line_no = u32::try_from(idx).unwrap_or(u32::MAX);
        if line.trim_start().starts_with("//") {
            if comment_start.is_none() {
                comment_start = Some(line_no);
            }
            comment_end = line_no;
        } else if let Some(start) = comment_start.take()
            && comment_end > start
        {
            ranges.push((start, comment_end, "comment"));
        }
    }
    if let Some(start) = comment_start
        && comment_end > start
    {
        ranges.push((start, comment_end, "comment"));
    }

    // Multi-line brace regions, skipping comments and string literals.
    let bytes = doc.text.as_bytes();
    let mut stack: Vec<u32> = Vec::new();
    let mut i = 0usize;
    let mut line = 0u32;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    if bytes[i + 1] == b'\n' {
                        line = line.saturating_add(1);
                    }
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\n' {
                    line = line.saturating_add(1);
                }
                let done = bytes[i] == b'"';
                i += 1;
                if done {
                    break;
                }
            }
            continue;
        }
        if b == b'\n' {
            line = line.saturating_add(1);
        } else if b == b'{' {
            stack.push(line);
        } else if b == b'}'
            && let Some(start_line) = stack.pop()
            && line > start_line
        {
            ranges.push((start_line, line, "region"));
        }
        i += 1;
    }

    ranges.sort_unstable();
    ranges.dedup();
    Json::Array(
        ranges
            .into_iter()
            .map(|(sl, el, kind)| {
                Json::obj([
                    ("startLine", Json::Number(i64::from(sl))),
                    ("endLine", Json::Number(i64::from(el))),
                    ("kind", Json::s(kind)),
                ])
            })
            .collect(),
    )
}

/// Validates and returns `{ range, placeholder }` for `textDocument/prepareRename`.
pub fn prepare_rename_json(doc: &DocumentState, line0: usize, col0: usize) -> Json {
    let Some((word, sc, ec)) = word_span_at_position(&doc.text, line0, col0) else {
        return Json::Null;
    };
    if !is_valid_rename_ident(&word) {
        return Json::Null;
    }
    let Ok(line_u32) = u32::try_from(line0) else {
        return Json::Null;
    };
    Json::obj([
        ("range", lsp_range_json(line_u32, sc, line_u32, ec)),
        ("placeholder", Json::s(word)),
    ])
}

/// Builds a multi-file LSP `WorkspaceEdit` renaming the symbol at `(line0, col0)` to `new_name`.
pub fn rename_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
    new_name: &str,
) -> Result<Json, String> {
    rename_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            depot_dir: None,
        },
        line0,
        col0,
        new_name,
    )
}

/// Builds a multi-file LSP `WorkspaceEdit`, refusing to mutate immutable offline depot files.
pub fn rename_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
    new_name: &str,
) -> Result<Json, String> {
    if !is_valid_rename_ident(new_name) {
        return Err(format!("invalid Shulni identifier: {new_name}"));
    }
    let Some(word) = word_at_position(&doc.text, line0, col0) else {
        return Err("symbol at cursor cannot be renamed".to_owned());
    };
    if !is_valid_rename_ident(&word) {
        return Err("symbol at cursor cannot be renamed".to_owned());
    }
    if let Some(depot) = scope.depot_dir
        && let Some((decl_path, _, _)) = find_decl_in_scope(doc, &word, scope)
        && workspace::is_path_inside_dir(&decl_path, depot)
    {
        return Err("cannot rename symbol defined in immutable offline depot".to_owned());
    }
    let sources = workspace::collect_workspace_sources_with_depot(Some(doc), scope);
    let mut changes: BTreeMap<String, Json> = BTreeMap::new();
    let mut edit_count = 0usize;
    for (path, text) in &sources {
        if let Some(depot) = scope.depot_dir
            && workspace::is_path_inside_dir(path, depot)
        {
            continue;
        }
        let occurrences = find_ident_occurrences(text, &word);
        edit_count = edit_count.saturating_add(occurrences.len());
        if edit_count > MAX_OCCURRENCE_RESULTS {
            return Err(format!(
                "symbol has more than {MAX_OCCURRENCE_RESULTS} occurrences; rename refused"
            ));
        }
        let edits: Vec<Json> = occurrences
            .into_iter()
            .map(|(sl, sc, el, ec)| {
                Json::obj([
                    ("range", lsp_range_json(sl, sc, el, ec)),
                    ("newText", Json::s(new_name)),
                ])
            })
            .collect();
        if !edits.is_empty() {
            changes.insert(workspace::path_to_file_uri(path), Json::Array(edits));
        }
    }
    Ok(Json::obj([("changes", Json::Object(changes))]))
}
