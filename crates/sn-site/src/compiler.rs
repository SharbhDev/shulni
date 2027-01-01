//! CLI-backed bridge invoking `srx-sn` JSON subcommands without a Cargo dependency.

use crate::error::SiteError;
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;
const MAX_JSON_DEPTH: usize = 64;
const MAX_JSON_NODES: usize = 250_000;
const MAX_CLI_ERROR_BYTES: usize = 4096;

/// Snapshot returned by `srx-sn guide --json`.
#[derive(Debug, Clone)]
pub struct GuideSnapshot {
    pub stdlib_index_yaml: String,
    pub stdlib_index_tokens: usize,
    pub ebnf_grammar: String,
    pub ebnf_rule_count: usize,
}

/// One diagnostic record emitted by `srx-sn inspect-wave --json`.
#[derive(Debug, Clone)]
pub struct WaveDiag {
    pub code: String,
    pub message: String,
    pub jsonl: String,
}

/// Outcome returned by `srx-sn inspect-wave --json`.
#[derive(Debug, Clone)]
pub struct WaveInspectResult {
    pub ok: bool,
    pub phase: String,
    pub error: String,
    pub diagnostics: Vec<WaveDiag>,
    pub source_sha256: String,
    pub c11_sha256: String,
    pub c11_source: String,
    pub header_source: String,
    pub source_map_yaml: String,
    pub sidecar_yaml: String,
    pub fn_count: usize,
    pub struct_count: usize,
    pub enum_count: usize,
    pub extern_count: usize,
    pub scc_count: usize,
    pub max_frame_bytes: usize,
    pub effects_used: Vec<String>,
}

fn sanitize_path_display(path: &Path) -> String {
    sanitize_error_text(&path.display().to_string(), 256)
}

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn has_unsafe_path_segment(path: &Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return true;
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || is_windows_reserved_device_name(sub)
            }) {
                return true;
            }
        }
    }
    false
}

fn validate_cargo_target_dir(raw: &OsStr) -> Result<PathBuf, SiteError> {
    let Some(s) = raw.to_str() else {
        return Err(SiteError::CompilerError(
            "CARGO_TARGET_DIR must be valid UTF-8.".to_owned(),
        ));
    };
    if s.trim().is_empty()
        || s != s.trim()
        || s.len() > crate::cli::MAX_CLI_ARG_BYTES
        || s.starts_with('-')
        || crate::has_control_or_invisible(s)
    {
        return Err(SiteError::CompilerError(
            "CARGO_TARGET_DIR exceeds max length or contains whitespace-only, untrimmed, flag-like, control, or invisible characters."
                .to_owned(),
        ));
    }
    let path = PathBuf::from(s);
    if has_unsafe_path_segment(&path) {
        return Err(SiteError::CompilerError(format!(
            "CARGO_TARGET_DIR path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
            sanitize_path_display(&path)
        )));
    }
    Ok(path)
}

fn validate_env_bin(raw: &OsStr) -> Result<PathBuf, SiteError> {
    if raw.is_empty() {
        return Err(SiteError::CompilerError(
            "SRX_SN_BIN must not be empty.".to_owned(),
        ));
    }
    let Some(s) = raw.to_str() else {
        return Err(SiteError::CompilerError(
            "SRX_SN_BIN must be valid UTF-8.".to_owned(),
        ));
    };
    if s.len() > crate::cli::MAX_CLI_ARG_BYTES
        || s.trim().is_empty()
        || s != s.trim()
        || s.starts_with('-')
        || crate::has_control_or_invisible(s)
    {
        return Err(SiteError::CompilerError(
            "SRX_SN_BIN exceeds max length or contains whitespace-only, untrimmed, flag-like, control, or invisible characters."
                .to_owned(),
        ));
    }
    let candidate = PathBuf::from(s);
    if has_unsafe_path_segment(&candidate) {
        return Err(SiteError::CompilerError(format!(
            "SRX_SN_BIN path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
            sanitize_path_display(&candidate)
        )));
    }
    if let Some(parent) = candidate.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    if !fs::symlink_metadata(&candidate)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::CompilerError(format!(
            "SRX_SN_BIN path '{}' is not an existing regular file.",
            sanitize_path_display(&candidate)
        )));
    }
    Ok(candidate)
}

fn validate_cli_arg(val: &str, label: &str) -> Result<(), SiteError> {
    if val.trim().is_empty()
        || val != val.trim()
        || val.len() > crate::cli::MAX_CLI_ARG_BYTES
        || crate::has_control_or_invisible(val)
    {
        return Err(SiteError::CompilerError(format!(
            "CLI argument '{label}' is empty, untrimmed, oversized, or contains disallowed characters."
        )));
    }
    Ok(())
}

fn validate_cli_flag_value(val: &str, label: &str) -> Result<(), SiteError> {
    validate_cli_arg(val, label)?;
    if val.starts_with('-') {
        return Err(SiteError::CompilerError(format!(
            "CLI argument '{label}' must not start with '-'."
        )));
    }
    Ok(())
}

fn safe_rel_arg(rel_path: &str) -> Result<String, SiteError> {
    validate_cli_arg(rel_path, "rel_path")?;
    if has_unsafe_path_segment(Path::new(rel_path)) {
        return Err(SiteError::CompilerError(format!(
            "CLI path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
            sanitize_error_text(rel_path, 256)
        )));
    }
    if Path::new(rel_path).is_relative() && rel_path.starts_with('-') {
        Ok(format!("./{rel_path}"))
    } else {
        Ok(rel_path.to_owned())
    }
}

/// Strips ANSI/C1 escapes, disallowed controls/invisible chars, scrubs secrets, and caps UTF-8 length.
pub(crate) fn sanitize_error_text(raw: &str, max_bytes: usize) -> String {
    let scrubbed = crate::cli::scrub_terminal_text(raw);
    let trimmed = scrubbed.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let mut end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    let mut out = trimmed[..end].to_owned();
    out.push_str("...");
    out
}

fn validate_srx_sn_backend_from(
    val: Option<&str>,
    has_explicit_bin: bool,
) -> Result<bool, SiteError> {
    match val {
        None | Some("") => Ok(false),
        Some("rust") => Ok(true),
        Some("sn") if has_explicit_bin => Ok(false),
        Some("sn") => Err(SiteError::CompilerError(
            "SRX_SN_BACKEND=sn requires SRX_SN_BIN pointing to a Stage 2 .sn compiler binary (ADR-0009 Phase 2)."
                .to_owned(),
        )),
        Some(other) => Err(SiteError::CompilerError(format!(
            "Invalid SRX_SN_BACKEND value '{}' (expected 'rust' or 'sn').",
            sanitize_error_text(other, 64)
        ))),
    }
}

fn validate_srx_sn_backend_var(
    val: Result<String, env::VarError>,
    has_explicit_bin: bool,
) -> Result<bool, SiteError> {
    match val {
        Ok(v) => validate_srx_sn_backend_from(Some(&v), has_explicit_bin),
        Err(env::VarError::NotPresent) => Ok(false),
        Err(env::VarError::NotUnicode(_)) => Err(SiteError::CompilerError(
            "Invalid SRX_SN_BACKEND value: must be valid UTF-8 (expected 'rust' or 'sn')."
                .to_owned(),
        )),
    }
}

fn find_bootstrap_srx_sn(repo_root: &Path, exe_name: &str) -> Result<Option<PathBuf>, SiteError> {
    let candidate = repo_root.join("target/bootstrap").join(exe_name);
    if fs::symlink_metadata(&candidate).is_err() {
        return Ok(None);
    }
    if let Some(parent) = candidate.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    if !fs::symlink_metadata(&candidate)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::CompilerError(format!(
            "Bootstrap srx-sn path '{}' is not a regular non-symlink file.",
            sanitize_path_display(&candidate)
        )));
    }
    Ok(Some(candidate))
}

fn verify_local_srx_sn_candidate(candidate: &Path) -> Result<Option<PathBuf>, SiteError> {
    if let Some(parent) = candidate.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_ancestors(parent)?;
    }
    match fs::symlink_metadata(candidate) {
        Ok(meta) if !crate::is_symlink_or_reparse(&meta) && meta.file_type().is_file() => {
            Ok(Some(candidate.to_path_buf()))
        }
        Ok(_) => Err(SiteError::CompilerError(format!(
            "Local srx-sn candidate '{}' is not a regular non-symlink file.",
            sanitize_path_display(candidate)
        ))),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(SiteError::Io(err)),
    }
}

/// Resolves or builds the `srx-sn` CLI binary once per process.
pub fn srx_sn_bin(repo_root: &Path) -> Result<PathBuf, SiteError> {
    static WARNED_RUST_BACKEND: AtomicBool = AtomicBool::new(false);
    let exe_name = format!("srx-sn{}", env::consts::EXE_SUFFIX);
    let env_bin = env::var_os("SRX_SN_BIN");
    let bootstrap_bin = if env_bin.is_none() {
        find_bootstrap_srx_sn(repo_root, &exe_name)?
    } else {
        None
    };
    let has_explicit_bin = env_bin.is_some() || bootstrap_bin.is_some();
    if validate_srx_sn_backend_var(env::var("SRX_SN_BACKEND"), has_explicit_bin)?
        && !WARNED_RUST_BACKEND.swap(true, Ordering::Relaxed)
    {
        eprintln!("warning: SRX_SN_BACKEND=rust is deprecated during ADR-0009 soak.");
    }
    if let Some(env_bin) = env_bin {
        return validate_env_bin(&env_bin);
    }
    if let Some(boot) = bootstrap_bin {
        return Ok(boot);
    }

    static BIN: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut guard = BIN
        .lock()
        .map_err(|_| SiteError::CompilerError("srx-sn binary cache lock poisoned.".to_owned()))?;
    if let Some(cached) = guard.as_ref() {
        return Ok(cached.clone());
    }

    if repo_root.join("crates/srx-sn/Cargo.toml").is_file() {
        let target_dir = match env::var_os("CARGO_TARGET_DIR") {
            Some(raw) if !raw.is_empty() => validate_cargo_target_dir(&raw)?,
            _ => repo_root.join("target"),
        };
        let status = Command::new("cargo")
            .args(["build", "-q", "--manifest-path"])
            .arg(repo_root.join("Cargo.toml"))
            .args(["-p", "srx-sn", "--bin", "srx-sn"])
            .status();
        match status {
            Ok(st) if st.success() => {
                let built = target_dir.join("debug").join(&exe_name);
                if let Some(verified) = verify_local_srx_sn_candidate(&built)? {
                    *guard = Some(verified.clone());
                    return Ok(verified);
                }
                return Err(SiteError::CompilerError(format!(
                    "cargo built srx-sn, but binary is missing at '{}'.",
                    sanitize_path_display(&built)
                )));
            }
            Ok(st) => {
                return Err(SiteError::CompilerError(format!(
                    "cargo build -p srx-sn exited with {st}."
                )));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                // Fall through to prebuilt target directories and PATH lookup.
            }
            Err(err) => {
                return Err(SiteError::CompilerError(format!(
                    "Failed invoking cargo build -p srx-sn: {err}"
                )));
            }
        }
    }

    for candidate in [
        repo_root.join("target/release").join(&exe_name),
        repo_root.join("target/debug").join(&exe_name),
    ] {
        if let Some(verified) = verify_local_srx_sn_candidate(&candidate)? {
            *guard = Some(verified.clone());
            return Ok(verified);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(&exe_name);
            if candidate.is_file() {
                *guard = Some(candidate.clone());
                return Ok(candidate);
            }
        }
    }

    Err(SiteError::CompilerError(
        "Unable to locate srx-sn binary via SRX_SN_BIN, cargo build, target/, or PATH.".to_owned(),
    ))
}

/// Calls `srx-sn guide --json` and parses the live stdlib index and EBNF grammar.
pub fn fetch_guide_json(repo_root: &Path) -> Result<GuideSnapshot, SiteError> {
    let bin = srx_sn_bin(repo_root)?;
    let out = Command::new(&bin)
        .args(["guide", "--json"])
        .output()
        .map_err(|e| SiteError::CompilerError(format!("Failed spawning srx-sn guide: {e}")))?;
    if !out.status.success() {
        return Err(SiteError::CompilerError(format!(
            "srx-sn guide --json failed ({:?}): {}",
            out.status.code(),
            sanitize_error_text(&String::from_utf8_lossy(&out.stderr), MAX_CLI_ERROR_BYTES)
        )));
    }
    let stdout = String::from_utf8(out.stdout)
        .map_err(|e| SiteError::CompilerError(format!("srx-sn guide output not UTF-8: {e}")))?;
    let val = parse_json(&stdout).map_err(SiteError::CompilerError)?;
    let obj = val.as_obj().map_err(SiteError::CompilerError)?;
    let schema = get_usize(obj, "schema_version").map_err(SiteError::CompilerError)?;
    if schema != 1 {
        return Err(SiteError::CompilerError(format!(
            "Unexpected guide --json schema_version {schema}."
        )));
    }
    Ok(GuideSnapshot {
        stdlib_index_yaml: get_str(obj, "stdlib_index_yaml")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        stdlib_index_tokens: get_usize(obj, "stdlib_index_tokens")
            .map_err(SiteError::CompilerError)?,
        ebnf_grammar: get_str(obj, "ebnf_grammar")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        ebnf_rule_count: get_usize(obj, "ebnf_rule_count").map_err(SiteError::CompilerError)?,
    })
}

/// Calls `srx-sn inspect-wave --json --stem <stem> <rel_path>` with cwd set to `repo_root`.
pub fn inspect_wave_file(
    repo_root: &Path,
    stem: &str,
    rel_path: &str,
) -> Result<WaveInspectResult, SiteError> {
    validate_cli_flag_value(stem, "stem")?;
    let safe_path = safe_rel_arg(rel_path)?;
    let bin = srx_sn_bin(repo_root)?;
    let out = Command::new(&bin)
        .current_dir(repo_root)
        .args(["inspect-wave", "--json", "--stem", stem, &safe_path])
        .output()
        .map_err(|e| {
            SiteError::CompilerError(format!("Failed spawning srx-sn inspect-wave: {e}"))
        })?;
    parse_wave_output(out.status.code(), &out.stdout, &out.stderr)
}

/// Calls `srx-sn inspect-wave --json --stem <stem> --stdin-name <virtual_name>` piping `src`.
pub fn inspect_wave_stdin(
    repo_root: &Path,
    stem: &str,
    virtual_name: &str,
    src: &str,
) -> Result<WaveInspectResult, SiteError> {
    validate_cli_flag_value(stem, "stem")?;
    validate_cli_flag_value(virtual_name, "virtual_name")?;
    let bin = srx_sn_bin(repo_root)?;
    let mut child = Command::new(&bin)
        .args([
            "inspect-wave",
            "--json",
            "--stem",
            stem,
            "--stdin-name",
            virtual_name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            SiteError::CompilerError(format!("Failed spawning srx-sn inspect-wave: {e}"))
        })?;
    if let Some(mut stdin) = child.stdin.take()
        && let Err(e) = stdin.write_all(src.as_bytes())
        && e.kind() != ErrorKind::BrokenPipe
    {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return Err(SiteError::CompilerError(format!(
            "Failed writing stdin to srx-sn inspect-wave: {e}"
        )));
    }
    let out = child.wait_with_output().map_err(|e| {
        SiteError::CompilerError(format!("Failed waiting on srx-sn inspect-wave: {e}"))
    })?;
    parse_wave_output(out.status.code(), &out.stdout, &out.stderr)
}

fn parse_wave_output(
    exit_code: Option<i32>,
    stdout_bytes: &[u8],
    stderr_bytes: &[u8],
) -> Result<WaveInspectResult, SiteError> {
    if !matches!(exit_code, Some(0 | 1)) {
        return Err(SiteError::CompilerError(format!(
            "srx-sn inspect-wave failed ({exit_code:?}): {}",
            sanitize_error_text(&String::from_utf8_lossy(stderr_bytes), MAX_CLI_ERROR_BYTES)
        )));
    }
    let stdout = std::str::from_utf8(stdout_bytes).map_err(|e| {
        SiteError::CompilerError(format!("srx-sn inspect-wave stdout not UTF-8: {e}"))
    })?;
    let val = parse_json(stdout).map_err(SiteError::CompilerError)?;
    let obj = val.as_obj().map_err(SiteError::CompilerError)?;
    let schema = get_usize(obj, "schema_version").map_err(SiteError::CompilerError)?;
    if schema != 1 {
        return Err(SiteError::CompilerError(format!(
            "Unexpected inspect-wave schema_version {schema}."
        )));
    }
    let ok = get_bool(obj, "ok").map_err(SiteError::CompilerError)?;
    if !ok {
        let phase = get_str(obj, "phase")
            .map_err(SiteError::CompilerError)?
            .to_owned();
        let error = match obj.get("error") {
            None | Some(JsonVal::Null) => String::new(),
            Some(JsonVal::Str(s)) => s.clone(),
            Some(_) => {
                return Err(SiteError::CompilerError(
                    "JSON field 'error' must be a string.".to_owned(),
                ));
            }
        };
        let mut diagnostics = Vec::new();
        if let Some(arr) = obj.get("diagnostics") {
            for item in arr.as_array().map_err(SiteError::CompilerError)? {
                let dobj = item.as_obj().map_err(SiteError::CompilerError)?;
                diagnostics.push(WaveDiag {
                    code: get_str(dobj, "code")
                        .map_err(SiteError::CompilerError)?
                        .to_owned(),
                    message: get_str(dobj, "message")
                        .map_err(SiteError::CompilerError)?
                        .to_owned(),
                    jsonl: get_str(dobj, "jsonl")
                        .map_err(SiteError::CompilerError)?
                        .to_owned(),
                });
            }
        }
        return Ok(WaveInspectResult {
            ok: false,
            phase,
            error,
            diagnostics,
            source_sha256: String::new(),
            c11_sha256: String::new(),
            c11_source: String::new(),
            header_source: String::new(),
            source_map_yaml: String::new(),
            sidecar_yaml: String::new(),
            fn_count: 0,
            struct_count: 0,
            enum_count: 0,
            extern_count: 0,
            scc_count: 0,
            max_frame_bytes: 0,
            effects_used: Vec::new(),
        });
    }

    let effects_arr = get_array(obj, "effects_used").map_err(SiteError::CompilerError)?;
    let mut effects_used = Vec::with_capacity(effects_arr.len());
    for item in effects_arr {
        match item {
            JsonVal::Str(s) => effects_used.push(s.clone()),
            _ => {
                return Err(SiteError::CompilerError(
                    "inspect-wave effects_used entry must be a string.".to_owned(),
                ));
            }
        }
    }

    Ok(WaveInspectResult {
        ok: true,
        phase: "ok".to_owned(),
        error: String::new(),
        diagnostics: Vec::new(),
        source_sha256: get_str(obj, "source_sha256")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        c11_sha256: get_str(obj, "c11_sha256")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        c11_source: get_str(obj, "c11_source")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        header_source: get_str(obj, "header_source")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        source_map_yaml: get_str(obj, "source_map_yaml")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        sidecar_yaml: get_str(obj, "sidecar_yaml")
            .map_err(SiteError::CompilerError)?
            .to_owned(),
        fn_count: get_usize(obj, "fn_count").map_err(SiteError::CompilerError)?,
        struct_count: get_usize(obj, "struct_count").map_err(SiteError::CompilerError)?,
        enum_count: get_usize(obj, "enum_count").map_err(SiteError::CompilerError)?,
        extern_count: get_usize(obj, "extern_count").map_err(SiteError::CompilerError)?,
        scc_count: get_usize(obj, "scc_count").map_err(SiteError::CompilerError)?,
        max_frame_bytes: get_usize(obj, "max_frame_bytes").map_err(SiteError::CompilerError)?,
        effects_used,
    })
}

/// Minimal RFC 8259 JSON value used for CLI IPC decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonVal {
    Null,
    Bool(bool),
    Uint(u64),
    Number(String),
    Str(String),
    Array(Vec<JsonVal>),
    Object(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    pub fn as_obj(&self) -> Result<&BTreeMap<String, JsonVal>, String> {
        match self {
            Self::Object(map) => Ok(map),
            _ => Err("Expected JSON object.".to_owned()),
        }
    }

    pub fn as_array(&self) -> Result<&[JsonVal], String> {
        match self {
            Self::Array(items) => Ok(items),
            _ => Err("Expected JSON array.".to_owned()),
        }
    }
}

fn get_str<'a>(obj: &'a BTreeMap<String, JsonVal>, key: &str) -> Result<&'a str, String> {
    match obj.get(key) {
        Some(JsonVal::Str(s)) => Ok(s.as_str()),
        Some(_) => Err(format!("JSON field '{key}' must be a string.")),
        None => Err(format!("JSON missing required field '{key}'.")),
    }
}

fn get_bool(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<bool, String> {
    match obj.get(key) {
        Some(JsonVal::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("JSON field '{key}' must be a boolean.")),
        None => Err(format!("JSON missing required field '{key}'.")),
    }
}

fn get_usize(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<usize, String> {
    match obj.get(key) {
        Some(JsonVal::Uint(n)) => {
            usize::try_from(*n).map_err(|_| format!("JSON field '{key}' overflows usize."))
        }
        Some(_) => Err(format!("JSON field '{key}' must be an unsigned integer.")),
        None => Err(format!("JSON missing required field '{key}'.")),
    }
}

fn get_array<'a>(obj: &'a BTreeMap<String, JsonVal>, key: &str) -> Result<&'a [JsonVal], String> {
    match obj.get(key) {
        Some(JsonVal::Array(items)) => Ok(items),
        Some(_) => Err(format!("JSON field '{key}' must be an array.")),
        None => Err(format!("JSON missing required field '{key}'.")),
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
}

/// Parses a bounded RFC 8259 JSON payload.
pub fn parse_json(input: &str) -> Result<JsonVal, String> {
    if input.len() > MAX_JSON_BYTES {
        return Err(format!(
            "JSON exceeds maximum size ({MAX_JSON_BYTES} bytes)."
        ));
    }
    let mut parser = JsonParser {
        bytes: input.as_bytes(),
        pos: 0,
        nodes: 0,
    };
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("Trailing JSON bytes at offset {}.", parser.pos));
    }
    Ok(val)
}

impl<'a> JsonParser<'a> {
    fn bump_node(&mut self) -> Result<(), String> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_JSON_NODES {
            return Err("JSON exceeds maximum node limit.".to_owned());
        }
        Ok(())
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON exceeds maximum nesting depth.".to_owned());
        }
        self.bump_node()?;
        self.skip_ws();
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err("Unexpected end of JSON input.".to_owned());
        };
        match b {
            b'"' => self.parse_string().map(JsonVal::Str),
            b'{' => self.parse_object(depth + 1).map(JsonVal::Object),
            b'[' => self.parse_array(depth + 1).map(JsonVal::Array),
            b't' => self.expect_literal(b"true", JsonVal::Bool(true)),
            b'f' => self.expect_literal(b"false", JsonVal::Bool(false)),
            b'n' => self.expect_literal(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("Unexpected JSON byte 0x{b:02x} at {}.", self.pos)),
        }
    }

    fn expect_literal(&mut self, lit: &[u8], out: JsonVal) -> Result<JsonVal, String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(out)
        } else {
            Err(format!("Invalid JSON literal at offset {}.", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        let mut is_plain_uint = true;
        if self.bytes.get(self.pos) == Some(&b'-') {
            is_plain_uint = false;
            self.pos += 1;
        }
        let first = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| "Unexpected end of JSON number.".to_owned())?;
        if !first.is_ascii_digit() {
            return Err(format!("Invalid JSON number at offset {start}."));
        }
        self.pos += 1;
        if first == b'0' {
            if matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err("Leading zero in JSON number is invalid.".to_owned());
            }
        } else {
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            is_plain_uint = false;
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err("Expected digit after '.' in JSON number.".to_owned());
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            is_plain_uint = false;
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err("Expected digit in JSON number exponent.".to_owned());
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "Invalid UTF-8 in JSON number.".to_owned())?;
        if is_plain_uint && let Ok(n) = s.parse::<u64>() {
            Ok(JsonVal::Uint(n))
        } else {
            Ok(JsonVal::Number(s.to_owned()))
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "Truncated \\uXXXX escape in JSON string.".to_owned())?;
        self.pos += 4;
        let hex = std::str::from_utf8(slice)
            .map_err(|_| "Invalid UTF-8 in \\uXXXX escape.".to_owned())?;
        u16::from_str_radix(hex, 16).map_err(|_| {
            format!(
                "Invalid hex escape '\\u{}' in JSON string.",
                hex.escape_default()
            )
        })
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err("Expected '\"' at start of JSON string.".to_owned());
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "Unterminated escape in JSON string.".to_owned())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let unit = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&unit) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("Missing low surrogate in JSON string.".to_owned());
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("Invalid low surrogate in JSON string.".to_owned());
                            }
                            let ch = char::decode_utf16([unit, low])
                                .next()
                                .ok_or_else(|| "Missing decoded UTF-16 scalar.".to_owned())?
                                .map_err(|_| "Invalid surrogate scalar value.".to_owned())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&unit) {
                            return Err("Unpaired low surrogate in JSON string.".to_owned());
                        } else {
                            let ch = char::from_u32(u32::from(unit))
                                .ok_or_else(|| "Invalid Unicode scalar value.".to_owned())?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(format!("Invalid JSON escape byte 0x{esc:02x}.")),
                }
                continue;
            }
            if b < 0x20 {
                return Err("Unescaped control character in JSON string.".to_owned());
            }
            let start = self.pos;
            while self.pos < self.bytes.len() {
                let c = self.bytes[self.pos];
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|_| "Invalid UTF-8 in JSON string.".to_owned())?;
            out.push_str(chunk);
        }
        Err("Unterminated JSON string.".to_owned())
    }

    fn parse_array(&mut self, depth: usize) -> Result<Vec<JsonVal>, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(items);
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(items);
                }
                _ => return Err("Expected ',' or ']' in JSON array.".to_owned()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<BTreeMap<String, JsonVal>, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(map);
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err("Expected ':' after JSON object key.".to_owned());
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            if map.insert(key, val).is_some() {
                return Err("Duplicate key in JSON object.".to_owned());
            }
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(map);
                }
                _ => return Err("Expected ',' or '}' in JSON object.".to_owned()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_handles_escapes_surrogates_and_nested_values() -> Result<(), String> {
        let raw = r#"{"ok":true,"n":42,"arr":["a\nb","☠ \u2620 \ud83d\ude80",null,false],"nested":{"x":0}}"#;
        let val = parse_json(raw)?;
        let obj = val.as_obj()?;
        assert!(get_bool(obj, "ok")?);
        assert_eq!(get_usize(obj, "n")?, 42);
        let arr = get_array(obj, "arr")?;
        assert_eq!(arr.len(), 4);
        assert_eq!(arr[0], JsonVal::Str("a\nb".to_owned()));
        assert_eq!(arr[1], JsonVal::Str("☠ ☠ 🚀".to_owned()));
        assert_eq!(arr[2], JsonVal::Null);
        assert_eq!(arr[3], JsonVal::Bool(false));
        let nested = obj
            .get("nested")
            .ok_or_else(|| "missing nested".to_owned())?
            .as_obj()?;
        assert_eq!(get_usize(nested, "x")?, 0);
        Ok(())
    }

    #[test]
    fn parse_json_rejects_depth_overflow_and_malformed_inputs() {
        let mut deep = String::new();
        for _ in 0..=MAX_JSON_DEPTH + 1 {
            deep.push('[');
        }
        for _ in 0..=MAX_JSON_DEPTH + 1 {
            deep.push(']');
        }
        assert!(parse_json(&deep).is_err());
        assert!(parse_json(r#"{"a":1,"a":2}"#).is_err());
        assert!(parse_json(r#"{"a":01}"#).is_err());
        assert!(parse_json(r#"{"a":"\ud83d"}"#).is_err());
        assert!(parse_json(r#"[] trailing"#).is_err());
        assert!(parse_json(r#"1."#).is_err());
        assert!(parse_json(r#"1e"#).is_err());
        assert!(parse_json(r#"-01"#).is_err());
    }

    #[test]
    fn parse_json_supports_rfc8259_negative_and_float_numbers() -> Result<(), String> {
        let val = parse_json(r#"{"neg":-42,"f":3.25,"e":1.5e-2,"u":7}"#)?;
        let obj = val.as_obj()?;
        assert_eq!(obj.get("neg"), Some(&JsonVal::Number("-42".to_owned())));
        assert_eq!(obj.get("f"), Some(&JsonVal::Number("3.25".to_owned())));
        assert_eq!(obj.get("e"), Some(&JsonVal::Number("1.5e-2".to_owned())));
        assert_eq!(obj.get("u"), Some(&JsonVal::Uint(7)));
        Ok(())
    }

    #[test]
    fn validate_env_bin_safe_rel_arg_and_sanitize_error_text() -> Result<(), SiteError> {
        let dir =
            std::env::temp_dir().join(format!("sn-site-compiler-test-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let fake_bin = dir.join("srx-sn-fake");
        fs::write(&fake_bin, b"stub")?;
        assert_eq!(validate_env_bin(fake_bin.as_os_str())?, fake_bin);
        assert!(validate_env_bin(OsStr::new("")).is_err());
        assert!(validate_env_bin(OsStr::new("   ")).is_err());
        assert!(validate_env_bin(OsStr::new("bad\u{202E}bin")).is_err());
        assert!(validate_env_bin(OsStr::new("/no/such/srx-sn-site")).is_err());
        assert!(validate_env_bin(dir.as_os_str()).is_err());
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(safe_rel_arg("-flag.sn")?, "./-flag.sn");
        assert_eq!(safe_rel_arg("dir/a.sn")?, "dir/a.sn");
        assert!(safe_rel_arg("bad\x1b.sn").is_err());
        assert!(safe_rel_arg("bad\u{200B}.sn").is_err());

        let dirty = "\x1b[31merr\x1b]0;osc\x07\x1bPignored\x1b\\ \u{202E}\u{E0001}ok";
        assert_eq!(sanitize_error_text(dirty, 4096), "err ok");
        assert_eq!(
            sanitize_error_text("a\u{00E9}\u{00E9}\u{00E9}", 4),
            "a\u{00E9}..."
        );

        let bad_err = r#"{"schema_version":1,"ok":false,"phase":"parse","error":123}"#;
        assert!(parse_wave_output(Some(1), bad_err.as_bytes(), b"").is_err());
        Ok(())
    }

    #[test]
    fn validate_env_bin_and_sanitize_error_text_block_symlinks_non_utf8_c1_and_secrets()
    -> Result<(), SiteError> {
        let dir =
            std::env::temp_dir().join(format!("sn-site-compiler-hard-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        let fake_bin = dir.join("srx-sn-fake");
        fs::write(&fake_bin, b"stub")?;

        let oversized = "a".repeat(crate::cli::MAX_CLI_ARG_BYTES + 1);
        assert!(validate_env_bin(OsStr::new("bad\u{3164}bin")).is_err());
        assert!(validate_env_bin(OsStr::new(&oversized)).is_err());
        assert!(safe_rel_arg("   ").is_err());
        assert!(safe_rel_arg(&oversized).is_err());

        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            use std::os::unix::fs::symlink;

            let link = dir.join("srx-sn-link");
            symlink(&fake_bin, &link)?;
            assert!(validate_env_bin(link.as_os_str()).is_err());

            let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
            assert!(validate_env_bin(non_utf8.as_os_str()).is_err());
        }
        let _ = fs::remove_dir_all(&dir);

        let raw = "\u{009B}31m\u{009D}0;t\u{009C}\r\u{3164}SRX-PQC-\x1b[31mSK1:site_comp_ansi SRX-PQC-\u{009B}31mSK1:site_comp_c1 Bea\rrer site_comp_bearer";
        let scrubbed = sanitize_error_text(raw, 4096);
        assert!(!scrubbed.contains('\u{009B}'));
        assert!(!scrubbed.contains('\u{009D}'));
        assert!(!scrubbed.contains('\u{009C}'));
        assert!(!scrubbed.contains('\r'));
        assert!(!scrubbed.contains('\u{3164}'));
        assert!(!scrubbed.contains("site_comp_ansi"));
        assert!(!scrubbed.contains("site_comp_c1"));
        assert!(!scrubbed.contains("site_comp_bearer"));
        assert_eq!(
            scrubbed,
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
        Ok(())
    }

    #[test]
    fn validate_srx_sn_backend_handles_all_modes() -> Result<(), SiteError> {
        assert!(!validate_srx_sn_backend_from(None, false)?);
        assert!(!validate_srx_sn_backend_from(Some(""), false)?);
        assert!(validate_srx_sn_backend_from(Some("rust"), false)?);
        assert!(!validate_srx_sn_backend_from(Some("sn"), true)?);
        assert!(validate_srx_sn_backend_from(Some("sn"), false).is_err());
        assert!(validate_srx_sn_backend_from(Some("bogus"), false).is_err());
        assert!(!validate_srx_sn_backend_var(
            Err(env::VarError::NotPresent),
            false
        )?);
        assert!(validate_srx_sn_backend_var(Ok("rust".to_owned()), false)?);
        assert!(
            validate_srx_sn_backend_var(
                Err(env::VarError::NotUnicode(std::ffi::OsString::from("bad"))),
                false
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn validate_cli_flag_value_rejects_leading_dash() -> Result<(), SiteError> {
        assert!(validate_cli_flag_value("blood", "stem").is_ok());
        assert!(validate_cli_flag_value("eff_leak.sn", "virtual_name").is_ok());
        assert!(validate_cli_flag_value("-bad", "stem").is_err());
        assert!(validate_cli_flag_value("--json", "virtual_name").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn validate_env_bin_rejects_symlink_ancestor_dir() -> Result<(), SiteError> {
        use std::os::unix::fs::symlink;

        let base =
            std::env::temp_dir().join(format!("sn-site-compiler-anc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        fs::create_dir_all(&real_dir)?;
        let bin = real_dir.join("srx-sn");
        fs::write(&bin, b"stub")?;
        symlink(&real_dir, &link_dir)?;

        let res = validate_env_bin(link_dir.join("srx-sn").as_os_str());
        let _ = fs::remove_dir_all(&base);
        assert!(res.is_err());
        Ok(())
    }

    #[test]
    fn find_bootstrap_srx_sn_returns_regular_and_rejects_symlink() -> Result<(), SiteError> {
        let base = std::env::temp_dir().join(format!("sn-site-boot-bin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let boot_dir = base.join("target/bootstrap");
        fs::create_dir_all(&boot_dir)?;
        assert_eq!(find_bootstrap_srx_sn(&base, "srx-sn")?, None);

        let boot_bin = boot_dir.join("srx-sn");
        fs::write(&boot_bin, b"stub")?;
        assert_eq!(
            find_bootstrap_srx_sn(&base, "srx-sn")?,
            Some(boot_bin.clone())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let other = base.join("other");
            fs::write(&other, b"x")?;
            fs::remove_file(&boot_bin)?;
            symlink(&other, &boot_bin)?;
            assert!(find_bootstrap_srx_sn(&base, "srx-sn").is_err());
        }

        let _ = fs::remove_dir_all(&base);
        Ok(())
    }

    #[test]
    fn verify_local_srx_sn_candidate_and_json_escape_errors_are_hardened() -> Result<(), SiteError>
    {
        let base = std::env::temp_dir().join(format!("sn-site-local-bin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let debug_dir = base.join("target/debug");
        fs::create_dir_all(&debug_dir)?;
        let bin = debug_dir.join("srx-sn");
        assert_eq!(verify_local_srx_sn_candidate(&bin)?, None);
        fs::write(&bin, b"stub")?;
        assert_eq!(verify_local_srx_sn_candidate(&bin)?, Some(bin.clone()));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let outside = base.join("outside-bin");
            fs::write(&outside, b"x")?;
            fs::remove_file(&bin)?;
            symlink(&outside, &bin)?;
            assert!(verify_local_srx_sn_candidate(&bin).is_err());

            let sym_root = base.join("sym_target");
            symlink(&debug_dir, &sym_root)?;
            assert!(verify_local_srx_sn_candidate(&sym_root.join("srx-sn")).is_err());
        }
        let _ = fs::remove_dir_all(&base);

        let bad_esc_err = parse_json("\"\\\x1b\"")
            .err()
            .ok_or_else(|| SiteError::CompilerError("expected escape error".to_owned()))?;
        assert!(
            !bad_esc_err.contains('\x1b'),
            "raw ESC leaked: {bad_esc_err:?}"
        );
        let bad_hex_err = parse_json("\"\\u\x1b[31\"")
            .err()
            .ok_or_else(|| SiteError::CompilerError("expected hex error".to_owned()))?;
        assert!(
            !bad_hex_err.contains('\x1b'),
            "raw ESC leaked: {bad_hex_err:?}"
        );
        Ok(())
    }

    #[test]
    fn compiler_path_validators_reject_untrimmed_dash_reserved_ads_mixed_separators_and_scrub_secrets()
    -> Result<(), SiteError> {
        for bad in [
            " /tmp/srx-sn",
            "/tmp/srx-sn ",
            "-srx-sn",
            "dir/CON",
            "dir/COM0",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /bin",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\bin",
            r"dir\sub \bin",
            r"dir\out:ads",
        ] {
            assert!(
                validate_env_bin(OsStr::new(bad)).is_err(),
                "expected validate_env_bin rejection for {bad:?}"
            );
        }

        let err = validate_env_bin(OsStr::new("/nonexistent/SRX-SECRET:site_bin_canary"))
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(!err.contains("site_bin_canary"), "leaked secret: {err}");

        assert_eq!(safe_rel_arg("-flag.sn")?, "./-flag.sn");
        for bad in [
            " dir/a.sn",
            "dir/a.sn ",
            "dir/CON.sn",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /a.sn",
            r"dir\CON.sn",
            r"dir\COM0",
            r"dir\out.\a.sn",
            r"dir\sub \a.sn",
            r"dir\out:ads",
        ] {
            assert!(
                safe_rel_arg(bad).is_err(),
                "expected safe_rel_arg rejection for {bad:?}"
            );
        }

        assert_eq!(
            validate_cargo_target_dir(OsStr::new("target/custom"))?,
            PathBuf::from("target/custom")
        );
        for bad in [
            "   ",
            " target",
            "target ",
            "-target",
            "dir/CON",
            r"dir\CON",
            r"dir\out:ads",
            "bad\u{202E}dir",
        ] {
            assert!(
                validate_cargo_target_dir(OsStr::new(bad)).is_err(),
                "expected validate_cargo_target_dir rejection for {bad:?}"
            );
        }
        Ok(())
    }
}
