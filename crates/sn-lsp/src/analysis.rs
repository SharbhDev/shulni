//! Per-document `srx-sn` analysis backing LSP diagnostics, hover, symbols,
//! definitions, formatting, completion, and `fix-plan` code actions.

use crate::doc_text::line_col_to_byte_offset;
pub use crate::doc_text::{
    MAX_CODE_ACTION_KINDS, MAX_SELECTION_RANGE_POSITIONS, SEMANTIC_TOKEN_MODIFIERS,
    SEMANTIC_TOKEN_TYPES, apply_text_change, document_end_position, uri_to_path,
};
use crate::guide_local as guide;
use crate::json::Json;
use crate::manifest_local;
use crate::profile::LspProfile;
use crate::scrub;
use crate::sha256;
use crate::text_pos::{ColumnCursor, LineIndex, PositionEncoding, TextSpan};
use crate::workspace::{self, WorkspaceScope};
use srx_sn::frontend::{self, Diagnostic, Effect, FixKind, Module, Span, Ty};
use srx_sn::inspect::{self, RepairItem};
use srx_sn::ir::{ModuleIr, TargetProfile};
use srx_sn::pkg;
use srx_sn::{CompileConfig, check_source_with_config};

impl From<Span> for TextSpan {
    fn from(s: Span) -> Self {
        Self {
            line: s.line,
            col: s.col,
            end_line: s.end_line,
            start_byte: s.start_byte,
            end_byte: s.end_byte,
        }
    }
}

impl From<TargetProfile> for LspProfile {
    fn from(p: TargetProfile) -> Self {
        match p {
            TargetProfile::HostOsSlab => Self::HostOsSlab,
            TargetProfile::McuStaticVault => Self::McuStaticVault,
        }
    }
}

const fn to_srx_profile(p: LspProfile) -> TargetProfile {
    match p {
        LspProfile::HostOsSlab => TargetProfile::HostOsSlab,
        LspProfile::McuStaticVault => TargetProfile::McuStaticVault,
    }
}
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_ANALYSIS_FILE_BYTES: usize = 8 * 1024 * 1024;

fn read_regular_text_capped(path: &Path, max_bytes: usize) -> Option<String> {
    manifest_local::check_safe_ancestors_nofollow(path).ok()?;
    let pre = fs::symlink_metadata(path).ok()?;
    if crate::is_symlink_or_reparse(&pre)
        || !pre.file_type().is_file()
        || pre.len() > max_bytes as u64
    {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path).ok()?;
    let post = file.metadata().ok()?;
    if crate::is_symlink_or_reparse(&post)
        || !post.file_type().is_file()
        || post.len() > max_bytes as u64
    {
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
    pub content_hash: String,
    pub ast: Option<Module>,
    pub ir: Option<ModuleIr>,
    pub diagnostics: Vec<Diagnostic>,
    pub repair_items: Vec<RepairItem>,
    /// Unit of every LSP `character` that this document sends and receives.
    pub position_encoding: PositionEncoding,
}

/// Parses and validates `text` using `srx-sn` under `profile`.
///
/// When `text` belongs to a `sn.toml` package, analysis runs through
/// `srx_sn::pkg::check_package_with_overlays` so multi-file dependencies resolve with
/// zero false single-file unresolved-import errors.
pub fn analyze_document(
    uri: &str,
    version: i64,
    text: String,
    profile: impl Into<LspProfile>,
) -> DocumentState {
    analyze_document_with_depot(uri, version, text, profile, None)
}

/// Parses and validates `text` using `srx-sn` under `profile` and optional air-gapped `depot_dir`.
pub fn analyze_document_with_depot(
    uri: &str,
    version: i64,
    text: String,
    profile: impl Into<LspProfile>,
    depot_dir: Option<&Path>,
) -> DocumentState {
    analyze_document_with_overlays(uri, version, text, profile, depot_dir, &BTreeMap::new())
}

/// Parses and validates `text` using `srx-sn` with in-memory package source overlays.
pub fn analyze_document_with_overlays(
    uri: &str,
    version: i64,
    text: String,
    profile: impl Into<LspProfile>,
    depot_dir: Option<&Path>,
    open_overlays: &BTreeMap<PathBuf, String>,
) -> DocumentState {
    let path = uri_to_path(uri);
    let doc_path = Path::new(&path);
    let norm_doc = workspace::normalize_path(doc_path);
    let content_hash = sha256::sha256_hex(text.as_bytes());
    let config = CompileConfig {
        target_profile: to_srx_profile(profile.into()),
        depot_dir: depot_dir.map(Path::to_path_buf),
        ..CompileConfig::default()
    };
    let ast = frontend::parse_module(&path, &text).ok();
    let has_uses = ast.as_ref().is_some_and(|m| !m.uses.is_empty());
    let candidate_manifest = workspace::find_package_manifest(doc_path);
    let use_pkg = candidate_manifest.as_ref().is_some_and(|manifest| {
        has_uses
            || workspace::collect_package_files_with_depot(manifest, depot_dir)
                .iter()
                .any(|p| workspace::normalize_path(p) == norm_doc)
    });
    let pkg_manifest = if use_pkg { candidate_manifest } else { None };

    let (ir, diagnostics) = if let Some(manifest) = pkg_manifest {
        let mut overlays = open_overlays.clone();
        overlays.insert(norm_doc.clone(), text.clone());
        match pkg::check_package_with_overlays(&manifest, &config, &overlays) {
            Ok((loaded, module_ir)) => {
                let in_loaded = loaded
                    .modules
                    .iter()
                    .any(|m| workspace::normalize_path(&m.file_path) == norm_doc);
                if in_loaded {
                    (Some(module_ir), Vec::new())
                } else {
                    match check_source_with_config(&path, &text, &config) {
                        Ok(single_ir) => (Some(single_ir), Vec::new()),
                        Err(errs) => (None, errs),
                    }
                }
            }
            Err(errs) => {
                let merged_file_name = read_regular_text_capped(&manifest, MAX_ANALYSIS_FILE_BYTES)
                    .and_then(|raw| manifest_local::parse_manifest(&raw).ok())
                    .map(|m| format!("{}.sn", m.name));
                let doc_name = doc_path.file_name().and_then(|n| n.to_str());
                let filtered: Vec<Diagnostic> = errs
                    .into_iter()
                    .filter(|d| {
                        if d.code.starts_with("DEPOT_") {
                            return true;
                        }
                        if merged_file_name.as_deref() == Some(d.file.as_str()) {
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
        content_hash,
        ast,
        ir,
        diagnostics,
        repair_items,
        position_encoding: PositionEncoding::default(),
    }
}

/// Converts a 1-based `srx-sn` [`Span`] into a 0-based LSP range `(start_line, start_col, end_line, end_col)`.
///
/// Columns are in `encoding` units. This builds a [`LineIndex`] for one span. Build one
/// index and call [`LineIndex::range`] to convert many spans of the same text.
pub fn span_to_lsp_range(
    text: &str,
    span: Span,
    encoding: PositionEncoding,
) -> (u32, u32, u32, u32) {
    LineIndex::new(text, encoding).range(span)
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

/// Extracts the identifier word (`[A-Za-z0-9_]+`) covering `(line0, col0)`.
///
/// `col0` is in `encoding` units.
pub fn word_at_position(
    text: &str,
    line0: usize,
    col0: usize,
    encoding: PositionEncoding,
) -> Option<String> {
    word_span_at_position(text, line0, col0, encoding).map(|(word, _, _)| word)
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_invisible_or_control(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

fn is_safe_resolve_str(s: &str, max_bytes: usize) -> bool {
    !s.is_empty() && s.len() <= max_bytes && !s.chars().any(is_invisible_or_control)
}

fn path_has_pkg_component(path: &Path, pkg: &str) -> bool {
    use std::path::Component;

    if pkg.is_empty() || !pkg.chars().all(is_ident_char) {
        return false;
    }
    let hyphen = pkg.replace('_', "-");
    let under = pkg.replace('-', "_");
    let Some(parent) = path.parent() else {
        return false;
    };
    parent.components().any(|comp| {
        let Component::Normal(seg) = comp else {
            return false;
        };
        let Some(name) = seg.to_str() else {
            return false;
        };
        name == hyphen
            || name == under
            || name
                .strip_prefix(&hyphen)
                .is_some_and(|rest| rest.starts_with('-') || rest.starts_with('@'))
            || name.strip_prefix(&under).is_some_and(|rest| {
                rest.starts_with('_') || rest.starts_with('-') || rest.starts_with('@')
            })
    })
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
    let index = LineIndex::new(&doc.text, doc.position_encoding);
    let mut items: Vec<Json> = doc
        .diagnostics
        .iter()
        .take(MAX_PUBLISHED_DIAGNOSTICS)
        .map(|d| {
            let (sl, sc, el, ec) = index.range(d.span);
            let scrubbed_msg = scrub::scrub_secret_text(&d.message);
            let mut full_msg = scrubbed_msg;
            if !d.delta.is_empty() {
                let _ = write!(full_msg, " ({})", scrub::scrub_secret_text(&d.delta));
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
    let index = LineIndex::new(&doc.text, doc.position_encoding);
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    let Some(md) = build_hover_markdown(doc, &word) else {
        return Json::Null;
    };
    let scrubbed = scrub::scrub_secret_text(&md);
    Json::obj([(
        "contents",
        Json::obj([("kind", Json::s("markdown")), ("value", Json::s(scrubbed))]),
    )])
}

fn build_hover_markdown(doc: &DocumentState, word: &str) -> Option<String> {
    if let Some(ast) = &doc.ast
        && let Some(md) = build_ast_symbol_markdown(ast, doc.ir.as_ref(), word)
    {
        return Some(md);
    }
    build_builtin_hover_markdown(word)
}

fn build_ast_symbol_markdown(
    ast: &Module,
    ir: Option<&srx_sn::ir::ModuleIr>,
    word: &str,
) -> Option<String> {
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
        if let Some(fi) = ir.and_then(|m| m.functions.iter().find(|fi| fi.name == f.name)) {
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
    if let Some(m) = ast
        .impls
        .iter()
        .flat_map(|im| im.methods.iter())
        .find(|m| m.name == word)
    {
        let vis = if m.is_pub { "pub " } else { "" };
        let params: Vec<String> = m
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, format_ty(&p.ty)))
            .collect();
        let eff = m.effects.as_deref().map(format_effects).unwrap_or_default();
        let attr_names = m.attrs.canonical_names();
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
        return Some(format!(
            "```shulni\n{attr_prefix}{vis}fn {}({}) -> {} {eff}\n```",
            m.name,
            params.join(", "),
            format_ty(&m.ret_ty)
        ));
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
        if let Some(si) = ir.and_then(|m| m.structs.iter().find(|si| si.name == s.name)) {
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
    None
}

fn build_builtin_hover_markdown(word: &str) -> Option<String> {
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
        "index" => Some("`Handle<T>::index(&self) -> U32`: extracts the packed slot index.".to_owned()),
        "generation" => {
            Some("`Handle<T>::generation(&self) -> U32`: extracts the ABA generation tag.".to_owned())
        }
        "is_valid" => {
            Some("`Handle<T>::is_valid(&self) -> Bool`: checks whether the handle generation is non-zero.".to_owned())
        }
        "new" => Some(
            "`Handle::new(index: U32, generation: U32) -> Handle<T>`: packs an ABA-safe handle."
                .to_owned(),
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    let Some(ast) = &doc.ast else {
        return Json::Null;
    };

    if let Some(span) = find_local_decl_span(ast, &word) {
        let (sl, sc, el, ec) = span_to_lsp_range(&doc.text, span, doc.position_encoding);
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
                    let (sl, sc, el, ec) =
                        span_to_lsp_range(&sibling_src, span, doc.position_encoding);
                    let target_uri = crate::workspace::path_to_file_uri(&mod_file);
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
    let (end_line, end_char) = document_end_position(&doc.text, doc.position_encoding);
    Json::Array(vec![Json::obj([
        ("range", lsp_range_json(0, 0, end_line, end_char)),
        ("newText", Json::s(formatted)),
    ])])
}

/// Maximum brace indentation depth emitted by `textDocument/onTypeFormatting`.
pub const MAX_ON_TYPE_INDENT_LEVEL: usize = 64;

fn code_action_kind_allowed(only: &[&str], kind: &str) -> bool {
    if only.is_empty() {
        return true;
    }
    only.iter().any(|&k| {
        k == kind
            || (kind.len() > k.len() && kind.starts_with(k) && kind.as_bytes()[k.len()] == b'.')
    })
}

/// Builds a `TextEdit` that canonically sorts and deduplicates the contiguous `use` block.
///
/// Returns `None` when the module has no `use` statements, is already canonical, or has
/// comments/other lines interleaved inside the `use` block.
pub fn organize_imports_edit_json(doc: &DocumentState) -> Option<Json> {
    let ast = doc.ast.as_ref()?;
    if ast.uses.is_empty() {
        return None;
    }
    let lines: Vec<&str> = doc
        .text
        .split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    let min_line0 = ast
        .uses
        .iter()
        .map(|u| u.span.line.saturating_sub(1))
        .min()?;
    let max_line0 = ast
        .uses
        .iter()
        .map(|u| u.span.end_line.max(u.span.line).saturating_sub(1))
        .max()?;
    if max_line0 >= lines.len() {
        return None;
    }
    let mut non_empty_lines = 0usize;
    for &line in &lines[min_line0..=max_line0] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty_lines += 1;
        if (!trimmed.starts_with("use ") && !trimmed.starts_with("pub use "))
            || trimmed.contains("//")
            || trimmed.contains("/*")
            || trimmed.contains("*/")
        {
            return None;
        }
        if let Some((_, trailing)) = trimmed.split_once(';')
            && !trailing.trim().is_empty()
        {
            return None;
        }
    }
    if non_empty_lines < ast.uses.len() {
        return None;
    }
    let mut uses = ast.uses.clone();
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
        return None;
    }
    let start_line = u32::try_from(min_line0).unwrap_or(u32::MAX);
    let end_line = u32::try_from(max_line0).unwrap_or(u32::MAX);
    let end_col = u32::try_from(doc.position_encoding.units(lines[max_line0])).unwrap_or(u32::MAX);
    Some(Json::obj([
        ("range", lsp_range_json(start_line, 0, end_line, end_col)),
        ("newText", Json::s(canonical)),
    ]))
}

/// Returns LSP `TextEdit[]` for `textDocument/willSaveWaitUntil`, organizing clean contiguous imports losslessly.
pub fn will_save_wait_until_json(doc: &DocumentState) -> Json {
    match organize_imports_edit_json(doc) {
        Some(edit) => Json::Array(vec![edit]),
        None => Json::Array(Vec::new()),
    }
}

/// Renders LSP `CodeAction[]` derived from `srx-sn` `fix-plan` repair items and `source.organizeImports`.
pub fn code_actions_json(doc: &DocumentState, req_start_line: u32, req_end_line: u32) -> Json {
    code_actions_with_only_json(doc, req_start_line, req_end_line, &[])
}

/// Renders LSP `CodeAction[]` filtered by `only` hierarchical kind prefixes (`quickfix`, `source.organizeImports`).
pub fn code_actions_with_only_json(
    doc: &DocumentState,
    req_start_line: u32,
    req_end_line: u32,
    only: &[&str],
) -> Json {
    let mut actions = Vec::new();
    if code_action_kind_allowed(only, "quickfix") {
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
            let scrubbed_action = scrub::scrub_secret_text(&item.action);
            let scrubbed_msg = scrub::scrub_secret_text(&item.message);
            let title = format!("[{}] {} ({})", item.code, scrubbed_action, kind_label);
            let mut entries = vec![
                ("title", Json::s(title)),
                ("kind", Json::s("quickfix")),
                ("isPreferred", Json::Bool(item.fix_kind.auto_fixable())),
                (
                    "data",
                    Json::obj([
                        ("uri", Json::s(doc.uri.clone())),
                        ("line", Json::Number(i64::from(item_line))),
                        ("fixKind", Json::s(kind_label)),
                        ("autoFixable", Json::Bool(item.fix_kind.auto_fixable())),
                        (
                            "requiresHumanApproval",
                            Json::Bool(item.fix_kind.requires_human_approval()),
                        ),
                        ("code", Json::s(scrub::scrub_secret_text(&item.code))),
                        ("handle", Json::s(scrub::scrub_secret_text(&item.handle))),
                    ]),
                ),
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
                        ("message", Json::s(scrubbed_msg)),
                    ])]),
                ),
            ];
            if let Some(edit) = build_fix_workspace_edit(doc, item, item_line as usize) {
                entries.push(("edit", edit));
            }
            actions.push(Json::obj(entries));
        }
    }
    if code_action_kind_allowed(only, "source.organizeImports")
        && let Some(text_edit) = organize_imports_edit_json(doc)
    {
        let mut changes = std::collections::BTreeMap::new();
        changes.insert(doc.uri.clone(), Json::Array(vec![text_edit]));
        actions.push(Json::obj([
            ("title", Json::s("Organize imports")),
            ("kind", Json::s("source.organizeImports")),
            ("isPreferred", Json::Bool(true)),
            (
                "data",
                Json::obj([
                    ("uri", Json::s(doc.uri.clone())),
                    ("kind", Json::s("source.organizeImports")),
                ]),
            ),
            ("edit", Json::obj([("changes", Json::Object(changes))])),
        ]));
    }
    Json::Array(actions)
}

/// Recomputes workspace edit details for an LSP `codeAction/resolve` request.
pub fn resolve_code_action_in_scope_json(action: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = action.clone() else {
        return action.clone();
    };
    let Some(uri) = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty() && s.len() <= MAX_RESOLVE_URI_BYTES)
        .map(str::to_owned)
    else {
        return Json::Object(map);
    };
    let Some(doc) = scope.open_docs.get(&uri) else {
        return Json::Object(map);
    };
    let is_organize = map.get("kind").and_then(Json::as_str) == Some("source.organizeImports")
        || map
            .get("data")
            .and_then(|d| d.get("kind"))
            .and_then(Json::as_str)
            == Some("source.organizeImports");
    if is_organize {
        if let Some(text_edit) = organize_imports_edit_json(doc) {
            let mut changes = BTreeMap::new();
            changes.insert(uri, Json::Array(vec![text_edit]));
            map.insert(
                "edit".to_owned(),
                Json::obj([("changes", Json::Object(changes))]),
            );
        }
        return Json::Object(map);
    }
    let Some(code) = map
        .get("data")
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty() && s.len() <= MAX_RESOLVE_IDENTIFIER_BYTES)
        .map(str::to_owned)
    else {
        return Json::Object(map);
    };
    let handle = map
        .get("data")
        .and_then(|d| d.get("handle"))
        .and_then(Json::as_str)
        .filter(|s| s.len() <= MAX_RESOLVE_IDENTIFIER_BYTES)
        .map(str::to_owned);
    let line = map
        .get("data")
        .and_then(|d| d.get("line"))
        .and_then(Json::as_i64);
    let matched = doc
        .repair_items
        .iter()
        .find(|item| {
            item.code == code
                && handle.as_deref().is_none_or(|h| item.handle == h)
                && line.is_none_or(|l| i64::try_from(item.line.saturating_sub(1)).ok() == Some(l))
        })
        .or_else(|| {
            doc.repair_items.iter().find(|item| {
                item.code == code && handle.as_deref().is_none_or(|h| item.handle == h)
            })
        })
        .or_else(|| doc.repair_items.iter().find(|item| item.code == code));
    if let Some(item) = matched
        && let Some(edit) = build_fix_workspace_edit(doc, item, item.line.saturating_sub(1))
    {
        map.insert("edit".to_owned(), edit);
    }
    Json::Object(map)
}

/// Renders LSP `TextEdit[]` for `textDocument/onTypeFormatting` on `}` and `\n`.
pub fn on_type_formatting_json(doc: &DocumentState, line0: usize, _col0: usize, ch: &str) -> Json {
    match ch {
        "}" => {
            if doc.ast.is_some() && doc.diagnostics.is_empty() {
                formatting_json(doc)
            } else {
                Json::Array(Vec::new())
            }
        }
        "\n" => {
            let lines: Vec<&str> = doc
                .text
                .split('\n')
                .map(|l| l.trim_end_matches('\r'))
                .collect();
            let Some(&cur_line) = lines.get(line0) else {
                return Json::Array(Vec::new());
            };
            let mut depth = 0usize;
            let mut in_block_comment = false;
            for &line in &lines[..line0] {
                let bytes = line.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if in_block_comment {
                        if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                            in_block_comment = false;
                            i += 2;
                        } else {
                            i += 1;
                        }
                        continue;
                    }
                    let b = bytes[i];
                    if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                        break;
                    }
                    if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                        in_block_comment = true;
                        i += 2;
                        continue;
                    }
                    if b == b'"' || b == b'\'' {
                        let quote = b;
                        i += 1;
                        while i < bytes.len() {
                            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                                i += 2;
                                continue;
                            }
                            let done = bytes[i] == quote;
                            i += 1;
                            if done {
                                break;
                            }
                        }
                        continue;
                    }
                    if b == b'{' {
                        depth = depth.saturating_add(1).min(MAX_ON_TYPE_INDENT_LEVEL);
                    } else if b == b'}' {
                        depth = depth.saturating_sub(1);
                    }
                    i += 1;
                }
            }
            if !in_block_comment && cur_line.trim_start().starts_with('}') {
                depth = depth.saturating_sub(1);
            }
            let desired = "    ".repeat(depth);
            let ws_bytes = cur_line.len() - cur_line.trim_start_matches([' ', '\t']).len();
            if cur_line[..ws_bytes] == desired {
                return Json::Array(Vec::new());
            }
            let ws_col = u32::try_from(doc.position_encoding.units(&cur_line[..ws_bytes]))
                .unwrap_or(u32::MAX);
            let line_u32 = u32::try_from(line0).unwrap_or(u32::MAX);
            Json::Array(vec![Json::obj([
                ("range", lsp_range_json(line_u32, 0, line_u32, ws_col)),
                ("newText", Json::s(desired)),
            ])])
        }
        _ => Json::Array(Vec::new()),
    }
}

fn build_fix_workspace_edit(
    doc: &DocumentState,
    item: &RepairItem,
    item_line: usize,
) -> Option<Json> {
    let text_edit = match item.fix_kind {
        FixKind::Mechanical if item.code == "FMT_DRIFT" => {
            if let Some(ast) = &doc.ast {
                let formatted = frontend::format_module(ast);
                let (end_line, end_char) = document_end_position(&doc.text, doc.position_encoding);
                Json::obj([
                    ("range", lsp_range_json(0, 0, end_line, end_char)),
                    ("newText", Json::s(formatted)),
                ])
            } else {
                build_comment_scaffold_edit(doc, item, item_line, "mechanical")
            }
        }
        FixKind::Mechanical if item.code == "SN_IR_01" => {
            if let Some((il, ic)) =
                missing_effect_insert_pos(&doc.text, item_line, doc.position_encoding)
            {
                Json::obj([
                    ("range", lsp_range_json(il, ic, il, ic)),
                    ("newText", Json::s(" ! {}")),
                ])
            } else {
                build_comment_scaffold_edit(doc, item, item_line, "mechanical")
            }
        }
        FixKind::Mechanical => build_comment_scaffold_edit(doc, item, item_line, "mechanical"),
        FixKind::SignatureWidening => {
            build_comment_scaffold_edit(doc, item, item_line, "signature-widening")
        }
        FixKind::CapabilityChange => {
            build_comment_scaffold_edit(doc, item, item_line, "capability-change")
        }
        FixKind::SplitRequired => {
            build_comment_scaffold_edit(doc, item, item_line, "split-required")
        }
        FixKind::PqcUnsafe => build_comment_scaffold_edit(doc, item, item_line, "pqc-unsafe"),
        FixKind::ContractChange => {
            build_comment_scaffold_edit(doc, item, item_line, "contract-change")
        }
        FixKind::StaleHandle => build_comment_scaffold_edit(doc, item, item_line, "stale-handle"),
    };
    let mut changes_map = std::collections::BTreeMap::new();
    changes_map.insert(doc.uri.clone(), Json::Array(vec![text_edit]));
    Some(Json::obj([("changes", Json::Object(changes_map))]))
}

fn build_comment_scaffold_edit(
    doc: &DocumentState,
    item: &RepairItem,
    item_line: usize,
    kind_label: &str,
) -> Json {
    let line_count = doc.text.lines().count();
    let target_line = if line_count == 0 {
        0
    } else {
        item_line.min(line_count.saturating_sub(1))
    };
    let indent: String = doc
        .text
        .lines()
        .nth(target_line)
        .map(|l| {
            l.chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect::<String>()
        })
        .unwrap_or_default();
    let code = scrub::scrub_secret_text(&item.code);
    let action = scrub::scrub_secret_text(&item.action);
    let fn_or_handle = if item.fn_name.is_empty() {
        scrub::scrub_secret_text(&item.handle)
    } else {
        scrub::scrub_secret_text(&item.fn_name)
    };
    let handle = scrub::scrub_secret_text(&item.handle);
    let comment = match item.fix_kind {
        FixKind::Mechanical => format!("{indent}// srx-sn({kind_label}, {code}): {action}\n"),
        FixKind::SignatureWidening => format!(
            "{indent}// srx-sn({kind_label}, human-review, {code}): review widened signature for {fn_or_handle}\n"
        ),
        FixKind::CapabilityChange => format!(
            "{indent}// srx-sn({kind_label}, human-review, {code}): review required capability/effect grant\n"
        ),
        FixKind::SplitRequired => format!(
            "{indent}// srx-sn({kind_label}, human-review, {code}): split edit batch before applying\n"
        ),
        FixKind::PqcUnsafe => format!(
            "{indent}// srx-sn({kind_label}, fail-closed, {code}): replace with approved PQC or stack-scoped Secret<T> primitive\n"
        ),
        FixKind::ContractChange => format!(
            "{indent}// srx-sn({kind_label}, human-review, {code}): verify requires/ensures contract invariant\n"
        ),
        FixKind::StaleHandle => format!(
            "{indent}// srx-sn({kind_label}, {code}): refresh CAS handle {handle} before re-applying\n"
        ),
    };
    let line_u32 = u32::try_from(target_line).unwrap_or(0);
    Json::obj([
        ("range", lsp_range_json(line_u32, 0, line_u32, 0)),
        ("newText", Json::s(comment)),
    ])
}

fn missing_effect_insert_pos(
    text: &str,
    line0: usize,
    encoding: PositionEncoding,
) -> Option<(u32, u32)> {
    let line = text.lines().nth(line0)?;
    let brace_col = line.find('{')?;
    let trimmed_before = line.get(..brace_col)?.trim_end();
    if trimmed_before.contains('!') {
        return None;
    }
    let col = encoding.units(trimmed_before);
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

/// Maximum completion items returned by context-aware `textDocument/completion`.
pub const MAX_COMPLETION_ITEMS: usize = 512;

fn parse_ast_or_recover_line(doc: &DocumentState, line0: usize) -> Option<Module> {
    if let Some(ast) = &doc.ast {
        return Some(ast.clone());
    }
    if doc.text.len() > MAX_ANALYSIS_FILE_BYTES {
        return None;
    }
    let lines: Vec<&str> = doc.text.lines().collect();
    if line0 >= lines.len() {
        return None;
    }
    for replacement in ["", "0"] {
        let mut candidate = String::with_capacity(doc.text.len().saturating_add(1));
        for (idx, line) in lines.iter().enumerate() {
            if idx == line0 {
                candidate.push_str(replacement);
            } else {
                candidate.push_str(line);
            }
            candidate.push('\n');
        }
        if let Ok(ast) = frontend::parse_module(&doc.path, &candidate) {
            return Some(ast);
        }
    }
    None
}

fn is_handle_ty(ty: &Ty) -> bool {
    match ty {
        Ty::Ref { inner, .. } => is_handle_ty(inner),
        Ty::Generic(name, _) | Ty::Named(name) => name.rsplit("::").next() == Some("Handle"),
        Ty::Array(_, _) | Ty::ArrayParam(_, _) | Ty::ConstInt(_) => false,
    }
}

fn collect_local_handles_stmts(stmts: &[frontend::Stmt], out: &mut BTreeSet<String>, depth: usize) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    for stmt in stmts {
        match stmt {
            frontend::Stmt::Let { name, ty, .. } => {
                if ty.as_ref().is_some_and(is_handle_ty) {
                    out.insert(name.clone());
                }
            }
            frontend::Stmt::While { body, .. } | frontend::Stmt::ForRange { body, .. } => {
                collect_local_handles_stmts(body, out, depth + 1);
            }
            frontend::Stmt::Expr(expr) => match expr {
                frontend::Expr::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    collect_local_handles_stmts(then_body, out, depth + 1);
                    collect_local_handles_stmts(else_body, out, depth + 1);
                }
                frontend::Expr::Loop { body, .. } => {
                    collect_local_handles_stmts(body, out, depth + 1);
                }
                _ => {}
            },
            frontend::Stmt::Assign { .. }
            | frontend::Stmt::IndexAssign { .. }
            | frontend::Stmt::Return { .. }
            | frontend::Stmt::Break(_)
            | frontend::Stmt::Continue(_) => {}
        }
    }
}

fn collect_local_handle_names(enclosing_fn: &frontend::FnDecl) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for p in &enclosing_fn.params {
        if is_handle_ty(&p.ty) {
            out.insert(p.name.clone());
        }
    }
    collect_local_handles_stmts(&enclosing_fn.body, &mut out, 0);
    out
}

fn matches_prefix(candidate: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    if candidate.len() < prefix.len() || !candidate.is_char_boundary(prefix.len()) {
        return false;
    }
    candidate[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Maximum label byte length accepted by `completionItem/resolve`.
pub const MAX_COMPLETION_RESOLVE_LABEL_BYTES: usize = 256;

/// Resolves Markdown documentation for a completion item using open docs, builtins, and workspace modules.
pub fn resolve_completion_item_in_scope_json(item: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = item.clone() else {
        return item.clone();
    };
    let Some(label) = map
        .get("label")
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_COMPLETION_RESOLVE_LABEL_BYTES))
        .map(str::to_owned)
    else {
        return Json::Object(map);
    };
    let bare = label.strip_prefix('@').unwrap_or(label.as_str());
    let origin_uri = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_URI_BYTES));

    let mut md: Option<String> = None;
    if let Some(uri) = origin_uri
        && let Some(doc) = scope.open_docs.get(uri)
    {
        md = build_hover_markdown(doc, &label).or_else(|| build_hover_markdown(doc, bare));
    }
    if md.is_none() {
        md = build_builtin_hover_markdown(bare);
    }
    if md.is_none() {
        for doc in scope.open_docs.values() {
            if let Some(found) = build_hover_markdown(doc, &label) {
                md = Some(found);
                break;
            }
        }
    }
    if md.is_none() {
        let ws = build_safe_workspace_map(None, scope);
        for (_, _, m_ast) in parse_workspace_modules(&ws) {
            if let Some(found) = build_ast_symbol_markdown(&m_ast, None, &label) {
                md = Some(found);
                break;
            }
        }
    }
    if let Some(text) = md {
        let scrubbed = scrub::scrub_secret_text(&text);
        map.insert(
            "documentation".to_owned(),
            Json::obj([("kind", Json::s("markdown")), ("value", Json::s(scrubbed))]),
        );
    }
    Json::Object(map)
}

fn push_completion(
    items: &mut Vec<Json>,
    seen: &mut BTreeSet<String>,
    label: String,
    kind: i64,
    detail: impl Into<String>,
) {
    if items.len() >= MAX_COMPLETION_ITEMS {
        return;
    }
    if seen.insert(label.clone()) {
        items.push(Json::obj([
            ("label", Json::s(label)),
            ("kind", Json::Number(kind)),
            ("detail", Json::s(detail.into())),
        ]));
    }
}

fn extract_ident_before(s: &str) -> Option<&str> {
    let trimmed = s.trim_end();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0 && is_ident_char(char::from(bytes[start - 1])) {
        start -= 1;
    }
    if start == bytes.len() {
        return None;
    }
    trimmed.get(start..)
}

fn push_pub_module_completions(
    ast: &Module,
    prefix: &str,
    items: &mut Vec<Json>,
    seen: &mut BTreeSet<String>,
) {
    for f in &ast.functions {
        if f.is_pub && matches_prefix(&f.name, prefix) {
            push_completion(items, seen, f.name.clone(), 3, fn_detail(f));
        }
    }
    for e in &ast.externs {
        if matches_prefix(&e.name, prefix) {
            push_completion(items, seen, e.name.clone(), 3, "extern fn");
        }
    }
    for s in &ast.structs {
        if s.is_pub && matches_prefix(&s.name, prefix) {
            push_completion(items, seen, s.name.clone(), 22, "struct");
        }
    }
    for en in &ast.enums {
        if en.is_pub && matches_prefix(&en.name, prefix) {
            push_completion(items, seen, en.name.clone(), 13, "enum");
        }
    }
    for iface in &ast.interfaces {
        if iface.is_pub && matches_prefix(&iface.name, prefix) {
            push_completion(items, seen, iface.name.clone(), 8, "interface");
        }
    }
    for c in &ast.consts {
        if c.is_pub && matches_prefix(&c.name, prefix) {
            push_completion(items, seen, c.name.clone(), 21, c.ty.to_string());
        }
    }
}

/// Renders context-aware LSP `CompletionItem[]` at `(line0, col0)` across `scope`.
///
/// Handles effect rows (`! {`), attributes (`@`), `::` paths (enums, `Handle::new`, modules),
/// `.` member access (struct fields, `impl` methods, `Handle` methods), and general locals/items.
/// Strictly excludes every keyword in `guide::FORBIDDEN_KEYWORDS`.
pub fn completion_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(line) = doc.text.lines().nth(line0) else {
        return completion_json(doc);
    };
    let cursor_byte = doc.position_encoding.byte_offset(line, col0);
    let Some(before) = line.get(..cursor_byte) else {
        return completion_json(doc);
    };
    let bytes = before.as_bytes();
    let mut ident_start = bytes.len();
    while ident_start > 0 && is_ident_char(char::from(bytes[ident_start - 1])) {
        ident_start -= 1;
    }
    let prefix = before.get(ident_start..).unwrap_or("");
    let raw_head = before.get(..ident_start).unwrap_or("");
    let head = raw_head.trim_end();

    let mut seen = BTreeSet::new();
    let mut items = Vec::new();

    // Context A: Effect row (`! { ...`).
    if let Some(brace_idx) = before.rfind('{')
        && !before[brace_idx + 1..].contains('}')
        && before[..brace_idx].trim_end().ends_with('!')
    {
        let present: BTreeSet<&str> = before
            .get(brace_idx + 1..ident_start)
            .unwrap_or("")
            .split(|c: char| !is_ident_char(c))
            .filter(|s| !s.is_empty())
            .collect();
        for &eff in &guide::REQUIRED_EFFECTS {
            if !present.contains(eff) && matches_prefix(eff, prefix) {
                push_completion(&mut items, &mut seen, eff.to_owned(), 13, "effect");
            }
        }
        return Json::Array(items);
    }

    // Context B: Attribute (`@<prefix>`).
    if raw_head.ends_with('@') {
        for &attr in ITEM_ATTRIBUTES {
            let bare = attr.strip_prefix('@').unwrap_or(attr);
            if matches_prefix(bare, prefix) {
                push_completion(&mut items, &mut seen, attr.to_owned(), 14, "attribute");
            }
        }
        return Json::Array(items);
    }

    // Context C: Path `::` (`<qualifier>::<prefix>`).
    if let Some(before_colons) = head.strip_suffix("::")
        && let Some(qualifier) = extract_ident_before(before_colons)
    {
        if qualifier == "Handle" && matches_prefix("new", prefix) {
            push_completion(
                &mut items,
                &mut seen,
                "new".to_owned(),
                3,
                "fn(index: U32, generation: U32) -> Handle<T>",
            );
        }
        let maybe_ast = parse_ast_or_recover_line(doc, line0);
        let ws = build_safe_workspace_map(Some(doc), scope);
        let modules = parse_workspace_modules(&ws);
        let canon = maybe_ast
            .as_ref()
            .map(|a| resolve_use_canon_name(a, qualifier))
            .unwrap_or_else(|| qualifier.to_owned());

        let mut enum_found = None;
        if let Some(ast) = &maybe_ast {
            enum_found = ast.enums.iter().find(|e| e.name == canon);
        }
        if enum_found.is_none() {
            enum_found = modules
                .iter()
                .find_map(|(_, _, m_ast)| m_ast.enums.iter().find(|e| e.name == canon));
        }
        if let Some(en) = enum_found {
            for v in &en.variants {
                if matches_prefix(&v.name, prefix) {
                    let detail = match &v.payload {
                        Some(ty) => format!("{canon}::{}({ty})", v.name),
                        None => format!("{canon}::{}", v.name),
                    };
                    push_completion(&mut items, &mut seen, v.name.clone(), 20, detail);
                }
            }
        }

        let mod_stem = format!("{qualifier}.sn");
        for (path, text) in &ws.sources {
            if path.file_name().and_then(|n| n.to_str()) == Some(mod_stem.as_str())
                && let Ok(mod_ast) = frontend::parse_module(&path.display().to_string(), text)
            {
                push_pub_module_completions(&mod_ast, prefix, &mut items, &mut seen);
            }
        }
        return Json::Array(items);
    }

    // Context D: Dot member (`<recv>.<prefix>`).
    if let Some(before_dot) = head.strip_suffix('.')
        && let Some(recv) = extract_ident_before(before_dot)
    {
        let Some(ast) = parse_ast_or_recover_line(doc, line0) else {
            return Json::Array(Vec::new());
        };
        if let Some(enclosing_fn) = find_enclosing_fn(&ast, line0) {
            if collect_local_handle_names(enclosing_fn).contains(recv) {
                for (name, sig) in [
                    ("index", "fn() -> U32"),
                    ("generation", "fn() -> U32"),
                    ("is_valid", "fn() -> Bool"),
                ] {
                    if matches_prefix(name, prefix) {
                        push_completion(&mut items, &mut seen, name.to_owned(), 2, sig);
                    }
                }
                return Json::Array(items);
            }
            let ws = build_safe_workspace_map(Some(doc), scope);
            let mut locals = BTreeMap::new();
            for p in &enclosing_fn.params {
                if let Some(tname) = extract_named_type(&p.ty) {
                    locals.insert(p.name.clone(), tname.to_owned());
                }
            }
            collect_stmt_local_types(&enclosing_fn.body, &ast, &ws.sources, &mut locals, 0);
            let raw_ty = locals.get(recv).cloned().or_else(|| {
                ast.consts
                    .iter()
                    .find(|c| c.name == recv)
                    .and_then(|c| extract_named_type(&c.ty).map(str::to_owned))
            });
            if let Some(raw_ty) = raw_ty {
                let canon_ty = resolve_use_canon_name(&ast, &raw_ty);
                let modules = parse_workspace_modules(&ws);
                let struct_decl = ast.structs.iter().find(|s| s.name == canon_ty).or_else(|| {
                    modules
                        .iter()
                        .find_map(|(_, _, m_ast)| m_ast.structs.iter().find(|s| s.name == canon_ty))
                });
                if let Some(s) = struct_decl {
                    for f in &s.fields {
                        if matches_prefix(&f.name, prefix) {
                            push_completion(
                                &mut items,
                                &mut seen,
                                f.name.clone(),
                                5,
                                f.ty.to_string(),
                            );
                        }
                    }
                }
                let mut emit_impls = |m_ast: &Module| {
                    for im in &m_ast.impls {
                        let Some(im_ty) = extract_named_type(&im.target_ty) else {
                            continue;
                        };
                        if resolve_use_canon_name(m_ast, im_ty) != canon_ty {
                            continue;
                        }
                        for m in &im.methods {
                            if matches_prefix(&m.name, prefix) {
                                push_completion(
                                    &mut items,
                                    &mut seen,
                                    m.name.clone(),
                                    2,
                                    fn_detail(m),
                                );
                            }
                        }
                    }
                };
                emit_impls(&ast);
                for (_, _, m_ast) in &modules {
                    emit_impls(m_ast);
                }
            }
        }
        return Json::Array(items);
    }

    // Context E: General identifier completion.
    if let Some(ast) = parse_ast_or_recover_line(doc, line0) {
        if let Some(enclosing_fn) = find_enclosing_fn(&ast, line0) {
            for p in &enclosing_fn.params {
                if matches_prefix(&p.name, prefix) {
                    push_completion(&mut items, &mut seen, p.name.clone(), 6, p.ty.to_string());
                }
            }
            let mut bindings = BTreeSet::new();
            collect_binding_names_stmts(&enclosing_fn.body, &mut bindings, 0);
            for b in bindings {
                if matches_prefix(&b, prefix) {
                    push_completion(&mut items, &mut seen, b, 6, "local");
                }
            }
        }
        for u in &ast.uses {
            if let Some(local) = u
                .alias
                .as_deref()
                .or_else(|| u.path.last().map(String::as_str))
                && matches_prefix(local, prefix)
            {
                push_completion(
                    &mut items,
                    &mut seen,
                    local.to_owned(),
                    9,
                    format!("use {}", u.path.join("::")),
                );
            }
        }
        for f in &ast.functions {
            if matches_prefix(&f.name, prefix) {
                push_completion(&mut items, &mut seen, f.name.clone(), 3, fn_detail(f));
            }
        }
        for e in &ast.externs {
            if matches_prefix(&e.name, prefix) {
                push_completion(&mut items, &mut seen, e.name.clone(), 3, "extern fn");
            }
        }
        for s in &ast.structs {
            if matches_prefix(&s.name, prefix) {
                push_completion(&mut items, &mut seen, s.name.clone(), 22, "struct");
            }
        }
        for en in &ast.enums {
            if matches_prefix(&en.name, prefix) {
                push_completion(&mut items, &mut seen, en.name.clone(), 13, "enum");
            }
        }
        for iface in &ast.interfaces {
            if matches_prefix(&iface.name, prefix) {
                push_completion(&mut items, &mut seen, iface.name.clone(), 8, "interface");
            }
        }
        for c in &ast.consts {
            if matches_prefix(&c.name, prefix) {
                push_completion(&mut items, &mut seen, c.name.clone(), 21, c.ty.to_string());
            }
        }
    }

    let forbidden: BTreeSet<&str> = guide::FORBIDDEN_KEYWORDS.iter().copied().collect();
    for &kw in KEYWORDS {
        if !forbidden.contains(kw) && matches_prefix(kw, prefix) {
            push_completion(&mut items, &mut seen, kw.to_owned(), 14, "keyword");
        }
    }
    for &ty in PRIMITIVE_TYPES {
        if matches_prefix(ty, prefix) {
            push_completion(&mut items, &mut seen, ty.to_owned(), 22, "type");
        }
    }
    for &eff in &guide::REQUIRED_EFFECTS {
        if matches_prefix(eff, prefix) {
            push_completion(&mut items, &mut seen, eff.to_owned(), 13, "effect");
        }
    }
    for &attr in ITEM_ATTRIBUTES {
        if matches_prefix(attr, prefix) {
            push_completion(&mut items, &mut seen, attr.to_owned(), 14, "attribute");
        }
    }
    attach_completion_origin_uri(&mut items, &doc.uri);
    Json::Array(items)
}

fn attach_completion_origin_uri(items: &mut [Json], uri: &str) {
    for item in items.iter_mut() {
        if let Json::Object(map) = item {
            map.insert("data".to_owned(), Json::obj([("uri", Json::s(uri))]));
        }
    }
}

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

/// Returns raw delta-encoded 5-tuple semantic tokens for `doc`.
pub fn semantic_tokens_raw(doc: &DocumentState) -> Vec<u32> {
    semantic_tokens_raw_in_range(doc, None)
}

fn u32_slice_to_json(data: &[u32]) -> Json {
    Json::Array(data.iter().map(|&n| Json::Number(i64::from(n))).collect())
}

/// Renders LSP `SemanticTokens` response containing `resultId` and full `data`.
pub fn semantic_tokens_full_with_id_json(result_id: &str, data: &[u32]) -> Json {
    Json::obj([
        ("resultId", Json::s(result_id)),
        ("data", u32_slice_to_json(data)),
    ])
}

/// Renders LSP `SemanticTokensDelta` comparing `prev` and `next` as a single minimal splice.
pub fn semantic_tokens_delta_json(result_id: &str, prev: &[u32], next: &[u32]) -> Json {
    let mut prefix = 0usize;
    let min_len = prev.len().min(next.len());
    while prefix < min_len && prev[prefix] == next[prefix] {
        prefix += 1;
    }
    if prefix == prev.len() && prefix == next.len() {
        return Json::obj([
            ("resultId", Json::s(result_id)),
            ("edits", Json::Array(Vec::new())),
        ]);
    }
    let mut suffix = 0usize;
    while prefix + suffix < prev.len()
        && prefix + suffix < next.len()
        && prev[prev.len() - 1 - suffix] == next[next.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let delete_count = prev.len() - prefix - suffix;
    let inserted = &next[prefix..next.len() - suffix];
    let mut edit = vec![
        ("start", Json::Number(i64::try_from(prefix).unwrap_or(0))),
        (
            "deleteCount",
            Json::Number(i64::try_from(delete_count).unwrap_or(0)),
        ),
    ];
    if !inserted.is_empty() {
        edit.push(("data", u32_slice_to_json(inserted)));
    }
    Json::obj([
        ("resultId", Json::s(result_id)),
        ("edits", Json::Array(vec![Json::obj(edit)])),
    ])
}

/// Returns LSP `textDocument/semanticTokens/full` delta-encoded 5-tuple data.
pub fn semantic_tokens_full_json(doc: &DocumentState) -> Json {
    let data = semantic_tokens_raw_in_range(doc, None);
    Json::obj([("data", u32_slice_to_json(&data))])
}

/// Returns LSP `textDocument/semanticTokens/range` delta-encoded 5-tuple data
/// for tokens overlapping the half-open range `[start, end)`.
pub fn semantic_tokens_range_json(
    doc: &DocumentState,
    start_line0: usize,
    start_col0: usize,
    end_line0: usize,
    end_col0: usize,
) -> Json {
    let sl = u32::try_from(start_line0).unwrap_or(u32::MAX);
    let sc = u32::try_from(start_col0).unwrap_or(u32::MAX);
    let el = u32::try_from(end_line0).unwrap_or(u32::MAX);
    let ec = u32::try_from(end_col0).unwrap_or(u32::MAX);
    if (sl, sc) >= (el, ec) {
        return Json::obj([("data", Json::Array(Vec::new()))]);
    }
    let data = semantic_tokens_raw_in_range(doc, Some((sl, sc, el, ec)));
    Json::obj([("data", u32_slice_to_json(&data))])
}

fn semantic_tokens_raw_in_range(
    doc: &DocumentState,
    range: Option<(u32, u32, u32, u32)>,
) -> Vec<u32> {
    let keywords: BTreeSet<&str> = KEYWORDS.iter().copied().collect();
    let effects: BTreeSet<&str> = guide::REQUIRED_EFFECTS.iter().copied().collect();
    let prim_types: BTreeSet<&str> = PRIMITIVE_TYPES.iter().copied().collect();

    let encoding = doc.position_encoding;
    let mut buf = SemanticTokenBuf {
        range,
        ..SemanticTokenBuf::default()
    };

    for (line_idx, line) in doc.text.lines().enumerate() {
        if buf.is_full() {
            break;
        }
        let line_u32 = u32::try_from(line_idx).unwrap_or(u32::MAX);
        if let Some((sl, _, el, _)) = range {
            if line_u32 < sl {
                continue;
            }
            if line_u32 > el {
                break;
            }
        }
        let bytes = line.as_bytes();
        let mut cols = ColumnCursor::new(encoding);
        let mut i = 0usize;
        while i < bytes.len() && !buf.is_full() {
            let b = bytes[i];
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                let col = cols.column(line, i);
                let len = encoding.units(&line[i..]) as u32;
                buf.emit(line_u32, col, len, TOK_COMMENT, 0);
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
                let col = cols.column(line, start);
                let len = encoding.units(&line[start..i]) as u32;
                buf.emit(line_u32, col, len, TOK_DECORATOR, 0);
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
                let col = cols.column(line, start);
                let len = encoding.units(&line[start..i]) as u32;
                buf.emit(line_u32, col, len, TOK_STRING, 0);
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
                let col = cols.column(line, start);
                let len = encoding.units(&line[start..i]) as u32;
                buf.emit(line_u32, col, len, TOK_NUMBER, 0);
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                let col = cols.column(line, start);
                let len = encoding.units(&line[start..i]) as u32;
                if keywords.contains(word) {
                    buf.emit(line_u32, col, len, TOK_KEYWORD, 0);
                } else if effects.contains(word) {
                    buf.emit(line_u32, col, len, TOK_ENUM_MEMBER, 0);
                } else if bytes.get(i) == Some(&b'(') {
                    buf.emit(line_u32, col, len, TOK_FUNCTION, 0);
                } else if prim_types.contains(word)
                    || word.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                {
                    buf.emit(line_u32, col, len, TOK_TYPE, 0);
                }
                continue;
            }
            if matches!(
                b,
                b'=' | b':' | b'+' | b'-' | b'*' | b'/' | b'!' | b'<' | b'>' | b'&' | b'|' | b'?'
            ) {
                let col = cols.column(line, i);
                buf.emit(line_u32, col, 1, TOK_OPERATOR, 0);
                i += 1;
                continue;
            }
            let step = line[i..].chars().next().map_or(1, char::len_utf8);
            i += step;
        }
    }

    buf.data
}

#[derive(Default)]
struct SemanticTokenBuf {
    data: Vec<u32>,
    count: usize,
    prev_line: u32,
    prev_col: u32,
    range: Option<(u32, u32, u32, u32)>,
}

impl SemanticTokenBuf {
    fn is_full(&self) -> bool {
        self.count >= MAX_SEMANTIC_TOKENS
    }

    fn emit(&mut self, line: u32, col: u32, len: u32, tok_type: u32, mods: u32) {
        if len == 0 || self.is_full() {
            return;
        }
        if let Some((sl, sc, el, ec)) = self.range
            && ((line, col.saturating_add(len)) <= (sl, sc) || (line, col) >= (el, ec))
        {
            return;
        }
        let delta_line = line.saturating_sub(self.prev_line);
        let delta_start = if delta_line == 0 {
            col.saturating_sub(self.prev_col)
        } else {
            col
        };
        self.data.push(delta_line);
        self.data.push(delta_start);
        self.data.push(len);
        self.data.push(tok_type);
        self.data.push(mods);
        self.prev_line = line;
        self.prev_col = col;
        self.count += 1;
    }
}

/// Maximum UTF-8 byte length permitted for identifier/module fields in LSP resolve payloads.
pub const MAX_RESOLVE_IDENTIFIER_BYTES: usize = 256;

const MAX_RESOLVE_URI_BYTES: usize = 4_096;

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
        let col = lines
            .get(sig_line0)
            .map_or(0, |l| doc.position_encoding.units(l) as i64);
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
                    ("character", Json::Number(col)),
                ]),
            ),
            ("label", Json::s(label)),
            ("kind", Json::Number(1)),
            ("paddingLeft", Json::Bool(true)),
            (
                "data",
                Json::obj([
                    ("uri", Json::s(doc.uri.clone())),
                    ("name", Json::s(ex.name.clone())),
                    ("kind", Json::s("extern")),
                ]),
            ),
        ]));
    }
    for f in &ast.functions {
        let sig_line0 = f.span.line.saturating_sub(1);
        if sig_line0 < start_line0 || sig_line0 > end_line0 {
            continue;
        }
        let col = lines
            .get(sig_line0)
            .map_or(0, |l| doc.position_encoding.units(l) as i64);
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
                    ("character", Json::Number(col)),
                ]),
            ),
            ("label", Json::s(label)),
            ("kind", Json::Number(1)),
            ("paddingLeft", Json::Bool(true)),
            (
                "data",
                Json::obj([
                    ("uri", Json::s(doc.uri.clone())),
                    ("name", Json::s(f.name.clone())),
                    ("kind", Json::s("fn")),
                ]),
            ),
        ]));
    }
    Json::Array(hints)
}

/// Resolves Markdown tooltip details for an LSP `inlayHint/resolve` request.
pub fn resolve_inlay_hint_in_scope_json(hint: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = hint.clone() else {
        return hint.clone();
    };
    let uri = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_URI_BYTES))
        .map(str::to_owned);
    let name = map
        .get("data")
        .and_then(|d| d.get("name"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_IDENTIFIER_BYTES))
        .map(str::to_owned);
    let (Some(uri), Some(name)) = (uri, name) else {
        return Json::Object(map);
    };
    let Some(doc) = scope.open_docs.get(&uri) else {
        return Json::Object(map);
    };
    let Some(mut md) = build_hover_markdown(doc, &name) else {
        return Json::Object(map);
    };
    let is_crypto_leaf = doc.ast.as_ref().is_some_and(|ast| {
        ast.functions
            .iter()
            .any(|f| f.name == name && f.attrs.is_crypto_leaf)
    });
    let crypto_note = "*@crypto_leaf:* excluded from Backend Tier 1 ISO C11 emission.";
    if is_crypto_leaf && !md.contains(crypto_note) {
        md.push_str("\n\n");
        md.push_str(crypto_note);
    }
    let scrubbed = scrub::scrub_secret_text(&md);
    map.insert(
        "tooltip".to_owned(),
        Json::obj([("kind", Json::s("markdown")), ("value", Json::s(scrubbed))]),
    );
    Json::Object(map)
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
                for (path, text) in &sources {
                    if !path_matches_use_hint(path, u) {
                        continue;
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
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    let Some((target_path, target_text, span)) = find_decl_in_scope(doc, &word, scope) else {
        return Json::Null;
    };
    let (sl, sc, el, ec) = span_to_lsp_range(&target_text, span, scope.position_encoding);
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
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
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
        let index = LineIndex::new(text, scope.position_encoding);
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
                    ("name", Json::s(name.clone())),
                    ("kind", Json::Number(kind)),
                    (
                        "location",
                        Json::obj([
                            ("uri", Json::s(uri.clone())),
                            ("range", lsp_range_json(sl, sc, el, ec)),
                        ]),
                    ),
                    (
                        "data",
                        Json::obj([("uri", Json::s(uri)), ("name", Json::s(name))]),
                    ),
                ])
            })
            .collect(),
    )
}

/// Resolves exact `location` details for an LSP `workspaceSymbol/resolve` request.
pub fn resolve_workspace_symbol_in_scope_json(sym: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = sym.clone() else {
        return sym.clone();
    };
    let uri = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .or_else(|| map.get("location").and_then(|l| l.get("uri")))
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty() && s.len() <= MAX_RESOLVE_URI_BYTES)
        .map(str::to_owned);
    let name = map
        .get("data")
        .and_then(|d| d.get("name"))
        .or_else(|| map.get("name"))
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty() && s.len() <= MAX_RESOLVE_IDENTIFIER_BYTES)
        .map(str::to_owned);
    let (Some(uri), Some(name)) = (uri, name) else {
        return Json::Object(map);
    };
    let ws = build_safe_workspace_map(scope.open_docs.get(&uri), scope);
    let uri_norm = workspace::normalize_path(Path::new(&uri_to_path(&uri)));
    let Some((target_path, target_text)) = ws.sources.iter().find(|(p, _)| {
        ws.path_to_uri.get(*p).map(String::as_str) == Some(uri.as_str()) || **p == uri_norm
    }) else {
        return Json::Object(map);
    };
    let Ok(m_ast) = frontend::parse_module(&target_path.display().to_string(), target_text) else {
        return Json::Object(map);
    };
    let Some(span) = find_local_decl_span(&m_ast, &name) else {
        return Json::Object(map);
    };
    let (sl, sc, el, ec) = LineIndex::new(target_text, scope.position_encoding).range(span);
    let resolved_uri = ws
        .path_to_uri
        .get(target_path)
        .cloned()
        .unwrap_or_else(|| workspace::path_to_file_uri(target_path));
    map.insert(
        "location".to_owned(),
        Json::obj([
            ("uri", Json::s(resolved_uri)),
            ("range", lsp_range_json(sl, sc, el, ec)),
        ]),
    );
    Json::Object(map)
}

/// Maximum locations returned by `textDocument/references` and `textDocument/documentHighlight`,
/// and maximum edits in one `textDocument/rename`.
pub const MAX_OCCURRENCE_RESULTS: usize = 10_000;

/// Scans `text` for exact identifier occurrences matching `target`, skipping comments and strings.
///
/// Columns are in `encoding` units.
fn find_ident_occurrences(
    text: &str,
    target: &str,
    encoding: PositionEncoding,
) -> Vec<(u32, u32, u32, u32)> {
    find_ident_occurrence_bytes(text, target, encoding)
        .into_iter()
        .map(|(range, _, _)| range)
        .collect()
}

/// LSP range `(start_line, start_col, end_line, end_col)` plus the `start..end` byte range.
type IdentOccurrence = ((u32, u32, u32, u32), usize, usize);

/// Like [`find_ident_occurrences`], and also returns the byte range of each occurrence in `text`.
fn find_ident_occurrence_bytes(
    text: &str,
    target: &str,
    encoding: PositionEncoding,
) -> Vec<IdentOccurrence> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 0u32;
    let mut line_start = 0usize;
    let mut cols = ColumnCursor::new(encoding);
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
                let c = bytes[i];
                if c == b'\\' && i + 1 < bytes.len() && bytes[i + 1] != b'\n' {
                    i += 2;
                    continue;
                }
                i += 1;
                if c == b'\n' {
                    line = line.saturating_add(1);
                    line_start = i;
                    cols = ColumnCursor::new(encoding);
                    continue;
                }
                if c == b'"' {
                    break;
                }
            }
            continue;
        }
        if b == b'\n' {
            i += 1;
            line = line.saturating_add(1);
            line_start = i;
            cols = ColumnCursor::new(encoding);
            continue;
        }
        if is_ident_char(char::from(b)) {
            let start = i;
            while i < bytes.len() && is_ident_char(char::from(bytes[i])) {
                i += 1;
            }
            if &text[start..i] == target {
                let start_col = cols.column(&text[line_start..], start - line_start);
                let len = u32::try_from(i - start).unwrap_or(u32::MAX);
                out.push((
                    (line, start_col, line, start_col.saturating_add(len)),
                    start,
                    i,
                ));
            }
            continue;
        }
        i += 1;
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
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    let decl_loc = if include_declaration {
        None
    } else {
        find_decl_in_scope(doc, &word, scope).map(|(p, t, sp)| {
            let (sl, sc, _, _) = span_to_lsp_range(&t, sp, scope.position_encoding);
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
        for (sl, sc, el, ec) in find_ident_occurrences(text, &word, scope.position_encoding) {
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
fn enclosing_call(
    text: &str,
    line0: usize,
    col0: usize,
    encoding: PositionEncoding,
) -> Option<(String, u32)> {
    let cursor = line_col_to_byte_offset(text, line0, col0, encoding).min(text.len());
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
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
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
    let Some((callee, raw_param_idx)) =
        enclosing_call(&doc.text, line0, col0, doc.position_encoding)
    else {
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
    let scrubbed = scrub::scrub_secret_text(&sig.doc_md);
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

/// Returns the identifier at `(line0, col0)` and its start and end columns.
///
/// All columns are in `encoding` units. Identifier characters are ASCII, so the word has
/// the same length in bytes and in columns.
fn word_span_at_position(
    text: &str,
    line0: usize,
    col0: usize,
    encoding: PositionEncoding,
) -> Option<(String, u32, u32)> {
    let line = text.lines().nth(line0)?;
    let bytes = line.as_bytes();
    let at = encoding.byte_offset(line, col0);
    let is_ident_byte = |i: usize| bytes.get(i).is_some_and(|&b| is_ident_char(char::from(b)));
    let idx = if is_ident_byte(at) {
        at
    } else if at > 0 && is_ident_byte(at - 1) {
        at - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_byte(start - 1) {
        start -= 1;
    }
    let mut end = idx + 1;
    while is_ident_byte(end) {
        end += 1;
    }
    let start_col = encoding.units(&line[..start]);
    let end_col = start_col + (end - start);
    Some((
        line[start..end].to_owned(),
        u32::try_from(start_col).ok()?,
        u32::try_from(end_col).ok()?,
    ))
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    if !is_valid_rename_ident(&word) {
        return Json::Array(Vec::new());
    }
    let mut out = Vec::new();
    for ((sl, sc, el, ec), start, end) in
        find_ident_occurrence_bytes(&doc.text, &word, doc.position_encoding)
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
    let Some((word, sc, ec)) = word_span_at_position(&doc.text, line0, col0, doc.position_encoding)
    else {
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
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::default(),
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
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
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
        let occurrences = find_ident_occurrences(text, &word, scope.position_encoding);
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

/// Maximum items returned by `callHierarchy/incomingCalls` and `callHierarchy/outgoingCalls`.
pub const MAX_CALL_HIERARCHY_RESULTS: usize = 256;

const MAX_CALL_HIERARCHY_FROM_RANGES: usize = 256;
const MAX_AST_WALK_DEPTH: usize = 64;

fn is_primitive_type_name(name: &str) -> bool {
    matches!(
        name,
        "U8" | "U16"
            | "U32"
            | "U64"
            | "I8"
            | "I16"
            | "I32"
            | "I64"
            | "F32"
            | "F64"
            | "Bool"
            | "Unit"
            | "Str"
    )
}

fn is_wrapper_type_name(name: &str) -> bool {
    matches!(
        name,
        "Result" | "Option" | "Handle" | "Secret" | "Slice" | "Arena" | "Box" | "Vec"
    )
}

fn extract_named_type(ty: &Ty) -> Option<&str> {
    match ty {
        Ty::Named(n) => {
            let base = n.rsplit("::").next().unwrap_or(n);
            if is_primitive_type_name(base) {
                None
            } else {
                Some(base)
            }
        }
        Ty::Ref { inner, .. } | Ty::Array(inner, _) | Ty::ArrayParam(inner, _) => {
            extract_named_type(inner)
        }
        Ty::Generic(n, args) => {
            let base = n.rsplit("::").next().unwrap_or(n);
            if is_wrapper_type_name(base) {
                args.iter().find_map(extract_named_type)
            } else if is_primitive_type_name(base) {
                None
            } else {
                Some(base)
            }
        }
        Ty::ConstInt(_) => None,
    }
}

fn find_local_type_decl_span(ast: &Module, name: &str) -> Option<Span> {
    ast.structs
        .iter()
        .find(|s| s.name == name)
        .map(|s| s.span)
        .or_else(|| ast.enums.iter().find(|e| e.name == name).map(|e| e.span))
        .or_else(|| {
            ast.interfaces
                .iter()
                .find(|i| i.name == name)
                .map(|i| i.span)
        })
}

fn use_matches_item(u: &frontend::UseDecl, local_name: &str) -> bool {
    let local = u
        .alias
        .as_deref()
        .or_else(|| u.path.last().map(String::as_str));
    local == Some(local_name)
}

fn path_matches_use_hint(path: &Path, u: &frontend::UseDecl) -> bool {
    if u.path.len() < 2 {
        return false;
    }
    let mod_stem = format!("{}.sn", u.path[u.path.len() - 2]);
    if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
        return false;
    }
    if u.path.len() >= 3 && !path_has_pkg_component(path, &u.path[u.path.len() - 3]) {
        return false;
    }
    true
}

fn find_type_decl_in_sources(
    ast: &Module,
    doc_path: &Path,
    doc_text: &str,
    type_name: &str,
    sources: &BTreeMap<PathBuf, String>,
) -> Option<(PathBuf, String, Span)> {
    if let Some(span) = find_local_type_decl_span(ast, type_name) {
        return Some((
            workspace::normalize_path(doc_path),
            doc_text.to_owned(),
            span,
        ));
    }
    // Priority 1: follow explicit `use` imports.
    for u in &ast.uses {
        if use_matches_item(u, type_name)
            && let Some(item_name) = u.path.last()
        {
            for (path, text) in sources {
                if !path_matches_use_hint(path, u) {
                    continue;
                }
                if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                    && let Some(span) = find_local_type_decl_span(&other_ast, item_name)
                {
                    return Some((path.clone(), text.clone(), span));
                }
            }
        }
    }
    // Priority 2: fallback scan across workspace sources.
    for (path, text) in sources {
        if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(span) = find_local_type_decl_span(&other_ast, type_name)
        {
            return Some((path.clone(), text.clone(), span));
        }
    }
    None
}

fn find_enclosing_fn(ast: &Module, line0: usize) -> Option<&frontend::FnDecl> {
    let line1 = line0.saturating_add(1);
    ast.functions
        .iter()
        .chain(ast.impls.iter().flat_map(|im| im.methods.iter()))
        .filter(|f| {
            let end_line = f.span.end_line.max(f.span.line);
            f.span.line <= line1 && line1 <= end_line
        })
        .min_by_key(|f| f.span.end_line.max(f.span.line).saturating_sub(f.span.line))
}

fn find_struct_field_ty(
    ast: &Module,
    sources: &BTreeMap<PathBuf, String>,
    struct_name: &str,
    field_name: &str,
) -> Option<Ty> {
    if let Some(s) = ast.structs.iter().find(|s| s.name == struct_name) {
        return s
            .fields
            .iter()
            .find(|f| f.name == field_name)
            .map(|f| f.ty.clone());
    }
    for u in &ast.uses {
        if use_matches_item(u, struct_name)
            && let Some(item_name) = u.path.last()
        {
            for (path, text) in sources {
                if !path_matches_use_hint(path, u) {
                    continue;
                }
                if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                    && let Some(s) = other_ast.structs.iter().find(|s| s.name == *item_name)
                {
                    return s
                        .fields
                        .iter()
                        .find(|f| f.name == field_name)
                        .map(|f| f.ty.clone());
                }
            }
        }
    }
    for (path, text) in sources {
        if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(s) = other_ast.structs.iter().find(|s| s.name == struct_name)
        {
            return s
                .fields
                .iter()
                .find(|f| f.name == field_name)
                .map(|f| f.ty.clone());
        }
    }
    None
}

fn find_callable_ret_ty(
    ast: &Module,
    sources: &BTreeMap<PathBuf, String>,
    callee: &str,
) -> Option<Ty> {
    if let Some(f) = ast
        .functions
        .iter()
        .chain(ast.impls.iter().flat_map(|im| im.methods.iter()))
        .find(|f| f.name == callee)
    {
        return Some(f.ret_ty.clone());
    }
    if let Some(ex) = ast.externs.iter().find(|e| e.name == callee) {
        return Some(ex.ret_ty.clone());
    }
    if let Some((mod_prefix, item_name)) = callee.rsplit_once("::") {
        let mod_stem = format!("{mod_prefix}.sn");
        for (path, text) in sources {
            if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
                continue;
            }
            if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                && let Some(ty) = local_callable_ret_ty(&other_ast, item_name)
            {
                return Some(ty);
            }
        }
    }
    for u in &ast.uses {
        if use_matches_item(u, callee)
            && let Some(item_name) = u.path.last()
        {
            for (path, text) in sources {
                if !path_matches_use_hint(path, u) {
                    continue;
                }
                if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                    && let Some(ty) = local_callable_ret_ty(&other_ast, item_name)
                {
                    return Some(ty);
                }
            }
        }
    }
    for (path, text) in sources {
        if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(ty) = local_callable_ret_ty(&other_ast, callee)
        {
            return Some(ty);
        }
    }
    None
}

fn local_callable_ret_ty(ast: &Module, name: &str) -> Option<Ty> {
    ast.functions
        .iter()
        .chain(ast.impls.iter().flat_map(|im| im.methods.iter()))
        .find(|f| f.name == name)
        .map(|f| f.ret_ty.clone())
        .or_else(|| {
            ast.externs
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.ret_ty.clone())
        })
}

fn find_const_ty(ast: &Module, sources: &BTreeMap<PathBuf, String>, name: &str) -> Option<Ty> {
    if let Some(c) = ast.consts.iter().find(|c| c.name == name) {
        return Some(c.ty.clone());
    }
    for u in &ast.uses {
        if use_matches_item(u, name)
            && let Some(item_name) = u.path.last()
        {
            for (path, text) in sources {
                if !path_matches_use_hint(path, u) {
                    continue;
                }
                if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                    && let Some(c) = other_ast.consts.iter().find(|c| c.name == *item_name)
                {
                    return Some(c.ty.clone());
                }
            }
        }
    }
    for (path, text) in sources {
        if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(c) = other_ast.consts.iter().find(|c| c.name == name)
        {
            return Some(c.ty.clone());
        }
    }
    None
}

fn infer_expr_type_name(
    expr: &frontend::Expr,
    ast: &Module,
    sources: &BTreeMap<PathBuf, String>,
    locals: &BTreeMap<String, String>,
    depth: usize,
) -> Option<String> {
    if depth >= MAX_AST_WALK_DEPTH {
        return None;
    }
    match expr {
        frontend::Expr::StructLit { name, .. } => {
            let base = name.rsplit("::").next().unwrap_or(name);
            if is_primitive_type_name(base) {
                None
            } else {
                Some(base.to_owned())
            }
        }
        frontend::Expr::Ident(name, _) => {
            if let Some((prefix, _)) = name.split_once("::") {
                if prefix == "Handle" || is_primitive_type_name(prefix) {
                    None
                } else {
                    Some(prefix.to_owned())
                }
            } else {
                locals.get(name).cloned()
            }
        }
        frontend::Expr::Call { callee, args, .. } => {
            if matches!(callee.as_str(), "Ok" | "Some" | "Err")
                && let Some(first) = args.first()
            {
                return infer_expr_type_name(first, ast, sources, locals, depth + 1);
            }
            if let Some((prefix, _)) = callee.split_once("::")
                && prefix != "Handle"
                && !is_primitive_type_name(prefix)
            {
                let has_enum = ast.enums.iter().any(|e| e.name == prefix);
                if has_enum {
                    return Some(prefix.to_owned());
                }
            }
            let ret_ty = find_callable_ret_ty(ast, sources, callee)?;
            extract_named_type(&ret_ty).map(str::to_owned)
        }
        frontend::Expr::Try(inner, _)
        | frontend::Expr::Borrow { target: inner, .. }
        | frontend::Expr::Index { target: inner, .. } => {
            infer_expr_type_name(inner, ast, sources, locals, depth + 1)
        }
        frontend::Expr::If {
            then_body,
            else_body,
            ..
        } => {
            let tail = then_body
                .last()
                .and_then(|s| match s {
                    frontend::Stmt::Expr(e) => Some(e),
                    _ => None,
                })
                .or_else(|| {
                    else_body.last().and_then(|s| match s {
                        frontend::Stmt::Expr(e) => Some(e),
                        _ => None,
                    })
                })?;
            infer_expr_type_name(tail, ast, sources, locals, depth + 1)
        }
        frontend::Expr::Field {
            target,
            name: field_name,
            ..
        } => {
            let struct_name = infer_expr_type_name(target, ast, sources, locals, depth + 1)?;
            let field_ty = find_struct_field_ty(ast, sources, &struct_name, field_name)?;
            extract_named_type(&field_ty).map(str::to_owned)
        }
        _ => None,
    }
}

fn collect_stmt_local_types(
    stmts: &[frontend::Stmt],
    ast: &Module,
    sources: &BTreeMap<PathBuf, String>,
    locals: &mut BTreeMap<String, String>,
    depth: usize,
) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    for stmt in stmts {
        match stmt {
            frontend::Stmt::Let {
                name, ty, value, ..
            } => {
                let resolved = ty
                    .as_ref()
                    .and_then(extract_named_type)
                    .map(str::to_owned)
                    .or_else(|| infer_expr_type_name(value, ast, sources, locals, depth + 1));
                if let Some(tname) = resolved {
                    locals.insert(name.clone(), tname);
                }
            }
            frontend::Stmt::While { body, .. } | frontend::Stmt::ForRange { body, .. } => {
                collect_stmt_local_types(body, ast, sources, locals, depth + 1);
            }
            frontend::Stmt::Expr(expr) => match expr {
                frontend::Expr::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    collect_stmt_local_types(then_body, ast, sources, locals, depth + 1);
                    collect_stmt_local_types(else_body, ast, sources, locals, depth + 1);
                }
                frontend::Expr::Loop { body, .. } => {
                    collect_stmt_local_types(body, ast, sources, locals, depth + 1);
                }
                _ => {}
            },
            frontend::Stmt::Assign { .. }
            | frontend::Stmt::IndexAssign { .. }
            | frontend::Stmt::Return { .. }
            | frontend::Stmt::Break(_)
            | frontend::Stmt::Continue(_) => {}
        }
    }
}

fn receiver_before_dot(
    text: &str,
    line0: usize,
    col0: usize,
    encoding: PositionEncoding,
) -> Option<String> {
    let line = text.lines().nth(line0)?;
    let bytes = line.as_bytes();
    let at = encoding.byte_offset(line, col0);
    let is_ident_byte = |i: usize| bytes.get(i).is_some_and(|&b| is_ident_char(char::from(b)));
    let idx = if is_ident_byte(at) {
        at
    } else if at > 0 && is_ident_byte(at - 1) {
        at - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_byte(start - 1) {
        start -= 1;
    }
    let mut back = start;
    while back > 0 && bytes[back - 1].is_ascii_whitespace() {
        back -= 1;
    }
    if back == 0 || bytes[back - 1] != b'.' {
        return None;
    }
    back -= 1;
    while back > 0 && bytes[back - 1].is_ascii_whitespace() {
        back -= 1;
    }
    if back == 0 || !is_ident_byte(back - 1) {
        return None;
    }
    let recv_end = back;
    let mut recv_start = recv_end;
    while recv_start > 0 && is_ident_byte(recv_start - 1) {
        recv_start -= 1;
    }
    text_slice_ident(line, recv_start, recv_end)
}

fn text_slice_ident(line: &str, start: usize, end: usize) -> Option<String> {
    line.get(start..end).map(str::to_owned)
}

/// Renders LSP `Location | null` for `textDocument/typeDefinition` across `open_docs` and `workspace_root`.
pub fn type_definition_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
) -> Json {
    type_definition_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: doc.position_encoding,
        },
        line0,
        col0,
    )
}

/// Renders LSP `Location | null` for `textDocument/typeDefinition` across `scope` (including offline depot).
pub fn type_definition_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Null;
    };
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    if is_primitive_type_name(&word) {
        return Json::Null;
    }
    let doc_path = Path::new(&doc.path);
    let doc_norm = workspace::normalize_path(doc_path);
    let sources = workspace::collect_workspace_sources_with_depot(Some(doc), scope);

    // Priority a: cursor is directly on a type declaration or type reference.
    let target = if let Some(hit) =
        find_type_decl_in_sources(ast, doc_path, &doc.text, &word, &sources)
    {
        Some(hit)
    } else {
        let mut type_name: Option<String> = None;
        if let Some(enclosing_fn) = find_enclosing_fn(ast, line0) {
            let mut locals = BTreeMap::new();
            for p in &enclosing_fn.params {
                if let Some(tname) = extract_named_type(&p.ty) {
                    locals.insert(p.name.clone(), tname.to_owned());
                }
            }
            collect_stmt_local_types(&enclosing_fn.body, ast, &sources, &mut locals, 0);

            // Priority b: field access `<recv>.<word>`.
            if let Some(recv) = receiver_before_dot(&doc.text, line0, col0, doc.position_encoding)
                && let Some(struct_name) = locals.get(&recv)
                && let Some(field_ty) = find_struct_field_ty(ast, &sources, struct_name, &word)
            {
                type_name = extract_named_type(&field_ty).map(str::to_owned);
            }
            // Priority c: local variable or parameter in enclosing function.
            if type_name.is_none() {
                type_name = locals.get(&word).cloned();
            }
        }
        // Priority d: function / extern return type or const type.
        if type_name.is_none()
            && let Some(ty) = find_callable_ret_ty(ast, &sources, &word)
                .or_else(|| find_const_ty(ast, &sources, &word))
        {
            type_name = extract_named_type(&ty).map(str::to_owned);
        }
        // Priority e: field inside a struct declaration.
        if type_name.is_none() {
            let line1 = line0.saturating_add(1);
            for s in &ast.structs {
                let end_line = s.span.end_line.max(s.span.line);
                if s.span.line <= line1
                    && line1 <= end_line
                    && let Some(f) = s.fields.iter().find(|f| f.name == word)
                {
                    type_name = extract_named_type(&f.ty).map(str::to_owned);
                    break;
                }
            }
        }
        type_name.and_then(|tn| find_type_decl_in_sources(ast, doc_path, &doc.text, &tn, &sources))
    };

    let Some((target_path, target_text, span)) = target else {
        return Json::Null;
    };
    let (sl, sc, el, ec) = span_to_lsp_range(&target_text, span, scope.position_encoding);
    let uri = if target_path == doc_norm {
        doc.uri.clone()
    } else {
        workspace::path_to_file_uri(&target_path)
    };
    Json::obj([
        ("uri", Json::s(uri)),
        ("range", lsp_range_json(sl, sc, el, ec)),
    ])
}

struct SafeWorkspaceMap {
    sources: BTreeMap<PathBuf, String>,
    uri_to_path: BTreeMap<String, PathBuf>,
    path_to_uri: BTreeMap<PathBuf, String>,
}

fn build_safe_workspace_map(
    active_doc: Option<&DocumentState>,
    scope: WorkspaceScope<'_>,
) -> SafeWorkspaceMap {
    let sources = workspace::collect_workspace_sources_with_depot(active_doc, scope);
    let mut uri_to_path = BTreeMap::new();
    let mut path_to_uri = BTreeMap::new();
    for path in sources.keys() {
        let uri = workspace::path_to_file_uri(path);
        uri_to_path.insert(uri.clone(), path.clone());
        path_to_uri.insert(path.clone(), uri);
    }
    for (uri, d) in scope.open_docs {
        let norm = workspace::normalize_path(Path::new(&d.path));
        uri_to_path.insert(uri.clone(), norm.clone());
        path_to_uri.insert(norm, uri.clone());
    }
    if let Some(d) = active_doc {
        let norm = workspace::normalize_path(Path::new(&d.path));
        uri_to_path.insert(d.uri.clone(), norm.clone());
        path_to_uri.insert(norm, d.uri.clone());
    }
    SafeWorkspaceMap {
        sources,
        uri_to_path,
        path_to_uri,
    }
}

#[derive(Clone)]
struct CallableMeta {
    name: String,
    detail: String,
    span: Span,
    is_pub: bool,
}

fn fn_detail(f: &frontend::FnDecl) -> String {
    let eff = f
        .effects
        .as_deref()
        .map(format_effects)
        .unwrap_or_else(|| "! {?}".to_owned());
    let attrs = format_item_attrs(f.attrs);
    if attrs.is_empty() {
        eff
    } else {
        format!("{attrs} {eff}")
    }
}

fn extern_detail(ex: &frontend::ExternDecl) -> String {
    let eff = format_effects(&ex.effects);
    let attrs = format_item_attrs(ex.attrs);
    if attrs.is_empty() {
        format!("extern {eff}")
    } else {
        format!("extern {attrs} {eff}")
    }
}

fn find_local_callable(ast: &Module, name: &str) -> Option<CallableMeta> {
    ast.functions
        .iter()
        .chain(ast.impls.iter().flat_map(|im| im.methods.iter()))
        .find(|f| f.name == name)
        .map(|f| CallableMeta {
            name: f.name.clone(),
            detail: fn_detail(f),
            span: f.span,
            is_pub: f.is_pub,
        })
        .or_else(|| {
            ast.externs
                .iter()
                .find(|e| e.name == name)
                .map(|e| CallableMeta {
                    name: e.name.clone(),
                    detail: extern_detail(e),
                    span: e.span,
                    is_pub: true,
                })
        })
}

fn callable_selection_range(
    text: &str,
    name: &str,
    span: Span,
    encoding: PositionEncoding,
) -> (u32, u32, u32, u32) {
    let full = LineIndex::new(text, encoding).range(span);
    let (sl, sc, el, ec) = full;
    let max_line = (sl.saturating_add(2)).min(el);
    let mut line_no = sl;
    while line_no <= max_line {
        if let Some(line) = text.lines().nth(line_no as usize)
            && let Some((tok_sc, tok_ec)) = find_fn_name_on_line(line, name, encoding)
            && (line_no, tok_sc) >= (sl, sc)
            && (line_no, tok_ec) <= (el, ec)
        {
            return (line_no, tok_sc, line_no, tok_ec);
        }
        line_no = line_no.saturating_add(1);
    }
    full
}

fn find_fn_name_on_line(line: &str, name: &str, encoding: PositionEncoding) -> Option<(u32, u32)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut saw_fn_kw = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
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
            continue;
        }
        if is_ident_char(char::from(b)) {
            let start = i;
            while i < bytes.len() && is_ident_char(char::from(bytes[i])) {
                i += 1;
            }
            let tok = line.get(start..i)?;
            if saw_fn_kw {
                if tok == name {
                    let sc = u32::try_from(encoding.units(line.get(..start)?)).ok()?;
                    let ec = sc.saturating_add(u32::try_from(tok.len()).ok()?);
                    return Some((sc, ec));
                }
                saw_fn_kw = false;
            } else if tok == "fn" {
                saw_fn_kw = true;
            }
            continue;
        }
        i += 1;
    }
    None
}

fn build_call_hierarchy_item(
    uri: &str,
    text: &str,
    meta: &CallableMeta,
    encoding: PositionEncoding,
) -> Json {
    let (sl, sc, el, ec) = LineIndex::new(text, encoding).range(meta.span);
    let (ssl, ssc, sel, sec) = callable_selection_range(text, &meta.name, meta.span, encoding);
    Json::obj([
        ("name", Json::s(meta.name.clone())),
        ("kind", Json::Number(12)),
        ("detail", Json::s(meta.detail.clone())),
        ("uri", Json::s(uri)),
        ("range", lsp_range_json(sl, sc, el, ec)),
        ("selectionRange", lsp_range_json(ssl, ssc, sel, sec)),
        (
            "data",
            Json::obj([("uri", Json::s(uri)), ("name", Json::s(meta.name.clone()))]),
        ),
    ])
}

fn resolve_callable_in_map(
    ast: &Module,
    caller_path: &Path,
    caller_text: &str,
    callee: &str,
    ws: &SafeWorkspaceMap,
) -> Option<(PathBuf, String, CallableMeta)> {
    if let Some(meta) = find_local_callable(ast, callee) {
        return Some((caller_path.to_owned(), caller_text.to_owned(), meta));
    }
    if let Some((mod_prefix, item_name)) = callee.rsplit_once("::") {
        let mod_stem = format!("{mod_prefix}.sn");
        for (path, text) in &ws.sources {
            if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
                continue;
            }
            if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                && let Some(meta) = find_local_callable(&other_ast, item_name)
            {
                return Some((path.clone(), text.clone(), meta));
            }
        }
    }
    for u in &ast.uses {
        if use_matches_item(u, callee)
            && let Some(item_name) = u.path.last()
        {
            for (path, text) in &ws.sources {
                if !path_matches_use_hint(path, u) {
                    continue;
                }
                if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
                    && let Some(meta) = find_local_callable(&other_ast, item_name)
                {
                    return Some((path.clone(), text.clone(), meta));
                }
            }
        }
    }
    for (path, text) in &ws.sources {
        if let Ok(other_ast) = frontend::parse_module(&path.display().to_string(), text)
            && let Some(meta) = find_local_callable(&other_ast, callee)
        {
            return Some((path.clone(), text.clone(), meta));
        }
    }
    None
}

fn collect_calls_in_expr(expr: &frontend::Expr, out: &mut Vec<(String, Span)>, depth: usize) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    match expr {
        frontend::Expr::Call {
            callee, args, span, ..
        } => {
            for a in args {
                collect_calls_in_expr(a, out, depth + 1);
            }
            if !matches!(callee.as_str(), "Ok" | "Err" | "Some" | "None") {
                out.push((callee.clone(), *span));
            }
        }
        frontend::Expr::MethodCall {
            receiver,
            method,
            args,
            span,
        } => {
            collect_calls_in_expr(receiver, out, depth + 1);
            for a in args {
                collect_calls_in_expr(a, out, depth + 1);
            }
            out.push((method.clone(), *span));
        }
        frontend::Expr::Field { target, .. }
        | frontend::Expr::Borrow { target, .. }
        | frontend::Expr::Try(target, _) => {
            collect_calls_in_expr(target, out, depth + 1);
        }
        frontend::Expr::Index { target, index, .. } => {
            collect_calls_in_expr(target, out, depth + 1);
            collect_calls_in_expr(index, out, depth + 1);
        }
        frontend::Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_calls_in_expr(e, out, depth + 1);
            }
        }
        frontend::Expr::ArrayRepeat { value, .. } => {
            collect_calls_in_expr(value, out, depth + 1);
        }
        frontend::Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_calls_in_expr(v, out, depth + 1);
            }
        }
        frontend::Expr::Bin { lhs, rhs, .. } => {
            collect_calls_in_expr(lhs, out, depth + 1);
            collect_calls_in_expr(rhs, out, depth + 1);
        }
        frontend::Expr::Unary { expr: inner, .. } => {
            collect_calls_in_expr(inner, out, depth + 1);
        }
        frontend::Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_calls_in_expr(cond, out, depth + 1);
            collect_calls_in_stmts(then_body, out, depth + 1);
            collect_calls_in_stmts(else_body, out, depth + 1);
        }
        frontend::Expr::Loop { body, .. } => {
            collect_calls_in_stmts(body, out, depth + 1);
        }
        frontend::Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_calls_in_expr(scrutinee, out, depth + 1);
            for arm in arms {
                collect_calls_in_expr(&arm.expr, out, depth + 1);
            }
        }
        frontend::Expr::Int(_, _)
        | frontend::Expr::Bool(_, _)
        | frontend::Expr::Str(_, _)
        | frontend::Expr::Ident(_, _) => {}
    }
}

fn collect_calls_in_stmts(stmts: &[frontend::Stmt], out: &mut Vec<(String, Span)>, depth: usize) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    for stmt in stmts {
        match stmt {
            frontend::Stmt::Let { value, .. } | frontend::Stmt::Assign { value, .. } => {
                collect_calls_in_expr(value, out, depth + 1);
            }
            frontend::Stmt::IndexAssign { index, value, .. } => {
                collect_calls_in_expr(index, out, depth + 1);
                collect_calls_in_expr(value, out, depth + 1);
            }
            frontend::Stmt::While { cond, body, .. } => {
                collect_calls_in_expr(cond, out, depth + 1);
                collect_calls_in_stmts(body, out, depth + 1);
            }
            frontend::Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_calls_in_expr(start, out, depth + 1);
                collect_calls_in_expr(end, out, depth + 1);
                collect_calls_in_stmts(body, out, depth + 1);
            }
            frontend::Stmt::Return { value: Some(v), .. } => {
                collect_calls_in_expr(v, out, depth + 1);
            }
            frontend::Stmt::Expr(e) => collect_calls_in_expr(e, out, depth + 1),
            frontend::Stmt::Return { value: None, .. }
            | frontend::Stmt::Break(_)
            | frontend::Stmt::Continue(_) => {}
        }
    }
}

fn collect_calls_in_fn(f: &frontend::FnDecl) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    for c in &f.contracts {
        collect_calls_in_expr(&c.expr, &mut out, 0);
        if let Some(fb) = &c.fallback {
            collect_calls_in_expr(fb, &mut out, 0);
        }
    }
    collect_calls_in_stmts(&f.body, &mut out, 0);
    out
}

fn call_site_range(
    text: &str,
    callee: &str,
    span: Span,
    encoding: PositionEncoding,
) -> (u32, u32, u32, u32) {
    let index = LineIndex::new(text, encoding);
    let end_byte = span.start_byte.saturating_add(callee.len());
    if text.get(span.start_byte..end_byte) == Some(callee) {
        return index.range(Span::with_bytes(
            span.line,
            span.col,
            span.line,
            span.start_byte,
            end_byte,
        ));
    }
    index.range(span)
}

fn extract_call_hierarchy_target(item: &Json) -> Option<(String, String)> {
    let data = item.get("data");
    let uri = data
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .or_else(|| item.get("uri").and_then(Json::as_str))?;
    let name = data
        .and_then(|d| d.get("name"))
        .and_then(Json::as_str)
        .or_else(|| item.get("name").and_then(Json::as_str))?;
    if uri.is_empty() || name.is_empty() {
        return None;
    }
    Some((uri.to_owned(), name.to_owned()))
}

/// Renders LSP `CallHierarchyItem[]` for `textDocument/prepareCallHierarchy`.
pub fn prepare_call_hierarchy_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(Some(doc), scope);
    let doc_norm = workspace::normalize_path(Path::new(&doc.path));
    let Some((target_path, target_text, meta)) =
        resolve_callable_in_map(ast, &doc_norm, &doc.text, &word, &ws)
    else {
        return Json::Array(Vec::new());
    };
    let uri = ws
        .path_to_uri
        .get(&target_path)
        .cloned()
        .unwrap_or_else(|| workspace::path_to_file_uri(&target_path));
    Json::Array(vec![build_call_hierarchy_item(
        &uri,
        &target_text,
        &meta,
        scope.position_encoding,
    )])
}

/// Renders LSP `CallHierarchyOutgoingCall[]` for `callHierarchy/outgoingCalls`.
pub fn outgoing_calls_in_scope_json(item: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Some((target_uri, target_name)) = extract_call_hierarchy_target(item) else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(None, scope);
    let Some(target_path) = ws.uri_to_path.get(&target_uri).cloned() else {
        return Json::Array(Vec::new());
    };
    let Some(target_text) = ws.sources.get(&target_path) else {
        return Json::Array(Vec::new());
    };
    let Ok(ast) = frontend::parse_module(&target_path.display().to_string(), target_text) else {
        return Json::Array(Vec::new());
    };
    let Some(target_fn) = ast
        .functions
        .iter()
        .chain(ast.impls.iter().flat_map(|im| im.methods.iter()))
        .find(|f| f.name == target_name)
    else {
        return Json::Array(Vec::new());
    };

    type CallRange = (u32, u32, u32, u32);
    let mut grouped: BTreeMap<(String, String), (Json, Vec<CallRange>)> = BTreeMap::new();
    for (raw_callee, call_span) in collect_calls_in_fn(target_fn) {
        let Some((callee_path, callee_text, callee_meta)) =
            resolve_callable_in_map(&ast, &target_path, target_text, &raw_callee, &ws)
        else {
            continue;
        };
        let callee_uri = ws
            .path_to_uri
            .get(&callee_path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(&callee_path));
        let key = (callee_uri.clone(), callee_meta.name.clone());
        if !grouped.contains_key(&key) && grouped.len() >= MAX_CALL_HIERARCHY_RESULTS {
            continue;
        }
        let range = call_site_range(target_text, &raw_callee, call_span, scope.position_encoding);
        let entry = grouped.entry(key).or_insert_with(|| {
            (
                build_call_hierarchy_item(
                    &callee_uri,
                    &callee_text,
                    &callee_meta,
                    scope.position_encoding,
                ),
                Vec::new(),
            )
        });
        if !entry.1.contains(&range) && entry.1.len() < MAX_CALL_HIERARCHY_FROM_RANGES {
            entry.1.push(range);
        }
    }

    Json::Array(
        grouped
            .into_values()
            .map(|(to_item, mut ranges)| {
                ranges.sort_unstable();
                Json::obj([
                    ("to", to_item),
                    (
                        "fromRanges",
                        Json::Array(
                            ranges
                                .into_iter()
                                .map(|(sl, sc, el, ec)| lsp_range_json(sl, sc, el, ec))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect(),
    )
}

/// Renders LSP `CallHierarchyIncomingCall[]` for `callHierarchy/incomingCalls`.
pub fn incoming_calls_in_scope_json(item: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Some((target_uri, target_name)) = extract_call_hierarchy_target(item) else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(None, scope);
    let Some(target_path) = ws.uri_to_path.get(&target_uri).cloned() else {
        return Json::Array(Vec::new());
    };
    let Some(target_text) = ws.sources.get(&target_path) else {
        return Json::Array(Vec::new());
    };
    let Ok(target_ast) = frontend::parse_module(&target_path.display().to_string(), target_text)
    else {
        return Json::Array(Vec::new());
    };
    let Some(target_meta) = find_local_callable(&target_ast, &target_name) else {
        return Json::Array(Vec::new());
    };
    let target_stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_owned);
    let qualified_name = target_stem
        .as_deref()
        .map(|s| format!("{s}::{target_name}"));

    type CallRange = (u32, u32, u32, u32);
    type IncomingKey = (String, usize, usize, String);
    let mut grouped: BTreeMap<IncomingKey, (Json, Vec<CallRange>)> = BTreeMap::new();

    for (caller_path, caller_text) in &ws.sources {
        let Ok(caller_ast) =
            frontend::parse_module(&caller_path.display().to_string(), caller_text)
        else {
            continue;
        };
        let mut accepted = BTreeSet::new();
        if *caller_path == target_path {
            accepted.insert(target_name.clone());
        } else {
            for u in &caller_ast.uses {
                if u.path.last().map(String::as_str) == Some(target_name.as_str())
                    && (u.path.len() < 2
                        || target_stem
                            .as_deref()
                            .is_none_or(|st| u.path[u.path.len() - 2] == st))
                {
                    let local = u
                        .alias
                        .as_deref()
                        .unwrap_or(target_name.as_str())
                        .to_owned();
                    accepted.insert(local);
                }
            }
            if let Some(q) = &qualified_name {
                accepted.insert(q.clone());
            }
            if target_meta.is_pub && find_local_callable(&caller_ast, &target_name).is_none() {
                accepted.insert(target_name.clone());
            }
        }
        if accepted.is_empty() {
            continue;
        }
        let caller_uri = ws
            .path_to_uri
            .get(caller_path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(caller_path));
        for caller_fn in caller_ast
            .functions
            .iter()
            .chain(caller_ast.impls.iter().flat_map(|im| im.methods.iter()))
        {
            let mut ranges = Vec::new();
            for (raw_callee, call_span) in collect_calls_in_fn(caller_fn) {
                if accepted.contains(&raw_callee) {
                    let r = call_site_range(
                        caller_text,
                        &raw_callee,
                        call_span,
                        scope.position_encoding,
                    );
                    if !ranges.contains(&r) && ranges.len() < MAX_CALL_HIERARCHY_FROM_RANGES {
                        ranges.push(r);
                    }
                }
            }
            if ranges.is_empty() {
                continue;
            }
            if grouped.len() >= MAX_CALL_HIERARCHY_RESULTS {
                break;
            }
            let meta = CallableMeta {
                name: caller_fn.name.clone(),
                detail: fn_detail(caller_fn),
                span: caller_fn.span,
                is_pub: caller_fn.is_pub,
            };
            ranges.sort_unstable();
            let key = (
                caller_uri.clone(),
                caller_fn.span.line,
                caller_fn.span.col,
                caller_fn.name.clone(),
            );
            grouped.insert(
                key,
                (
                    build_call_hierarchy_item(
                        &caller_uri,
                        caller_text,
                        &meta,
                        scope.position_encoding,
                    ),
                    ranges,
                ),
            );
        }
        if grouped.len() >= MAX_CALL_HIERARCHY_RESULTS {
            break;
        }
    }

    Json::Array(
        grouped
            .into_values()
            .map(|(from_item, ranges)| {
                Json::obj([
                    ("from", from_item),
                    (
                        "fromRanges",
                        Json::Array(
                            ranges
                                .into_iter()
                                .map(|(sl, sc, el, ec)| lsp_range_json(sl, sc, el, ec))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect(),
    )
}

/// Maximum locations returned by `textDocument/implementation`.
pub const MAX_IMPLEMENTATION_RESULTS: usize = 256;

type LspRangeTuple = (u32, u32, u32, u32);

fn resolve_use_canon_name(ast: &Module, name: &str) -> String {
    for u in &ast.uses {
        if use_matches_item(u, name)
            && let Some(item) = u.path.last()
        {
            return item.clone();
        }
    }
    name.rsplit("::").next().unwrap_or(name).to_owned()
}

/// Renders LSP `Location[]` for `textDocument/implementation` across `open_docs` and `workspace_root`.
pub fn implementation_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
    line0: usize,
    col0: usize,
) -> Json {
    implementation_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: doc.position_encoding,
        },
        line0,
        col0,
    )
}

/// Renders LSP `Location[]` for `textDocument/implementation` across `scope` (including offline depot).
pub fn implementation_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(Some(doc), scope);
    let mut modules: Vec<(String, String, Module)> = Vec::new();
    for (path, text) in &ws.sources {
        let Ok(ast) = frontend::parse_module(&path.display().to_string(), text) else {
            continue;
        };
        let uri = ws
            .path_to_uri
            .get(path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(path));
        modules.push((uri, text.clone(), ast));
    }

    let line1 = line0.saturating_add(1);
    let mut method_targets: Vec<(String, String)> = Vec::new();
    let mut iface_target: Option<String> = None;
    let mut type_target: Option<String> = None;

    if let Some(doc_ast) = &doc.ast {
        for iface in &doc_ast.interfaces {
            let end_line = iface.span.end_line.max(iface.span.line);
            if iface.span.line <= line1
                && line1 <= end_line
                && iface.methods.iter().any(|m| m.name == word)
            {
                method_targets.push((iface.name.clone(), word.clone()));
            }
        }
        if method_targets.is_empty() {
            for im in &doc_ast.impls {
                let end_line = im.span.end_line.max(im.span.line);
                if im.span.line <= line1
                    && line1 <= end_line
                    && im.methods.iter().any(|m| m.name == word)
                {
                    let iface_name = resolve_use_canon_name(doc_ast, &im.interface_name);
                    method_targets.push((iface_name, word.clone()));
                }
            }
        }
        if method_targets.is_empty()
            && receiver_before_dot(&doc.text, line0, col0, doc.position_encoding).is_some()
        {
            for (_, _, m_ast) in &modules {
                for iface in &m_ast.interfaces {
                    if iface.methods.iter().any(|m| m.name == word) {
                        method_targets.push((iface.name.clone(), word.clone()));
                    }
                }
            }
        }
        if method_targets.is_empty() {
            let canon = resolve_use_canon_name(doc_ast, &word);
            let is_iface = modules
                .iter()
                .any(|(_, _, m_ast)| m_ast.interfaces.iter().any(|i| i.name == canon));
            if is_iface {
                iface_target = Some(canon);
            } else {
                let is_nominal = modules.iter().any(|(_, _, m_ast)| {
                    m_ast.structs.iter().any(|s| s.name == canon)
                        || m_ast.enums.iter().any(|e| e.name == canon)
                });
                if is_nominal {
                    type_target = Some(canon);
                }
            }
        }
    }

    let mut hits: Vec<(String, LspRangeTuple)> = Vec::new();
    for (uri, text, m_ast) in &modules {
        let index = LineIndex::new(text, scope.position_encoding);
        for im in &m_ast.impls {
            let im_iface = resolve_use_canon_name(m_ast, &im.interface_name);
            if !method_targets.is_empty() {
                for (ti, tm) in &method_targets {
                    if im_iface == *ti
                        && let Some(m) = im.methods.iter().find(|m| m.name == *tm)
                    {
                        hits.push((uri.clone(), index.range(m.span)));
                    }
                }
            } else if let Some(ti) = &iface_target {
                if im_iface == *ti {
                    hits.push((uri.clone(), index.range(im.span)));
                }
            } else if let Some(tt) = &type_target
                && let Some(im_ty) = extract_named_type(&im.target_ty)
                && resolve_use_canon_name(m_ast, im_ty) == *tt
            {
                hits.push((uri.clone(), index.range(im.span)));
            }
        }
    }

    hits.sort_unstable();
    hits.dedup();
    hits.truncate(MAX_IMPLEMENTATION_RESULTS);
    Json::Array(
        hits.into_iter()
            .map(|(uri, (sl, sc, el, ec))| {
                Json::obj([
                    ("uri", Json::s(uri)),
                    ("range", lsp_range_json(sl, sc, el, ec)),
                ])
            })
            .collect(),
    )
}

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i.saturating_add(1));
        }
    }
    starts
}

fn byte_to_lsp_pos(
    text: &str,
    line_starts: &[usize],
    byte: usize,
    encoding: PositionEncoding,
) -> (u32, u32) {
    let clamped = byte.min(text.len());
    let line_idx = match line_starts.binary_search(&clamped) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let line_start = line_starts.get(line_idx).copied().unwrap_or(0);
    let prefix = text.get(line_start..clamped).unwrap_or("");
    let col = encoding.units(prefix);
    (
        u32::try_from(line_idx).unwrap_or(u32::MAX),
        u32::try_from(col).unwrap_or(u32::MAX),
    )
}

fn collect_delimiter_pairs(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut pairs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            let open_b = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] != b'\n' {
                    i += 2;
                    continue;
                }
                let done = bytes[i] == b'"';
                if done {
                    pairs.push((open_b, i));
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        match b {
            b'(' | b'[' | b'{' => stack.push((b, i)),
            b')' | b']' | b'}' => {
                let want = match b {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(&(top, open_b)) = stack.last()
                    && top == want
                {
                    stack.pop();
                    pairs.push((open_b, i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    pairs
}

fn range_contains(outer: LspRangeTuple, inner: LspRangeTuple) -> bool {
    outer != inner
        && (outer.0, outer.1) <= (inner.0, inner.1)
        && (inner.2, inner.3) <= (outer.2, outer.3)
}

fn range_size_key(r: LspRangeTuple) -> (u32, u32, u32, u32) {
    let lines = r.2.saturating_sub(r.0);
    let cols = if lines == 0 {
        r.3.saturating_sub(r.1)
    } else {
        u32::MAX
    };
    (lines, cols, r.0, r.1)
}

fn build_selection_chain(
    candidates: &mut Vec<LspRangeTuple>,
    seed: LspRangeTuple,
    doc_range: LspRangeTuple,
) -> Json {
    candidates.push(seed);
    candidates.push(doc_range);
    candidates.sort_by_key(|&r| range_size_key(r));
    candidates.dedup();

    let mut chain: Vec<LspRangeTuple> = Vec::new();
    if let Some(&first) = candidates
        .iter()
        .find(|&&r| (r.0, r.1) <= (seed.0, seed.1) && (seed.2, seed.3) <= (r.2, r.3))
    {
        chain.push(first);
    } else {
        chain.push(seed);
    }
    while let Some(&cur) = chain.last() {
        let Some(&next) = candidates.iter().find(|&&cand| range_contains(cand, cur)) else {
            break;
        };
        chain.push(next);
    }
    if chain.last().copied() != Some(doc_range)
        && let Some(&last) = chain.last()
        && range_contains(doc_range, last)
    {
        chain.push(doc_range);
    }

    let mut acc: Option<Json> = None;
    for (sl, sc, el, ec) in chain.into_iter().rev() {
        let mut entries = vec![("range", lsp_range_json(sl, sc, el, ec))];
        if let Some(parent) = acc {
            entries.push(("parent", parent));
        }
        acc = Some(Json::obj(entries));
    }
    acc.unwrap_or_else(|| Json::obj([("range", lsp_range_json(0, 0, doc_range.2, doc_range.3))]))
}

/// Renders LSP `SelectionRange[]` for `textDocument/selectionRange`.
pub fn selection_ranges_json(doc: &DocumentState, positions: &[(usize, usize)]) -> Json {
    let text = doc.text.as_str();
    let enc = doc.position_encoding;
    let index = LineIndex::new(text, enc);
    let doc_end = document_end_position(text, enc);
    let doc_range: LspRangeTuple = (0, 0, doc_end.0, doc_end.1);
    let line_starts = compute_line_starts(text);
    let delim_pairs = collect_delimiter_pairs(text);

    let mut item_spans: Vec<Span> = Vec::new();
    if let Some(ast) = &doc.ast {
        for s in &ast.structs {
            item_spans.push(s.span);
        }
        for e in &ast.enums {
            item_spans.push(e.span);
        }
        for iface in &ast.interfaces {
            item_spans.push(iface.span);
        }
        for c in &ast.consts {
            item_spans.push(c.span);
        }
        for ex in &ast.externs {
            item_spans.push(ex.span);
        }
        for f in &ast.functions {
            item_spans.push(f.span);
        }
        for im in &ast.impls {
            item_spans.push(im.span);
            for m in &im.methods {
                item_spans.push(m.span);
            }
        }
    }

    let mut out = Vec::new();
    for &(line0, col0) in positions.iter().take(MAX_SELECTION_RANGE_POSITIONS) {
        let line_u32 = u32::try_from(line0).unwrap_or(u32::MAX);
        let col_u32 = u32::try_from(col0).unwrap_or(u32::MAX);
        let line_start = line_starts.get(line0).copied().unwrap_or(text.len());
        let line_raw_end = line_starts
            .get(line0.saturating_add(1))
            .map(|&n| n.saturating_sub(1))
            .unwrap_or(text.len());
        let line_end = text
            .get(line_start..line_raw_end)
            .and_then(|s| s.strip_suffix('\r').map(|t| line_start + t.len()))
            .unwrap_or(line_raw_end);
        let line_str = text.get(line_start..line_end).unwrap_or("");
        let at = line_start
            .saturating_add(enc.byte_offset(line_str, col0))
            .min(text.len());

        let mut candidates: Vec<LspRangeTuple> = Vec::new();
        let seed = if let Some((_, sc, ec)) = word_span_at_position(text, line0, col0, enc) {
            let wr = (line_u32, sc, line_u32, ec);
            candidates.push(wr);
            wr
        } else {
            (line_u32, col_u32, line_u32, col_u32)
        };

        for &(open_b, close_b) in &delim_pairs {
            if open_b <= at && at <= close_b {
                let inner_start = open_b.saturating_add(1);
                if inner_start < close_b && inner_start <= at && at <= close_b {
                    let (isl, isc) = byte_to_lsp_pos(text, &line_starts, inner_start, enc);
                    let (iel, iec) = byte_to_lsp_pos(text, &line_starts, close_b, enc);
                    if (isl, isc) <= (iel, iec) {
                        candidates.push((isl, isc, iel, iec));
                    }
                }
                let outer_end = close_b.saturating_add(1).min(text.len());
                let (osl, osc) = byte_to_lsp_pos(text, &line_starts, open_b, enc);
                let (oel, oec) = byte_to_lsp_pos(text, &line_starts, outer_end, enc);
                if (osl, osc) <= (oel, oec) {
                    candidates.push((osl, osc, oel, oec));
                }
            }
        }

        if line_start < line_end {
            let trimmed_start = line_str.len() - line_str.trim_start().len();
            let trimmed_end = line_str.trim_end().len();
            if trimmed_start < trimmed_end {
                let ts_col = u32::try_from(enc.units(line_str.get(..trimmed_start).unwrap_or("")))
                    .unwrap_or(0);
                let te_col = u32::try_from(enc.units(line_str.get(..trimmed_end).unwrap_or("")))
                    .unwrap_or(ts_col);
                if ts_col <= col_u32 && col_u32 <= te_col {
                    candidates.push((line_u32, ts_col, line_u32, te_col));
                }
            }
            let full_line_end_col = u32::try_from(enc.units(line_str)).unwrap_or(0);
            if col_u32 <= full_line_end_col {
                candidates.push((line_u32, 0, line_u32, full_line_end_col));
            }
        }

        for span in &item_spans {
            if span.end_byte > span.start_byte && span.start_byte <= at && at <= span.end_byte {
                let r = index.range(*span);
                if (r.0, r.1) <= (r.2, r.3) {
                    candidates.push(r);
                }
            }
        }

        out.push(build_selection_chain(&mut candidates, seed, doc_range));
    }

    Json::Array(out)
}

/// Maximum links returned by `textDocument/documentLink`.
pub const MAX_DOCUMENT_LINKS: usize = 256;

/// Maximum lenses returned by `textDocument/codeLens`.
pub const MAX_CODE_LENSES: usize = 256;

/// Renders LSP `DocumentLink[]` for `textDocument/documentLink` across `open_docs` and `workspace_root`.
pub fn document_links_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
) -> Json {
    document_links_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: doc.position_encoding,
        },
    )
}

/// Renders LSP `DocumentLink[]` for `use` imports across `scope` (including offline depot).
pub fn document_links_in_scope_json(doc: &DocumentState, scope: WorkspaceScope<'_>) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(Some(doc), scope);
    let index = LineIndex::new(&doc.text, scope.position_encoding);
    let mut links = Vec::new();
    for u in &ast.uses {
        if links.len() >= MAX_DOCUMENT_LINKS {
            break;
        }
        if u.path.len() < 2 {
            continue;
        }
        let Some((target_path, _)) = ws
            .sources
            .iter()
            .find(|(path, _)| path_matches_use_hint(path, u))
        else {
            continue;
        };
        let target_uri = ws
            .path_to_uri
            .get(target_path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(target_path));
        let joined = u.path.join("::");
        let span = if doc
            .text
            .get(u.span.start_byte..u.span.start_byte.saturating_add(joined.len()))
            == Some(joined.as_str())
        {
            Span::with_bytes(
                u.span.line,
                u.span.col,
                u.span.line,
                u.span.start_byte,
                u.span.start_byte.saturating_add(joined.len()),
            )
        } else {
            u.span
        };
        let (sl, sc, el, ec) = index.range(span);
        let tooltip = format!(
            "Open {}",
            target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&joined)
        );
        links.push(Json::obj([
            ("range", lsp_range_json(sl, sc, el, ec)),
            ("target", Json::s(target_uri)),
            ("tooltip", Json::s(tooltip)),
            (
                "data",
                Json::obj([
                    ("uri", Json::s(doc.uri.clone())),
                    ("module", Json::s(joined)),
                ]),
            ),
        ]));
    }
    Json::Array(links)
}

fn path_matches_module_segments(path: &Path, segs: &[&str]) -> bool {
    if segs.len() < 2
        || segs
            .iter()
            .any(|s| s.is_empty() || !s.chars().all(is_ident_char))
    {
        return false;
    }
    let mod_stem = format!("{}.sn", segs[segs.len() - 2]);
    if path.file_name().and_then(|n| n.to_str()) != Some(mod_stem.as_str()) {
        return false;
    }
    if segs.len() >= 3 && !path_has_pkg_component(path, segs[segs.len() - 3]) {
        return false;
    }
    true
}

/// Resolves target URI and exported public item summary for an LSP `documentLink/resolve` request.
pub fn resolve_document_link_in_scope_json(link: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = link.clone() else {
        return link.clone();
    };
    let uri = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_URI_BYTES))
        .map(str::to_owned);
    let module = map
        .get("data")
        .and_then(|d| d.get("module"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_IDENTIFIER_BYTES))
        .map(str::to_owned);
    let (Some(uri), Some(module)) = (uri, module) else {
        return Json::Object(map);
    };
    let origin_doc = scope.open_docs.get(&uri);
    let ws = build_safe_workspace_map(origin_doc, scope);
    let ast_match = origin_doc
        .and_then(|d| d.ast.as_ref())
        .and_then(|ast| ast.uses.iter().find(|u| u.path.join("::") == module))
        .and_then(|u| {
            ws.sources
                .iter()
                .find(|(path, _)| path_matches_use_hint(path, u))
        });
    let resolved = ast_match.or_else(|| {
        let segs: Vec<&str> = module.split("::").collect();
        if segs.len() < 2 || segs.iter().any(|s| s.is_empty()) {
            return None;
        }
        ws.sources
            .iter()
            .find(|(path, _)| path_matches_module_segments(path, &segs))
    });
    let Some((target_path, target_text)) = resolved else {
        return Json::Object(map);
    };
    let target_uri = ws
        .path_to_uri
        .get(target_path)
        .cloned()
        .unwrap_or_else(|| workspace::path_to_file_uri(target_path));
    let filename = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&module);
    let tooltip = if let Ok(target_ast) =
        frontend::parse_module(&target_path.display().to_string(), target_text)
    {
        let pub_count = target_ast.functions.iter().filter(|f| f.is_pub).count()
            + target_ast.structs.iter().filter(|s| s.is_pub).count()
            + target_ast.enums.iter().filter(|e| e.is_pub).count()
            + target_ast.consts.iter().filter(|c| c.is_pub).count()
            + target_ast.interfaces.iter().filter(|i| i.is_pub).count();
        let noun = if pub_count == 1 {
            "pub item"
        } else {
            "pub items"
        };
        format!("Open {filename} ({pub_count} {noun})")
    } else {
        format!("Open {filename}")
    };
    map.insert("target".to_owned(), Json::s(target_uri));
    map.insert(
        "tooltip".to_owned(),
        Json::s(scrub::scrub_secret_text(&tooltip)),
    );
    Json::Object(map)
}

/// Renders LSP `CodeLens[]` for `textDocument/codeLens` across `open_docs` and `workspace_root`.
pub fn code_lens_json(
    doc: &DocumentState,
    open_docs: &BTreeMap<String, DocumentState>,
    workspace_root: Option<&Path>,
) -> Json {
    code_lens_in_scope_json(
        doc,
        WorkspaceScope {
            open_docs,
            workspace_root,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: doc.position_encoding,
        },
    )
}

/// Renders LSP `CodeLens[]` showing caller and implementation counts across `scope`.
pub fn code_lens_in_scope_json(doc: &DocumentState, scope: WorkspaceScope<'_>) -> Json {
    let Some(doc_ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let ws = build_safe_workspace_map(Some(doc), scope);
    let doc_norm = workspace::normalize_path(Path::new(&doc.path));
    let doc_stem = doc_norm
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_owned);
    let index = LineIndex::new(&doc.text, scope.position_encoding);

    let mut parsed: Vec<(PathBuf, Module)> = Vec::new();
    for (path, text) in &ws.sources {
        if let Ok(ast) = frontend::parse_module(&path.display().to_string(), text) {
            parsed.push((path.clone(), ast));
        }
    }

    let mut iface_impl_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut type_impl_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, m_ast) in &parsed {
        for im in &m_ast.impls {
            let iface_canon = resolve_use_canon_name(m_ast, &im.interface_name);
            *iface_impl_counts.entry(iface_canon).or_insert(0) += 1;
            if let Some(t) = extract_named_type(&im.target_ty) {
                let type_canon = resolve_use_canon_name(m_ast, t);
                *type_impl_counts.entry(type_canon).or_insert(0) += 1;
            }
        }
    }

    let mut caller_entries: Vec<(&PathBuf, &Module, BTreeSet<String>)> = Vec::new();
    for (caller_path, caller_ast) in &parsed {
        for caller_fn in caller_ast
            .functions
            .iter()
            .chain(caller_ast.impls.iter().flat_map(|im| im.methods.iter()))
        {
            let called: BTreeSet<String> = collect_calls_in_fn(caller_fn)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            if !called.is_empty() {
                caller_entries.push((caller_path, caller_ast, called));
            }
        }
    }

    let count_callers = |target_name: &str, is_pub: bool| -> usize {
        let qualified = doc_stem.as_deref().map(|s| format!("{s}::{target_name}"));
        let mut count = 0usize;
        for (caller_path, caller_ast, called) in &caller_entries {
            if **caller_path == doc_norm {
                if called.contains(target_name) {
                    count += 1;
                }
                continue;
            }
            let mut matched = false;
            for u in &caller_ast.uses {
                if u.path.last().map(String::as_str) == Some(target_name)
                    && (u.path.len() < 2
                        || doc_stem
                            .as_deref()
                            .is_none_or(|st| u.path[u.path.len() - 2] == st))
                {
                    let local = u.alias.as_deref().unwrap_or(target_name);
                    if called.contains(local) {
                        matched = true;
                        break;
                    }
                }
            }
            if !matched && let Some(q) = &qualified {
                matched = called.contains(q);
            }
            if !matched && is_pub && find_local_callable(caller_ast, target_name).is_none() {
                matched = called.contains(target_name);
            }
            if matched {
                count += 1;
            }
        }
        count
    };

    let mut lenses: Vec<((u32, u32, String), Json)> = Vec::new();
    let push_impl_lens =
        |out: &mut Vec<((u32, u32, String), Json)>, name: &str, span: Span, count: usize| {
            let title = if count == 1 {
                "1 implementation".to_owned()
            } else {
                format!("{count} implementations")
            };
            let (sl, sc, el, ec) = index.range(span);
            let name_len = u32::try_from(name.len()).unwrap_or(0);
            let end_col = if el == sl {
                sc.saturating_add(name_len).min(ec)
            } else {
                sc.saturating_add(name_len)
            };
            let lens = Json::obj([
                ("range", lsp_range_json(sl, sc, sl, end_col)),
                (
                    "command",
                    Json::obj([
                        ("title", Json::s(title.clone())),
                        ("command", Json::s("sn-lsp.showImplementations")),
                        (
                            "arguments",
                            Json::Array(vec![
                                Json::s(doc.uri.clone()),
                                Json::obj([
                                    ("line", Json::Number(i64::from(sl))),
                                    ("character", Json::Number(i64::from(sc))),
                                ]),
                            ]),
                        ),
                    ]),
                ),
                (
                    "data",
                    Json::obj([
                        ("uri", Json::s(doc.uri.clone())),
                        ("name", Json::s(name.to_owned())),
                        ("kind", Json::s("impls")),
                    ]),
                ),
            ]);
            out.push(((sl, sc, title), lens));
        };

    for iface in &doc_ast.interfaces {
        let count = iface_impl_counts.get(&iface.name).copied().unwrap_or(0);
        push_impl_lens(&mut lenses, &iface.name, iface.span, count);
    }
    for s in &doc_ast.structs {
        let count = type_impl_counts.get(&s.name).copied().unwrap_or(0);
        if count > 0 {
            push_impl_lens(&mut lenses, &s.name, s.span, count);
        }
    }
    for e in &doc_ast.enums {
        let count = type_impl_counts.get(&e.name).copied().unwrap_or(0);
        if count > 0 {
            push_impl_lens(&mut lenses, &e.name, e.span, count);
        }
    }
    for f in doc_ast
        .functions
        .iter()
        .chain(doc_ast.impls.iter().flat_map(|im| im.methods.iter()))
    {
        let count = count_callers(&f.name, f.is_pub);
        let title = if count == 1 {
            "1 caller".to_owned()
        } else {
            format!("{count} callers")
        };
        let (ssl, ssc, sel, sec) =
            callable_selection_range(&doc.text, &f.name, f.span, scope.position_encoding);
        let lens = Json::obj([
            ("range", lsp_range_json(ssl, ssc, sel, sec)),
            (
                "command",
                Json::obj([
                    ("title", Json::s(title.clone())),
                    ("command", Json::s("sn-lsp.showReferences")),
                    (
                        "arguments",
                        Json::Array(vec![
                            Json::s(doc.uri.clone()),
                            Json::obj([
                                ("line", Json::Number(i64::from(ssl))),
                                ("character", Json::Number(i64::from(ssc))),
                            ]),
                        ]),
                    ),
                ]),
            ),
            (
                "data",
                Json::obj([
                    ("uri", Json::s(doc.uri.clone())),
                    ("name", Json::s(f.name.clone())),
                    ("kind", Json::s("callers")),
                ]),
            ),
        ]);
        lenses.push(((ssl, ssc, title), lens));
    }

    lenses.sort_by(|a, b| a.0.cmp(&b.0));
    lenses.truncate(MAX_CODE_LENSES);
    Json::Array(lenses.into_iter().map(|(_, lens)| lens).collect())
}

/// Recomputes fresh command metadata for an LSP `codeLens/resolve` request.
pub fn resolve_code_lens_in_scope_json(lens: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Json::Object(mut map) = lens.clone() else {
        return lens.clone();
    };
    let uri = map
        .get("data")
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_URI_BYTES))
        .map(str::to_owned);
    let name = map
        .get("data")
        .and_then(|d| d.get("name"))
        .and_then(Json::as_str)
        .filter(|s| is_safe_resolve_str(s, MAX_RESOLVE_IDENTIFIER_BYTES))
        .map(str::to_owned);
    let kind = map
        .get("data")
        .and_then(|d| d.get("kind"))
        .and_then(Json::as_str)
        .filter(|k| matches!(*k, "impls" | "callers"))
        .map(str::to_owned);
    let (Some(uri), Some(name), Some(kind)) = (uri, name, kind) else {
        return Json::Object(map);
    };
    let Some(doc) = scope.open_docs.get(&uri) else {
        return Json::Object(map);
    };
    let fresh = code_lens_in_scope_json(doc, scope);
    let Some(items) = fresh.as_array() else {
        return Json::Object(map);
    };
    let req_line = map
        .get("range")
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64);
    let matches_data = |item: &Json| -> bool {
        item.get("data")
            .and_then(|d| d.get("name"))
            .and_then(Json::as_str)
            == Some(name.as_str())
            && item
                .get("data")
                .and_then(|d| d.get("kind"))
                .and_then(Json::as_str)
                == Some(kind.as_str())
    };
    let matched = req_line
        .and_then(|line| {
            items.iter().find(|item| {
                matches_data(item)
                    && item
                        .get("range")
                        .and_then(|r| r.get("start"))
                        .and_then(|s| s.get("line"))
                        .and_then(Json::as_i64)
                        == Some(line)
            })
        })
        .or_else(|| items.iter().find(|item| matches_data(item)));
    if let Some(found) = matched {
        if let Some(cmd) = found.get("command") {
            map.insert("command".to_owned(), cmd.clone());
        }
        if !map.contains_key("range")
            && let Some(range) = found.get("range")
        {
            map.insert("range".to_owned(), range.clone());
        }
    }
    Json::Object(map)
}

/// Maximum linked ranges returned by `textDocument/linkedEditingRange`.
pub const MAX_LINKED_EDITING_RANGES: usize = 256;

fn collect_binding_names_expr(expr: &frontend::Expr, out: &mut BTreeSet<String>, depth: usize) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    match expr {
        frontend::Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_binding_names_expr(cond, out, depth + 1);
            collect_binding_names_stmts(then_body, out, depth + 1);
            collect_binding_names_stmts(else_body, out, depth + 1);
        }
        frontend::Expr::Loop { body, .. } => {
            collect_binding_names_stmts(body, out, depth + 1);
        }
        frontend::Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_binding_names_expr(scrutinee, out, depth + 1);
            for arm in arms {
                if let Some(b) = &arm.binding {
                    out.insert(b.clone());
                }
                collect_binding_names_expr(&arm.expr, out, depth + 1);
            }
        }
        frontend::Expr::Call { args, .. } | frontend::Expr::ArrayLit(args, _) => {
            for a in args {
                collect_binding_names_expr(a, out, depth + 1);
            }
        }
        frontend::Expr::MethodCall { receiver, args, .. } => {
            collect_binding_names_expr(receiver, out, depth + 1);
            for a in args {
                collect_binding_names_expr(a, out, depth + 1);
            }
        }
        frontend::Expr::Field { target, .. }
        | frontend::Expr::Borrow { target, .. }
        | frontend::Expr::Try(target, _)
        | frontend::Expr::ArrayRepeat { value: target, .. }
        | frontend::Expr::Unary { expr: target, .. } => {
            collect_binding_names_expr(target, out, depth + 1);
        }
        frontend::Expr::Index { target, index, .. } => {
            collect_binding_names_expr(target, out, depth + 1);
            collect_binding_names_expr(index, out, depth + 1);
        }
        frontend::Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_binding_names_expr(v, out, depth + 1);
            }
        }
        frontend::Expr::Bin { lhs, rhs, .. } => {
            collect_binding_names_expr(lhs, out, depth + 1);
            collect_binding_names_expr(rhs, out, depth + 1);
        }
        frontend::Expr::Int(_, _)
        | frontend::Expr::Bool(_, _)
        | frontend::Expr::Str(_, _)
        | frontend::Expr::Ident(_, _) => {}
    }
}

fn collect_binding_names_stmts(stmts: &[frontend::Stmt], out: &mut BTreeSet<String>, depth: usize) {
    if depth >= MAX_AST_WALK_DEPTH {
        return;
    }
    for stmt in stmts {
        match stmt {
            frontend::Stmt::Let { name, value, .. } => {
                out.insert(name.clone());
                collect_binding_names_expr(value, out, depth + 1);
            }
            frontend::Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                out.insert(var.clone());
                collect_binding_names_expr(start, out, depth + 1);
                collect_binding_names_expr(end, out, depth + 1);
                collect_binding_names_stmts(body, out, depth + 1);
            }
            frontend::Stmt::While { cond, body, .. } => {
                collect_binding_names_expr(cond, out, depth + 1);
                collect_binding_names_stmts(body, out, depth + 1);
            }
            frontend::Stmt::Assign { value, .. } => {
                collect_binding_names_expr(value, out, depth + 1);
            }
            frontend::Stmt::IndexAssign { index, value, .. } => {
                collect_binding_names_expr(index, out, depth + 1);
                collect_binding_names_expr(value, out, depth + 1);
            }
            frontend::Stmt::Return { value: Some(v), .. } => {
                collect_binding_names_expr(v, out, depth + 1);
            }
            frontend::Stmt::Expr(e) => {
                collect_binding_names_expr(e, out, depth + 1);
            }
            frontend::Stmt::Return { value: None, .. }
            | frontend::Stmt::Break(_)
            | frontend::Stmt::Continue(_) => {}
        }
    }
}

fn preceded_by_dot_or_coloncolon(bytes: &[u8], start: usize) -> bool {
    let mut i = start;
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    if bytes[i - 1] == b'.' {
        return true;
    }
    bytes[i - 1] == b':' && i >= 2 && bytes[i - 2] == b':'
}

/// Renders LSP `LinkedEditingRanges | null` for function-local bindings at `(line0, col0)`.
pub fn linked_editing_ranges_json(doc: &DocumentState, line0: usize, col0: usize) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Null;
    };
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    if !is_valid_rename_ident(&word) {
        return Json::Null;
    }
    let Some(enclosing_fn) = find_enclosing_fn(ast, line0) else {
        return Json::Null;
    };
    let mut bindings = BTreeSet::new();
    for p in &enclosing_fn.params {
        bindings.insert(p.name.clone());
    }
    collect_binding_names_stmts(&enclosing_fn.body, &mut bindings, 0);
    if !bindings.contains(&word) {
        return Json::Null;
    }

    let bytes = doc.text.as_bytes();
    let line_u32 = match u32::try_from(line0) {
        Ok(v) => v,
        Err(_) => return Json::Null,
    };
    let col_u32 = match u32::try_from(col0) {
        Ok(v) => v,
        Err(_) => return Json::Null,
    };
    let mut ranges = Vec::new();
    let mut cursor_included = false;
    for (range, start, end) in find_ident_occurrence_bytes(&doc.text, &word, doc.position_encoding)
    {
        if start < enclosing_fn.span.start_byte || end > enclosing_fn.span.end_byte {
            continue;
        }
        if preceded_by_dot_or_coloncolon(bytes, start) {
            continue;
        }
        if range.0 == line_u32 && range.1 <= col_u32 && col_u32 <= range.3 {
            cursor_included = true;
        }
        ranges.push(range);
        if ranges.len() > MAX_LINKED_EDITING_RANGES {
            return Json::Null;
        }
    }
    if !cursor_included || ranges.is_empty() {
        return Json::Null;
    }
    Json::obj([
        (
            "ranges",
            Json::Array(
                ranges
                    .into_iter()
                    .map(|(sl, sc, el, ec)| lsp_range_json(sl, sc, el, ec))
                    .collect(),
            ),
        ),
        ("wordPattern", Json::s("[A-Za-z_][A-Za-z0-9_]*")),
    ])
}

/// Maximum items returned by `typeHierarchy/supertypes` or `typeHierarchy/subtypes`.
pub const MAX_TYPE_HIERARCHY_RESULTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TypeDeclKind {
    Interface,
    Struct,
    Enum,
}

impl TypeDeclKind {
    const fn lsp_symbol_kind(self) -> i64 {
        match self {
            Self::Interface => 11,
            Self::Struct => 23,
            Self::Enum => 10,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Interface => "interface",
            Self::Struct => "struct",
            Self::Enum => "enum",
        }
    }

    fn from_kind_str(s: &str) -> Option<Self> {
        match s {
            "interface" => Some(Self::Interface),
            "struct" => Some(Self::Struct),
            "enum" => Some(Self::Enum),
            _ => None,
        }
    }

    const fn from_symbol_kind(kind: i64) -> Option<Self> {
        match kind {
            11 => Some(Self::Interface),
            23 => Some(Self::Struct),
            10 => Some(Self::Enum),
            _ => None,
        }
    }
}

fn find_keyword_name_on_line(
    line: &str,
    keyword: &str,
    name: &str,
    encoding: PositionEncoding,
) -> Option<(u32, u32)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut saw_kw = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let step = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += 1 + step;
                    continue;
                }
                let step = line[i..].chars().next().map_or(1, char::len_utf8);
                let done = bytes[i] == b'"';
                i += step;
                if done {
                    break;
                }
            }
            continue;
        }
        if is_ident_char(char::from(b)) {
            let start = i;
            while i < bytes.len() && is_ident_char(char::from(bytes[i])) {
                i += 1;
            }
            let tok = line.get(start..i)?;
            if saw_kw {
                if tok == name {
                    let sc = u32::try_from(encoding.units(line.get(..start)?)).ok()?;
                    let ec = sc.saturating_add(u32::try_from(encoding.units(tok)).ok()?);
                    return Some((sc, ec));
                }
                saw_kw = false;
            } else if tok == keyword {
                saw_kw = true;
            }
            continue;
        }
        let step = line[i..].chars().next().map_or(1, char::len_utf8);
        i += step;
    }
    None
}

fn decl_selection_range(
    text: &str,
    keyword: &str,
    name: &str,
    span: Span,
    encoding: PositionEncoding,
) -> (u32, u32, u32, u32) {
    let full = LineIndex::new(text, encoding).range(span);
    let (sl, sc, el, ec) = full;
    let max_line = (sl.saturating_add(2)).min(el);
    let mut line_no = sl;
    while line_no <= max_line {
        if let Some(line) = text.lines().nth(line_no as usize)
            && let Some((tok_sc, tok_ec)) = find_keyword_name_on_line(line, keyword, name, encoding)
            && (line_no, tok_sc) >= (sl, sc)
            && (line_no, tok_ec) <= (el, ec)
        {
            return (line_no, tok_sc, line_no, tok_ec);
        }
        line_no = line_no.saturating_add(1);
    }
    full
}

fn build_type_hierarchy_item(
    uri: &str,
    text: &str,
    kind: TypeDeclKind,
    name: &str,
    span: Span,
    encoding: PositionEncoding,
) -> Json {
    let (sl, sc, el, ec) = LineIndex::new(text, encoding).range(span);
    let (ssl, ssc, sel, sec) = decl_selection_range(text, kind.as_str(), name, span, encoding);
    Json::obj([
        ("name", Json::s(name)),
        ("kind", Json::Number(kind.lsp_symbol_kind())),
        ("detail", Json::s(kind.as_str())),
        ("uri", Json::s(uri)),
        ("range", lsp_range_json(sl, sc, el, ec)),
        ("selectionRange", lsp_range_json(ssl, ssc, sel, sec)),
        (
            "data",
            Json::obj([
                ("uri", Json::s(uri)),
                ("name", Json::s(name)),
                ("kind", Json::s(kind.as_str())),
            ]),
        ),
    ])
}

fn extract_type_hierarchy_target(item: &Json) -> Option<(String, String, Option<TypeDeclKind>)> {
    let data = item.get("data");
    let uri = data
        .and_then(|d| d.get("uri"))
        .and_then(Json::as_str)
        .or_else(|| item.get("uri").and_then(Json::as_str))?;
    let name = data
        .and_then(|d| d.get("name"))
        .and_then(Json::as_str)
        .or_else(|| item.get("name").and_then(Json::as_str))?;
    if uri.is_empty() || name.is_empty() {
        return None;
    }
    let kind = data
        .and_then(|d| d.get("kind"))
        .and_then(Json::as_str)
        .and_then(TypeDeclKind::from_kind_str)
        .or_else(|| {
            item.get("kind")
                .and_then(Json::as_i64)
                .and_then(TypeDeclKind::from_symbol_kind)
        });
    Some((uri.to_owned(), name.to_owned(), kind))
}

fn parse_workspace_modules(ws: &SafeWorkspaceMap) -> Vec<(String, String, Module)> {
    let mut modules = Vec::new();
    for (path, text) in &ws.sources {
        let Ok(ast) = frontend::parse_module(&path.display().to_string(), text) else {
            continue;
        };
        let uri = ws
            .path_to_uri
            .get(path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(path));
        modules.push((uri, text.clone(), ast));
    }
    modules
}

fn find_type_decl_in_module(
    ast: &Module,
    name: &str,
    expected: Option<TypeDeclKind>,
) -> Option<(TypeDeclKind, Span)> {
    if matches!(expected, None | Some(TypeDeclKind::Interface))
        && let Some(iface) = ast.interfaces.iter().find(|i| i.name == name)
    {
        return Some((TypeDeclKind::Interface, iface.span));
    }
    if matches!(expected, None | Some(TypeDeclKind::Struct))
        && let Some(s) = ast.structs.iter().find(|s| s.name == name)
    {
        return Some((TypeDeclKind::Struct, s.span));
    }
    if matches!(expected, None | Some(TypeDeclKind::Enum))
        && let Some(e) = ast.enums.iter().find(|e| e.name == name)
    {
        return Some((TypeDeclKind::Enum, e.span));
    }
    None
}

/// Renders LSP `TypeHierarchyItem[]` for `textDocument/prepareTypeHierarchy`.
pub fn prepare_type_hierarchy_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(ast) = &doc.ast else {
        return Json::Array(Vec::new());
    };
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    let canon = resolve_use_canon_name(ast, &word);
    if let Some((kind, span)) = find_type_decl_in_module(ast, &canon, None) {
        return Json::Array(vec![build_type_hierarchy_item(
            &doc.uri,
            &doc.text,
            kind,
            &canon,
            span,
            scope.position_encoding,
        )]);
    }
    let ws = build_safe_workspace_map(Some(doc), scope);
    let modules = parse_workspace_modules(&ws);
    for (uri, text, m_ast) in &modules {
        if let Some((kind, span)) = find_type_decl_in_module(m_ast, &canon, None) {
            return Json::Array(vec![build_type_hierarchy_item(
                uri,
                text,
                kind,
                &canon,
                span,
                scope.position_encoding,
            )]);
        }
    }
    Json::Array(Vec::new())
}

/// Renders LSP `TypeHierarchyItem[]` for `typeHierarchy/supertypes` (interfaces implemented by a type).
pub fn type_hierarchy_supertypes_in_scope_json(item: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Some((target_uri, target_name, maybe_kind)) = extract_type_hierarchy_target(item) else {
        return Json::Array(Vec::new());
    };
    if maybe_kind == Some(TypeDeclKind::Interface) {
        return Json::Array(Vec::new());
    }
    let ws = build_safe_workspace_map(None, scope);
    if !ws.uri_to_path.contains_key(&target_uri) {
        return Json::Array(Vec::new());
    }
    let modules = parse_workspace_modules(&ws);
    let exists_as_nominal = modules.iter().any(|(uri, _, m_ast)| {
        uri == &target_uri
            && (matches!(maybe_kind, None | Some(TypeDeclKind::Struct))
                && m_ast.structs.iter().any(|s| s.name == target_name)
                || matches!(maybe_kind, None | Some(TypeDeclKind::Enum))
                    && m_ast.enums.iter().any(|e| e.name == target_name))
    });
    if !exists_as_nominal {
        return Json::Array(Vec::new());
    }

    let mut found: BTreeMap<(String, String, usize), Json> = BTreeMap::new();
    for (_, _, m_ast) in &modules {
        for im in &m_ast.impls {
            let Some(im_ty) = extract_named_type(&im.target_ty) else {
                continue;
            };
            if resolve_use_canon_name(m_ast, im_ty) != target_name {
                continue;
            }
            let iface_name = resolve_use_canon_name(m_ast, &im.interface_name);
            for (iface_uri, iface_text, iface_ast) in &modules {
                if let Some((TypeDeclKind::Interface, span)) =
                    find_type_decl_in_module(iface_ast, &iface_name, Some(TypeDeclKind::Interface))
                {
                    let key = (iface_name.clone(), iface_uri.clone(), span.start_byte);
                    if !found.contains_key(&key) && found.len() >= MAX_TYPE_HIERARCHY_RESULTS {
                        continue;
                    }
                    found.entry(key).or_insert_with(|| {
                        build_type_hierarchy_item(
                            iface_uri,
                            iface_text,
                            TypeDeclKind::Interface,
                            &iface_name,
                            span,
                            scope.position_encoding,
                        )
                    });
                }
            }
        }
    }
    Json::Array(found.into_values().collect())
}

/// Renders LSP `TypeHierarchyItem[]` for `typeHierarchy/subtypes` (types implementing an interface).
pub fn type_hierarchy_subtypes_in_scope_json(item: &Json, scope: WorkspaceScope<'_>) -> Json {
    let Some((target_uri, target_name, maybe_kind)) = extract_type_hierarchy_target(item) else {
        return Json::Array(Vec::new());
    };
    if matches!(maybe_kind, Some(TypeDeclKind::Struct | TypeDeclKind::Enum)) {
        return Json::Array(Vec::new());
    }
    let ws = build_safe_workspace_map(None, scope);
    if !ws.uri_to_path.contains_key(&target_uri) {
        return Json::Array(Vec::new());
    }
    let modules = parse_workspace_modules(&ws);
    let exists_as_iface = modules.iter().any(|(uri, _, m_ast)| {
        uri == &target_uri && m_ast.interfaces.iter().any(|i| i.name == target_name)
    });
    if !exists_as_iface {
        return Json::Array(Vec::new());
    }

    let mut found: BTreeMap<(String, String, usize), Json> = BTreeMap::new();
    for (_, _, m_ast) in &modules {
        for im in &m_ast.impls {
            if resolve_use_canon_name(m_ast, &im.interface_name) != target_name {
                continue;
            }
            let Some(im_ty) = extract_named_type(&im.target_ty) else {
                continue;
            };
            let type_name = resolve_use_canon_name(m_ast, im_ty);
            for (ty_uri, ty_text, ty_ast) in &modules {
                let decl = find_type_decl_in_module(ty_ast, &type_name, Some(TypeDeclKind::Struct))
                    .or_else(|| {
                        find_type_decl_in_module(ty_ast, &type_name, Some(TypeDeclKind::Enum))
                    });
                if let Some((kind, span)) = decl {
                    let key = (type_name.clone(), ty_uri.clone(), span.start_byte);
                    if !found.contains_key(&key) && found.len() >= MAX_TYPE_HIERARCHY_RESULTS {
                        continue;
                    }
                    found.entry(key).or_insert_with(|| {
                        build_type_hierarchy_item(
                            ty_uri,
                            ty_text,
                            kind,
                            &type_name,
                            span,
                            scope.position_encoding,
                        )
                    });
                }
            }
        }
    }
    Json::Array(found.into_values().collect())
}

fn find_interface_method_location(
    doc: &DocumentState,
    modules: &[(String, String, Module)],
    iface_name: &str,
    method_name: &str,
    encoding: PositionEncoding,
) -> Option<Json> {
    if let Some(ast) = &doc.ast
        && let Some(iface) = ast.interfaces.iter().find(|i| i.name == iface_name)
        && let Some(method) = iface.methods.iter().find(|m| m.name == method_name)
    {
        let (sl, sc, el, ec) = span_to_lsp_range(&doc.text, method.span, encoding);
        return Some(Json::obj([
            ("uri", Json::s(doc.uri.clone())),
            ("range", lsp_range_json(sl, sc, el, ec)),
        ]));
    }
    for (uri, text, m_ast) in modules {
        if let Some(iface) = m_ast.interfaces.iter().find(|i| i.name == iface_name)
            && let Some(method) = iface.methods.iter().find(|m| m.name == method_name)
        {
            let (sl, sc, el, ec) = span_to_lsp_range(text, method.span, encoding);
            return Some(Json::obj([
                ("uri", Json::s(uri.clone())),
                ("range", lsp_range_json(sl, sc, el, ec)),
            ]));
        }
    }
    None
}

/// Renders LSP `Location | null` for `textDocument/declaration`.
///
/// Jumps from `impl` methods and dot-method calls to the declaring `interface` method,
/// falling back to `definition_in_scope_json` for all other symbols.
pub fn declaration_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Null;
    };
    if let Some(ast) = &doc.ast {
        let ws = build_safe_workspace_map(Some(doc), scope);
        let modules = parse_workspace_modules(&ws);
        let line1 = line0.saturating_add(1);

        // Check 1: cursor inside an `impl` block on one of its methods.
        for im in &ast.impls {
            let end_line = im.span.end_line.max(im.span.line);
            if im.span.line <= line1
                && line1 <= end_line
                && im.methods.iter().any(|m| m.name == word)
            {
                let iface_name = resolve_use_canon_name(ast, &im.interface_name);
                if let Some(loc) = find_interface_method_location(
                    doc,
                    &modules,
                    &iface_name,
                    &word,
                    scope.position_encoding,
                ) {
                    return loc;
                }
            }
        }

        // Check 2: dot-method call `<recv>.<method>`.
        if let Some(recv) = receiver_before_dot(&doc.text, line0, col0, doc.position_encoding)
            && let Some(enclosing_fn) = find_enclosing_fn(ast, line0)
        {
            let mut locals = BTreeMap::new();
            for p in &enclosing_fn.params {
                if let Some(tname) = extract_named_type(&p.ty) {
                    locals.insert(p.name.clone(), tname.to_owned());
                }
            }
            collect_stmt_local_types(&enclosing_fn.body, ast, &ws.sources, &mut locals, 0);
            if let Some(raw_ty) = locals.get(&recv) {
                let canon_ty = resolve_use_canon_name(ast, raw_ty);
                for (_, _, m_ast) in &modules {
                    for im in &m_ast.impls {
                        let Some(im_ty) = extract_named_type(&im.target_ty) else {
                            continue;
                        };
                        if resolve_use_canon_name(m_ast, im_ty) == canon_ty
                            && im.methods.iter().any(|m| m.name == word)
                        {
                            let iface_name = resolve_use_canon_name(m_ast, &im.interface_name);
                            if let Some(loc) = find_interface_method_location(
                                doc,
                                &modules,
                                &iface_name,
                                &word,
                                scope.position_encoding,
                            ) {
                                return loc;
                            }
                        }
                    }
                }
            }
        }
    }
    definition_in_scope_json(doc, scope, line0, col0)
}

/// Computes `WorkspaceEdit` rewriting `use` imports and qualified module paths for `workspace/willRenameFiles`.
pub fn will_rename_files_in_scope_json(
    renames: &[(String, String)],
    scope: WorkspaceScope<'_>,
) -> Json {
    let valid_renames: Vec<(PathBuf, String, String)> = renames
        .iter()
        .filter_map(|(old_uri, new_uri)| {
            let old_raw = uri_to_path(old_uri);
            let new_raw = uri_to_path(new_uri);
            if !old_raw.ends_with(".sn") || !new_raw.ends_with(".sn") {
                return None;
            }
            let old_path = workspace::normalize_path(Path::new(&old_raw));
            let new_path = workspace::normalize_path(Path::new(&new_raw));
            let old_stem = old_path.file_stem()?.to_str()?.to_owned();
            let new_stem = new_path.file_stem()?.to_str()?.to_owned();
            if old_stem == new_stem
                || !is_valid_rename_ident(&old_stem)
                || !is_valid_rename_ident(&new_stem)
            {
                return None;
            }
            Some((old_path, old_stem, new_stem))
        })
        .collect();
    if valid_renames.is_empty() {
        return Json::Null;
    }

    let ws = build_safe_workspace_map(None, scope);
    let mut changes: BTreeMap<String, Json> = BTreeMap::new();
    let mut total_edits = 0usize;

    for (file_path, text) in &ws.sources {
        let Ok(ast) = frontend::parse_module(&file_path.display().to_string(), text) else {
            continue;
        };
        let index = LineIndex::new(text, scope.position_encoding);
        let file_manifest =
            workspace::find_package_manifest(file_path).map(|m| workspace::normalize_path(&m));
        let mut seen_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut file_edits: Vec<(usize, Json)> = Vec::new();

        for (old_norm, old_stem, new_stem) in &valid_renames {
            let mut has_matching_use = false;
            for u in &ast.uses {
                if u.path.len() < 2 || !path_matches_use_hint(old_norm, u) {
                    continue;
                }
                has_matching_use = true;
                let prefix_segs = &u.path[..u.path.len() - 2];
                let prefix_bytes: usize =
                    prefix_segs.iter().map(|s| s.len().saturating_add(2)).sum();
                let seg_start = u.span.start_byte.saturating_add(prefix_bytes);
                let seg_end = seg_start.saturating_add(old_stem.len());
                if text.get(seg_start..seg_end) == Some(old_stem.as_str())
                    && seen_spans.insert((seg_start, seg_end))
                {
                    let seg_span =
                        Span::with_bytes(u.span.line, u.span.col, u.span.line, seg_start, seg_end);
                    let (sl, sc, el, ec) = index.range(seg_span);
                    file_edits.push((
                        seg_start,
                        Json::obj([
                            ("range", lsp_range_json(sl, sc, el, ec)),
                            ("newText", Json::s(new_stem.clone())),
                        ]),
                    ));
                }
            }
            let same_dir = file_path.parent().is_some() && file_path.parent() == old_norm.parent();
            let same_pkg = file_manifest.is_some()
                && file_manifest
                    == workspace::find_package_manifest(old_norm)
                        .map(|m| workspace::normalize_path(&m));
            if has_matching_use || same_dir || same_pkg {
                let bytes = text.as_bytes();
                for (range, start, end) in
                    find_ident_occurrence_bytes(text, old_stem, scope.position_encoding)
                {
                    let followed_by_sep = bytes.get(end..end.saturating_add(2)) == Some(b"::");
                    let preceded_by_sep = start >= 2 && bytes.get(start - 2..start) == Some(b"::");
                    if followed_by_sep && !preceded_by_sep && seen_spans.insert((start, end)) {
                        file_edits.push((
                            start,
                            Json::obj([
                                ("range", lsp_range_json(range.0, range.1, range.2, range.3)),
                                ("newText", Json::s(new_stem.clone())),
                            ]),
                        ));
                    }
                }
            }
        }

        if file_edits.is_empty() {
            continue;
        }
        total_edits = total_edits.saturating_add(file_edits.len());
        if total_edits > MAX_OCCURRENCE_RESULTS {
            return Json::Null;
        }
        file_edits.sort_by_key(|(start, _)| *start);
        let file_uri = ws
            .path_to_uri
            .get(file_path)
            .cloned()
            .unwrap_or_else(|| workspace::path_to_file_uri(file_path));
        changes.insert(
            file_uri,
            Json::Array(file_edits.into_iter().map(|(_, edit)| edit).collect()),
        );
    }

    if changes.is_empty() {
        Json::Null
    } else {
        Json::obj([("changes", Json::Object(changes))])
    }
}

fn package_name_for_path(path: &Path) -> String {
    workspace::find_package_manifest(path)
        .and_then(|manifest| read_regular_text_capped(&manifest, MAX_ANALYSIS_FILE_BYTES))
        .and_then(|raw| pkg::parse_manifest(&raw).ok())
        .map(|m| m.name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "local".to_owned())
}

fn module_stem_for_path(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("main")
        .to_owned()
}

fn moniker_json(identifier: String, unique: &str, kind: &str) -> Json {
    Json::obj([
        ("scheme", Json::s("shulni")),
        ("identifier", Json::s(scrub::scrub_secret_text(&identifier))),
        ("unique", Json::s(unique)),
        ("kind", Json::s(kind)),
    ])
}

/// Returns LSP `Moniker[]` identifying the exported, local, or imported symbol at `(line0, col0)`.
pub fn monikers_in_scope_json(
    doc: &DocumentState,
    scope: WorkspaceScope<'_>,
    line0: usize,
    col0: usize,
) -> Json {
    let Some(word) = word_at_position(&doc.text, line0, col0, doc.position_encoding) else {
        return Json::Array(Vec::new());
    };
    let doc_path = workspace::normalize_path(Path::new(&doc.path));
    if let Some(ast) = &doc.ast {
        let pkg = package_name_for_path(&doc_path);
        let mod_stem = module_stem_for_path(&doc_path);
        let local_pub: Option<bool> = ast
            .functions
            .iter()
            .find(|f| f.name == word)
            .map(|f| f.is_pub)
            .or_else(|| {
                ast.structs
                    .iter()
                    .find(|s| s.name == word)
                    .map(|s| s.is_pub)
            })
            .or_else(|| ast.enums.iter().find(|e| e.name == word).map(|e| e.is_pub))
            .or_else(|| ast.consts.iter().find(|c| c.name == word).map(|c| c.is_pub))
            .or_else(|| {
                ast.interfaces
                    .iter()
                    .find(|i| i.name == word)
                    .map(|i| i.is_pub)
            });
        if let Some(is_pub) = local_pub {
            let (kind, unique) = if is_pub {
                ("export", "scheme")
            } else {
                ("local", "document")
            };
            return Json::Array(vec![moniker_json(
                format!("{pkg}::{mod_stem}::{word}"),
                unique,
                kind,
            )]);
        }
        if ast.externs.iter().any(|ex| ex.name == word) {
            return Json::Array(vec![moniker_json(
                format!("{pkg}::{mod_stem}::{word}"),
                "scheme",
                "import",
            )]);
        }
        for im in &ast.impls {
            if let Some(m) = im.methods.iter().find(|m| m.name == word) {
                let (kind, unique) = if m.is_pub {
                    ("export", "scheme")
                } else {
                    ("local", "document")
                };
                let ident = match extract_named_type(&im.target_ty) {
                    Some(tname) => format!("{pkg}::{mod_stem}::{tname}::{}", m.name),
                    None => format!("{pkg}::{mod_stem}::{}", m.name),
                };
                return Json::Array(vec![moniker_json(ident, unique, kind)]);
            }
        }
    }
    if let Some((target_path, _, _)) = find_decl_in_scope(doc, &word, scope) {
        let target_pkg = package_name_for_path(&target_path);
        let target_mod = module_stem_for_path(&target_path);
        let canon = doc
            .ast
            .as_ref()
            .map(|ast| resolve_use_canon_name(ast, &word))
            .unwrap_or(word);
        return Json::Array(vec![moniker_json(
            format!("{target_pkg}::{target_mod}::{canon}"),
            "scheme",
            "import",
        )]);
    }
    Json::Array(Vec::new())
}

#[cfg(test)]
mod analysis_hardening_tests {
    use super::*;

    #[test]
    fn organize_imports_skips_inline_comments_and_same_line_trailing_code() {
        let with_comment = analyze_document(
            "file:///tmp/org_comment.sn",
            1,
            "use z::B // keep note\nuse a::A\n\npub fn f() -> U32 ! {} { 1 }\n".to_owned(),
            TargetProfile::HostOsSlab,
        );
        assert!(organize_imports_edit_json(&with_comment).is_none());

        let with_trailing_code = analyze_document(
            "file:///tmp/org_trailing.sn",
            1,
            "use z::B; pub fn keep() -> U32 ! {} { 1 }\nuse a::A\n".to_owned(),
            TargetProfile::HostOsSlab,
        );
        assert!(organize_imports_edit_json(&with_trailing_code).is_none());
    }

    #[test]
    fn on_type_formatting_handles_eof_newline_block_comments_and_char_literals() {
        // Pressing Enter at EOF leaves a trailing empty line that `.lines()` would drop.
        let eof_doc = analyze_document(
            "file:///tmp/ot_eof.sn",
            1,
            "pub fn f() -> U32 ! {} {\n".to_owned(),
            TargetProfile::HostOsSlab,
        );
        let eof_edits = on_type_formatting_json(&eof_doc, 1, 0, "\n");
        let eof_arr = eof_edits.as_array().unwrap_or(&[]);
        assert_eq!(eof_arr.len(), 1);
        assert_eq!(
            eof_arr[0].get("newText").and_then(Json::as_str),
            Some("    ")
        );

        // Braces inside multi-line `/* ... */` block comments or char literals must not skew depth.
        let comment_char_doc = analyze_document(
            "file:///tmp/ot_cc.sn",
            1,
            "/* open {\nstill comment { */\nconst _C: U8 = '{';\npub fn f() -> U32 ! {} {\n1\n}\n"
                .to_owned(),
            TargetProfile::HostOsSlab,
        );
        let edits = on_type_formatting_json(&comment_char_doc, 4, 0, "\n");
        let arr = edits.as_array().unwrap_or(&[]);
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0].get("newText").and_then(Json::as_str), Some("    "));
    }

    #[test]
    fn pkg_component_matching_rejects_unrelated_substrings_and_resolve_blocks_bad_payloads() {
        assert!(path_matches_module_segments(
            Path::new("/ws/depot/dep-math/src/lib.sn"),
            &["dep_math", "lib", "twice"]
        ));
        assert!(path_matches_module_segments(
            Path::new("/ws/depot/dep-math-0.1.0/src/lib.sn"),
            &["dep_math", "lib", "twice"]
        ));
        assert!(!path_matches_module_segments(
            Path::new("/home/alice/other_pkg/src/util.sn"),
            &["a", "util", "helper"]
        ));
        assert!(!path_matches_module_segments(
            Path::new("/ws/src/util.sn"),
            &["../etc", "util", "helper"]
        ));

        let uri = "file:///tmp/resolve_ok.sn".to_owned();
        let doc = analyze_document(
            &uri,
            1,
            "pub fn helper() -> U32 ! {} { 1 }\n".to_owned(),
            TargetProfile::HostOsSlab,
        );
        let mut open_docs = BTreeMap::new();
        open_docs.insert(uri.clone(), doc);
        let scope = WorkspaceScope {
            open_docs: &open_docs,
            workspace_root: None,
            workspace_folders: &[],
            depot_dir: None,
            position_encoding: PositionEncoding::Utf16,
        };

        let bad_link = Json::obj([(
            "data",
            Json::obj([
                ("uri", Json::s(&uri)),
                ("module", Json::s("../etc::resolve_ok::helper")),
            ]),
        )]);
        assert!(
            resolve_document_link_in_scope_json(&bad_link, scope)
                .get("target")
                .is_none()
        );

        let bad_hint = Json::obj([(
            "data",
            Json::obj([("uri", Json::s(&uri)), ("name", Json::s("helper\u{202E}"))]),
        )]);
        assert!(
            resolve_inlay_hint_in_scope_json(&bad_hint, scope)
                .get("tooltip")
                .is_none()
        );

        let bad_comp = Json::obj([("label", Json::s("helper\u{E0001}"))]);
        assert!(
            resolve_completion_item_in_scope_json(&bad_comp, scope)
                .get("documentation")
                .is_none()
        );
    }
}
