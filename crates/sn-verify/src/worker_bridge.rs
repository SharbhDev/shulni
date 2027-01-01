//! Zero-oracle `Content-Length`-framed stdio JSON bridge for `sn-verify` (`ADR-0009` §5).
//!
//! Allows `--no-default-features` builds of `crates/sn-verify` (zero `srx-sn` Cargo dep)
//! to run `check` and `pkg-check` through an external `sn-verify worker --stdio` or
//! canonical `tools/sn-verify` subprocess.

#![forbid(unsafe_code)]

use crate::scrub::{is_disallowed_invisible, scrub_and_strip_terminal_escapes};
use crate::types::{FnAnalysis, ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict};
use crate::worker_json::{
    JsonVal, bounded_error_token, expect_obj, get_arr, get_bool, get_opt_str, get_str, get_u64,
    get_usize, parse_json,
};
use crate::{
    FnVerifyReport, ModuleVerifyReport, VerifyLane, json_escape, sanitize_diagnostic_text,
};
use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const VERIFY_WORKER_SCHEMA_VERSION: u64 = 1;
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_HEADER_BYTES: usize = 8 * 1024;
pub const MAX_HEADERS: usize = 64;
pub const MAX_STDERR_BYTES: usize = 16 * 1024;
pub const MAX_WORKER_PATH_BYTES: usize = 4_096;
pub const DEFAULT_WORKER_RPC_TIMEOUT_MS: u64 = 30_000;
pub const MAX_WORKER_RPC_TIMEOUT_MS: u64 = 300_000;
pub const MAX_WORKER_FUNCTIONS: usize = 16_384;
pub const MAX_WORKER_OBLIGATIONS_PER_FN: usize = 4_096;
const WORKER_EXIT_GRACE_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyWorkerOp {
    Check,
    PkgCheck,
}

impl VerifyWorkerOp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::PkgCheck => "pkg-check",
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "check" => Ok(Self::Check),
            "pkg-check" => Ok(Self::PkgCheck),
            other => Err(format!(
                "unsupported verify worker op '{}'",
                bounded_error_token(other, 64)
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyWorkerRequest {
    pub op: VerifyWorkerOp,
    pub path: PathBuf,
    pub lane: VerifyLane,
    pub strict_no_trap: bool,
    pub rlimit: u64,
    pub timeout_ms: u64,
    pub cache_dir: Option<PathBuf>,
    pub cvc5_path: Option<PathBuf>,
}

fn is_bad_path_char(ch: char) -> bool {
    ch.is_control() || is_disallowed_invisible(ch)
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

pub(crate) fn has_unsafe_path_segment(path: &Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return true;
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.starts_with(' ')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || sub
                        .chars()
                        .any(|c| matches!(c, '<' | '>' | '|' | '?' | '*' | '"'))
                    || is_windows_reserved_device_name(sub)
            }) {
                return true;
            }
        }
    }
    false
}

fn validate_wire_path(raw: &str, label: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() || raw != raw.trim() {
        return Err(format!("empty or untrimmed {label}"));
    }
    if raw.len() > MAX_WORKER_PATH_BYTES {
        return Err(format!(
            "{label} exceeds {MAX_WORKER_PATH_BYTES} byte limit"
        ));
    }
    if raw.chars().any(is_bad_path_char) {
        return Err(format!(
            "{label} must not contain control or invisible characters"
        ));
    }
    let path = PathBuf::from(raw);
    if has_unsafe_path_segment(&path) {
        return Err(format!(
            "{label} contains an unsafe Windows device name, wildcard, ADS colon, or trailing dot/space"
        ));
    }
    Ok(path)
}

fn encode_opt_path(out: &mut String, key: &str, path: &Option<PathBuf>) {
    let _ = write!(out, ",\"{key}\":");
    match path {
        Some(p) => {
            let s = p.display().to_string();
            let _ = write!(out, "\"{}\"", json_escape(&s));
        }
        None => out.push_str("null"),
    }
}

fn obligation_kind_to_wire(kind: ObligationKind) -> &'static str {
    match kind {
        ObligationKind::Bounds => "bounds",
        ObligationKind::DivZero => "div_zero",
        ObligationKind::DivOverflow => "div_overflow",
        ObligationKind::ShiftRange => "shift_range",
        ObligationKind::Ensures => "ensures",
        ObligationKind::VacuousRequires => "vacuous_requires",
        ObligationKind::Overflow => "overflow",
    }
}

fn obligation_kind_from_wire(raw: &str) -> Result<ObligationKind, String> {
    match raw {
        "bounds" => Ok(ObligationKind::Bounds),
        "div_zero" => Ok(ObligationKind::DivZero),
        "div_overflow" => Ok(ObligationKind::DivOverflow),
        "shift_range" => Ok(ObligationKind::ShiftRange),
        "ensures" => Ok(ObligationKind::Ensures),
        "vacuous_requires" => Ok(ObligationKind::VacuousRequires),
        "overflow" => Ok(ObligationKind::Overflow),
        other => Err(format!(
            "unknown obligation kind '{}'",
            bounded_error_token(other, 64)
        )),
    }
}

fn obligation_status_to_wire(status: ObligationStatus) -> &'static str {
    match status {
        ObligationStatus::Proved => "proved",
        ObligationStatus::Refuted => "refuted",
        ObligationStatus::Unknown => "unknown",
    }
}

fn obligation_status_from_wire(raw: &str) -> Result<ObligationStatus, String> {
    match raw {
        "proved" => Ok(ObligationStatus::Proved),
        "refuted" => Ok(ObligationStatus::Refuted),
        "unknown" => Ok(ObligationStatus::Unknown),
        other => Err(format!(
            "unknown obligation status '{}'",
            bounded_error_token(other, 64)
        )),
    }
}

fn verdict_from_wire(raw: &str) -> Result<VerifyVerdict, String> {
    match raw {
        "proved" => Ok(VerifyVerdict::Proved),
        "refuted" => Ok(VerifyVerdict::Refuted),
        "unknown" => Ok(VerifyVerdict::Unknown),
        "unsupported" => Ok(VerifyVerdict::Unsupported),
        "unavailable" => Ok(VerifyVerdict::Unavailable),
        other => Err(format!(
            "unknown verify verdict '{}'",
            bounded_error_token(other, 64)
        )),
    }
}

fn lane_from_wire(raw: &str) -> Result<VerifyLane, String> {
    match raw {
        "v1" => Ok(VerifyLane::V1),
        "v2" => Ok(VerifyLane::V2),
        other => Err(format!(
            "unknown verify lane '{}'",
            bounded_error_token(other, 64)
        )),
    }
}

/// Writes one `Content-Length`-framed UTF-8 JSON message.
pub fn write_framed_message<W: Write>(writer: &mut W, payload: &str) -> Result<(), String> {
    if payload.is_empty() {
        return Err("worker frame payload must not be empty".to_owned());
    }
    if payload.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "worker frame exceeds maximum size ({MAX_FRAME_BYTES} bytes)"
        ));
    }
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    writer
        .write_all(header.as_bytes())
        .and_then(|()| writer.write_all(payload.as_bytes()))
        .and_then(|()| writer.flush())
        .map_err(|e| sanitize_diagnostic_text(&format!("worker frame write failed: {e}")))
}

fn read_header_line<R: BufRead>(
    reader: &mut R,
    budget_left: &mut usize,
) -> Result<Option<String>, String> {
    let mut line = Vec::new();
    loop {
        if *budget_left == 0 {
            return Err(format!(
                "worker header section exceeds {MAX_HEADER_BYTES} bytes"
            ));
        }
        let mut byte = [0u8; 1];
        let n = reader
            .read(&mut byte)
            .map_err(|e| sanitize_diagnostic_text(&format!("worker header read failed: {e}")))?;
        if n == 0 {
            if line.is_empty() {
                return Ok(None);
            }
            return Err("truncated worker header line".to_owned());
        }
        *budget_left -= 1;
        let b = byte[0];
        if b == b'\n' {
            if line.last().copied() == Some(b'\r') {
                line.pop();
            }
            let text = String::from_utf8(line)
                .map_err(|_| "worker header line is not valid UTF-8".to_owned())?;
            return Ok(Some(text));
        }
        line.push(b);
    }
}

/// Reads one `Content-Length`-framed UTF-8 JSON message. Returns `Ok(None)` on clean EOF.
pub fn read_framed_message<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut budget = MAX_HEADER_BYTES;
    let mut header_count = 0usize;
    let mut content_length: Option<usize> = None;

    loop {
        let Some(line) = read_header_line(reader, &mut budget)? else {
            if header_count == 0 {
                return Ok(None);
            }
            return Err("unexpected EOF inside worker message headers".to_owned());
        };
        if line.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADERS {
            return Err(format!("worker message exceeds {MAX_HEADERS} headers"));
        }
        let Some((raw_name, raw_val)) = line.split_once(':') else {
            return Err("malformed worker header line (missing ':')".to_owned());
        };
        if raw_name.is_empty() || raw_name.bytes().any(|b| b <= 0x20 || b >= 0x7F) {
            return Err("invalid worker header name".to_owned());
        }
        if raw_val
            .chars()
            .any(|c| (c.is_control() && c != '\t') || is_disallowed_invisible(c))
        {
            return Err("control or invisible character in worker header value".to_owned());
        }
        if raw_name.eq_ignore_ascii_case("content-length") {
            if content_length.is_some() {
                return Err("duplicate Content-Length header".to_owned());
            }
            let trimmed = raw_val.trim();
            if trimmed.is_empty()
                || (trimmed.len() > 1 && trimmed.starts_with('0'))
                || !trimmed.bytes().all(|b| b.is_ascii_digit())
            {
                return Err("invalid Content-Length header value".to_owned());
            }
            let len = trimmed
                .parse::<usize>()
                .map_err(|_| "Content-Length overflows usize".to_owned())?;
            if len == 0 || len > MAX_FRAME_BYTES {
                return Err(format!(
                    "Content-Length {len} outside allowed range 1..={MAX_FRAME_BYTES}"
                ));
            }
            content_length = Some(len);
        }
    }

    let len = content_length.ok_or_else(|| "missing Content-Length header".to_owned())?;
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|e| sanitize_diagnostic_text(&format!("worker frame body read failed: {e}")))?;
    String::from_utf8(body)
        .map(Some)
        .map_err(|_| "worker frame body is not valid UTF-8".to_owned())
}

/// Encodes a [`VerifyWorkerRequest`] as a schema v1 JSON object.
pub fn encode_verify_request(req: &VerifyWorkerRequest) -> String {
    let mut out = String::with_capacity(256);
    let path_str = req.path.display().to_string();
    let _ = write!(
        out,
        "{{\"schema_version\":{},\"op\":\"{}\",\"path\":\"{}\",\"lane\":\"{}\",\"strict_no_trap\":{},\"rlimit\":{},\"timeout_ms\":{}",
        VERIFY_WORKER_SCHEMA_VERSION,
        req.op.as_str(),
        json_escape(&path_str),
        req.lane.as_str(),
        req.strict_no_trap,
        req.rlimit,
        req.timeout_ms,
    );
    encode_opt_path(&mut out, "cache_dir", &req.cache_dir);
    encode_opt_path(&mut out, "cvc5_path", &req.cvc5_path);
    out.push('}');
    out
}

fn reject_unknown_keys(
    obj: &BTreeMap<String, JsonVal>,
    allowed: &[&str],
    ctx: &str,
) -> Result<(), String> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!(
                "unexpected JSON field '{}' in {ctx}",
                bounded_error_token(key, 64)
            ));
        }
    }
    Ok(())
}

/// Decodes and validates a schema v1 [`VerifyWorkerRequest`].
pub fn decode_verify_request(raw: &str) -> Result<VerifyWorkerRequest, String> {
    let val = parse_json(raw)?;
    let obj = expect_obj(&val, "verify request")?;
    reject_unknown_keys(
        obj,
        &[
            "schema_version",
            "op",
            "path",
            "lane",
            "strict_no_trap",
            "rlimit",
            "timeout_ms",
            "cache_dir",
            "cvc5_path",
        ],
        "verify request",
    )?;
    let ver = get_u64(obj, "schema_version")?;
    if ver != VERIFY_WORKER_SCHEMA_VERSION {
        return Err(format!(
            "unsupported verify worker schema_version {ver} (expected {VERIFY_WORKER_SCHEMA_VERSION})"
        ));
    }
    let op = VerifyWorkerOp::parse(get_str(obj, "op")?)?;
    let path = validate_wire_path(get_str(obj, "path")?, "request path")?;
    let lane = lane_from_wire(get_str(obj, "lane")?)?;
    let strict_no_trap = get_bool(obj, "strict_no_trap")?;
    let rlimit = get_u64(obj, "rlimit")?;
    let timeout_ms = get_u64(obj, "timeout_ms")?;
    let cache_dir = match get_opt_str(obj, "cache_dir")? {
        Some(s) => Some(validate_wire_path(s, "cache_dir")?),
        None => None,
    };
    let cvc5_path = match get_opt_str(obj, "cvc5_path")? {
        Some(s) => Some(validate_wire_path(s, "cvc5_path")?),
        None => None,
    };
    Ok(VerifyWorkerRequest {
        op,
        path,
        lane,
        strict_no_trap,
        rlimit,
        timeout_ms,
        cache_dir,
        cvc5_path,
    })
}

fn encode_obligation(out: &mut String, obl: &ObligationReport) {
    let safe_detail = sanitize_diagnostic_text(&obl.detail);
    let _ = write!(
        out,
        "{{\"kind\":\"{}\",\"line\":{},\"col\":{},\"status\":\"{}\",\"detail\":\"{}\"}}",
        obligation_kind_to_wire(obl.kind),
        obl.line,
        obl.col,
        obligation_status_to_wire(obl.status),
        json_escape(&safe_detail),
    );
}

fn encode_fn_report(out: &mut String, f: &FnVerifyReport) {
    let safe_handle = sanitize_diagnostic_text(&f.handle);
    let safe_name = sanitize_diagnostic_text(&f.name);
    let safe_cex = sanitize_diagnostic_text(&f.cex);
    let _ = write!(
        out,
        "{{\"handle\":\"{}\",\"name\":\"{}\",\"lane\":\"{}\",\"solver_rlimit\":{},\"is_no_trap\":{},\"verdict\":\"{}\",\"proved\":{},\"refuted\":{},\"unknown\":{},\"vacuous\":{},\"verify_ms\":{},\"cache_hit\":{},\"cex\":\"{}\",\"obligations\":[",
        json_escape(&safe_handle),
        json_escape(&safe_name),
        f.lane.as_str(),
        f.solver_rlimit,
        f.is_no_trap,
        f.verdict.as_str(),
        f.proved,
        f.refuted,
        f.unknown,
        f.vacuous,
        f.verify_ms,
        f.cache_hit,
        json_escape(&safe_cex),
    );
    for (idx, obl) in f.obligations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        encode_obligation(out, obl);
    }
    out.push_str("]}");
}

/// Encodes a verification response as a schema v1 JSON object with `K-INV-12` scrubbing.
pub fn encode_verify_response(res: &Result<ModuleVerifyReport, String>) -> String {
    let mut out = String::with_capacity(512);
    match res {
        Ok(report) => {
            let _ = write!(
                out,
                "{{\"schema_version\":{},\"ok\":true,\"report\":{{\"trusted_extern_fns\":{},\"crypto_leaf_fns\":{},\"assumed_requires_fns\":{},\"functions\":[",
                VERIFY_WORKER_SCHEMA_VERSION,
                report.trusted_extern_fns,
                report.crypto_leaf_fns,
                report.assumed_requires_fns,
            );
            for (idx, f) in report.functions.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                encode_fn_report(&mut out, f);
            }
            out.push_str("]}}");
        }
        Err(msg) => {
            let safe = sanitize_diagnostic_text(msg);
            let _ = write!(
                out,
                "{{\"schema_version\":{},\"ok\":false,\"error\":\"{}\"}}",
                VERIFY_WORKER_SCHEMA_VERSION,
                json_escape(&safe),
            );
        }
    }
    out
}

fn decode_obligation(val: &JsonVal) -> Result<ObligationReport, String> {
    let obj = expect_obj(val, "obligation")?;
    reject_unknown_keys(
        obj,
        &["kind", "line", "col", "status", "detail"],
        "obligation",
    )?;
    Ok(ObligationReport {
        kind: obligation_kind_from_wire(get_str(obj, "kind")?)?,
        line: get_usize(obj, "line")?,
        col: get_usize(obj, "col")?,
        status: obligation_status_from_wire(get_str(obj, "status")?)?,
        detail: sanitize_diagnostic_text(get_str(obj, "detail")?),
    })
}

fn decode_fn_report(val: &JsonVal) -> Result<FnVerifyReport, String> {
    let obj = expect_obj(val, "function report")?;
    reject_unknown_keys(
        obj,
        &[
            "handle",
            "name",
            "lane",
            "solver_rlimit",
            "is_no_trap",
            "verdict",
            "proved",
            "refuted",
            "unknown",
            "vacuous",
            "verify_ms",
            "cache_hit",
            "cex",
            "obligations",
        ],
        "function report",
    )?;
    let obl_arr = get_arr(obj, "obligations")?;
    if obl_arr.len() > MAX_WORKER_OBLIGATIONS_PER_FN {
        return Err(format!(
            "worker returned {} obligations for one function (max {MAX_WORKER_OBLIGATIONS_PER_FN})",
            obl_arr.len()
        ));
    }
    let mut obligations = Vec::with_capacity(obl_arr.len());
    for item in obl_arr {
        obligations.push(decode_obligation(item)?);
    }
    let analysis = FnAnalysis {
        verdict: verdict_from_wire(get_str(obj, "verdict")?)?,
        proved: get_usize(obj, "proved")?,
        refuted: get_usize(obj, "refuted")?,
        unknown: get_usize(obj, "unknown")?,
        vacuous: get_bool(obj, "vacuous")?,
        cex: sanitize_diagnostic_text(get_str(obj, "cex")?),
        obligations,
    };
    Ok(FnVerifyReport {
        handle: sanitize_diagnostic_text(get_str(obj, "handle")?),
        name: sanitize_diagnostic_text(get_str(obj, "name")?),
        lane: lane_from_wire(get_str(obj, "lane")?)?,
        solver_rlimit: get_u64(obj, "solver_rlimit")?,
        is_no_trap: get_bool(obj, "is_no_trap")?,
        verdict: analysis.verdict,
        proved: analysis.proved,
        refuted: analysis.refuted,
        unknown: analysis.unknown,
        vacuous: analysis.vacuous,
        verify_ms: get_u64(obj, "verify_ms")?,
        cache_hit: get_bool(obj, "cache_hit")?,
        cex: analysis.cex,
        obligations: analysis.obligations,
    })
}

/// Decodes and validates a schema v1 worker response.
pub fn decode_verify_response(raw: &str) -> Result<Result<ModuleVerifyReport, String>, String> {
    let val = parse_json(raw)?;
    let obj = expect_obj(&val, "verify response")?;
    let ver = get_u64(obj, "schema_version")?;
    if ver != VERIFY_WORKER_SCHEMA_VERSION {
        return Err(format!(
            "unsupported verify worker response schema_version {ver} (expected {VERIFY_WORKER_SCHEMA_VERSION})"
        ));
    }
    if !get_bool(obj, "ok")? {
        reject_unknown_keys(obj, &["schema_version", "ok", "error"], "verify response")?;
        let err = sanitize_diagnostic_text(get_str(obj, "error")?);
        return Ok(Err(err));
    }
    reject_unknown_keys(obj, &["schema_version", "ok", "report"], "verify response")?;
    let rep_val = obj
        .get("report")
        .ok_or_else(|| "missing JSON field 'report'".to_owned())?;
    let rep_obj = expect_obj(rep_val, "report")?;
    reject_unknown_keys(
        rep_obj,
        &[
            "trusted_extern_fns",
            "crypto_leaf_fns",
            "assumed_requires_fns",
            "functions",
        ],
        "report",
    )?;
    let fn_arr = get_arr(rep_obj, "functions")?;
    if fn_arr.len() > MAX_WORKER_FUNCTIONS {
        return Err(format!(
            "worker returned {} functions (max {MAX_WORKER_FUNCTIONS})",
            fn_arr.len()
        ));
    }
    let mut functions = Vec::with_capacity(fn_arr.len());
    for item in fn_arr {
        functions.push(decode_fn_report(item)?);
    }
    Ok(Ok(ModuleVerifyReport {
        functions,
        trusted_extern_fns: get_usize(rep_obj, "trusted_extern_fns")?,
        crypto_leaf_fns: get_usize(rep_obj, "crypto_leaf_fns")?,
        assumed_requires_fns: get_usize(rep_obj, "assumed_requires_fns")?,
    }))
}

fn normalize_exec_path(path: PathBuf) -> PathBuf {
    if !path.is_absolute() && path.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Path::new(".").join(path)
    } else {
        path
    }
}

/// Validates a worker binary path against length, control chars, ancestor symlinks, and file type.
pub fn validate_worker_binary_path(path: &Path) -> Result<PathBuf, String> {
    let raw = path
        .to_str()
        .ok_or_else(|| "verify worker binary path must be valid UTF-8".to_owned())?;
    let validated = validate_wire_path(raw, "verify worker binary path")?;
    if let Some(parent) = validated.parent()
        && !parent.as_os_str().is_empty()
    {
        crate::check_safe_ancestors_nofollow(parent, "verify worker binary")?;
    }
    let meta = fs::symlink_metadata(&validated)
        .map_err(|e| sanitize_diagnostic_text(&format!("verify worker binary unavailable: {e}")))?;
    if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err("verify worker binary must be a regular non-symlink file".to_owned());
    }
    Ok(normalize_exec_path(validated))
}

fn is_shulni_workspace_root(dir: &Path) -> bool {
    let is_file = |p: PathBuf| {
        fs::symlink_metadata(p)
            .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
    };
    is_file(dir.join("Cargo.toml"))
        && (is_file(dir.join("crates/srx-sn/Cargo.toml"))
            || is_file(dir.join("compiler/srx-sn/sn.toml")))
}

fn bootstrap_worker_name() -> &'static str {
    if cfg!(windows) {
        "sn-verify-worker.exe"
    } else {
        "sn-verify-worker"
    }
}

/// Resolves the external verify worker binary from explicit flag, `SRX_VERIFY_WORKER_BIN`,
/// or `target/bootstrap/sn-verify-worker[.exe]` in an ancestor Shulni workspace.
pub fn resolve_verify_worker_bin(explicit: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(path) = explicit {
        return validate_worker_binary_path(path).map(Some);
    }
    match env::var_os("SRX_VERIFY_WORKER_BIN") {
        Some(raw) if !raw.is_empty() => {
            let s = raw
                .into_string()
                .map_err(|_| "SRX_VERIFY_WORKER_BIN must be valid UTF-8".to_owned())?;
            return validate_worker_binary_path(Path::new(&s)).map(Some);
        }
        _ => {}
    }
    if let Ok(cwd) = env::current_dir() {
        for ancestor in cwd.ancestors() {
            if is_shulni_workspace_root(ancestor) {
                let candidate = ancestor
                    .join("target")
                    .join("bootstrap")
                    .join(bootstrap_worker_name());
                if let Some(parent) = candidate.parent() {
                    crate::check_safe_ancestors_nofollow(parent, "verify worker binary")?;
                }
                if fs::symlink_metadata(&candidate).is_ok() {
                    return validate_worker_binary_path(&candidate).map(Some);
                }
                break;
            }
        }
    }
    Ok(None)
}

fn validate_request_paths(req: &VerifyWorkerRequest) -> Result<(), String> {
    let raw_path = req
        .path
        .to_str()
        .ok_or_else(|| "request path must be valid UTF-8".to_owned())?;
    let _ = validate_wire_path(raw_path, "request path")?;
    if let Some(cache_dir) = &req.cache_dir {
        let raw_cache = cache_dir
            .to_str()
            .ok_or_else(|| "cache_dir must be valid UTF-8".to_owned())?;
        let _ = validate_wire_path(raw_cache, "cache_dir")?;
    }
    if let Some(cvc5_path) = &req.cvc5_path {
        let raw_cvc5 = cvc5_path
            .to_str()
            .ok_or_else(|| "cvc5_path must be valid UTF-8".to_owned())?;
        let _ = validate_wire_path(raw_cvc5, "cvc5_path")?;
    }
    Ok(())
}

fn reap_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_child_until(
    child: &mut Child,
    deadline: Instant,
) -> Result<Option<std::process::ExitStatus>, String> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    reap_child(child);
                    return Ok(None);
                }
                let remain = deadline.saturating_duration_since(now);
                thread::sleep(remain.min(Duration::from_millis(5)));
            }
            Err(e) => {
                reap_child(child);
                return Err(sanitize_diagnostic_text(&format!(
                    "failed waiting on verify worker: {e}"
                )));
            }
        }
    }
}

/// Invokes `<worker_bin> worker --stdio` for a single bounded framed JSON request.
pub fn invoke_verify_worker(
    worker_bin: &Path,
    req: &VerifyWorkerRequest,
    rpc_timeout_ms: u64,
) -> Result<ModuleVerifyReport, String> {
    let bin = validate_worker_binary_path(worker_bin)?;
    validate_request_paths(req)?;
    let timeout = Duration::from_millis(rpc_timeout_ms.clamp(1_000, MAX_WORKER_RPC_TIMEOUT_MS));
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(&bin)
        .args(["worker", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| sanitize_diagnostic_text(&format!("failed spawning verify worker: {e}")))?;

    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            reap_child(&mut child);
            return Err("verify worker stdin unavailable".to_owned());
        }
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => {
            drop(stdin);
            reap_child(&mut child);
            return Err("verify worker stdout unavailable".to_owned());
        }
    };
    let stderr = match child.stderr.take() {
        Some(s) => s,
        None => {
            drop(stdin);
            reap_child(&mut child);
            return Err("verify worker stderr unavailable".to_owned());
        }
    };

    let (stderr_tx, stderr_rx) = mpsc::channel();
    let _stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.take(MAX_STDERR_BYTES as u64).read_to_end(&mut buf);
        let _ = stderr_tx.send(scrub_and_strip_terminal_escapes(&String::from_utf8_lossy(
            &buf,
        )));
    });

    let (tx, rx) = mpsc::channel();
    let stdout_handle = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let res = read_framed_message(&mut reader);
        let _ = tx.send(res);
    });

    let payload = encode_verify_request(req);
    let write_res = write_framed_message(&mut stdin, &payload);
    drop(stdin);

    let recv_res = if write_res.is_ok() {
        let remain = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remain) {
            Ok(inner) => inner,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                reap_child(&mut child);
                return Err(format!(
                    "verify worker timed out after {} ms",
                    timeout.as_millis()
                ));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err("verify worker response channel closed unexpectedly".to_owned())
            }
        }
    } else {
        Err(write_res
            .err()
            .unwrap_or_else(|| "worker write failed".to_owned()))
    };

    let status = if recv_res.is_err() {
        reap_child(&mut child);
        None
    } else {
        match wait_child_until(&mut child, deadline)? {
            Some(st) => Some(st),
            None => {
                return Err(format!(
                    "verify worker did not exit within {} ms",
                    timeout.as_millis()
                ));
            }
        }
    };
    let _ = stdout_handle.join();
    let stderr_snip = stderr_rx
        .recv_timeout(Duration::from_millis(WORKER_EXIT_GRACE_MS))
        .unwrap_or_default();
    let stderr_suffix = {
        let trimmed = stderr_snip.trim();
        if trimmed.is_empty() {
            String::new()
        } else {
            format!(" ({trimmed})")
        }
    };

    match recv_res {
        Ok(Some(frame)) => decode_verify_response(&frame)?,
        Ok(None) => Err(format!(
            "verify worker exited ({}) without sending a response{stderr_suffix}",
            status
                .and_then(|s| s.code())
                .map_or_else(|| "signal".to_owned(), |c| c.to_string())
        )),
        Err(err) => Err(format!("{err}{stderr_suffix}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_exec_path_prefixes_only_single_segment_relative_names() {
        assert_eq!(
            normalize_exec_path(PathBuf::from("sn-verify-worker")),
            Path::new(".").join("sn-verify-worker")
        );
        assert_eq!(
            normalize_exec_path(PathBuf::from("bin/worker")),
            PathBuf::from("bin/worker")
        );
        assert_eq!(
            normalize_exec_path(PathBuf::from("/usr/bin/worker")),
            PathBuf::from("/usr/bin/worker")
        );
    }

    #[test]
    fn write_framed_message_rejects_empty_payload_and_wire_path_rejects_unsafe_segments() {
        let mut out = Vec::new();
        assert!(write_framed_message(&mut out, "").is_err());

        assert!(validate_wire_path("crates/demo/src/lib.sn", "path").is_ok());
        for bad in [
            " leading.sn",
            "trailing.sn ",
            "dir/CON.sn",
            "dir/NUL",
            "dir/COM0.sn",
            "dir/CONIN$",
            "dir/file*.sn",
            "dir/file?.sn",
            "dir/file|a.sn",
            "dir/file.sn.",
            "dir/ads:stream.sn",
            r"dir\CON.sn",
            r"dir\COM0.sn",
            r"dir\file.sn.",
            r"dir\sub \file.sn",
            r"dir\ sub\file.sn",
            r"dir\ads:stream.sn",
        ] {
            assert!(
                validate_wire_path(bad, "path").is_err(),
                "expected validate_wire_path rejection for {bad:?}"
            );
        }
    }
}
