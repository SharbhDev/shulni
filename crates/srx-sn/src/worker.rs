//! Bounded 3-op framed `stdio` compiler worker for `sn-lsp` (`ADR-0009`).
//!
//! Reuses [`crate::mcp`] framing (`Content-Length` / NDJSON, `8 MiB` frame cap,
//! `8 KiB` header cap, `64` headers, depth `64`, `250_000` nodes) and `K-INV-12`
//! scrubbing with a `50 MiB` LRU overlay cache (`G15`), `5 s` request timeout,
//! and version-based stale-request cancellation.

use crate::CompileConfig;
use crate::check_source_with_config;
use crate::frontend::{self, Diagnostic, Module, Ty};
use crate::inspect;
use crate::ir::{ModuleIr, TargetProfile};
use crate::mcp::{self, Framing, Json};
use crate::pkg;
use crate::sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Default `G15` LRU cache ceiling (`50 MiB`).
pub const DEFAULT_MAX_CACHE_BYTES: usize = 50 * 1024 * 1024;

/// Default per-request execution timeout (`5 s`).
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;

/// Maximum UTF-8 source buffer accepted per overlay (`16 MiB`).
pub const MAX_WORKER_SOURCE_BYTES: usize = 16 * 1024 * 1024;

/// Configuration for [`serve_stdio`].
#[derive(Clone, Debug)]
pub struct WorkerConfig {
    pub profile: TargetProfile,
    pub depot_dir: Option<PathBuf>,
    pub max_cache_bytes: usize,
    pub timeout_ms: u64,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            profile: TargetProfile::HostOsSlab,
            depot_dir: None,
            max_cache_bytes: DEFAULT_MAX_CACHE_BYTES,
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}

#[derive(Clone, Debug)]
struct WorkerDiag {
    code: String,
    severity: &'static str,
    file: String,
    line: u32,
    col: u32,
    message: String,
    fix_kind: &'static str,
}

impl WorkerDiag {
    fn from_diag(d: &Diagnostic, severity: &'static str) -> Self {
        Self {
            code: scrub(&d.code),
            severity,
            file: scrub(&d.file),
            line: d.span.line.max(1) as u32,
            col: d.span.col.max(1) as u32,
            message: scrub(&d.message),
            fix_kind: d.fix_kind.as_str(),
        }
    }

    fn to_json(&self) -> Json {
        Json::obj([
            ("code", Json::s(&self.code)),
            ("severity", Json::s(self.severity)),
            ("file", Json::s(&self.file)),
            ("line", Json::Number(i64::from(self.line))),
            ("col", Json::Number(i64::from(self.col))),
            ("message", Json::s(&self.message)),
            ("fix_kind", Json::s(self.fix_kind)),
        ])
    }
}

struct OverlayEntry {
    version: u64,
    text: String,
    body_hash: String,
    last_tick: u64,
    est_bytes: usize,
    ast: Option<Module>,
    ir: Option<ModuleIr>,
    diagnostics: Vec<WorkerDiag>,
    fn_handles: Vec<String>,
}

struct WorkerState {
    overlays: BTreeMap<String, OverlayEntry>,
    tick: u64,
    resident_bytes: usize,
    evictions: u64,
}

impl WorkerState {
    fn new() -> Self {
        Self {
            overlays: BTreeMap::new(),
            tick: 0,
            resident_bytes: 0,
            evictions: 0,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    fn estimate_entry_bytes(
        text: &str,
        ast: Option<&Module>,
        ir: Option<&ModuleIr>,
        diags: &[WorkerDiag],
    ) -> usize {
        let mut bytes = text.len().saturating_mul(2).saturating_add(256);
        if ast.is_some() {
            bytes = bytes.saturating_add(text.len().saturating_mul(2));
        }
        if let Some(m) = ir {
            bytes = bytes.saturating_add(m.functions.len().saturating_mul(512));
            bytes = bytes.saturating_add(m.structs.len().saturating_mul(128));
            bytes = bytes.saturating_add(m.enums.len().saturating_mul(128));
        }
        bytes = bytes.saturating_add(diags.len().saturating_mul(192));
        bytes
    }

    fn insert_overlay(&mut self, path: String, entry: OverlayEntry, max_cache_bytes: usize) {
        if let Some(prev) = self.overlays.remove(&path) {
            self.resident_bytes = self.resident_bytes.saturating_sub(prev.est_bytes);
        }
        self.resident_bytes = self.resident_bytes.saturating_add(entry.est_bytes);
        self.overlays.insert(path.clone(), entry);
        self.evict_lru_to_budget(max_cache_bytes, Some(&path));
    }

    fn remove_overlay(&mut self, path: &str) -> bool {
        if let Some(prev) = self.overlays.remove(path) {
            self.resident_bytes = self.resident_bytes.saturating_sub(prev.est_bytes);
            true
        } else {
            false
        }
    }

    fn evict_lru_to_budget(&mut self, max_cache_bytes: usize, protect_path: Option<&str>) {
        while self.resident_bytes > max_cache_bytes {
            let victim = self
                .overlays
                .iter()
                .filter(|(k, _)| Some(k.as_str()) != protect_path)
                .min_by_key(|(_, v)| v.last_tick)
                .map(|(k, _)| k.clone());
            if let Some(key) = victim {
                if let Some(removed) = self.overlays.remove(&key) {
                    self.resident_bytes = self.resident_bytes.saturating_sub(removed.est_bytes);
                    self.evictions = self.evictions.saturating_add(1);
                }
                continue;
            }
            if let Some(prot) = protect_path
                && let Some(entry) = self.overlays.get_mut(prot)
                && (entry.ast.is_some() || entry.ir.is_some())
            {
                let old = entry.est_bytes;
                entry.ast = None;
                entry.ir = None;
                entry.est_bytes =
                    Self::estimate_entry_bytes(&entry.text, None, None, &entry.diagnostics);
                self.resident_bytes = self
                    .resident_bytes
                    .saturating_sub(old)
                    .saturating_add(entry.est_bytes);
                self.evictions = self.evictions.saturating_add(1);
                continue;
            }
            break;
        }
    }
}

fn scrub(raw: &str) -> String {
    inspect::scrub_secret_text(raw)
}

fn has_disallowed_path_char(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{00AD}'
                    | '\u{034F}'
                    | '\u{061C}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
                    | '\u{E0000}'..='\u{E007F}'
            )
    })
}

fn envelope(
    id: u64,
    ok: bool,
    payload: Json,
    diagnostics: &[WorkerDiag],
    body_hash: &str,
    fn_handles: &[String],
) -> Json {
    Json::obj([
        ("id", Json::Number(id.min(i64::MAX as u64) as i64)),
        ("ok", Json::Bool(ok)),
        ("payload", payload),
        (
            "diagnostics",
            Json::Array(diagnostics.iter().map(WorkerDiag::to_json).collect()),
        ),
        ("body_hash", Json::s(scrub(body_hash))),
        (
            "fn_handles",
            Json::Array(fn_handles.iter().map(|h| Json::s(scrub(h))).collect()),
        ),
    ])
}

fn err_envelope(id: u64, msg: &str) -> Json {
    envelope(
        id,
        false,
        Json::obj([("error", Json::s(scrub(msg)))]),
        &[],
        "",
        &[],
    )
}

fn analyze_source(
    path: &str,
    text: &str,
    config: &WorkerConfig,
) -> (
    Option<Module>,
    Option<ModuleIr>,
    Vec<WorkerDiag>,
    Vec<String>,
    String,
) {
    let body_hash = sha256::sha256_hex(text.as_bytes());
    let ast = frontend::parse_module(path, text).ok();
    let compile_cfg = CompileConfig {
        target_profile: config.profile,
        depot_dir: config.depot_dir.clone(),
        ..CompileConfig::default()
    };
    let mut diags = Vec::new();
    let mut fn_handles = Vec::new();
    let ir = match check_source_with_config(path, text, &compile_cfg) {
        Ok(module_ir) => {
            for (idx, f) in module_ir.functions.iter().enumerate() {
                fn_handles.push(format!("@fn:{idx}:{}", scrub(&f.name)));
            }
            for w in &module_ir.warnings {
                diags.push(WorkerDiag::from_diag(w, "warning"));
            }
            Some(module_ir)
        }
        Err(errs) => {
            for d in &errs {
                diags.push(WorkerDiag::from_diag(d, "error"));
            }
            if let Some(ref m) = ast {
                for (idx, f) in m.functions.iter().enumerate() {
                    fn_handles.push(format!("@fn:{idx}:{}", scrub(&f.name)));
                }
            }
            None
        }
    };
    (ast, ir, diags, fn_handles, body_hash)
}

fn handle_overlay_update(
    id: u64,
    params: &Json,
    state: &mut WorkerState,
    config: &WorkerConfig,
) -> Json {
    let Some(path) = params.get("path").and_then(Json::as_str) else {
        return err_envelope(id, "overlay_update requires string 'path'.");
    };
    if path.is_empty() || has_disallowed_path_char(path) {
        return err_envelope(id, "overlay_update 'path' is empty or invalid.");
    }
    let Some(ver_raw) = params.get("version").and_then(Json::as_i64) else {
        return err_envelope(id, "overlay_update requires integer 'version'.");
    };
    if ver_raw < 0 {
        return err_envelope(id, "overlay_update 'version' must be non-negative.");
    }
    let version = ver_raw as u64;
    let remove = params
        .get("remove")
        .and_then(Json::as_bool)
        .unwrap_or(false);

    if let Some(existing) = state.overlays.get(path)
        && existing.version > version
    {
        return envelope(
            id,
            true,
            Json::obj([
                ("path", Json::s(scrub(path))),
                ("version", Json::Number(existing.version as i64)),
                ("superseded", Json::Bool(true)),
                ("cancelled", Json::Bool(true)),
                ("resident_bytes", Json::Number(state.resident_bytes as i64)),
                ("evictions", Json::Number(state.evictions as i64)),
            ]),
            &[],
            &existing.body_hash,
            &existing.fn_handles,
        );
    }

    if remove {
        let removed = state.remove_overlay(path);
        return envelope(
            id,
            true,
            Json::obj([
                ("path", Json::s(scrub(path))),
                ("version", Json::Number(version as i64)),
                ("removed", Json::Bool(removed)),
                ("superseded", Json::Bool(false)),
                ("resident_bytes", Json::Number(state.resident_bytes as i64)),
                ("evictions", Json::Number(state.evictions as i64)),
            ]),
            &[],
            "",
            &[],
        );
    }

    let Some(text) = params.get("text").and_then(Json::as_str) else {
        return err_envelope(id, "overlay_update requires string 'text'.");
    };
    if text.len() > MAX_WORKER_SOURCE_BYTES {
        return err_envelope(id, "overlay_update 'text' exceeds 16 MiB cap.");
    }

    let (ast, ir, diagnostics, fn_handles, body_hash) = analyze_source(path, text, config);
    let est_bytes =
        WorkerState::estimate_entry_bytes(text, ast.as_ref(), ir.as_ref(), &diagnostics);
    let tick = state.next_tick();
    let entry = OverlayEntry {
        version,
        text: text.to_owned(),
        body_hash: body_hash.clone(),
        last_tick: tick,
        est_bytes,
        ast,
        ir,
        diagnostics: diagnostics.clone(),
        fn_handles: fn_handles.clone(),
    };
    state.insert_overlay(path.to_owned(), entry, config.max_cache_bytes);

    envelope(
        id,
        true,
        Json::obj([
            ("path", Json::s(scrub(path))),
            ("version", Json::Number(version as i64)),
            ("superseded", Json::Bool(false)),
            ("resident_bytes", Json::Number(state.resident_bytes as i64)),
            ("evictions", Json::Number(state.evictions as i64)),
        ]),
        &diagnostics,
        &body_hash,
        &fn_handles,
    )
}

fn parse_profile_opt(
    raw: Option<&str>,
    default_profile: TargetProfile,
) -> Result<TargetProfile, String> {
    match raw {
        None => Ok(default_profile),
        Some("host" | "host-os-slab" | "HostOsSlab") => Ok(TargetProfile::HostOsSlab),
        Some("rp2350" | "mcu" | "mcu-static-vault" | "McuStaticVault") => {
            Ok(TargetProfile::McuStaticVault)
        }
        Some(other) => Err(format!(
            "Invalid profile '{other}' (expected 'host' or 'rp2350')."
        )),
    }
}

fn handle_check(
    id: u64,
    params: &Json,
    state: &WorkerState,
    config: &WorkerConfig,
    start: Instant,
) -> Json {
    let Some(target_raw) = params.get("manifest_or_root").and_then(Json::as_str) else {
        return err_envelope(id, "check requires string 'manifest_or_root'.");
    };
    if target_raw.is_empty() || has_disallowed_path_char(target_raw) {
        return err_envelope(id, "check 'manifest_or_root' is empty or invalid.");
    }
    let profile =
        match parse_profile_opt(params.get("profile").and_then(Json::as_str), config.profile) {
            Ok(p) => p,
            Err(msg) => return err_envelope(id, &msg),
        };
    let target_path = Path::new(target_raw);
    let manifest_opt = if target_path.file_name().and_then(|n| n.to_str()) == Some("sn.toml") {
        Some(target_path.to_path_buf())
    } else if target_path.is_dir() && target_path.join("sn.toml").is_file() {
        Some(target_path.join("sn.toml"))
    } else {
        None
    };

    let compile_cfg = CompileConfig {
        target_profile: profile,
        depot_dir: config.depot_dir.clone(),
        ..CompileConfig::default()
    };

    let check_res = if let Some(manifest_path) = manifest_opt {
        let mut overlays = BTreeMap::new();
        for (k, v) in &state.overlays {
            overlays.insert(PathBuf::from(k), v.text.clone());
        }
        pkg::check_package_with_overlays(&manifest_path, &compile_cfg, &overlays)
            .map(|(loaded, module_ir)| (loaded.lock.manifest_sha256, module_ir))
    } else {
        let source = if let Some(ov) = state.overlays.get(target_raw) {
            ov.text.clone()
        } else {
            match mcp::read_regular_utf8_capped(target_path, MAX_WORKER_SOURCE_BYTES) {
                Ok(text) => text,
                Err(msg) => return err_envelope(id, &msg),
            }
        };
        let hash = sha256::sha256_hex(source.as_bytes());
        check_source_with_config(target_raw, &source, &compile_cfg).map(|ir| (hash, ir))
    };

    if start.elapsed().as_millis() > u128::from(config.timeout_ms) {
        return envelope(
            id,
            false,
            Json::obj([
                ("timed_out", Json::Bool(true)),
                ("timeout_ms", Json::Number(config.timeout_ms as i64)),
            ]),
            &[],
            "",
            &[],
        );
    }

    match check_res {
        Ok((body_hash, module_ir)) => {
            let fn_handles: Vec<String> = module_ir
                .functions
                .iter()
                .enumerate()
                .map(|(idx, f)| format!("@fn:{idx}:{}", scrub(&f.name)))
                .collect();
            let diags: Vec<WorkerDiag> = module_ir
                .warnings
                .iter()
                .map(|w| WorkerDiag::from_diag(w, "warning"))
                .collect();
            envelope(
                id,
                true,
                Json::obj([
                    ("manifest_or_root", Json::s(scrub(target_raw))),
                    ("fn_count", Json::Number(module_ir.functions.len() as i64)),
                    ("struct_count", Json::Number(module_ir.structs.len() as i64)),
                    ("enum_count", Json::Number(module_ir.enums.len() as i64)),
                    ("extern_count", Json::Number(module_ir.externs.len() as i64)),
                    (
                        "scc_count",
                        Json::Number(module_ir.scc_summaries.len() as i64),
                    ),
                    ("resident_bytes", Json::Number(state.resident_bytes as i64)),
                    ("evictions", Json::Number(state.evictions as i64)),
                ]),
                &diags,
                &body_hash,
                &fn_handles,
            )
        }
        Err(errs) => {
            let diags: Vec<WorkerDiag> = errs
                .iter()
                .map(|d| WorkerDiag::from_diag(d, "error"))
                .collect();
            envelope(
                id,
                false,
                Json::obj([
                    ("manifest_or_root", Json::s(scrub(target_raw))),
                    ("error_count", Json::Number(diags.len() as i64)),
                    ("resident_bytes", Json::Number(state.resident_bytes as i64)),
                    ("evictions", Json::Number(state.evictions as i64)),
                ]),
                &diags,
                "",
                &[],
            )
        }
    }
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn word_at_position(text: &str, line0: usize, col0: usize) -> Option<(String, usize, usize)> {
    let line = text.lines().nth(line0)?;
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let idx = if col0 < bytes.len() && is_ident_char(bytes[col0]) {
        col0
    } else if col0 > 0 && col0 <= bytes.len() && is_ident_char(bytes[col0 - 1]) {
        col0 - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_char(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < bytes.len() && is_ident_char(bytes[end]) {
        end += 1;
    }
    Some((line[start..end].to_owned(), start, end))
}

fn extract_base_type_name(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Named(n) => Some(n.clone()),
        Ty::Generic(n, args) if matches!(n.as_str(), "Handle" | "Option") && args.len() == 1 => {
            extract_base_type_name(&args[0])
        }
        Ty::Generic(n, _) => Some(n.clone()),
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            extract_base_type_name(inner)
        }
        Ty::ConstInt(_) => None,
    }
}

fn query_hover(sym: Option<&str>, ast: Option<&Module>, ir: Option<&ModuleIr>) -> Option<String> {
    let name = sym?;
    if let Some(m) = ir
        && let Some(f) = m.functions.iter().find(|f| f.name == name)
    {
        let effs: Vec<&str> = f
            .inferred_effects
            .to_vec()
            .into_iter()
            .map(frontend::Effect::as_str)
            .collect();
        let eff_str = if effs.is_empty() {
            String::new()
        } else {
            effs.join(", ")
        };
        let params: Vec<String> = f
            .params
            .iter()
            .map(|(n, ty, _)| format!("{n}: {ty:?}"))
            .collect();
        return Some(scrub(&format!(
            "fn {}({}) -> {:?} ! {{{eff_str}}}\nframe_bytes: {}, contracts: {}",
            f.name,
            params.join(", "),
            f.ret_ty,
            f.frame_layout.frame_bytes,
            f.contracts.len()
        )));
    }
    if let Some(m) = ast {
        if let Some(f) = m.functions.iter().find(|f| f.name == name) {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, p.ty))
                .collect();
            return Some(scrub(&format!(
                "fn {}({}) -> {}",
                f.name,
                params.join(", "),
                f.ret_ty
            )));
        }
        if let Some(s) = m.structs.iter().find(|s| s.name == name) {
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|f| format!("{}: {}", f.name, f.ty))
                .collect();
            return Some(scrub(&format!(
                "struct {} {{ {} }}",
                s.name,
                fields.join(", ")
            )));
        }
        if let Some(e) = m.enums.iter().find(|e| e.name == name) {
            let variants: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
            return Some(scrub(&format!(
                "enum {} {{ {} }}",
                e.name,
                variants.join(", ")
            )));
        }
        if let Some(iface) = m.interfaces.iter().find(|i| i.name == name) {
            return Some(scrub(&format!(
                "interface {} ({} methods)",
                iface.name,
                iface.methods.len()
            )));
        }
        if let Some(ex) = m.externs.iter().find(|x| x.name == name) {
            return Some(scrub(&format!("extern fn {} -> {}", ex.name, ex.ret_ty)));
        }
        if let Some(c) = m.consts.iter().find(|c| c.name == name) {
            return Some(scrub(&format!("const {}: {}", c.name, c.ty)));
        }
    }
    None
}

fn find_type_decl(path: &str, name: &str, ast: &Module) -> Option<Json> {
    if let Some(s) = ast.structs.iter().find(|s| s.name == name) {
        return Some(Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&s.name))),
            ("item_kind", Json::s("struct")),
            ("line", Json::Number(s.span.line.max(1) as i64)),
            ("col", Json::Number(s.span.col.max(1) as i64)),
        ]));
    }
    if let Some(e) = ast.enums.iter().find(|e| e.name == name) {
        return Some(Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&e.name))),
            ("item_kind", Json::s("enum")),
            ("line", Json::Number(e.span.line.max(1) as i64)),
            ("col", Json::Number(e.span.col.max(1) as i64)),
        ]));
    }
    if let Some(i) = ast.interfaces.iter().find(|i| i.name == name) {
        return Some(Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&i.name))),
            ("item_kind", Json::s("interface")),
            ("line", Json::Number(i.span.line.max(1) as i64)),
            ("col", Json::Number(i.span.col.max(1) as i64)),
        ]));
    }
    None
}

fn query_type_def(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Json {
    let (Some(name), Some(m)) = (sym, ast) else {
        return Json::Null;
    };
    if let Some(decl) = find_type_decl(path, name, m) {
        return decl;
    }
    for f in &m.functions {
        if f.name == name
            && let Some(t) = extract_base_type_name(&f.ret_ty)
            && let Some(decl) = find_type_decl(path, &t, m)
        {
            return decl;
        }
        for p in &f.params {
            if p.name == name
                && let Some(t) = extract_base_type_name(&p.ty)
                && let Some(decl) = find_type_decl(path, &t, m)
            {
                return decl;
            }
        }
    }
    for c in &m.consts {
        if c.name == name
            && let Some(t) = extract_base_type_name(&c.ty)
            && let Some(decl) = find_type_decl(path, &t, m)
        {
            return decl;
        }
    }
    Json::Null
}

fn query_impls(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Vec<Json> {
    let (Some(name), Some(m)) = (sym, ast) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for imp in &m.impls {
        let target_name = extract_base_type_name(&imp.target_ty).unwrap_or_default();
        if imp.interface_name == name || target_name == name {
            out.push(Json::obj([
                ("path", Json::s(scrub(path))),
                ("interface", Json::s(scrub(&imp.interface_name))),
                ("target", Json::s(scrub(&target_name))),
                ("line", Json::Number(imp.span.line.max(1) as i64)),
                ("col", Json::Number(imp.span.col.max(1) as i64)),
            ]));
        }
    }
    if out.is_empty() {
        for f in &m.functions {
            let matches_sig = extract_base_type_name(&f.ret_ty).as_deref() == Some(name)
                || f.params
                    .iter()
                    .any(|p| extract_base_type_name(&p.ty).as_deref() == Some(name));
            if matches_sig {
                out.push(Json::obj([
                    ("path", Json::s(scrub(path))),
                    ("name", Json::s(scrub(&f.name))),
                    ("item_kind", Json::s("fn")),
                    ("line", Json::Number(f.span.line.max(1) as i64)),
                    ("col", Json::Number(f.span.col.max(1) as i64)),
                ]));
            }
        }
    }
    out
}

fn query_call_hierarchy(
    path: &str,
    sym: Option<&str>,
    line1: usize,
    ir: Option<&ModuleIr>,
) -> (Json, Vec<Json>, Vec<Json>) {
    let Some(m) = ir else {
        return (Json::Null, Vec::new(), Vec::new());
    };
    let target = sym
        .and_then(|s| m.functions.iter().find(|f| f.name == s))
        .or_else(|| {
            m.functions
                .iter()
                .filter(|f| f.span.line <= line1)
                .max_by_key(|f| f.span.line)
        });
    let Some(func) = target else {
        return (Json::Null, Vec::new(), Vec::new());
    };
    let item = Json::obj([
        ("name", Json::s(scrub(&func.name))),
        ("path", Json::s(scrub(path))),
        ("line", Json::Number(func.span.line.max(1) as i64)),
        ("col", Json::Number(func.span.col.max(1) as i64)),
    ]);
    let mut incoming = Vec::new();
    for caller in &m.functions {
        if caller.body_callees.iter().any(|c| c == &func.name) {
            incoming.push(Json::obj([
                ("name", Json::s(scrub(&caller.name))),
                ("path", Json::s(scrub(path))),
                ("line", Json::Number(caller.span.line.max(1) as i64)),
                ("col", Json::Number(caller.span.col.max(1) as i64)),
            ]));
        }
    }
    let mut seen = BTreeSet::new();
    let mut outgoing = Vec::new();
    for callee in &func.body_callees {
        if !seen.insert(callee.as_str()) {
            continue;
        }
        let (ln, col) = m
            .functions
            .iter()
            .find(|f| &f.name == callee)
            .map(|f| (f.span.line.max(1), f.span.col.max(1)))
            .unwrap_or((1, 1));
        outgoing.push(Json::obj([
            ("name", Json::s(scrub(callee))),
            ("path", Json::s(scrub(path))),
            ("line", Json::Number(ln as i64)),
            ("col", Json::Number(col as i64)),
        ]));
    }
    (item, incoming, outgoing)
}

fn query_selection_ranges(
    text: &str,
    line0: usize,
    word_span: Option<(usize, usize)>,
    ast: Option<&Module>,
) -> Vec<Json> {
    let mut ranges = Vec::new();
    if let Some((start_col, end_col)) = word_span {
        ranges.push(Json::obj([
            ("start_line", Json::Number(line0 as i64)),
            ("start_col", Json::Number(start_col as i64)),
            ("end_line", Json::Number(line0 as i64)),
            ("end_col", Json::Number(end_col as i64)),
        ]));
    }
    if let Some(line_str) = text.lines().nth(line0) {
        ranges.push(Json::obj([
            ("start_line", Json::Number(line0 as i64)),
            ("start_col", Json::Number(0)),
            ("end_line", Json::Number(line0 as i64)),
            ("end_col", Json::Number(line_str.len() as i64)),
        ]));
    }
    let lines: Vec<&str> = text.lines().collect();
    let doc_end_line = lines.len().saturating_sub(1);
    let doc_end_col = lines.last().map_or(0, |l| l.len());
    if let Some(m) = ast {
        let mut item_lines: Vec<usize> = m
            .functions
            .iter()
            .map(|f| f.span.line.saturating_sub(1))
            .chain(m.structs.iter().map(|s| s.span.line.saturating_sub(1)))
            .chain(m.enums.iter().map(|e| e.span.line.saturating_sub(1)))
            .chain(m.interfaces.iter().map(|i| i.span.line.saturating_sub(1)))
            .collect();
        item_lines.sort_unstable();
        if let Some(&start_ln) = item_lines.iter().rev().find(|&&ln| ln <= line0) {
            let end_ln = item_lines
                .iter()
                .find(|&&ln| ln > start_ln)
                .map_or(doc_end_line, |&next| next.saturating_sub(1).max(start_ln));
            let end_col = lines.get(end_ln).map_or(0, |l| l.len());
            ranges.push(Json::obj([
                ("start_line", Json::Number(start_ln as i64)),
                ("start_col", Json::Number(0)),
                ("end_line", Json::Number(end_ln as i64)),
                ("end_col", Json::Number(end_col as i64)),
            ]));
        }
    }
    ranges.push(Json::obj([
        ("start_line", Json::Number(0)),
        ("start_col", Json::Number(0)),
        ("end_line", Json::Number(doc_end_line as i64)),
        ("end_col", Json::Number(doc_end_col as i64)),
    ]));
    ranges
}

fn handle_lsp_query(
    id: u64,
    params: &Json,
    state: &mut WorkerState,
    config: &WorkerConfig,
    start: Instant,
) -> Json {
    let Some(kind) = params.get("kind").and_then(Json::as_str) else {
        return err_envelope(id, "lsp_query requires string 'kind'.");
    };
    let Some(path) = params.get("path").and_then(Json::as_str) else {
        return err_envelope(id, "lsp_query requires string 'path'.");
    };
    if path.is_empty() || has_disallowed_path_char(path) {
        return err_envelope(id, "lsp_query 'path' is empty or invalid.");
    }
    let line0 = match params.get("line").and_then(Json::as_i64) {
        Some(n) if n >= 0 => n as usize,
        _ => return err_envelope(id, "lsp_query requires non-negative integer 'line'."),
    };
    let col0 = match params.get("col").and_then(Json::as_i64) {
        Some(n) if n >= 0 => n as usize,
        _ => return err_envelope(id, "lsp_query requires non-negative integer 'col'."),
    };
    if let Some(req_ver) = params.get("version").and_then(Json::as_i64) {
        if req_ver < 0 {
            return err_envelope(id, "lsp_query 'version' must be non-negative.");
        }
        if let Some(ov) = state.overlays.get(path)
            && ov.version > req_ver as u64
        {
            return envelope(
                id,
                false,
                Json::obj([
                    ("cancelled", Json::Bool(true)),
                    ("reason", Json::s("stale_version")),
                    ("latest_version", Json::Number(ov.version as i64)),
                ]),
                &[],
                &ov.body_hash,
                &ov.fn_handles,
            );
        }
    }

    let (text, ast, ir, diags, fn_handles, body_hash) = if state.overlays.contains_key(path) {
        let tick = state.next_tick();
        if let Some(ov) = state.overlays.get_mut(path) {
            ov.last_tick = tick;
            if ov.ast.is_none() && ov.ir.is_none() {
                let (a, i, d, h, bh) = analyze_source(path, &ov.text, config);
                ov.ast = a;
                ov.ir = i;
                ov.diagnostics = d;
                ov.fn_handles = h;
                ov.body_hash = bh;
            }
            (
                ov.text.clone(),
                ov.ast.clone(),
                ov.ir.clone(),
                ov.diagnostics.clone(),
                ov.fn_handles.clone(),
                ov.body_hash.clone(),
            )
        } else {
            return err_envelope(id, "Internal overlay lookup error.");
        }
    } else {
        let text = match mcp::read_regular_utf8_capped(Path::new(path), MAX_WORKER_SOURCE_BYTES) {
            Ok(s) => s,
            Err(msg) => return err_envelope(id, &msg),
        };
        let (a, i, d, h, bh) = analyze_source(path, &text, config);
        (text, a, i, d, h, bh)
    };

    if start.elapsed().as_millis() > u128::from(config.timeout_ms) {
        return envelope(
            id,
            false,
            Json::obj([
                ("timed_out", Json::Bool(true)),
                ("timeout_ms", Json::Number(config.timeout_ms as i64)),
            ]),
            &[],
            &body_hash,
            &fn_handles,
        );
    }

    let word = word_at_position(&text, line0, col0);
    let sym = word.as_ref().map(|(w, _, _)| w.as_str());
    let payload = match kind {
        "diagnostics" => Json::obj([
            ("kind", Json::s("diagnostics")),
            ("count", Json::Number(diags.len() as i64)),
        ]),
        "hover" => {
            let contents = match query_hover(sym, ast.as_ref(), ir.as_ref()) {
                Some(s) => Json::s(s),
                None => Json::Null,
            };
            Json::obj([
                ("kind", Json::s("hover")),
                ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
                ("contents", contents),
            ])
        }
        "type_def" => Json::obj([
            ("kind", Json::s("type_def")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            ("location", query_type_def(path, sym, ast.as_ref())),
        ]),
        "impl" => Json::obj([
            ("kind", Json::s("impl")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            (
                "implementations",
                Json::Array(query_impls(path, sym, ast.as_ref())),
            ),
        ]),
        "call_hierarchy" => {
            let (item, incoming, outgoing) =
                query_call_hierarchy(path, sym, line0.saturating_add(1), ir.as_ref());
            Json::obj([
                ("kind", Json::s("call_hierarchy")),
                ("item", item),
                ("incoming", Json::Array(incoming)),
                ("outgoing", Json::Array(outgoing)),
            ])
        }
        "selection_range" => {
            let ranges = query_selection_ranges(
                &text,
                line0,
                word.as_ref().map(|(_, s, e)| (*s, *e)),
                ast.as_ref(),
            );
            Json::obj([
                ("kind", Json::s("selection_range")),
                ("ranges", Json::Array(ranges)),
            ])
        }
        other => {
            return err_envelope(
                id,
                &format!(
                    "Unknown lsp_query kind '{other}' (expected hover, type_def, impl, call_hierarchy, selection_range, or diagnostics)."
                ),
            );
        }
    };

    envelope(id, true, payload, &diags, &body_hash, &fn_handles)
}

fn dispatch_request(req: &Json, state: &mut WorkerState, config: &WorkerConfig) -> Json {
    let start = Instant::now();
    let Some(id_raw) = req.get("id").and_then(Json::as_i64) else {
        return err_envelope(0, "Worker request missing non-negative integer 'id'.");
    };
    if id_raw < 0 {
        return err_envelope(0, "Worker request 'id' must be non-negative.");
    }
    let id = id_raw as u64;
    let Some(op) = req.get("op").and_then(Json::as_str) else {
        return err_envelope(id, "Worker request missing string 'op'.");
    };
    let Some(params) = req.get("params") else {
        return err_envelope(id, "Worker request missing 'params' object.");
    };
    if !matches!(params, Json::Object(_)) {
        return err_envelope(id, "Worker request 'params' must be an object.");
    }
    match op {
        "overlay_update" => handle_overlay_update(id, params, state, config),
        "check" => handle_check(id, params, state, config, start),
        "lsp_query" => handle_lsp_query(id, params, state, config, start),
        other => err_envelope(
            id,
            &format!("Unknown worker op '{other}' (expected overlay_update, check, or lsp_query)."),
        ),
    }
}

fn serialize_json(val: &Json) -> String {
    let mut out = String::new();
    mcp::write_json(val, &mut out);
    out
}

/// Runs the bounded 3-op framed stdio worker loop until EOF.
pub fn serve_stdio<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    config: WorkerConfig,
) -> Result<(), String> {
    let mut state = WorkerState::new();
    while let Some((framing, raw)) = mcp::read_message(reader)? {
        let resp = match mcp::parse_json(&raw) {
            Ok(req) => dispatch_request(&req, &mut state, &config),
            Err(msg) => err_envelope(0, &msg),
        };
        let encoded = serialize_json(&resp);
        mcp::write_message(writer, framing, &encoded)?;
        let _ = matches!(framing, Framing::ContentLength);
    }
    Ok(())
}
