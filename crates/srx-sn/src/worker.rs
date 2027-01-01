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

/// Maximum UTF-8 byte length accepted for a worker path (`4 KiB`).
pub const MAX_WORKER_PATH_BYTES: usize = 4096;

/// Maximum number of concurrent overlays retained in the worker cache.
pub const MAX_WORKER_OVERLAYS: usize = 4096;

fn clamp_i64_u64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn clamp_i64_usize(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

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
            line: u32::try_from(d.span.line.max(1)).unwrap_or(u32::MAX),
            col: u32::try_from(d.span.col.max(1)).unwrap_or(u32::MAX),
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
        path: &str,
        text: &str,
        ast: Option<&Module>,
        ir: Option<&ModuleIr>,
        diags: &[WorkerDiag],
    ) -> usize {
        let mut bytes = path
            .len()
            .saturating_add(text.len().saturating_mul(2))
            .saturating_add(256);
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
        while self.overlays.len() >= MAX_WORKER_OVERLAYS {
            let victim = self
                .overlays
                .iter()
                .min_by_key(|(_, v)| v.last_tick)
                .map(|(k, _)| k.clone());
            let Some(key) = victim else {
                break;
            };
            if let Some(removed) = self.overlays.remove(&key) {
                self.resident_bytes = self.resident_bytes.saturating_sub(removed.est_bytes);
                self.evictions = self.evictions.saturating_add(1);
            }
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
                    Self::estimate_entry_bytes(prot, &entry.text, None, None, &entry.diagnostics);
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
    s.chars()
        .any(|c| c.is_control() || crate::backend_common::is_bidi_or_invisible(c))
}

fn is_valid_worker_path(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_WORKER_PATH_BYTES && !has_disallowed_path_char(s)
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
        ("id", Json::Number(clamp_i64_u64(id))),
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
    // Canonical source-order `@fn:k` handles (`specs/sn.md` §6), identical on success and failure.
    let fn_handles: Vec<String> = ast
        .as_ref()
        .map(|m| {
            m.functions
                .iter()
                .enumerate()
                .map(|(idx, f)| format!("{}:{}", crate::cas::source_fn_handle(idx), scrub(&f.name)))
                .collect()
        })
        .unwrap_or_default();
    let ir = match check_source_with_config(path, text, &compile_cfg) {
        Ok(module_ir) => {
            for w in &module_ir.warnings {
                diags.push(WorkerDiag::from_diag(w, "warning"));
            }
            Some(module_ir)
        }
        Err(errs) => {
            for d in &errs {
                diags.push(WorkerDiag::from_diag(d, "error"));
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
    if !is_valid_worker_path(path) {
        return err_envelope(id, "overlay_update 'path' is empty or invalid.");
    }
    let Some(ver_raw) = params.get("version").and_then(Json::as_i64) else {
        return err_envelope(id, "overlay_update requires integer 'version'.");
    };
    if ver_raw < 0 {
        return err_envelope(id, "overlay_update 'version' must be non-negative.");
    }
    let version = ver_raw as u64;
    let remove = match params.get("remove") {
        None | Some(Json::Null) => false,
        Some(v) => {
            let Some(b) = v.as_bool() else {
                return err_envelope(id, "overlay_update 'remove' must be a boolean.");
            };
            b
        }
    };

    if let Some(existing) = state.overlays.get(path)
        && existing.version > version
    {
        return envelope(
            id,
            true,
            Json::obj([
                ("path", Json::s(scrub(path))),
                ("version", Json::Number(clamp_i64_u64(existing.version))),
                ("superseded", Json::Bool(true)),
                ("cancelled", Json::Bool(true)),
                (
                    "resident_bytes",
                    Json::Number(clamp_i64_usize(state.resident_bytes)),
                ),
                ("evictions", Json::Number(clamp_i64_u64(state.evictions))),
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
                ("version", Json::Number(clamp_i64_u64(version))),
                ("removed", Json::Bool(removed)),
                ("superseded", Json::Bool(false)),
                (
                    "resident_bytes",
                    Json::Number(clamp_i64_usize(state.resident_bytes)),
                ),
                ("evictions", Json::Number(clamp_i64_u64(state.evictions))),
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
        WorkerState::estimate_entry_bytes(path, text, ast.as_ref(), ir.as_ref(), &diagnostics);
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
            ("version", Json::Number(clamp_i64_u64(version))),
            ("superseded", Json::Bool(false)),
            (
                "resident_bytes",
                Json::Number(clamp_i64_usize(state.resident_bytes)),
            ),
            ("evictions", Json::Number(clamp_i64_u64(state.evictions))),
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
    if !is_valid_worker_path(target_raw) {
        return err_envelope(id, "check 'manifest_or_root' is empty or invalid.");
    }
    let profile_raw = match params.get("profile") {
        None | Some(Json::Null) => None,
        Some(Json::Str(s)) => Some(s.as_str()),
        Some(_) => return err_envelope(id, "check 'profile' must be a string."),
    };
    let profile = match parse_profile_opt(profile_raw, config.profile) {
        Ok(p) => p,
        Err(msg) => return err_envelope(id, &msg),
    };
    let target_path = Path::new(target_raw);
    let manifest_opt = if target_path.file_name().and_then(|n| n.to_str()) == Some("sn.toml") {
        if let Some(parent) = target_path.parent().filter(|p| !p.as_os_str().is_empty())
            && let Err(msg) = crate::backend_common::reject_symlink_dir(parent)
        {
            return err_envelope(id, &msg);
        }
        if let Err(msg) = crate::backend_common::reject_symlink_or_nonfile(target_path) {
            return err_envelope(id, &msg);
        }
        Some(target_path.to_path_buf())
    } else {
        match std::fs::symlink_metadata(target_path) {
            Ok(meta) => {
                if crate::backend_common::is_symlink_or_reparse(&meta) {
                    return err_envelope(id, "check target must not be a symlink.");
                }
                if meta.file_type().is_dir() {
                    if let Err(msg) = crate::backend_common::reject_symlink_dir(target_path) {
                        return err_envelope(id, &msg);
                    }
                    let cand = target_path.join("sn.toml");
                    match std::fs::symlink_metadata(&cand) {
                        Ok(cm) => {
                            if crate::backend_common::is_symlink_or_reparse(&cm)
                                || !cm.file_type().is_file()
                            {
                                return err_envelope(
                                    id,
                                    "check manifest 'sn.toml' must be a regular non-symlink file.",
                                );
                            }
                            Some(cand)
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => {
                            return err_envelope(
                                id,
                                &format!("Failed inspecting '{}': {e}", cand.display()),
                            );
                        }
                    }
                } else {
                    None
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return err_envelope(
                    id,
                    &format!("Failed inspecting '{}': {e}", target_path.display()),
                );
            }
        }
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
                ("timeout_ms", Json::Number(clamp_i64_u64(config.timeout_ms))),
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
                    (
                        "fn_count",
                        Json::Number(clamp_i64_usize(module_ir.functions.len())),
                    ),
                    (
                        "struct_count",
                        Json::Number(clamp_i64_usize(module_ir.structs.len())),
                    ),
                    (
                        "enum_count",
                        Json::Number(clamp_i64_usize(module_ir.enums.len())),
                    ),
                    (
                        "extern_count",
                        Json::Number(clamp_i64_usize(module_ir.externs.len())),
                    ),
                    (
                        "scc_count",
                        Json::Number(clamp_i64_usize(module_ir.scc_summaries.len())),
                    ),
                    (
                        "resident_bytes",
                        Json::Number(clamp_i64_usize(state.resident_bytes)),
                    ),
                    ("evictions", Json::Number(clamp_i64_u64(state.evictions))),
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
                    ("error_count", Json::Number(clamp_i64_usize(diags.len()))),
                    (
                        "resident_bytes",
                        Json::Number(clamp_i64_usize(state.resident_bytes)),
                    ),
                    ("evictions", Json::Number(clamp_i64_u64(state.evictions))),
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
            ("line", Json::Number(clamp_i64_usize(s.span.line.max(1)))),
            ("col", Json::Number(clamp_i64_usize(s.span.col.max(1)))),
        ]));
    }
    if let Some(e) = ast.enums.iter().find(|e| e.name == name) {
        return Some(Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&e.name))),
            ("item_kind", Json::s("enum")),
            ("line", Json::Number(clamp_i64_usize(e.span.line.max(1)))),
            ("col", Json::Number(clamp_i64_usize(e.span.col.max(1)))),
        ]));
    }
    if let Some(i) = ast.interfaces.iter().find(|i| i.name == name) {
        return Some(Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&i.name))),
            ("item_kind", Json::s("interface")),
            ("line", Json::Number(clamp_i64_usize(i.span.line.max(1)))),
            ("col", Json::Number(clamp_i64_usize(i.span.col.max(1)))),
        ]));
    }
    None
}

fn query_definition(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Json {
    let (Some(name), Some(m)) = (sym, ast) else {
        return Json::Null;
    };
    if let Some(f) = m.functions.iter().find(|f| f.name == name) {
        return Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&f.name))),
            ("item_kind", Json::s("function")),
            ("line", Json::Number(f.span.line.max(1) as i64)),
            ("col", Json::Number(f.span.col.max(1) as i64)),
        ]);
    }
    if let Some(decl) = find_type_decl(path, name, m) {
        return decl;
    }
    if let Some(c) = m.consts.iter().find(|c| c.name == name) {
        return Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&c.name))),
            ("item_kind", Json::s("const")),
            ("line", Json::Number(c.span.line.max(1) as i64)),
            ("col", Json::Number(c.span.col.max(1) as i64)),
        ]);
    }
    if let Some(ex) = m.externs.iter().find(|x| x.name == name) {
        return Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&ex.name))),
            ("item_kind", Json::s("extern")),
            ("line", Json::Number(ex.span.line.max(1) as i64)),
            ("col", Json::Number(ex.span.col.max(1) as i64)),
        ]);
    }
    for en in &m.enums {
        if en.variants.iter().any(|v| v.name == name) {
            return Json::obj([
                ("path", Json::s(scrub(path))),
                ("name", Json::s(scrub(&en.name))),
                ("item_kind", Json::s("enum")),
                ("line", Json::Number(en.span.line.max(1) as i64)),
                ("col", Json::Number(en.span.col.max(1) as i64)),
            ]);
        }
    }
    Json::Null
}

fn query_declaration(path: &str, sym: Option<&str>, ast: Option<&Module>) -> Json {
    let (Some(name), Some(m)) = (sym, ast) else {
        return Json::Null;
    };
    if let Some(ex) = m.externs.iter().find(|x| x.name == name) {
        return Json::obj([
            ("path", Json::s(scrub(path))),
            ("name", Json::s(scrub(&ex.name))),
            ("item_kind", Json::s("extern")),
            ("line", Json::Number(ex.span.line.max(1) as i64)),
            ("col", Json::Number(ex.span.col.max(1) as i64)),
        ]);
    }
    query_definition(path, sym, ast)
}

fn query_document_symbols(ast: Option<&Module>, ir: Option<&ModuleIr>) -> Vec<Json> {
    let Some(m) = ast else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in &m.structs {
        let detail = ir
            .and_then(|mod_ir| mod_ir.structs.iter().find(|si| si.name == s.name))
            .map(|si| format!("{} B, align {} B", si.size, si.align))
            .unwrap_or_else(|| "struct".to_owned());
        out.push(Json::obj([
            ("name", Json::s(scrub(&s.name))),
            ("detail", Json::s(scrub(&detail))),
            ("kind", Json::Number(23)),
            ("line", Json::Number(s.span.line.max(1) as i64)),
            ("col", Json::Number(s.span.col.max(1) as i64)),
        ]));
    }
    for en in &m.enums {
        out.push(Json::obj([
            ("name", Json::s(scrub(&en.name))),
            (
                "detail",
                Json::s(scrub(&format!("enum ({} variants)", en.variants.len()))),
            ),
            ("kind", Json::Number(10)),
            ("line", Json::Number(en.span.line.max(1) as i64)),
            ("col", Json::Number(en.span.col.max(1) as i64)),
        ]));
    }
    for iface in &m.interfaces {
        out.push(Json::obj([
            ("name", Json::s(scrub(&iface.name))),
            (
                "detail",
                Json::s(scrub(&format!(
                    "interface ({} methods)",
                    iface.methods.len()
                ))),
            ),
            ("kind", Json::Number(11)),
            ("line", Json::Number(iface.span.line.max(1) as i64)),
            ("col", Json::Number(iface.span.col.max(1) as i64)),
        ]));
    }
    for c in &m.consts {
        out.push(Json::obj([
            ("name", Json::s(scrub(&c.name))),
            ("detail", Json::s("const")),
            ("kind", Json::Number(14)),
            ("line", Json::Number(c.span.line.max(1) as i64)),
            ("col", Json::Number(c.span.col.max(1) as i64)),
        ]));
    }
    for ex in &m.externs {
        out.push(Json::obj([
            ("name", Json::s(scrub(&ex.name))),
            ("detail", Json::s("extern fn")),
            ("kind", Json::Number(12)),
            ("line", Json::Number(ex.span.line.max(1) as i64)),
            ("col", Json::Number(ex.span.col.max(1) as i64)),
        ]));
    }
    for f in &m.functions {
        out.push(Json::obj([
            ("name", Json::s(scrub(&f.name))),
            ("detail", Json::s("fn")),
            ("kind", Json::Number(12)),
            ("line", Json::Number(f.span.line.max(1) as i64)),
            ("col", Json::Number(f.span.col.max(1) as i64)),
        ]));
    }
    out
}

fn query_formatting(text: &str, ast: Option<&Module>) -> Json {
    let Some(m) = ast else {
        return Json::obj([
            ("kind", Json::s("formatting")),
            ("changed", Json::Bool(false)),
            ("formatted", Json::Null),
        ]);
    };
    let formatted = frontend::format_module(m);
    let changed = formatted != text;
    Json::obj([
        ("kind", Json::s("formatting")),
        ("changed", Json::Bool(changed)),
        (
            "formatted",
            if changed {
                Json::s(formatted)
            } else {
                Json::Null
            },
        ),
    ])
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
                ("line", Json::Number(clamp_i64_usize(imp.span.line.max(1)))),
                ("col", Json::Number(clamp_i64_usize(imp.span.col.max(1)))),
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
                    ("line", Json::Number(clamp_i64_usize(f.span.line.max(1)))),
                    ("col", Json::Number(clamp_i64_usize(f.span.col.max(1)))),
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
        ("line", Json::Number(clamp_i64_usize(func.span.line.max(1)))),
        ("col", Json::Number(clamp_i64_usize(func.span.col.max(1)))),
    ]);
    let mut incoming = Vec::new();
    for caller in &m.functions {
        if caller.body_callees.iter().any(|c| c == &func.name) {
            incoming.push(Json::obj([
                ("name", Json::s(scrub(&caller.name))),
                ("path", Json::s(scrub(path))),
                (
                    "line",
                    Json::Number(clamp_i64_usize(caller.span.line.max(1))),
                ),
                ("col", Json::Number(clamp_i64_usize(caller.span.col.max(1)))),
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
            ("line", Json::Number(clamp_i64_usize(ln))),
            ("col", Json::Number(clamp_i64_usize(col))),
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
            ("start_line", Json::Number(clamp_i64_usize(line0))),
            ("start_col", Json::Number(clamp_i64_usize(start_col))),
            ("end_line", Json::Number(clamp_i64_usize(line0))),
            ("end_col", Json::Number(clamp_i64_usize(end_col))),
        ]));
    }
    if let Some(line_str) = text.lines().nth(line0) {
        ranges.push(Json::obj([
            ("start_line", Json::Number(clamp_i64_usize(line0))),
            ("start_col", Json::Number(0)),
            ("end_line", Json::Number(clamp_i64_usize(line0))),
            ("end_col", Json::Number(clamp_i64_usize(line_str.len()))),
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
                ("start_line", Json::Number(clamp_i64_usize(start_ln))),
                ("start_col", Json::Number(0)),
                ("end_line", Json::Number(clamp_i64_usize(end_ln))),
                ("end_col", Json::Number(clamp_i64_usize(end_col))),
            ]));
        }
    }
    ranges.push(Json::obj([
        ("start_line", Json::Number(0)),
        ("start_col", Json::Number(0)),
        ("end_line", Json::Number(clamp_i64_usize(doc_end_line))),
        ("end_col", Json::Number(clamp_i64_usize(doc_end_col))),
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
    if !is_valid_worker_path(path) {
        return err_envelope(id, "lsp_query 'path' is empty or invalid.");
    }
    let line0 = match params
        .get("line")
        .and_then(Json::as_i64)
        .and_then(|n| usize::try_from(n).ok())
    {
        Some(v) => v,
        None => return err_envelope(id, "lsp_query requires non-negative integer 'line'."),
    };
    let col0 = match params
        .get("col")
        .and_then(Json::as_i64)
        .and_then(|n| usize::try_from(n).ok())
    {
        Some(v) => v,
        None => return err_envelope(id, "lsp_query requires non-negative integer 'col'."),
    };
    let req_ver = match params.get("version") {
        None | Some(Json::Null) => None,
        Some(Json::Number(n)) if *n >= 0 => Some(*n as u64),
        Some(_) => return err_envelope(id, "lsp_query 'version' must be a non-negative integer."),
    };
    if let Some(req_ver) = req_ver
        && let Some(ov) = state.overlays.get(path)
        && ov.version > req_ver
    {
        return envelope(
            id,
            false,
            Json::obj([
                ("cancelled", Json::Bool(true)),
                ("reason", Json::s("stale_version")),
                ("latest_version", Json::Number(clamp_i64_u64(ov.version))),
            ]),
            &[],
            &ov.body_hash,
            &ov.fn_handles,
        );
    }

    let (text, ast, ir, diags, fn_handles, body_hash) = if state.overlays.contains_key(path) {
        let tick = state.next_tick();
        let mut reanalyzed = false;
        let snapshot = if let Some(ov) = state.overlays.get_mut(path) {
            ov.last_tick = tick;
            if ov.ast.is_none() && ov.ir.is_none() {
                let (a, i, d, h, bh) = analyze_source(path, &ov.text, config);
                let old_est = ov.est_bytes;
                let new_est =
                    WorkerState::estimate_entry_bytes(path, &ov.text, a.as_ref(), i.as_ref(), &d);
                ov.ast = a;
                ov.ir = i;
                ov.diagnostics = d;
                ov.fn_handles = h;
                ov.body_hash = bh;
                ov.est_bytes = new_est;
                state.resident_bytes = state
                    .resident_bytes
                    .saturating_sub(old_est)
                    .saturating_add(new_est);
                reanalyzed = true;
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
        };
        if reanalyzed {
            state.evict_lru_to_budget(config.max_cache_bytes, Some(path));
        }
        snapshot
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
                ("timeout_ms", Json::Number(clamp_i64_u64(config.timeout_ms))),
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
            ("count", Json::Number(clamp_i64_usize(diags.len()))),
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
        "definition" => Json::obj([
            ("kind", Json::s("definition")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            ("location", query_definition(path, sym, ast.as_ref())),
        ]),
        "declaration" => Json::obj([
            ("kind", Json::s("declaration")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            ("location", query_declaration(path, sym, ast.as_ref())),
        ]),
        "document_symbols" => Json::obj([
            ("kind", Json::s("document_symbols")),
            (
                "symbols",
                Json::Array(query_document_symbols(ast.as_ref(), ir.as_ref())),
            ),
        ]),
        "formatting" => query_formatting(&text, ast.as_ref()),
        "references" => Json::obj([
            ("kind", Json::s("references")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            (
                "locations",
                Json::Array(crate::worker_queries::query_references(path, &text, sym)),
            ),
        ]),
        "signature_help" => Json::obj([
            ("kind", Json::s("signature_help")),
            (
                "signature",
                crate::worker_queries::query_signature_help(&text, line0, col0, ast.as_ref()),
            ),
        ]),
        "completion" => Json::obj([
            ("kind", Json::s("completion")),
            (
                "items",
                Json::Array(crate::worker_queries::query_completion(
                    &text,
                    line0,
                    col0,
                    ast.as_ref(),
                )),
            ),
        ]),
        "code_actions" => Json::obj([
            ("kind", Json::s("code_actions")),
            (
                "actions",
                Json::Array(crate::worker_queries::query_code_actions(&text)),
            ),
        ]),
        "document_highlight" => Json::obj([
            ("kind", Json::s("document_highlight")),
            ("symbol", sym.map_or(Json::Null, |s| Json::s(scrub(s)))),
            (
                "highlights",
                Json::Array(crate::worker_queries::query_document_highlights(
                    path, &text, sym,
                )),
            ),
        ]),
        "folding_range" => Json::obj([
            ("kind", Json::s("folding_range")),
            (
                "ranges",
                Json::Array(crate::worker_queries::query_folding_ranges(&text)),
            ),
        ]),
        "linked_editing" => Json::obj([
            ("kind", Json::s("linked_editing")),
            (
                "linked",
                crate::worker_queries::query_linked_editing(path, &text, sym),
            ),
        ]),
        "prepare_rename" => crate::worker_queries::query_prepare_rename(
            line0,
            sym,
            word.as_ref().map(|(_, s, e)| (*s, *e)),
        ),
        "rename" => crate::worker_queries::query_rename(path, &text, sym),
        "semantic_tokens" => Json::obj([
            ("kind", Json::s("semantic_tokens")),
            (
                "data",
                Json::Array(
                    crate::worker_queries_ext::query_semantic_tokens(&text)
                        .into_iter()
                        .map(Json::Number)
                        .collect(),
                ),
            ),
        ]),
        "inlay_hints" => Json::obj([
            ("kind", Json::s("inlay_hints")),
            (
                "hints",
                Json::Array(crate::worker_queries_ext::query_inlay_hints(
                    &text,
                    ast.as_ref(),
                )),
            ),
        ]),
        "code_lens" => Json::obj([
            ("kind", Json::s("code_lens")),
            (
                "lenses",
                Json::Array(crate::worker_queries_ext::query_code_lens(
                    path,
                    &text,
                    ast.as_ref(),
                )),
            ),
        ]),
        "moniker" => Json::obj([
            ("kind", Json::s("moniker")),
            (
                "monikers",
                Json::Array(crate::worker_queries_ext::query_moniker(
                    path,
                    sym,
                    ast.as_ref(),
                )),
            ),
        ]),
        "type_hierarchy" => {
            crate::worker_queries_ext::query_type_hierarchy(path, sym, ast.as_ref())
        }
        "organize_imports" => Json::obj([
            ("kind", Json::s("organize_imports")),
            (
                "edit",
                crate::worker_queries_ext::query_organize_imports(&text, ast.as_ref()),
            ),
        ]),
        "document_links" => Json::obj([
            ("kind", Json::s("document_links")),
            (
                "links",
                Json::Array(crate::worker_queries_ext::query_document_links(
                    &text,
                    ast.as_ref(),
                )),
            ),
        ]),
        "graph_summary" => match crate::graph::index_source_to_graph(path, &text) {
            Ok(shard) => {
                let modules = shard
                    .nodes
                    .iter()
                    .filter(|n| n.kind == crate::graph::GraphNodeKind::Module)
                    .count();
                Json::obj([
                    ("kind", Json::s("graph_summary")),
                    ("root_blake3", Json::s(&shard.root_blake3)),
                    ("node_count", Json::Number(shard.nodes.len() as i64)),
                    ("modules", Json::Number(modules as i64)),
                    (
                        "wit_contract",
                        Json::s(crate::wasm::SHARBH_CORE_WIT_CONTRACT),
                    ),
                ])
            }
            Err(err) => {
                let safe = crate::inspect::scrub_secret_text(&err);
                Json::obj([
                    ("kind", Json::s("graph_summary")),
                    ("error", Json::s(&safe)),
                    (
                        "wit_contract",
                        Json::s(crate::wasm::SHARBH_CORE_WIT_CONTRACT),
                    ),
                ])
            }
        },
        other => {
            let safe = mcp::sanitize_error_token(other);
            return err_envelope(
                id,
                &format!(
                    "Unknown lsp_query kind '{safe}' (expected hover, type_def, impl, call_hierarchy, selection_range, diagnostics, definition, declaration, document_symbols, formatting, references, signature_help, completion, code_actions, document_highlight, folding_range, linked_editing, prepare_rename, rename, semantic_tokens, inlay_hints, code_lens, moniker, type_hierarchy, organize_imports, document_links, or graph_summary)."
                ),
            );
        }
    };

    envelope(id, true, payload, &diags, &body_hash, &fn_handles)
}

fn dispatch_request(req: &Json, state: &mut WorkerState, config: &WorkerConfig) -> Json {
    let start = Instant::now();
    if !matches!(req, Json::Object(_)) {
        return err_envelope(0, "Worker request must be a JSON object.");
    }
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
        other => {
            let safe = mcp::sanitize_error_token(other);
            err_envelope(
                id,
                &format!(
                    "Unknown worker op '{safe}' (expected overlay_update, check, or lsp_query)."
                ),
            )
        }
    }
}

fn serialize_json(val: &Json) -> String {
    let mut out = String::new();
    mcp::write_json(val, &mut out);
    out
}

fn cap_outgoing_worker_message_with_limit(id: u64, outgoing: String, max_bytes: usize) -> String {
    if outgoing.len() <= max_bytes {
        return outgoing;
    }
    let msg = format!(
        "Worker response of {} bytes exceeds the {} byte message limit.",
        outgoing.len(),
        max_bytes
    );
    serialize_json(&err_envelope(id, &msg))
}

fn cap_outgoing_worker_message(id: u64, outgoing: String) -> String {
    cap_outgoing_worker_message_with_limit(id, outgoing, mcp::MAX_MCP_MESSAGE_BYTES)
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
        let resp_id = resp
            .get("id")
            .and_then(Json::as_i64)
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0);
        let encoded = cap_outgoing_worker_message(resp_id, serialize_json(&resp));
        mcp::write_message(writer, framing, &encoded)?;
        let _ = matches!(framing, Framing::ContentLength);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_reanalysis_updates_resident_bytes_and_evicts_lru() -> Result<(), String> {
        let cfg = WorkerConfig {
            max_cache_bytes: 900,
            ..WorkerConfig::default()
        };
        let mut state = WorkerState::new();
        let src = "pub fn ping(x: U64) -> U64 ! {} { x }\n";
        let ov_a = mcp::parse_json(&format!(
            "{{\"path\":\"virtual/a.sn\",\"version\":1,\"text\":\"{}\"}}",
            src.replace('\n', "\\n")
        ))?;
        let ov_b = mcp::parse_json(&format!(
            "{{\"path\":\"virtual/b.sn\",\"version\":1,\"text\":\"{}\"}}",
            src.replace('\n', "\\n")
        ))?;
        let _ = handle_overlay_update(1, &ov_a, &mut state, &cfg);
        let _ = handle_overlay_update(2, &ov_b, &mut state, &cfg);

        // Force b.sn to drop AST/IR so lsp_query triggers lazy reanalysis.
        if let Some(entry) = state.overlays.get_mut("virtual/b.sn") {
            let old = entry.est_bytes;
            entry.ast = None;
            entry.ir = None;
            entry.est_bytes =
                WorkerState::estimate_entry_bytes("virtual/b.sn", &entry.text, None, None, &[]);
            state.resident_bytes = state
                .resident_bytes
                .saturating_sub(old)
                .saturating_add(entry.est_bytes);
        }
        let before = state.resident_bytes;
        let q = mcp::parse_json(
            "{\"kind\":\"hover\",\"path\":\"virtual/b.sn\",\"line\":0,\"col\":8,\"version\":1}",
        )?;
        let resp = handle_lsp_query(3, &q, &mut state, &cfg, Instant::now());
        assert_eq!(resp.get("ok").and_then(Json::as_bool), Some(true));
        let expected_b = state
            .overlays
            .get("virtual/b.sn")
            .ok_or_else(|| "missing b.sn overlay".to_owned())?
            .est_bytes;
        let sum: usize = state.overlays.values().map(|v| v.est_bytes).sum();
        assert_eq!(state.resident_bytes, sum);
        assert!(state.resident_bytes <= cfg.max_cache_bytes || expected_b > cfg.max_cache_bytes);
        assert!(state.evictions > 0 || state.resident_bytes >= before);
        Ok(())
    }

    #[test]
    fn rejects_mistyped_params_and_oversized_paths() -> Result<(), String> {
        let cfg = WorkerConfig::default();
        let mut state = WorkerState::new();

        let bad_remove =
            mcp::parse_json("{\"path\":\"virtual/a.sn\",\"version\":1,\"remove\":\"yes\"}")?;
        assert_eq!(
            handle_overlay_update(1, &bad_remove, &mut state, &cfg)
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );

        let bad_profile =
            mcp::parse_json("{\"manifest_or_root\":\"virtual/a.sn\",\"profile\":123}")?;
        assert_eq!(
            handle_check(2, &bad_profile, &state, &cfg, Instant::now())
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );

        let bad_ver = mcp::parse_json(
            "{\"kind\":\"hover\",\"path\":\"virtual/a.sn\",\"line\":0,\"col\":0,\"version\":\"abc\"}",
        )?;
        assert_eq!(
            handle_lsp_query(3, &bad_ver, &mut state, &cfg, Instant::now())
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );

        let long_path = "a".repeat(MAX_WORKER_PATH_BYTES + 1);
        let too_long = mcp::parse_json(&format!(
            "{{\"path\":\"{long_path}\",\"version\":1,\"text\":\"\"}}"
        ))?;
        assert_eq!(
            handle_overlay_update(4, &too_long, &mut state, &cfg)
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );
        let bad_neg_line = mcp::parse_json(
            "{\"kind\":\"hover\",\"path\":\"virtual/a.sn\",\"line\":-1,\"col\":0}",
        )?;
        assert_eq!(
            handle_lsp_query(5, &bad_neg_line, &mut state, &cfg, Instant::now())
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );

        let non_obj = mcp::parse_json("[1,2,3]")?;
        assert_eq!(
            dispatch_request(&non_obj, &mut state, &cfg)
                .get("ok")
                .and_then(Json::as_bool),
            Some(false)
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn handle_check_rejects_symlink_dir_and_symlink_manifest() -> Result<(), String> {
        use std::os::unix::fs::symlink;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("srx-sn-worker-sym-{}-{nanos}", std::process::id()));
        let real = dir.join("real");
        std::fs::create_dir_all(&real).map_err(|e| e.to_string())?;
        let manifest = real.join("sn.toml");
        std::fs::write(
            &manifest,
            "[package]\nname=\"x\"\nversion=\"0.1.0\"\nentry=\"src/lib.sn\"\n",
        )
        .map_err(|e| e.to_string())?;
        let link_dir = dir.join("link_dir");
        symlink(&real, &link_dir).map_err(|e| e.to_string())?;
        let link_manifest_dir = dir.join("link_manifest_dir");
        std::fs::create_dir_all(&link_manifest_dir).map_err(|e| e.to_string())?;
        symlink(&manifest, link_manifest_dir.join("sn.toml")).map_err(|e| e.to_string())?;

        let cfg = WorkerConfig::default();
        let state = WorkerState::new();
        for target in [link_dir, link_manifest_dir] {
            let p = mcp::parse_json(&format!(
                "{{\"manifest_or_root\":\"{}\"}}",
                inspect::json_escape(&target.display().to_string())
            ))?;
            let resp = handle_check(1, &p, &state, &cfg, Instant::now());
            assert_eq!(resp.get("ok").and_then(Json::as_bool), Some(false));
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn serve_stdio_handles_definition_declaration_symbols_and_formatting() -> Result<(), String> {
        let src = "const K: U32 = 7\nstruct Point { x: U32 }\nextern fn ext_op(v: U32) -> U32 ! {Io}\npub fn helper(x: U32) -> U32 ! {} { x + K }\npub fn entry(p: Point) -> U32 ! {Io} { ext_op(helper(p.x)) }\n";
        let reqs = [
            format!(
                r#"{{"id":1,"op":"overlay_update","params":{{"path":"virtual/fmt.sn","version":1,"text":"{}"}}}}"#,
                inspect::json_escape(src)
            ),
            r#"{"id":2,"op":"lsp_query","params":{"kind":"document_symbols","path":"virtual/fmt.sn","line":0,"col":0,"version":1}}"#.to_owned(),
            r#"{"id":3,"op":"lsp_query","params":{"kind":"definition","path":"virtual/fmt.sn","line":4,"col":47,"version":1}}"#.to_owned(),
            r#"{"id":4,"op":"lsp_query","params":{"kind":"declaration","path":"virtual/fmt.sn","line":4,"col":40,"version":1}}"#.to_owned(),
            r#"{"id":5,"op":"lsp_query","params":{"kind":"formatting","path":"virtual/fmt.sn","line":0,"col":0,"version":1}}"#.to_owned(),
        ];
        let mut input = Vec::new();
        for r in &reqs {
            input.extend_from_slice(format!("Content-Length: {}\r\n\r\n{r}", r.len()).as_bytes());
        }
        let mut out = Vec::new();
        serve_stdio(
            &mut std::io::Cursor::new(input),
            &mut out,
            WorkerConfig::default(),
        )?;

        let mut reader = std::io::Cursor::new(out);
        let mut resps = Vec::new();
        while let Some((_, body)) = mcp::read_message(&mut reader)? {
            resps.push(mcp::parse_json(&body)?);
        }
        assert_eq!(resps.len(), 5);

        let Some(Json::Array(syms)) = resps[1].get("payload").and_then(|p| p.get("symbols")) else {
            return Err(format!("missing symbols: {:?}", resps[1]));
        };
        assert!(syms.len() >= 5, "expected >= 5 symbols, got {syms:?}");
        assert!(
            syms.iter()
                .any(|s| s.get("name").and_then(Json::as_str) == Some("Point")
                    && s.get("kind").and_then(Json::as_i64) == Some(23))
        );

        let def_line = resps[2]
            .get("payload")
            .and_then(|p| p.get("location"))
            .and_then(|l| l.get("line"))
            .and_then(Json::as_i64);
        assert_eq!(
            def_line,
            Some(4),
            "expected helper def line 4: {:?}",
            resps[2]
        );

        let decl_line = resps[3]
            .get("payload")
            .and_then(|p| p.get("location"))
            .and_then(|l| l.get("line"))
            .and_then(Json::as_i64);
        assert_eq!(
            decl_line,
            Some(3),
            "expected ext_op decl line 3: {:?}",
            resps[3]
        );

        let formatted = resps[4]
            .get("payload")
            .and_then(|p| p.get("formatted"))
            .and_then(Json::as_str)
            .ok_or("expected formatted text")?;
        assert_eq!(
            resps[4]
                .get("payload")
                .and_then(|p| p.get("changed"))
                .and_then(Json::as_bool),
            Some(true)
        );

        let reqs2 = [
            format!(
                r#"{{"id":6,"op":"overlay_update","params":{{"path":"virtual/fmt.sn","version":2,"text":"{}"}}}}"#,
                inspect::json_escape(formatted)
            ),
            r#"{"id":7,"op":"lsp_query","params":{"kind":"formatting","path":"virtual/fmt.sn","line":0,"col":0,"version":2}}"#.to_owned(),
        ];
        let mut input2 = Vec::new();
        for r in &reqs2 {
            input2.extend_from_slice(format!("Content-Length: {}\r\n\r\n{r}", r.len()).as_bytes());
        }
        let mut out2 = Vec::new();
        serve_stdio(
            &mut std::io::Cursor::new(input2),
            &mut out2,
            WorkerConfig::default(),
        )?;
        let mut reader2 = std::io::Cursor::new(out2);
        let mut resps2 = Vec::new();
        while let Some((_, body)) = mcp::read_message(&mut reader2)? {
            resps2.push(mcp::parse_json(&body)?);
        }
        assert_eq!(
            resps2[1]
                .get("payload")
                .and_then(|p| p.get("changed"))
                .and_then(Json::as_bool),
            Some(false)
        );
        Ok(())
    }

    #[test]
    fn unknown_op_and_query_kind_sanitize_and_bound_error_tokens() -> Result<(), String> {
        let mut state = WorkerState::new();
        let cfg = WorkerConfig::default();
        let dirty = format!(
            "bad_\x1b[31mSRX-PQC-\x1b[32mSK1:worker_op_canary_1_{}",
            "z".repeat(256)
        );

        let bad_op_req = Json::obj([
            ("id", Json::Number(1)),
            ("op", Json::s(&dirty)),
            ("params", Json::obj([])),
        ]);
        let bad_op_resp = dispatch_request(&bad_op_req, &mut state, &cfg);
        assert_eq!(bad_op_resp.get("ok").and_then(Json::as_bool), Some(false));
        let op_err = bad_op_resp
            .get("payload")
            .and_then(|p| p.get("error"))
            .and_then(Json::as_str)
            .ok_or("missing error message for unknown op")?;
        assert!(op_err.len() <= 256, "error message not bounded: {op_err}");
        assert!(op_err.contains("[REDACTED:K-INV-12]"), "got: {op_err}");
        assert!(!op_err.contains("worker_op_canary_1"));
        assert!(!op_err.contains('\x1b'));

        let ov_req = Json::obj([
            ("id", Json::Number(0)),
            ("op", Json::s("overlay_update")),
            (
                "params",
                Json::obj([
                    ("path", Json::s("virtual/a.sn")),
                    ("version", Json::Number(1)),
                    ("text", Json::s("pub fn f() -> U64 ! {} { 1 }\n")),
                ]),
            ),
        ]);
        assert_eq!(
            dispatch_request(&ov_req, &mut state, &cfg)
                .get("ok")
                .and_then(Json::as_bool),
            Some(true)
        );

        let bad_kind_req = Json::obj([
            ("id", Json::Number(2)),
            ("op", Json::s("lsp_query")),
            (
                "params",
                Json::obj([
                    ("kind", Json::s(&dirty)),
                    ("path", Json::s("virtual/a.sn")),
                    ("line", Json::Number(0)),
                    ("col", Json::Number(0)),
                    ("version", Json::Number(1)),
                ]),
            ),
        ]);
        let bad_kind_resp = dispatch_request(&bad_kind_req, &mut state, &cfg);
        assert_eq!(bad_kind_resp.get("ok").and_then(Json::as_bool), Some(false));
        let kind_err = bad_kind_resp
            .get("payload")
            .and_then(|p| p.get("error"))
            .and_then(Json::as_str)
            .ok_or("missing error message for unknown lsp_query kind")?;
        assert!(kind_err.contains("[REDACTED:K-INV-12]"), "got: {kind_err}");
        assert!(!kind_err.contains("worker_op_canary_1"));
        assert!(!kind_err.contains('\x1b'));
        Ok(())
    }

    #[test]
    fn cap_outgoing_worker_message_converts_oversized_payload_to_error_envelope()
    -> Result<(), String> {
        #[cfg(miri)]
        let cap_limit = 1_024usize;
        #[cfg(not(miri))]
        let cap_limit = mcp::MAX_MCP_MESSAGE_BYTES;
        let big = "x".repeat(cap_limit + 1);
        #[cfg(miri)]
        let capped = cap_outgoing_worker_message_with_limit(42, big, cap_limit);
        #[cfg(not(miri))]
        let capped = cap_outgoing_worker_message(42, big);
        assert!(capped.len() <= cap_limit);
        let parsed = mcp::parse_json(&capped)?;
        assert_eq!(parsed.get("id").and_then(Json::as_i64), Some(42));
        assert_eq!(parsed.get("ok").and_then(Json::as_bool), Some(false));
        let err = parsed
            .get("payload")
            .and_then(|p| p.get("error"))
            .and_then(Json::as_str)
            .ok_or("missing worker cap error")?;
        assert!(err.contains("exceeds"), "got: {err}");
        Ok(())
    }
}
