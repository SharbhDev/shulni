//! Harness-side `edit-CAS` YAML sidecars, locked `K <= 4` byte-span patching, and scrubbed JSONL.

use crate::CompileConfig;
use crate::backend_common;
use crate::frontend::{self, Diagnostic, FixKind, Span};
use crate::inspect;
use crate::ir::{FnIr, ModuleIr};
use crate::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const MAX_SIDECAR_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SOURCE_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CACHE_SCAN_DEPTH: usize = 16;
const MAX_CACHE_SCAN_ENTRIES: usize = 16_384;
const MAX_SIDECAR_FUNCTIONS: usize = 16_384;
const MAX_YAML_ERROR_SNIPPET_CHARS: usize = 120;

fn sanitize_yaml_error_token(raw: &str) -> String {
    let scrubbed: String = inspect::scrub_and_strip_terminal_escapes(raw)
        .chars()
        .filter(|&ch| ch != '\n' && ch != '\t')
        .collect();
    let mut out = String::new();
    for (count, ch) in scrubbed.chars().enumerate() {
        if count >= MAX_YAML_ERROR_SNIPPET_CHARS {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn parse_strict_usize(raw: &str, label: &str) -> Result<usize, String> {
    let t = raw.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid {label} '{}': expected unsigned decimal digits.",
            sanitize_yaml_error_token(t)
        ));
    }
    t.parse::<usize>()
        .map_err(|e| format!("Invalid {label} '{}': {e}", sanitize_yaml_error_token(t)))
}

fn parse_strict_u32(raw: &str, label: &str) -> Result<u32, String> {
    let t = raw.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid {label} '{}': expected unsigned decimal digits.",
            sanitize_yaml_error_token(t)
        ));
    }
    t.parse::<u32>()
        .map_err(|e| format!("Invalid {label} '{}': {e}", sanitize_yaml_error_token(t)))
}

fn parse_strict_u64(raw: &str, label: &str) -> Result<u64, String> {
    let t = raw.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid {label} '{}': expected unsigned decimal digits.",
            sanitize_yaml_error_token(t)
        ));
    }
    t.parse::<u64>()
        .map_err(|e| format!("Invalid {label} '{}': {e}", sanitize_yaml_error_token(t)))
}

fn check_parent_dir_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        backend_common::reject_symlink_dir(parent)?;
    }
    Ok(())
}

fn read_regular_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    check_parent_dir_nofollow(path)?;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!(
            "Path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_open_custom_flags());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let fmeta = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if crate::backend_common::is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(format!("Path '{}' is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(format!(
                "Path '{}' changed identity while opening",
                path.display()
            ));
        }
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    Ok(buf)
}

fn write_new_temp_file(tmp_path: &Path, bytes: &[u8], restrict_mode: bool) -> Result<(), String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_open_custom_flags());
        if restrict_mode {
            opts.mode(0o600);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = restrict_mode;
    }
    let mut file = opts
        .open(tmp_path)
        .map_err(|e| format!("Failed creating temp file '{}': {e}", tmp_path.display()))?;
    let fmeta = file.metadata().map_err(|e| {
        let _ = fs::remove_file(tmp_path);
        format!("Failed stating temp file '{}': {e}", tmp_path.display())
    })?;
    if crate::backend_common::is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(tmp_path);
        return Err(format!(
            "Temp file '{}' is not a regular file",
            tmp_path.display()
        ));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(tmp_path);
        return Err(format!(
            "Failed writing temp file '{}': {e}",
            tmp_path.display()
        ));
    }
    Ok(())
}

/// Current `edit-CAS` sidecar YAML schema version (`design/rfc-seam-contracts.md`).
pub const SIDECAR_SCHEMA_VERSION: u32 = 3;

/// Default maximum cache footprint across `leases/` and `ir/` (`50 MiB`, `specs/sn.md` §5).
pub const MAX_CACHE_BYTES: u64 = 50 * 1024 * 1024;

/// Maximum coupled functions allowed in one atomic batch refactor.
pub const MAX_BATCH_FUNCTIONS: usize = 4;

/// Number of prompt epochs retained per source file inside `target/sn-cache/leases/`.
pub const MAX_RETAINED_EPOCHS: usize = 8;

/// Minimum age before orphaned `.tmp.*` files may be evicted.
pub const TMP_MIN_AGE_SECS: u64 = 60;

/// Sidecar entry for one function inside a `.sn` module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionLease {
    pub handle: String,
    pub name: String,
    pub start_line: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
    pub body_hash: String,
    pub sig_hash: String,
    pub contract_hash: String,
    pub dep_env_hash: String,
    pub inferred_effect_hash: String,
    pub inferred_frame_bytes: usize,
}

/// Regenerable module lease sidecar stored under `target/sn-cache/leases/<epoch>_<path16>.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sidecar {
    pub schema_version: u32,
    pub hash_alg: String,
    pub prompt_epoch: u64,
    pub file_path: String,
    pub file_hash: String,
    pub extern_attrs_hash: String,
    pub functions: Vec<FunctionLease>,
}

/// One proposed edit inside a locked `K <= 4` batch patch.
#[derive(Clone, Debug)]
pub struct PatchOp {
    pub target_file: PathBuf,
    pub handle: String,
    pub expect_body_hash: String,
    pub expect_sig_hash: String,
    pub expect_file_hash: String,
    pub start_byte: Option<usize>,
    pub end_byte: Option<usize>,
    pub new_content: String,
}

/// One contract or capability lock violation emitted under `cas-patch --lock-contracts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractLockViolation {
    pub diag: Diagnostic,
    pub handle: String,
}

/// Error returned by `load_lease_sidecar`, `validate_locked_candidate`, and `apply_batch_patch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CasError {
    StaleHandle(String),
    SplitRequired(String),
    OverlapSpan(String),
    ContractLocked(Vec<ContractLockViolation>),
    CandidateCheckFailed(Vec<Diagnostic>),
    LockFailed(String),
    Io(String),
}

fn normalize_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn path_hash16(path: &Path) -> String {
    let norm = normalize_path(path);
    let digest = sha256_hex(norm.to_string_lossy().as_bytes());
    digest[..16.min(digest.len())].to_owned()
}

/// Returns the deterministic lease path `cache_dir/leases/<epoch>_<path_hash16>.yaml`.
pub fn lease_path_for(cache_dir: &Path, epoch: u64, target_path: &Path) -> PathBuf {
    let key = path_hash16(target_path);
    cache_dir.join("leases").join(format!("{epoch}_{key}.yaml"))
}

/// Returns the canonical `@fn:k` handle for top-level source declaration index `k`.
///
/// Canonical numbering (`specs/sn.md` §6): `k` is the index of the top-level `fn`
/// declaration in source order, before monomorphization.
pub fn source_fn_handle(idx: usize) -> String {
    format!("@fn:{idx}")
}

/// Maps each top-level function name to its canonical `@fn:k` handle.
pub fn source_fn_handles(ast: &frontend::Module) -> BTreeMap<String, String> {
    ast.functions
        .iter()
        .enumerate()
        .map(|(idx, f)| (f.name.clone(), source_fn_handle(idx)))
        .collect()
}

fn ir_effect_hash(f: &FnIr) -> String {
    sha256_hex(&f.inferred_effects.0.to_le_bytes())
}

fn src_slice(src: &str, span: Span) -> &str {
    src.get(span.start_byte..span.end_byte).unwrap_or("")
}

/// Joins per-instance hashes in instance-name order so that IR order cannot change the result.
fn aggregate_hash(tag: &str, instances: &[&FnIr], field: impl Fn(&FnIr) -> String) -> String {
    let mut parts: Vec<String> = instances
        .iter()
        .map(|f| format!("{}={}", f.name, field(f)))
        .collect();
    parts.sort();
    sha256_hex(format!("mono-{tag}|{}", parts.join("|")).as_bytes())
}

/// Builds one lease for a top-level source declaration and its post-mono IR instances.
///
/// A non-generic declaration has exactly one IR function with the same name; its lease
/// copies the IR hashes. A generic declaration aggregates every monomorphized instance.
/// An uninstantiated generic hashes its source text, so sibling drift stays visible.
fn canonical_lease(
    idx: usize,
    decl: &frontend::FnDecl,
    instances: &[&FnIr],
    src: &str,
) -> FunctionLease {
    let (body_hash, sig_hash, contract_hash, dep_env_hash, inferred_effect_hash) = match instances {
        [only] if only.name == decl.name => (
            only.body_hash.clone(),
            only.sig_hash.clone(),
            only.contract_hash.clone(),
            only.dep_env_hash.clone(),
            ir_effect_hash(only),
        ),
        [] => {
            let params: Vec<String> = decl
                .params
                .iter()
                .map(|p| format!("{}:{}", p.name, p.ty))
                .collect();
            let tparams: Vec<&str> = decl.type_params.iter().map(|t| t.name.as_str()).collect();
            let contracts: Vec<&str> = decl
                .contracts
                .iter()
                .map(|c| src_slice(src, c.span))
                .collect();
            let sig = format!(
                "uninstantiated|pub={}|name={}|tparams=[{}]|params=[{}]|ret={}|eff={:?}",
                decl.is_pub,
                decl.name,
                tparams.join(","),
                params.join(","),
                decl.ret_ty,
                decl.effects
            );
            let contract = format!(
                "uninstantiated|attrs={}|contracts=[{}]",
                decl.attrs.canonical_names().join(","),
                contracts.join("|")
            );
            (
                sha256_hex(format!("uninstantiated|{}", src_slice(src, decl.span)).as_bytes()),
                sha256_hex(sig.as_bytes()),
                sha256_hex(contract.as_bytes()),
                sha256_hex(b"uninstantiated"),
                sha256_hex(format!("uninstantiated|{:?}", decl.effects).as_bytes()),
            )
        }
        many => (
            aggregate_hash("body", many, |f| f.body_hash.clone()),
            aggregate_hash("sig", many, |f| f.sig_hash.clone()),
            aggregate_hash("contract", many, |f| f.contract_hash.clone()),
            aggregate_hash("dep", many, |f| f.dep_env_hash.clone()),
            aggregate_hash("effect", many, ir_effect_hash),
        ),
    };
    FunctionLease {
        handle: source_fn_handle(idx),
        name: decl.name.clone(),
        start_line: decl.span.line,
        end_line: decl.span.end_line,
        start_byte: decl.span.start_byte,
        end_byte: decl.span.end_byte,
        body_hash,
        sig_hash,
        contract_hash,
        dep_env_hash,
        inferred_effect_hash,
        inferred_frame_bytes: instances
            .iter()
            .map(|f| f.frame_layout.frame_bytes)
            .max()
            .unwrap_or(0),
    }
}

/// Canonical leases plus IR functions that map to no top-level declaration.
struct CanonicalFns<'m> {
    leases: Vec<FunctionLease>,
    /// `impl` methods and synthesized `dispatch__*` functions (not addressable by `@fn:k`).
    unmapped: Vec<&'m FnIr>,
}

/// Groups post-mono IR functions under their top-level source declaration by byte span.
///
/// Monomorphized instances keep the span of their generic source declaration.
fn canonical_fns<'m>(module: &'m ModuleIr, src: &str) -> CanonicalFns<'m> {
    let Ok(ast) = frontend::parse_module(&module.module_path, src) else {
        return CanonicalFns {
            leases: Vec::new(),
            unmapped: module.functions.iter().collect(),
        };
    };
    let mut by_span: BTreeMap<(usize, usize), Vec<&FnIr>> = BTreeMap::new();
    for f in &module.functions {
        by_span
            .entry((f.span.start_byte, f.span.end_byte))
            .or_default()
            .push(f);
    }
    let mut leases = Vec::with_capacity(ast.functions.len());
    for (idx, decl) in ast.functions.iter().enumerate() {
        let key = (decl.span.start_byte, decl.span.end_byte);
        let instances = by_span.remove(&key).unwrap_or_default();
        leases.push(canonical_lease(idx, decl, &instances, src));
    }
    let unmapped = by_span.into_values().flatten().collect();
    CanonicalFns { leases, unmapped }
}

/// Builds a v3 `Sidecar` from checked `ModuleIr` and the exact source text it came from.
///
/// Handles follow the canonical source-order numbering of [`source_fn_handle`].
pub fn build_sidecar(module: &ModuleIr, src: &str, epoch: u64) -> Sidecar {
    let functions = canonical_fns(module, src).leases;
    Sidecar {
        schema_version: SIDECAR_SCHEMA_VERSION,
        hash_alg: "sha256".to_owned(),
        prompt_epoch: epoch,
        file_path: module.module_path.clone(),
        file_hash: module.source_hash.clone(),
        extern_attrs_hash: module.extern_attrs_hash.clone(),
        functions,
    }
}

/// Serializes a `Sidecar` into canonical v3 YAML (`specs/sn.md` §5).
pub fn render_sidecar_yaml(sidecar: &Sidecar) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "schema_version: {}", sidecar.schema_version);
    let _ = writeln!(
        out,
        "hash_alg: \"{}\"",
        inspect::json_escape(&sidecar.hash_alg)
    );
    let _ = writeln!(out, "prompt_epoch: {}", sidecar.prompt_epoch);
    let _ = writeln!(
        out,
        "file_path: \"{}\"",
        inspect::json_escape(&sidecar.file_path)
    );
    let _ = writeln!(
        out,
        "file_hash: \"{}\"",
        inspect::json_escape(&sidecar.file_hash)
    );
    let _ = writeln!(
        out,
        "extern_attrs_hash: \"{}\"",
        inspect::json_escape(&sidecar.extern_attrs_hash)
    );
    let _ = writeln!(out, "functions:");
    for f in &sidecar.functions {
        let _ = writeln!(out, "  - handle: \"{}\"", inspect::json_escape(&f.handle));
        let _ = writeln!(out, "    name: \"{}\"", inspect::json_escape(&f.name));
        let _ = writeln!(
            out,
            "    span: {{ start_line: {}, end_line: {}, start_byte: {}, end_byte: {} }}",
            f.start_line, f.end_line, f.start_byte, f.end_byte
        );
        let _ = writeln!(
            out,
            "    body_hash: \"{}\"",
            inspect::json_escape(&f.body_hash)
        );
        let _ = writeln!(
            out,
            "    sig_hash: \"{}\"",
            inspect::json_escape(&f.sig_hash)
        );
        let _ = writeln!(
            out,
            "    contract_hash: \"{}\"",
            inspect::json_escape(&f.contract_hash)
        );
        let _ = writeln!(
            out,
            "    dep_env_hash: \"{}\"",
            inspect::json_escape(&f.dep_env_hash)
        );
        let _ = writeln!(
            out,
            "    inferred_effect_hash: \"{}\"",
            inspect::json_escape(&f.inferred_effect_hash)
        );
        let _ = writeln!(out, "    inferred_frame_bytes: {}", f.inferred_frame_bytes);
    }
    out
}

fn decode_hex_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let end = pos
        .checked_add(4)
        .ok_or_else(|| "Truncated \\uXXXX escape in sidecar YAML.".to_owned())?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| "Truncated \\uXXXX escape in sidecar YAML.".to_owned())?;
    let mut val = 0u16;
    for &b in slice {
        let digit = match b {
            b'0'..=b'9' => u16::from(b - b'0'),
            b'a'..=b'f' => u16::from(b - b'a' + 10),
            b'A'..=b'F' => u16::from(b - b'A' + 10),
            _ => return Err("Invalid hex digit in \\uXXXX escape in sidecar YAML.".to_owned()),
        };
        val = (val << 4) | digit;
    }
    *pos = end;
    Ok(val)
}

fn decode_unicode_escape(bytes: &[u8], pos: &mut usize) -> Result<char, String> {
    let first = decode_hex_u16(bytes, pos)?;
    if (0xD800..=0xDBFF).contains(&first) {
        let next_end = pos
            .checked_add(2)
            .ok_or_else(|| "Missing low UTF-16 surrogate in sidecar YAML.".to_owned())?;
        if bytes.get(*pos..next_end) != Some(b"\\u") {
            return Err("Missing low UTF-16 surrogate in sidecar YAML.".to_owned());
        }
        *pos = next_end;
        let second = decode_hex_u16(bytes, pos)?;
        if !(0xDC00..=0xDFFF).contains(&second) {
            return Err("Invalid low UTF-16 surrogate in sidecar YAML.".to_owned());
        }
        char::decode_utf16([first, second])
            .next()
            .ok_or_else(|| "Invalid UTF-16 surrogate pair in sidecar YAML.".to_owned())?
            .map_err(|_| "Invalid UTF-16 surrogate pair in sidecar YAML.".to_owned())
    } else if (0xDC00..=0xDFFF).contains(&first) {
        Err("Unpaired low UTF-16 surrogate in sidecar YAML.".to_owned())
    } else {
        char::from_u32(u32::from(first))
            .ok_or_else(|| "Invalid Unicode scalar in sidecar YAML.".to_owned())
    }
}

fn unquote_yaml(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.chars()
        .any(|ch| ch.is_control() || backend_common::is_bidi_or_invisible(ch))
    {
        return Err(format!(
            "Unescaped control or invisible character in YAML string '{}'.",
            sanitize_yaml_error_token(t)
        ));
    }
    if !t.starts_with('"') {
        return Ok(t.to_owned());
    }
    let bytes = t.as_bytes();
    if bytes.len() < 2 || bytes[bytes.len() - 1] != b'"' {
        return Err(format!(
            "Unterminated quoted YAML string '{}'.",
            sanitize_yaml_error_token(t)
        ));
    }
    let mut out = Vec::new();
    let mut pos = 1usize;
    let end = bytes.len() - 1;
    while pos < end {
        let b = bytes[pos];
        pos += 1;
        match b {
            b'"' => {
                return Err(format!(
                    "Unescaped quote in YAML string '{}'.",
                    sanitize_yaml_error_token(t)
                ));
            }
            b'\\' => {
                if pos >= end {
                    return Err(format!(
                        "Truncated escape in YAML string '{}'.",
                        sanitize_yaml_error_token(t)
                    ));
                }
                let esc = bytes[pos];
                pos += 1;
                match esc {
                    b'"' => out.push(b'"'),
                    b'\\' => out.push(b'\\'),
                    b'/' => out.push(b'/'),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'u' => {
                        let ch = decode_unicode_escape(&bytes[..end], &mut pos)?;
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    _ => {
                        return Err(format!(
                            "Unknown escape in YAML string '{}'.",
                            sanitize_yaml_error_token(t)
                        ));
                    }
                }
            }
            0x00..=0x1F => {
                return Err(format!(
                    "Unescaped control byte in YAML string '{}'.",
                    sanitize_yaml_error_token(t)
                ));
            }
            _ => out.push(b),
        }
    }
    String::from_utf8(out).map_err(|_| {
        format!(
            "Invalid UTF-8 in YAML string '{}'.",
            sanitize_yaml_error_token(t)
        )
    })
}

fn parse_span_inline(raw: &str) -> Result<(usize, usize, usize, usize), String> {
    let t = raw.trim();
    let inner = t
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| format!("Invalid span object '{}'.", sanitize_yaml_error_token(raw)))?;
    let mut start_line = None;
    let mut end_line = None;
    let mut start_byte = None;
    let mut end_byte = None;
    for part in inner.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once(':') else {
            return Err(format!(
                "Malformed span entry '{}'.",
                sanitize_yaml_error_token(part)
            ));
        };
        let key = k.trim();
        let parsed = parse_strict_usize(v, "span integer")?;
        match key {
            "start_line" => {
                if start_line.is_some() {
                    return Err("Duplicate span.start_line.".to_owned());
                }
                start_line = Some(parsed);
            }
            "end_line" => {
                if end_line.is_some() {
                    return Err("Duplicate span.end_line.".to_owned());
                }
                end_line = Some(parsed);
            }
            "start_byte" => {
                if start_byte.is_some() {
                    return Err("Duplicate span.start_byte.".to_owned());
                }
                start_byte = Some(parsed);
            }
            "end_byte" => {
                if end_byte.is_some() {
                    return Err("Duplicate span.end_byte.".to_owned());
                }
                end_byte = Some(parsed);
            }
            other => {
                return Err(format!(
                    "Unknown span field '{}'.",
                    sanitize_yaml_error_token(other)
                ));
            }
        }
    }
    let start_line = start_line.ok_or_else(|| "Missing span.start_line.".to_owned())?;
    let end_line = end_line.ok_or_else(|| "Missing span.end_line.".to_owned())?;
    let start_byte = start_byte.ok_or_else(|| "Missing span.start_byte.".to_owned())?;
    let end_byte = end_byte.ok_or_else(|| "Missing span.end_byte.".to_owned())?;
    if start_line > end_line {
        return Err(format!(
            "Invalid span line range {start_line}..{end_line}: start_line exceeds end_line."
        ));
    }
    if start_byte > end_byte {
        return Err(format!(
            "Invalid span byte range {start_byte}..{end_byte}: start_byte exceeds end_byte."
        ));
    }
    Ok((start_line, end_line, start_byte, end_byte))
}

#[derive(Default)]
struct FnLeaseBuilder {
    handle: String,
    name: Option<String>,
    span: Option<(usize, usize, usize, usize)>,
    body_hash: Option<String>,
    sig_hash: Option<String>,
    contract_hash: Option<String>,
    dep_env_hash: Option<String>,
    inferred_effect_hash: Option<String>,
    inferred_frame_bytes: Option<usize>,
}

impl FnLeaseBuilder {
    fn build(self) -> Result<FunctionLease, String> {
        let h = self.handle;
        if h.is_empty() {
            return Err("Function lease missing handle.".to_owned());
        }
        let (start_line, end_line, start_byte, end_byte) = self
            .span
            .ok_or_else(|| format!("Function lease '{h}' missing span."))?;
        Ok(FunctionLease {
            name: self
                .name
                .ok_or_else(|| format!("Function lease '{h}' missing name."))?,
            start_line,
            end_line,
            start_byte,
            end_byte,
            body_hash: self
                .body_hash
                .ok_or_else(|| format!("Function lease '{h}' missing body_hash."))?,
            sig_hash: self
                .sig_hash
                .ok_or_else(|| format!("Function lease '{h}' missing sig_hash."))?,
            contract_hash: self
                .contract_hash
                .ok_or_else(|| format!("Function lease '{h}' missing contract_hash."))?,
            dep_env_hash: self
                .dep_env_hash
                .ok_or_else(|| format!("Function lease '{h}' missing dep_env_hash."))?,
            inferred_effect_hash: self
                .inferred_effect_hash
                .ok_or_else(|| format!("Function lease '{h}' missing inferred_effect_hash."))?,
            inferred_frame_bytes: self
                .inferred_frame_bytes
                .ok_or_else(|| format!("Function lease '{h}' missing inferred_frame_bytes."))?,
            handle: h,
        })
    }
}

/// Parses canonical v3 sidecar YAML and fails closed on old or unknown schema versions.
pub fn parse_sidecar_yaml(raw: &str) -> Result<Sidecar, String> {
    parse_sidecar_yaml_capped(raw, MAX_SIDECAR_FUNCTIONS)
}

fn parse_sidecar_yaml_capped(raw: &str, max_functions: usize) -> Result<Sidecar, String> {
    let mut schema_version: Option<u32> = None;
    let mut hash_alg: Option<String> = None;
    let mut prompt_epoch: Option<u64> = None;
    let mut file_path: Option<String> = None;
    let mut file_hash: Option<String> = None;
    let mut extern_attrs_hash: Option<String> = None;
    let mut seen_handles: BTreeSet<String> = BTreeSet::new();
    let mut functions: Vec<FunctionLease> = Vec::new();
    let mut current: Option<FnLeaseBuilder> = None;

    for line in raw.lines() {
        if line
            .chars()
            .any(|ch| (ch.is_control() && ch != '\t') || backend_common::is_bidi_or_invisible(ch))
        {
            return Err(format!(
                "Unescaped control or invisible character in sidecar YAML line: '{}'.",
                sanitize_yaml_error_token(line.trim())
            ));
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "functions:" {
            continue;
        }
        if let Some(after_dash) = trimmed.strip_prefix("- handle:") {
            if let Some(prev) = current.take() {
                functions.push(prev.build()?);
            }
            if functions.len() >= max_functions {
                return Err(format!(
                    "Sidecar function lease count exceeded maximum ({max_functions})."
                ));
            }
            let handle = unquote_yaml(after_dash)?;
            if handle.is_empty() {
                return Err("Empty function lease handle.".to_owned());
            }
            if !seen_handles.insert(handle.clone()) {
                return Err(format!(
                    "Duplicate function lease handle '{}'.",
                    sanitize_yaml_error_token(&handle)
                ));
            }
            current = Some(FnLeaseBuilder {
                handle,
                ..FnLeaseBuilder::default()
            });
            continue;
        }
        let Some((key, val)) = trimmed.split_once(':') else {
            return Err(format!(
                "Malformed sidecar YAML line: '{}'.",
                sanitize_yaml_error_token(trimmed)
            ));
        };
        let key = key.trim();
        let val = val.trim();
        if let Some(func) = current.as_mut() {
            match key {
                "name" => {
                    if func.name.is_some() {
                        return Err(format!(
                            "Duplicate name for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.name = Some(unquote_yaml(val)?);
                }
                "span" => {
                    if func.span.is_some() {
                        return Err(format!(
                            "Duplicate span for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.span = Some(parse_span_inline(val)?);
                }
                "body_hash" => {
                    if func.body_hash.is_some() {
                        return Err(format!(
                            "Duplicate body_hash for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.body_hash = Some(unquote_yaml(val)?);
                }
                "sig_hash" => {
                    if func.sig_hash.is_some() {
                        return Err(format!(
                            "Duplicate sig_hash for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.sig_hash = Some(unquote_yaml(val)?);
                }
                "contract_hash" => {
                    if func.contract_hash.is_some() {
                        return Err(format!(
                            "Duplicate contract_hash for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.contract_hash = Some(unquote_yaml(val)?);
                }
                "dep_env_hash" => {
                    if func.dep_env_hash.is_some() {
                        return Err(format!(
                            "Duplicate dep_env_hash for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.dep_env_hash = Some(unquote_yaml(val)?);
                }
                "inferred_effect_hash" => {
                    if func.inferred_effect_hash.is_some() {
                        return Err(format!(
                            "Duplicate inferred_effect_hash for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.inferred_effect_hash = Some(unquote_yaml(val)?);
                }
                "inferred_frame_bytes" => {
                    if func.inferred_frame_bytes.is_some() {
                        return Err(format!(
                            "Duplicate inferred_frame_bytes for '{}'.",
                            sanitize_yaml_error_token(&func.handle)
                        ));
                    }
                    func.inferred_frame_bytes =
                        Some(parse_strict_usize(val, "inferred_frame_bytes")?);
                }
                other => {
                    return Err(format!(
                        "Unknown function lease field '{}'.",
                        sanitize_yaml_error_token(other)
                    ));
                }
            }
        } else {
            match key {
                "schema_version" => {
                    if schema_version.is_some() {
                        return Err("Duplicate sidecar field 'schema_version'.".to_owned());
                    }
                    schema_version = Some(parse_strict_u32(val, "schema_version")?);
                }
                "hash_alg" => {
                    if hash_alg.is_some() {
                        return Err("Duplicate sidecar field 'hash_alg'.".to_owned());
                    }
                    hash_alg = Some(unquote_yaml(val)?);
                }
                "prompt_epoch" => {
                    if prompt_epoch.is_some() {
                        return Err("Duplicate sidecar field 'prompt_epoch'.".to_owned());
                    }
                    prompt_epoch = Some(parse_strict_u64(val, "prompt_epoch")?);
                }
                "file_path" => {
                    if file_path.is_some() {
                        return Err("Duplicate sidecar field 'file_path'.".to_owned());
                    }
                    file_path = Some(unquote_yaml(val)?);
                }
                "file_hash" => {
                    if file_hash.is_some() {
                        return Err("Duplicate sidecar field 'file_hash'.".to_owned());
                    }
                    file_hash = Some(unquote_yaml(val)?);
                }
                "extern_attrs_hash" => {
                    if extern_attrs_hash.is_some() {
                        return Err("Duplicate sidecar field 'extern_attrs_hash'.".to_owned());
                    }
                    extern_attrs_hash = Some(unquote_yaml(val)?);
                }
                other => {
                    return Err(format!(
                        "Unknown sidecar field '{}'.",
                        sanitize_yaml_error_token(other)
                    ));
                }
            }
        }
    }
    if let Some(last) = current.take() {
        functions.push(last.build()?);
    }

    let ver = schema_version.ok_or_else(|| "Sidecar missing schema_version.".to_owned())?;
    if ver != SIDECAR_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported sidecar schema_version {ver}; expected {SIDECAR_SCHEMA_VERSION}."
        ));
    }
    let alg = hash_alg.ok_or_else(|| "Sidecar missing hash_alg.".to_owned())?;
    if alg != "sha256" {
        return Err(format!(
            "Unsupported sidecar hash_alg '{}'.",
            sanitize_yaml_error_token(&alg)
        ));
    }
    Ok(Sidecar {
        schema_version: ver,
        hash_alg: alg,
        prompt_epoch: prompt_epoch.ok_or_else(|| "Sidecar missing prompt_epoch.".to_owned())?,
        file_path: file_path.ok_or_else(|| "Sidecar missing file_path.".to_owned())?,
        file_hash: file_hash.ok_or_else(|| "Sidecar missing file_hash.".to_owned())?,
        extern_attrs_hash: extern_attrs_hash
            .ok_or_else(|| "Sidecar missing extern_attrs_hash.".to_owned())?,
        functions,
    })
}

/// Loads a persisted v3 lease sidecar; fails closed with `StaleHandle` on miss, corruption, or non-v3.
pub fn load_lease_sidecar(
    cache_dir: &Path,
    epoch: u64,
    target_path: &Path,
) -> Result<Sidecar, CasError> {
    let path = lease_path_for(cache_dir, epoch, target_path);
    let bytes = read_regular_capped(&path, MAX_SIDECAR_BYTES).map_err(|e| {
        CasError::StaleHandle(format!(
            "Missing or invalid lease sidecar '{}' for epoch {epoch}: {e}. Run cas-index.",
            path.display()
        ))
    })?;
    let raw = String::from_utf8(bytes).map_err(|e| {
        CasError::StaleHandle(format!(
            "Invalid UTF-8 lease sidecar '{}': {e}. Run cas-index.",
            path.display()
        ))
    })?;
    parse_sidecar_yaml(&raw).map_err(|e| {
        CasError::StaleHandle(format!(
            "Invalid or stale lease sidecar '{}': {e}. Run cas-index.",
            path.display()
        ))
    })
}

/// Atomically writes a v3 lease sidecar under `cache_dir/leases/`, retains `N = 8` epochs, and caps size.
pub fn write_sidecar(
    cache_dir: &Path,
    sidecar: &Sidecar,
    max_bytes: u64,
) -> Result<PathBuf, String> {
    static SIDECAR_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let leases_dir = cache_dir.join("leases");
    backend_common::ensure_safe_dir_nofollow(&leases_dir)?;
    let key = path_hash16(Path::new(&sidecar.file_path));
    let final_name = format!("{}_{key}.yaml", sidecar.prompt_epoch);
    let final_path = leases_dir.join(&final_name);
    backend_common::reject_symlink_or_nonfile(&final_path)?;
    let seq = SIDECAR_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = leases_dir.join(format!(".{final_name}.tmp.{}.{seq}", process::id()));
    let body = render_sidecar_yaml(sidecar);
    write_new_temp_file(&tmp_path, body.as_bytes(), true)?;
    if let Err(e) = backend_common::reject_symlink_dir(&leases_dir) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = backend_common::reject_symlink_or_nonfile(&final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed renaming temp sidecar: {e}")
    })?;
    prune_retained_epochs(&leases_dir, &key, MAX_RETAINED_EPOCHS);
    enforce_cache_cap(cache_dir, max_bytes)?;
    Ok(final_path)
}

fn prune_retained_epochs(leases_dir: &Path, path_key: &str, max_epochs: usize) {
    let Ok(entries) = fs::read_dir(leases_dir) else {
        return;
    };
    let suffix = format!("_{path_key}.yaml");
    let mut matching: Vec<(u64, PathBuf)> = Vec::new();
    for entry in entries.take(MAX_CACHE_SCAN_ENTRIES).flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') {
            continue;
        }
        let Some(epoch_str) = name_str.strip_suffix(&suffix) else {
            continue;
        };
        if !epoch_str.is_empty()
            && epoch_str.bytes().all(|b| b.is_ascii_digit())
            && let Ok(ep) = epoch_str.parse::<u64>()
        {
            matching.push((ep, entry.path()));
        }
    }
    if matching.len() <= max_epochs {
        return;
    }
    matching.sort_by_key(|(ep, _)| *ep);
    let drop_count = matching.len() - max_epochs;
    for (_, path) in matching.into_iter().take(drop_count) {
        if fs::symlink_metadata(&path).is_ok_and(|m| {
            !crate::backend_common::is_symlink_or_reparse(&m) && m.file_type().is_file()
        }) {
            let _ = fs::remove_file(path);
        }
    }
}

fn collect_cache_files(
    dir: &Path,
    bucket: u8,
    depth: usize,
    visited: &mut usize,
    now: SystemTime,
    out: &mut Vec<(u8, SystemTime, u64, PathBuf)>,
    total: &mut u64,
) -> Result<(), String> {
    if depth > MAX_CACHE_SCAN_DEPTH {
        return Err(format!(
            "Cache directory depth exceeded {MAX_CACHE_SCAN_DEPTH} at '{}'",
            dir.display()
        ));
    }
    let dir_meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Failed inspecting '{}': {e}", dir.display())),
    };
    if crate::backend_common::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed reading cache dir '{}': {e}", dir.display()))?;
    for entry in entries.flatten() {
        if *visited >= MAX_CACHE_SCAN_ENTRIES {
            return Err(format!(
                "Cache directory scan exceeded {MAX_CACHE_SCAN_ENTRIES} entries at '{}'",
                dir.display()
            ));
        }
        *visited += 1;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".lock" {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::backend_common::is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.file_type().is_dir() {
            let sub_bucket = match name_str.as_ref() {
                "ir" => 1,
                "leases" => 2,
                _ => bucket,
            };
            collect_cache_files(&path, sub_bucket, depth + 1, visited, now, out, total)?;
            continue;
        }
        if !meta.file_type().is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let is_tmp = name_str.contains(".tmp.");
        if is_tmp {
            let age = now.duration_since(modified).unwrap_or(Duration::ZERO);
            if age < Duration::from_secs(TMP_MIN_AGE_SECS) {
                continue;
            }
        }
        let len = meta.len();
        *total = total.saturating_add(len);
        let prio = if is_tmp { 0 } else { bucket };
        out.push((prio, modified, len, path));
    }
    Ok(())
}

/// Recursively evicts stale `.tmp.*`, then `ir/`, then `leases/` until size is `<= max_bytes`.
pub fn enforce_cache_cap(cache_dir: &Path, max_bytes: u64) -> Result<usize, String> {
    backend_common::reject_symlink_dir(cache_dir)?;
    let now = SystemTime::now();
    let mut files: Vec<(u8, SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    let mut visited = 0usize;
    collect_cache_files(cache_dir, 2, 0, &mut visited, now, &mut files, &mut total)?;
    if total <= max_bytes {
        return Ok(0);
    }
    files.sort_by_key(|(prio, t, _, p)| (*prio, *t, p.clone()));
    let mut evicted = 0usize;
    for (_, _, len, path) in files {
        if total <= max_bytes {
            break;
        }
        if fs::symlink_metadata(&path).is_ok_and(|m| {
            !crate::backend_common::is_symlink_or_reparse(&m) && m.file_type().is_file()
        }) && fs::remove_file(&path).is_ok()
        {
            total = total.saturating_sub(len);
            evicted += 1;
        }
    }
    Ok(evicted)
}

fn sibling_temp_path(target: &Path, tag: &str, idx: usize) -> PathBuf {
    static SIBLING_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SIBLING_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let base = target
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file.sn".to_owned());
    dir.join(format!(".{base}.{tag}.tmp.{}.{idx}.{seq}", process::id()))
}

fn verify_locked_candidate_invariants(
    target_str: &str,
    prev_str: &str,
    candidate_src: &str,
    sidecar: &Sidecar,
    ops: &[&PatchOp],
    config: &CompileConfig,
) -> Result<(), CasError> {
    let old_ir = crate::check_source_with_config(target_str, prev_str, config)
        .map_err(CasError::CandidateCheckFailed)?;
    let new_ir = crate::check_source_with_config(target_str, candidate_src, config)
        .map_err(CasError::CandidateCheckFailed)?;

    let mut violations: Vec<ContractLockViolation> = Vec::new();
    if new_ir.extern_attrs_hash != sidecar.extern_attrs_hash {
        violations.push(ContractLockViolation {
            handle: "@file".to_owned(),
            diag: Diagnostic {
                code: crate::catalog::DIAG_EXTERN_ATTRS_LOCKED.to_owned(),
                file: target_str.to_owned(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: "Contract lock rejected change to extern fn declarations or attributes."
                    .to_owned(),
                fix_kind: FixKind::CapabilityChange,
                delta: String::new(),
            },
        });
    }

    let old_fns = canonical_fns(&old_ir, prev_str);
    let new_fns = canonical_fns(&new_ir, candidate_src);
    let residual = |fns: &[&FnIr]| -> Vec<(String, String, String)> {
        let mut v: Vec<(String, String, String)> = fns
            .iter()
            .map(|f| (f.name.clone(), f.body_hash.clone(), f.sig_hash.clone()))
            .collect();
        v.sort();
        v
    };
    if residual(&old_fns.unmapped) != residual(&new_fns.unmapped) {
        violations.push(ContractLockViolation {
            handle: "@file".to_owned(),
            diag: Diagnostic {
                code: crate::catalog::DIAG_CAS_SIBLING_DRIFT.to_owned(),
                file: target_str.to_owned(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: "Contract lock rejected unintended change to impl or dispatch functions."
                    .to_owned(),
                fix_kind: FixKind::ContractChange,
                delta: String::new(),
            },
        });
    }

    if old_fns.leases.len() != new_fns.leases.len() {
        violations.push(ContractLockViolation {
            handle: "@file".to_owned(),
            diag: Diagnostic {
                code: crate::catalog::DIAG_CAS_SIBLING_DRIFT.to_owned(),
                file: target_str.to_owned(),
                span: Span::single(1, 1),
                fn_name: String::new(),
                message: "Contract lock rejected patch that adds or removes functions.".to_owned(),
                fix_kind: FixKind::ContractChange,
                delta: String::new(),
            },
        });
    } else {
        let patched_handles: BTreeSet<&str> = ops.iter().map(|o| o.handle.as_str()).collect();
        for (old_fn, new_fn) in old_fns.leases.iter().zip(new_fns.leases.iter()) {
            let handle = old_fn.handle.clone();
            let old_span = Span {
                line: old_fn.start_line,
                col: 1,
                end_line: old_fn.end_line,
                start_byte: old_fn.start_byte,
                end_byte: old_fn.end_byte,
            };
            if !patched_handles.contains(handle.as_str()) {
                if new_fn.name != old_fn.name
                    || new_fn.body_hash != old_fn.body_hash
                    || new_fn.sig_hash != old_fn.sig_hash
                {
                    violations.push(ContractLockViolation {
                        handle,
                        diag: Diagnostic {
                            code: crate::catalog::DIAG_CAS_SIBLING_DRIFT.to_owned(),
                            file: target_str.to_owned(),
                            span: old_span,
                            fn_name: old_fn.name.clone(),
                            message: format!(
                                "Contract lock rejected unintended change to sibling function '{}'.",
                                old_fn.name
                            ),
                            fix_kind: FixKind::ContractChange,
                            delta: String::new(),
                        },
                    });
                }
                continue;
            }
            let Some(old_lease) = sidecar.functions.iter().find(|f| f.handle == handle) else {
                return Err(CasError::StaleHandle(format!(
                    "Handle '{handle}' not found in epoch {}.",
                    sidecar.prompt_epoch
                )));
            };
            if new_fn.contract_hash != old_lease.contract_hash
                || new_fn.contract_hash != old_fn.contract_hash
            {
                violations.push(ContractLockViolation {
                    handle,
                    diag: Diagnostic {
                        code: crate::catalog::DIAG_CONTRACT_LOCKED.to_owned(),
                        file: target_str.to_owned(),
                        span: old_span,
                        fn_name: old_fn.name.clone(),
                        message: format!(
                            "Contract lock rejected edit to '{}': attributes, requires, fallback, or ensures changed.",
                            old_fn.name
                        ),
                        fix_kind: FixKind::ContractChange,
                        delta: String::new(),
                    },
                });
            } else if new_fn.inferred_effect_hash != old_lease.inferred_effect_hash {
                violations.push(ContractLockViolation {
                    handle,
                    diag: Diagnostic {
                        code: crate::catalog::DIAG_CAS_EFFECT_LOCKED.to_owned(),
                        file: target_str.to_owned(),
                        span: old_span,
                        fn_name: old_fn.name.clone(),
                        message: format!(
                            "Contract lock rejected edit to '{}': inferred effects changed.",
                            old_fn.name
                        ),
                        fix_kind: FixKind::CapabilityChange,
                        delta: String::new(),
                    },
                });
            } else if new_fn.sig_hash != old_fn.sig_hash || new_fn.name != old_fn.name {
                violations.push(ContractLockViolation {
                    handle,
                    diag: Diagnostic {
                        code: crate::catalog::DIAG_CAS_SIGNATURE_LOCKED.to_owned(),
                        file: target_str.to_owned(),
                        span: old_span,
                        fn_name: old_fn.name.clone(),
                        message: format!(
                            "Contract lock rejected edit to '{}': function signature changed.",
                            old_fn.name
                        ),
                        fix_kind: FixKind::SignatureWidening,
                        delta: String::new(),
                    },
                });
            }
        }
    }

    if violations.is_empty() {
        for op in ops {
            let parsed = frontend::parse_module("<patch>", &op.new_content);
            let single_fn_ok = parsed.is_ok_and(|ast| {
                ast.functions.len() == 1
                    && ast.uses.is_empty()
                    && ast.structs.is_empty()
                    && ast.enums.is_empty()
                    && ast.interfaces.is_empty()
                    && ast.consts.is_empty()
                    && ast.externs.is_empty()
                    && ast.impls.is_empty()
            });
            if !single_fn_ok {
                let (line, fn_name) = sidecar
                    .functions
                    .iter()
                    .find(|f| f.handle == op.handle)
                    .map_or((1, String::new()), |l| (l.start_line, l.name.clone()));
                violations.push(ContractLockViolation {
                    handle: op.handle.clone(),
                    diag: Diagnostic {
                        code: crate::catalog::DIAG_CAS_LOCK_SPLICE.to_owned(),
                        file: target_str.to_owned(),
                        span: Span::single(line, 1),
                        fn_name: fn_name.clone(),
                        message: format!(
                            "Contract lock requires patch for '{fn_name}' to contain exactly one fn declaration."
                        ),
                        fix_kind: FixKind::ContractChange,
                        delta: String::new(),
                    },
                });
            }
        }
    }

    if !violations.is_empty() {
        violations.sort_by(|a, b| {
            a.handle
                .cmp(&b.handle)
                .then_with(|| a.diag.code.cmp(&b.diag.code))
                .then_with(|| a.diag.span.line.cmp(&b.diag.span.line))
                .then_with(|| a.diag.span.col.cmp(&b.diag.span.col))
        });
        return Err(CasError::ContractLocked(violations));
    }
    Ok(())
}

/// Validates a single-file batch of byte-span patches in memory before disk writes.
///
/// When `enforce_lock` is true, checks locked `extern_attrs_hash`, `contract_hash`,
/// `inferred_effect_hash`, `sig_hash`, sibling stability, and single-`FnDecl` splice boundaries.
pub fn validate_locked_candidate(
    target_file: &Path,
    sidecar: &Sidecar,
    ops: &[PatchOp],
    config: &CompileConfig,
    enforce_lock: bool,
) -> Result<String, CasError> {
    if ops.len() > MAX_BATCH_FUNCTIONS {
        return Err(CasError::SplitRequired(format!(
            "Batch patch touches {} functions; max is {MAX_BATCH_FUNCTIONS}. Split the refactor.",
            ops.len()
        )));
    }
    if sidecar.schema_version != SIDECAR_SCHEMA_VERSION {
        return Err(CasError::StaleHandle(format!(
            "Unsupported sidecar schema_version {} for '{}'; expected {SIDECAR_SCHEMA_VERSION}.",
            sidecar.schema_version,
            target_file.display()
        )));
    }
    let prev_bytes =
        read_regular_capped(target_file, MAX_SOURCE_FILE_BYTES).map_err(CasError::Io)?;
    let actual_hash = sha256_hex(&prev_bytes);
    if actual_hash != sidecar.file_hash {
        return Err(CasError::StaleHandle(format!(
            "File hash mismatch on '{}'; rebuild sidecar.",
            target_file.display()
        )));
    }
    let prev_str = String::from_utf8(prev_bytes).map_err(|e| {
        CasError::Io(format!(
            "Target '{}' is not valid UTF-8: {e}",
            target_file.display()
        ))
    })?;
    let lease_map: BTreeMap<&str, &FunctionLease> = sidecar
        .functions
        .iter()
        .map(|f| (f.handle.as_str(), f))
        .collect();
    let target_str = target_file.display().to_string();

    let mut resolved: Vec<(usize, usize, &str)> = Vec::with_capacity(ops.len());
    for op in ops {
        let Some(lease) = lease_map.get(op.handle.as_str()).copied() else {
            return Err(CasError::StaleHandle(format!(
                "Handle '{}' not found in epoch {}.",
                op.handle, sidecar.prompt_epoch
            )));
        };
        if op.expect_body_hash != lease.body_hash
            || op.expect_sig_hash != lease.sig_hash
            || op.expect_file_hash != sidecar.file_hash
        {
            return Err(CasError::StaleHandle(format!(
                "Stale edit-CAS lease for '{}' in epoch {}.",
                op.handle, sidecar.prompt_epoch
            )));
        }
        let sb = op.start_byte.unwrap_or(lease.start_byte);
        let eb = op.end_byte.unwrap_or(lease.end_byte);
        if sb >= eb
            || eb > prev_str.len()
            || !prev_str.is_char_boundary(sb)
            || !prev_str.is_char_boundary(eb)
        {
            return Err(CasError::StaleHandle(format!(
                "Invalid byte span {sb}..{eb} for '{}' on '{}'.",
                op.handle,
                target_file.display()
            )));
        }
        resolved.push((sb, eb, op.new_content.as_str()));
    }

    resolved.sort_by_key(|(sb, eb, _)| (*sb, *eb));
    for pair in resolved.windows(2) {
        let (_, prev_end, _) = pair[0];
        let (next_start, _, _) = pair[1];
        if next_start < prev_end {
            return Err(CasError::OverlapSpan(format!(
                "Overlapping patch spans on '{}'.",
                target_file.display()
            )));
        }
    }

    let mut candidate_src = prev_str.clone();
    for (sb, eb, replacement) in resolved.into_iter().rev() {
        candidate_src.replace_range(sb..eb, replacement);
    }
    if enforce_lock {
        let op_refs: Vec<&PatchOp> = ops.iter().collect();
        verify_locked_candidate_invariants(
            &target_str,
            &prev_str,
            &candidate_src,
            sidecar,
            &op_refs,
            config,
        )?;
    }
    Ok(candidate_src)
}

/// Applies up to `MAX_BATCH_FUNCTIONS` (`4`) lease-checked byte-span patches under `File::lock()`.
pub fn apply_batch_patch(
    cache_dir: &Path,
    sidecars: &BTreeMap<PathBuf, Sidecar>,
    ops: &[PatchOp],
) -> Result<(), CasError> {
    apply_batch_patch_with_config(cache_dir, sidecars, ops, false, &CompileConfig::default())
}

struct PreparedFile {
    target: PathBuf,
    prev_bytes: Vec<u8>,
    merged_content: String,
}

fn prepare_batch_patch(
    sidecars: &BTreeMap<PathBuf, Sidecar>,
    ops: &[PatchOp],
    lock_contracts: bool,
    config: &CompileConfig,
) -> Result<Vec<PreparedFile>, CasError> {
    if ops.len() > MAX_BATCH_FUNCTIONS {
        return Err(CasError::SplitRequired(format!(
            "Batch patch touches {} functions; max is {MAX_BATCH_FUNCTIONS}. Split the refactor.",
            ops.len()
        )));
    }
    if ops.is_empty() {
        return Ok(Vec::new());
    }

    // Index sidecars by normalized path for deterministic multi-file lookup.
    let mut sidecar_map: BTreeMap<PathBuf, &Sidecar> = BTreeMap::new();
    for (k, v) in sidecars {
        sidecar_map.insert(normalize_path(k), v);
    }

    // Group ops per target file while preserving order.
    let mut grouped: BTreeMap<PathBuf, Vec<(PathBuf, &PatchOp)>> = BTreeMap::new();
    for op in ops {
        grouped
            .entry(normalize_path(&op.target_file))
            .or_default()
            .push((op.target_file.clone(), op));
    }

    let mut prepared: Vec<PreparedFile> = Vec::with_capacity(grouped.len());
    for (norm_path, file_ops) in grouped {
        let Some(sidecar) = sidecar_map.get(&norm_path).copied() else {
            return Err(CasError::StaleHandle(format!(
                "Missing lease sidecar for '{}'. Run cas-index.",
                norm_path.display()
            )));
        };
        if sidecar.schema_version != SIDECAR_SCHEMA_VERSION {
            return Err(CasError::StaleHandle(format!(
                "Unsupported sidecar schema_version {} for '{}'; expected {SIDECAR_SCHEMA_VERSION}.",
                sidecar.schema_version,
                norm_path.display()
            )));
        }
        let target = file_ops[0].0.clone();
        let prev_bytes =
            read_regular_capped(&target, MAX_SOURCE_FILE_BYTES).map_err(CasError::Io)?;
        let actual_hash = sha256_hex(&prev_bytes);
        if actual_hash != sidecar.file_hash {
            return Err(CasError::StaleHandle(format!(
                "File hash mismatch on '{}'; rebuild sidecar.",
                target.display()
            )));
        }
        let prev_str = String::from_utf8(prev_bytes.clone()).map_err(|e| {
            CasError::Io(format!(
                "Target '{}' is not valid UTF-8: {e}",
                target.display()
            ))
        })?;
        let lease_map: BTreeMap<&str, &FunctionLease> = sidecar
            .functions
            .iter()
            .map(|f| (f.handle.as_str(), f))
            .collect();

        let mut resolved: Vec<(usize, usize, &str)> = Vec::with_capacity(file_ops.len());
        for (_, op) in &file_ops {
            let Some(lease) = lease_map.get(op.handle.as_str()) else {
                return Err(CasError::StaleHandle(format!(
                    "Handle '{}' not found in epoch {}.",
                    op.handle, sidecar.prompt_epoch
                )));
            };
            if op.expect_body_hash != lease.body_hash
                || op.expect_sig_hash != lease.sig_hash
                || op.expect_file_hash != sidecar.file_hash
            {
                return Err(CasError::StaleHandle(format!(
                    "Stale edit-CAS lease for '{}' in epoch {}.",
                    op.handle, sidecar.prompt_epoch
                )));
            }
            let sb = op.start_byte.unwrap_or(lease.start_byte);
            let eb = op.end_byte.unwrap_or(lease.end_byte);
            if sb >= eb
                || eb > prev_str.len()
                || !prev_str.is_char_boundary(sb)
                || !prev_str.is_char_boundary(eb)
            {
                return Err(CasError::StaleHandle(format!(
                    "Invalid byte span {sb}..{eb} for '{}' on '{}'.",
                    op.handle,
                    target.display()
                )));
            }
            resolved.push((sb, eb, op.new_content.as_str()));
        }

        // Reject overlapping spans before splicing.
        resolved.sort_by_key(|(sb, eb, _)| (*sb, *eb));
        for pair in resolved.windows(2) {
            let (_, prev_end, _) = pair[0];
            let (next_start, _, _) = pair[1];
            if next_start < prev_end {
                return Err(CasError::OverlapSpan(format!(
                    "Overlapping patch spans on '{}'.",
                    target.display()
                )));
            }
        }

        // Apply splices in descending byte-offset order so earlier offsets stay valid.
        let mut merged = prev_str.clone();
        for (sb, eb, replacement) in resolved.into_iter().rev() {
            merged.replace_range(sb..eb, replacement);
        }
        if lock_contracts {
            let op_refs: Vec<&PatchOp> = file_ops.iter().map(|(_, o)| *o).collect();
            verify_locked_candidate_invariants(
                &target.display().to_string(),
                &prev_str,
                &merged,
                sidecar,
                &op_refs,
                config,
            )?;
        }
        prepared.push(PreparedFile {
            target,
            prev_bytes,
            merged_content: merged,
        });
    }
    Ok(prepared)
}

/// Validates and previews up to `MAX_BATCH_FUNCTIONS` (`4`) lease-checked byte-span patches
/// in memory without acquiring `.lock` or writing any target file on disk.
pub fn preview_batch_patch_with_config(
    sidecars: &BTreeMap<PathBuf, Sidecar>,
    ops: &[PatchOp],
    lock_contracts: bool,
    config: &CompileConfig,
) -> Result<BTreeMap<PathBuf, String>, CasError> {
    let prepared = prepare_batch_patch(sidecars, ops, lock_contracts, config)?;
    let mut out = BTreeMap::new();
    for item in prepared {
        out.insert(item.target, item.merged_content);
    }
    Ok(out)
}

/// Applies up to `MAX_BATCH_FUNCTIONS` (`4`) lease-checked byte-span patches under `File::lock()`,
/// verifying locked contract and extern-attribute invariants in memory when `lock_contracts` is true.
///
/// Phase A stages sibling temporary files before Phase B renames them onto targets.
/// On non-fatal I/O errors during Phase B, already-renamed targets roll back via sibling
/// temporary file + `rename`. Recovery from `SIGKILL` mid-rename uses `git checkout`.
pub fn apply_batch_patch_with_config(
    cache_dir: &Path,
    sidecars: &BTreeMap<PathBuf, Sidecar>,
    ops: &[PatchOp],
    lock_contracts: bool,
    config: &CompileConfig,
) -> Result<(), CasError> {
    if ops.len() > MAX_BATCH_FUNCTIONS {
        return Err(CasError::SplitRequired(format!(
            "Batch patch touches {} functions; max is {MAX_BATCH_FUNCTIONS}. Split the refactor.",
            ops.len()
        )));
    }
    if ops.is_empty() {
        return Ok(());
    }

    backend_common::ensure_safe_dir_nofollow(cache_dir).map_err(CasError::LockFailed)?;
    let lock_path = cache_dir.join(".lock");
    backend_common::reject_symlink_or_nonfile(&lock_path).map_err(CasError::LockFailed)?;
    let mut lock_opts = OpenOptions::new();
    lock_opts
        .create(true)
        .read(true)
        .write(true)
        .truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        lock_opts
            .custom_flags(crate::unix_open_custom_flags())
            .mode(0o600);
    }
    let lock_file = lock_opts.open(&lock_path).map_err(|e| {
        CasError::LockFailed(format!(
            "Failed opening lockfile '{}': {e}",
            lock_path.display()
        ))
    })?;
    let lock_meta = lock_file.metadata().map_err(|e| {
        CasError::LockFailed(format!(
            "Failed stating lockfile '{}': {e}",
            lock_path.display()
        ))
    })?;
    if crate::backend_common::is_symlink_or_reparse(&lock_meta) || !lock_meta.file_type().is_file()
    {
        return Err(CasError::LockFailed(format!(
            "Lockfile '{}' is not a regular file",
            lock_path.display()
        )));
    }
    #[cfg(not(miri))]
    lock_file.lock().map_err(|e| {
        CasError::LockFailed(format!(
            "Failed acquiring exclusive lock on '{}': {e}",
            lock_path.display()
        ))
    })?;
    #[cfg(miri)]
    let _ = &lock_file;

    let prepared = prepare_batch_patch(sidecars, ops, lock_contracts, config)?;

    // Phase A: stage every merged output into a sibling temp file.
    let mut staged: Vec<(PathBuf, PathBuf, Vec<u8>)> = Vec::with_capacity(prepared.len());
    for (idx, item) in prepared.into_iter().enumerate() {
        if let Err(err) = check_parent_dir_nofollow(&item.target)
            .and_then(|()| backend_common::reject_symlink_or_nonfile(&item.target))
        {
            for (other_tmp, _, _) in staged {
                let _ = fs::remove_file(other_tmp);
            }
            return Err(CasError::Io(err));
        }
        let tmp = sibling_temp_path(&item.target, "patch", idx);
        if let Err(err) = write_new_temp_file(&tmp, item.merged_content.as_bytes(), false) {
            let _ = fs::remove_file(&tmp);
            for (other_tmp, _, _) in staged {
                let _ = fs::remove_file(other_tmp);
            }
            return Err(CasError::Io(format!(
                "Failed staging '{}': {err}; no targets modified.",
                item.target.display()
            )));
        }
        staged.push((tmp, item.target, item.prev_bytes));
    }

    // Phase B: rename staged temps onto targets; roll back via sibling temp + rename on error.
    let mut committed: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for idx in 0..staged.len() {
        let (ref tmp, ref target, ref prev_bytes) = staged[idx];
        let commit_res = check_parent_dir_nofollow(target)
            .and_then(|()| backend_common::reject_symlink_or_nonfile(target))
            .and_then(|()| fs::rename(tmp, target).map_err(|e| e.to_string()));
        if let Err(err) = commit_res {
            for (rem_tmp, _, _) in staged.iter().skip(idx) {
                let _ = fs::remove_file(rem_tmp);
            }
            for (ridx, (bpath, bdata)) in committed.into_iter().enumerate() {
                let rtmp = sibling_temp_path(&bpath, "rollback", ridx);
                if check_parent_dir_nofollow(&bpath).is_ok()
                    && write_new_temp_file(&rtmp, &bdata, false).is_ok()
                {
                    if check_parent_dir_nofollow(&bpath).is_err()
                        || backend_common::reject_symlink_or_nonfile(&bpath).is_err()
                        || fs::rename(&rtmp, &bpath).is_err()
                    {
                        let _ = fs::remove_file(&rtmp);
                    }
                } else {
                    let _ = fs::remove_file(&rtmp);
                }
            }
            return Err(CasError::Io(format!(
                "Failed committing '{}': {err}; rolled back batch.",
                target.display()
            )));
        }
        committed.push((target.clone(), prev_bytes.clone()));
    }

    Ok(())
}

/// Default maximum number of JSONL diagnostic lines emitted before truncation (`0` = unlimited).
pub const DEFAULT_MAX_DIAGNOSTICS: usize = 8;

/// Default maximum cumulative UTF-8 bytes emitted for JSONL diagnostics (`0` = unlimited).
pub const DEFAULT_MAX_DIAG_BYTES: usize = 4096;

/// Limits applied to structured JSONL diagnostic streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagCapConfig {
    pub max_diagnostics: usize,
    pub max_bytes: usize,
}

impl Default for DiagCapConfig {
    fn default() -> Self {
        Self {
            max_diagnostics: DEFAULT_MAX_DIAGNOSTICS,
            max_bytes: DEFAULT_MAX_DIAG_BYTES,
        }
    }
}

impl DiagCapConfig {
    pub const UNLIMITED: Self = Self {
        max_diagnostics: 0,
        max_bytes: 0,
    };
}

/// Formats and caps structured JSONL diagnostics, always emitting the first entry.
///
/// Treats `max_diagnostics == 0` and `max_bytes == 0` independently as unlimited.
/// When any entries are omitted, appends one sentinel line outside both budgets.
pub fn cap_diagnostics_jsonl(
    entries: &[(&Diagnostic, &str)],
    epoch: u64,
    check_ms: u64,
    cap: DiagCapConfig,
) -> Vec<String> {
    let total = entries.len();
    if total == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut bytes_used = 0usize;
    for (idx, (diag, handle)) in entries.iter().enumerate() {
        let line = format_diagnostic_jsonl(diag, epoch, handle, check_ms);
        let line_bytes = line.len().saturating_add(1);
        let count_ok = cap.max_diagnostics == 0 || idx < cap.max_diagnostics;
        let bytes_ok = cap.max_bytes == 0 || bytes_used.saturating_add(line_bytes) <= cap.max_bytes;
        if idx == 0 || (count_ok && bytes_ok) {
            bytes_used = bytes_used.saturating_add(line_bytes);
            out.push(line);
        } else {
            break;
        }
    }
    let emitted = out.len();
    if emitted < total {
        let omitted = total - emitted;
        out.push(format!(
            "{{\"ep\":{epoch},\"op\":\"truncated\",\"omitted\":{omitted},\"total\":{total},\"max_diagnostics\":{},\"max_bytes\":{},\"note\":\"Re-run with --no-diag-cap or --max-diagnostics 0 for all diagnostics.\"}}",
            cap.max_diagnostics, cap.max_bytes
        ));
    }
    out
}

/// Formats one diagnostic as a hash-free, `K-INV-12`-scrubbed JSONL line (`specs/sn.md` §5).
pub fn format_diagnostic_jsonl(
    diag: &Diagnostic,
    epoch: u64,
    handle: &str,
    check_ms: u64,
) -> String {
    let safe_handle = inspect::scrub_secret_text(handle);
    let safe_code = inspect::scrub_secret_text(&diag.code);
    let safe_fn_name = inspect::scrub_secret_text(&diag.fn_name);
    let safe_file = inspect::scrub_secret_text(&diag.file);
    let safe_msg = inspect::scrub_secret_text(&diag.message);
    let safe_delta = inspect::scrub_secret_text(&diag.delta);
    format!(
        "{{\"ep\":{epoch},\"h\":\"{}\",\"op\":\"err\",\"code\":\"{}\",\"loc\":\"{}:{}:{}\",\"fn\":\"{}\",\"msg\":\"{}\",\"fix_kind\":\"{}\",\"auto_fixable\":{},\"requires_human_approval\":{},\"delta\":\"{}\",\"check_ms\":{check_ms}}}",
        inspect::json_escape(&safe_handle),
        inspect::json_escape(&safe_code),
        inspect::json_escape(&safe_file),
        diag.span.line,
        diag.span.col,
        inspect::json_escape(&safe_fn_name),
        inspect::json_escape(&safe_msg),
        diag.fix_kind.as_str(),
        diag.fix_kind.auto_fixable(),
        diag.fix_kind.requires_human_approval(),
        inspect::json_escape(&safe_delta),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("srx-sn-cas-{tag}-{}-{nanos}-{seq}", process::id()))
    }

    #[test]
    fn read_regular_capped_enforces_byte_limit() {
        let dir = unique_temp_dir("cap");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sample.sn");
        let _ = fs::write(&file, b"0123456789");
        assert!(read_regular_capped(&file, 10).is_ok());
        assert!(read_regular_capped(&file, 9).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_sidecar_and_load_reject_symlinks() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let real_root = dir.join("real");
        let cache = real_root.join("cache");
        let leases = cache.join("leases");
        let nested = real_root.join("nested");
        fs::create_dir_all(&leases).map_err(|e| e.to_string())?;
        fs::create_dir_all(&nested).map_err(|e| e.to_string())?;
        let outside = dir.join("outside.txt");
        fs::write(&outside, b"keep").map_err(|e| e.to_string())?;

        let target = nested.join("demo.sn");
        fs::write(&target, b"pub fn ok() -> U32 ! {} { 1 }\n").map_err(|e| e.to_string())?;
        let sidecar_path = lease_path_for(&cache, 1, &target);
        symlink(&outside, &sidecar_path).map_err(|e| e.to_string())?;
        assert!(load_lease_sidecar(&cache, 1, &target).is_err());

        let sidecar = Sidecar {
            schema_version: SIDECAR_SCHEMA_VERSION,
            hash_alg: "sha256".to_owned(),
            prompt_epoch: 1,
            file_path: target.display().to_string(),
            file_hash: sha256_hex(b"pub fn ok() -> U32 ! {} { 1 }\n"),
            extern_attrs_hash: sha256_hex(b""),
            functions: Vec::new(),
        };
        assert!(write_sidecar(&cache, &sidecar, MAX_CACHE_BYTES).is_err());
        assert_eq!(fs::read(&outside).map_err(|e| e.to_string())?, b"keep");

        // Reject symlinked ancestor directories on load, write, cap, and batch patch.
        let link_root = dir.join("link_root");
        symlink(&real_root, &link_root).map_err(|e| e.to_string())?;
        let link_cache = link_root.join("cache");
        let link_target = link_root.join("nested/demo.sn");
        assert!(load_lease_sidecar(&link_cache, 1, &target).is_err());
        assert!(write_sidecar(&link_cache, &sidecar, MAX_CACHE_BYTES).is_err());
        assert!(enforce_cache_cap(&link_cache, MAX_CACHE_BYTES).is_err());
        let mut sc_map = BTreeMap::new();
        sc_map.insert(link_target.clone(), sidecar);
        let dummy_op = PatchOp {
            target_file: link_target,
            handle: "@fn:0".to_owned(),
            expect_body_hash: String::new(),
            expect_sig_hash: String::new(),
            expect_file_hash: sha256_hex(b"pub fn ok() -> U32 ! {} { 1 }\n"),
            start_byte: None,
            end_byte: None,
            new_content: String::new(),
        };
        assert!(apply_batch_patch(&cache, &sc_map, &[dummy_op]).is_err());
        assert_eq!(
            fs::read(&target).map_err(|e| e.to_string())?,
            b"pub fn ok() -> U32 ! {} { 1 }\n"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn sidecar_yaml_roundtrips_escaped_paths_and_rejects_malformed_or_duplicate_fields()
    -> Result<(), String> {
        let sidecar = Sidecar {
            schema_version: SIDECAR_SCHEMA_VERSION,
            hash_alg: "sha256".to_owned(),
            prompt_epoch: 3,
            file_path: "C:\\dir\\\"sub\n\u{202E}\u{E0001}mod.sn".to_owned(),
            file_hash: sha256_hex(b"file"),
            extern_attrs_hash: sha256_hex(b"ext"),
            functions: vec![FunctionLease {
                handle: "@fn:0".to_owned(),
                name: "ok".to_owned(),
                start_line: 1,
                end_line: 1,
                start_byte: 0,
                end_byte: 10,
                body_hash: sha256_hex(b"body"),
                sig_hash: sha256_hex(b"sig"),
                contract_hash: sha256_hex(b"con"),
                dep_env_hash: sha256_hex(b"dep"),
                inferred_effect_hash: sha256_hex(b"eff"),
                inferred_frame_bytes: 16,
            }],
        };
        let yaml = render_sidecar_yaml(&sidecar);
        assert!(!yaml.contains('\u{202E}'));
        assert!(!yaml.contains('\u{E0001}'));
        assert!(yaml.contains("\\u202e"));
        assert!(yaml.contains("\\udb40\\udc01"));
        assert_eq!(parse_sidecar_yaml(&yaml)?, sidecar);

        let dup_header = format!("{yaml}file_hash: \"{}\"\n", sha256_hex(b"other"));
        assert!(parse_sidecar_yaml(&dup_header).is_err());

        let dup_handle = format!(
            "{yaml}  - handle: \"@fn:0\"\n    name: \"ok\"\n    span: {{ start_line: 1, end_line: 1, start_byte: 0, end_byte: 10 }}\n    body_hash: \"{}\"\n    sig_hash: \"{}\"\n    contract_hash: \"{}\"\n    dep_env_hash: \"{}\"\n    inferred_effect_hash: \"{}\"\n    inferred_frame_bytes: 16\n",
            sha256_hex(b"body"),
            sha256_hex(b"sig"),
            sha256_hex(b"con"),
            sha256_hex(b"dep"),
            sha256_hex(b"eff"),
        );
        assert!(parse_sidecar_yaml(&dup_handle).is_err());

        let dup_fn_field = format!("{yaml}    body_hash: \"{}\"\n", sha256_hex(b"other"));
        assert!(parse_sidecar_yaml(&dup_fn_field).is_err());

        let missing_sig = yaml
            .lines()
            .filter(|l| !l.contains("sig_hash:"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse_sidecar_yaml(&missing_sig).is_err());

        let dup_span_key = yaml.replace(
            "start_line: 1, end_line: 1",
            "start_line: 1, start_line: 2, end_line: 1",
        );
        assert!(parse_sidecar_yaml(&dup_span_key).is_err());

        let bad_span = yaml.replace("start_line: 1, end_line: 1", "start_line: 1, garbage");
        assert!(parse_sidecar_yaml(&bad_span).is_err());
        Ok(())
    }

    fn sample_diag(code: &str, msg: &str) -> Diagnostic {
        Diagnostic {
            code: code.to_owned(),
            file: "demo.sn".to_owned(),
            span: Span::single(1, 1),
            fn_name: "f".to_owned(),
            message: msg.to_owned(),
            fix_kind: FixKind::Mechanical,
            delta: String::new(),
        }
    }

    #[test]
    fn cap_diagnostics_enforces_count_and_appends_sentinel() {
        let diags: Vec<Diagnostic> = (0..12)
            .map(|i| sample_diag(&format!("E{i}"), "short error"))
            .collect();
        let pairs: Vec<(&Diagnostic, &str)> = diags.iter().map(|d| (d, "@fn:0")).collect();
        let lines = cap_diagnostics_jsonl(&pairs, 7, 3, DiagCapConfig::default());
        assert_eq!(lines.len(), DEFAULT_MAX_DIAGNOSTICS + 1);
        let sentinel = lines.last().map(String::as_str).unwrap_or("");
        assert!(sentinel.contains("\"op\":\"truncated\""));
        assert!(sentinel.contains("\"omitted\":4"));
        assert!(sentinel.contains("\"total\":12"));
        assert!(sentinel.contains("\"ep\":7"));
    }

    #[test]
    fn cap_diagnostics_always_emits_first_even_when_oversized() {
        let big = sample_diag("E_BIG", &"x".repeat(6000));
        let second = sample_diag("E_SECOND", "tiny");
        let pairs = vec![(&big, "@fn:0"), (&second, "@fn:1")];
        let lines = cap_diagnostics_jsonl(
            &pairs,
            2,
            1,
            DiagCapConfig {
                max_diagnostics: 10,
                max_bytes: 128,
            },
        );
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("\"code\":\"E_BIG\""));
        assert!(lines[1].contains("\"op\":\"truncated\""));
        assert!(lines[1].contains("\"omitted\":1"));
    }

    #[test]
    fn cap_diagnostics_treats_zero_limits_independently() {
        let diags: Vec<Diagnostic> = (0..4)
            .map(|i| sample_diag(&format!("E{i}"), &"a".repeat(50)))
            .collect();
        let pairs: Vec<(&Diagnostic, &str)> = diags.iter().map(|d| (d, "@fn:0")).collect();
        let unlimited = cap_diagnostics_jsonl(&pairs, 0, 0, DiagCapConfig::UNLIMITED);
        assert_eq!(unlimited.len(), 4);

        let count_only = cap_diagnostics_jsonl(
            &pairs,
            0,
            0,
            DiagCapConfig {
                max_diagnostics: 2,
                max_bytes: 0,
            },
        );
        assert_eq!(count_only.len(), 3);
        assert!(count_only[2].contains("\"omitted\":2"));

        let bytes_only = cap_diagnostics_jsonl(
            &pairs,
            0,
            0,
            DiagCapConfig {
                max_diagnostics: 0,
                max_bytes: 380,
            },
        );
        assert!(bytes_only.len() < 4 || bytes_only.last().is_some_and(|l| l.contains("truncated")));
    }

    #[test]
    fn format_diagnostic_jsonl_escapes_controls_bidi_and_scrubs_file_paths() {
        let diag = Diagnostic {
            code: "E_TEST".to_owned(),
            file: "src/\x00\x1b\u{007F}\u{0085}\u{202E}\u{E0001}ghp_1234567890abcdefghijklmnop.sn"
                .to_owned(),
            span: Span::single(1, 2),
            fn_name: "demo".to_owned(),
            message: "msg".to_owned(),
            fix_kind: FixKind::Mechanical,
            delta: String::new(),
        };
        let line = format_diagnostic_jsonl(&diag, 1, "@fn:0", 5);
        assert!(!line.contains('\x00'));
        assert!(!line.contains('\x1b'));
        assert!(!line.contains('\u{007F}'));
        assert!(!line.contains('\u{0085}'));
        assert!(!line.contains('\u{202E}'));
        assert!(!line.contains('\u{E0001}'));
        assert!(!line.contains("ghp_1234567890abcdefghijklmnop"));
        assert!(line.contains("\\u0000"));
        assert!(line.contains("\\u001b"));
        assert!(line.contains("\\u007f"));
        assert!(line.contains("\\u0085"));
        assert!(line.contains("\\u202e"));
        assert!(line.contains("\\udb40\\udc01"));
        assert!(line.contains("[REDACTED"));
    }

    #[test]
    fn sidecar_yaml_rejects_signed_ints_inverted_spans_raw_controls_and_caps_functions() {
        let base = Sidecar {
            schema_version: SIDECAR_SCHEMA_VERSION,
            hash_alg: "sha256".to_owned(),
            prompt_epoch: 3,
            file_path: "demo.sn".to_owned(),
            file_hash: sha256_hex(b"file"),
            extern_attrs_hash: sha256_hex(b"ext"),
            functions: vec![FunctionLease {
                handle: "@fn:0".to_owned(),
                name: "ok".to_owned(),
                start_line: 1,
                end_line: 2,
                start_byte: 0,
                end_byte: 10,
                body_hash: sha256_hex(b"body"),
                sig_hash: sha256_hex(b"sig"),
                contract_hash: sha256_hex(b"con"),
                dep_env_hash: sha256_hex(b"dep"),
                inferred_effect_hash: sha256_hex(b"eff"),
                inferred_frame_bytes: 16,
            }],
        };
        let yaml = render_sidecar_yaml(&base);

        // Signed '+' integers rejected.
        assert!(
            parse_sidecar_yaml(&yaml.replace("schema_version: 3", "schema_version: +3")).is_err()
        );
        assert!(parse_sidecar_yaml(&yaml.replace("prompt_epoch: 3", "prompt_epoch: +3")).is_err());
        assert!(
            parse_sidecar_yaml(
                &yaml.replace("inferred_frame_bytes: 16", "inferred_frame_bytes: +16")
            )
            .is_err()
        );
        assert!(parse_sidecar_yaml(&yaml.replace("start_line: 1", "start_line: +1")).is_err());

        // Inverted spans rejected.
        assert!(
            parse_sidecar_yaml(
                &yaml.replace("start_line: 1, end_line: 2", "start_line: 3, end_line: 2")
            )
            .is_err()
        );
        assert!(
            parse_sidecar_yaml(&yaml.replace(
                "start_byte: 0, end_byte: 10",
                "start_byte: 11, end_byte: 10"
            ))
            .is_err()
        );

        // Raw unescaped control/DEL/C1/BiDi/invisible chars rejected in quoted and unquoted values.
        for bad in ["\x1b", "\u{007F}", "\u{009B}", "\u{202E}", "\u{FE0F}"] {
            let unquoted = yaml.replace("hash_alg: \"sha256\"", &format!("hash_alg: sha{bad}256"));
            assert!(parse_sidecar_yaml(&unquoted).is_err());
            let quoted = yaml.replace(
                "file_path: \"demo.sn\"",
                &format!("file_path: \"d{bad}.sn\""),
            );
            assert!(parse_sidecar_yaml(&quoted).is_err());
        }

        // Error messages scrub ANSI/C1/BiDi and secrets.
        let bad_field = format!("{yaml}bad\x1b[31m\u{009B}31m\u{202E}_sk_live_canary77: 1\n");
        let err = parse_sidecar_yaml(&bad_field).err().unwrap_or_default();
        assert!(!err.contains('\x1b'), "raw ESC in error: {err}");
        assert!(!err.contains('\u{009B}'), "raw C1 in error: {err}");
        assert!(!err.contains('\u{202E}'), "raw BiDi in error: {err}");
        assert!(!err.contains("[31m"), "CSI residue in error: {err}");
        assert!(!err.contains("canary77"), "secret leaked in error: {err}");
        assert!(
            err.contains("[REDACTED:K-INV-12]"),
            "missing redact in: {err}"
        );
        for sample in [
            "\u{009B}SRX-PQC-SK1:cas_csi",
            "\x1b[AKIA1234567890ABCDEF",
            "\x1bSRX-PQC-SK1:cas_esc",
        ] {
            assert_eq!(sanitize_yaml_error_token(sample), "[REDACTED:K-INV-12]");
        }

        // Function count cap enforced.
        assert!(parse_sidecar_yaml_capped(&yaml, 1).is_ok());
        let cap_err = parse_sidecar_yaml_capped(&yaml, 0);
        assert!(cap_err.is_err());
        assert!(
            cap_err
                .err()
                .is_some_and(|msg| msg.contains("exceeded maximum (0)"))
        );
    }

    #[test]
    fn format_diagnostic_jsonl_scrubs_handle_code_and_fn_name() {
        let diag = Diagnostic {
            code: "ghp_codecanary01".to_owned(),
            file: "src/ok.sn".to_owned(),
            span: Span::single(1, 2),
            fn_name: "sk_live_fncanary02".to_owned(),
            message: "msg".to_owned(),
            fix_kind: FixKind::Mechanical,
            delta: String::new(),
        };
        let line = format_diagnostic_jsonl(&diag, 1, "rk_live_hcanary03", 5);
        assert!(!line.contains("codecanary01"), "leaked code: {line}");
        assert!(!line.contains("fncanary02"), "leaked fn_name: {line}");
        assert!(!line.contains("hcanary03"), "leaked handle: {line}");
        assert!(
            line.matches("[REDACTED:K-INV-12]").count() >= 3,
            "expected 3 redactions in: {line}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_sidecar_sets_private_0600_mode() -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;

        let dir = unique_temp_dir("mode0600");
        let cache = dir.join("cache");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let sidecar = Sidecar {
            schema_version: SIDECAR_SCHEMA_VERSION,
            hash_alg: "sha256".to_owned(),
            prompt_epoch: 1,
            file_path: "demo.sn".to_owned(),
            file_hash: sha256_hex(b"file"),
            extern_attrs_hash: sha256_hex(b"ext"),
            functions: Vec::new(),
        };
        let path = write_sidecar(&cache, &sidecar, MAX_CACHE_BYTES)?;
        let mode = fs::metadata(&path)
            .map_err(|e| e.to_string())?
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "expected 0600 sidecar mode, got {mode:o}");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_sidecar_rejects_missing_nested_cache_under_symlink_ancestor() -> Result<(), String> {
        let dir = unique_temp_dir("sidecar-sym-ancestor");
        let outside = dir.join("outside");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        let link = dir.join("link");
        std::os::unix::fs::symlink(&outside, &link).map_err(|e| e.to_string())?;
        let nested_cache = link.join("nested").join("cache");
        let sidecar = Sidecar {
            schema_version: SIDECAR_SCHEMA_VERSION,
            hash_alg: "sha256".to_owned(),
            prompt_epoch: 1,
            file_path: "demo.sn".to_owned(),
            file_hash: sha256_hex(b"file"),
            extern_attrs_hash: sha256_hex(b"ext"),
            functions: Vec::new(),
        };
        assert!(write_sidecar(&nested_cache, &sidecar, MAX_CACHE_BYTES).is_err());
        assert!(!outside.join("nested").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
