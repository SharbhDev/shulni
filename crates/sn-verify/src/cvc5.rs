//! Optional out-of-process `cvc5` subprocess driver for `Verify Lane V2` Phase 2.
//!
//! Uses `std::process::Command` with zero shell invocation, stdin pipes only,
//! bounded `--rlimit` and wall-clock timeouts, a `64 KiB` stdout cap, `K-INV-12`
//! hygiene scrubbing, and concrete `falsify.rs` model replay.

#[cfg(feature = "in-process-oracle")]
use crate::analyzer::eval_module_consts;
#[cfg(feature = "in-process-oracle")]
use crate::falsify;
#[cfg(feature = "in-process-oracle")]
use crate::scrub::scrub_secret_text;
use crate::scrub::{is_disallowed_invisible, scrub_and_strip_terminal_escapes};
#[cfg(feature = "in-process-oracle")]
use crate::smt2::{emit_function_smt2, emit_requires_sat_smt2};
#[cfg(feature = "in-process-oracle")]
use crate::types::{FnAnalysis, ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict};
#[cfg(feature = "in-process-oracle")]
use srx_sn::ir::{ContractKind, FnIr, ModuleIr};
use std::collections::BTreeMap;
#[cfg(feature = "in-process-oracle")]
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_RLIMIT: u64 = 100_000;
pub const MAX_RLIMIT: u64 = 1_000_000;
pub const DEFAULT_TIMEOUT_MS: u64 = 2_000;
pub const MAX_TIMEOUT_MS: u64 = 300_000;
const MAX_STDOUT_BYTES: u64 = 64 * 1024;
const VERSION_TIMEOUT_MS: u64 = 2_000;
const MAX_VERSION_BYTES: u64 = 4 * 1024;
const MAX_VERSION_LINE_BYTES: usize = 256;
const MAX_SOLVER_PATH_BYTES: usize = 4_096;
const MAX_MODEL_EXPR_DEPTH: usize = 32;
const MAX_MODEL_ENTRIES: usize = 1_024;

fn validate_solver_bin_path(bin: &Path) -> Result<(), String> {
    let raw = bin
        .to_str()
        .ok_or_else(|| "solver binary path must be valid UTF-8".to_owned())?;
    if raw.trim().is_empty() || raw != raw.trim() {
        return Err("solver binary path must not be empty or whitespace-padded".to_owned());
    }
    if raw.starts_with('-') {
        return Err("solver binary path must not start with '-'".to_owned());
    }
    if raw.len() > MAX_SOLVER_PATH_BYTES {
        return Err(format!(
            "solver binary path exceeds {MAX_SOLVER_PATH_BYTES} byte cap"
        ));
    }
    if raw
        .chars()
        .any(|c| c.is_control() || is_disallowed_invisible(c))
    {
        return Err("solver binary path contains control or invisible characters".to_owned());
    }
    if crate::worker_bridge::has_unsafe_path_segment(bin) {
        return Err(
            "solver binary path contains an unsafe Windows device name, wildcard, ADS colon, or trailing dot/space"
                .to_owned(),
        );
    }
    Ok(())
}

/// Parsed response from one out-of-process `cvc5` invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverAnswer {
    Unsat,
    Sat(BTreeMap<String, i128>),
    Unknown,
    Timeout,
    Unavailable(String),
}

/// Normalizes `--rlimit` to `[1, MAX_RLIMIT]`, defaulting `0` to `DEFAULT_RLIMIT`.
pub fn clamp_rlimit(rlimit: u64) -> u64 {
    if rlimit == 0 {
        DEFAULT_RLIMIT
    } else {
        rlimit.min(MAX_RLIMIT)
    }
}

/// Normalizes `--timeout-ms` to `[1, MAX_TIMEOUT_MS]`, defaulting `0` to `DEFAULT_TIMEOUT_MS`.
pub fn clamp_timeout_ms(timeout_ms: u64) -> u64 {
    if timeout_ms == 0 {
        DEFAULT_TIMEOUT_MS
    } else {
        timeout_ms.min(MAX_TIMEOUT_MS)
    }
}

fn wait_with_bounded_stdout(
    mut child: std::process::Child,
    max_bytes: u64,
    timeout_ms: u64,
    stdin_payload: Option<&[u8]>,
) -> Result<(std::process::ExitStatus, Vec<u8>), bool> {
    let stdout = child.stdout.take();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(out) = stdout {
            let _ = out.take(max_bytes).read_to_end(&mut buf);
        }
        buf
    });

    let writer = match (stdin_payload, child.stdin.take()) {
        (Some(payload), Some(mut stdin)) => {
            let owned = payload.to_vec();
            Some(thread::spawn(move || {
                // Ignore BrokenPipe if the solver exits early before draining stdin.
                let _ = stdin.write_all(&owned);
                drop(stdin);
            }))
        }
        _ => None,
    };

    let eff_timeout = clamp_timeout_ms(timeout_ms);
    let deadline = Instant::now().checked_add(Duration::from_millis(eff_timeout));
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    if let Some(w) = writer {
        let _ = w.join();
    }
    let bytes = reader.join().unwrap_or_default();
    match status {
        Some(st) => Ok((st, bytes)),
        None => Err(true),
    }
}

/// Probes `cvc5 --version` with a bounded timeout and stdout cap.
pub fn probe_cvc5_version(cvc5_bin: &Path) -> Option<String> {
    validate_solver_bin_path(cvc5_bin).ok()?;
    let child = Command::new(cvc5_bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (status, bytes) =
        wait_with_bounded_stdout(child, MAX_VERSION_BYTES, VERSION_TIMEOUT_MS, None).ok()?;
    if !status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let scrubbed = scrub_and_strip_terminal_escapes(line)
        .replace(['\t', '\n'], " ")
        .trim()
        .to_owned();
    if scrubbed.is_empty() {
        return None;
    }
    let mut end = scrubbed.len().min(MAX_VERSION_LINE_BYTES);
    while end > 0 && !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    Some(scrubbed[..end].to_owned())
}

/// Detects an available out-of-process `cvc5` or `z3` binary on `PATH` using bounded version probing.
pub fn detect_live_solver() -> Option<PathBuf> {
    for bin in ["cvc5", "z3"] {
        let path = PathBuf::from(bin);
        if probe_cvc5_version(&path).is_some() {
            return Some(path);
        }
    }
    None
}

fn is_z3_binary(bin: &Path) -> bool {
    let Some(stem) = bin.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = stem.to_ascii_lowercase();
    lower == "z3" || lower.starts_with("z3-") || lower.starts_with("z3_")
}

/// Runs a single `SMT-LIB 2.6` query against an out-of-process `cvc5` or `z3` binary.
pub fn run_smt2_query(cvc5_bin: &Path, script: &str, rlimit: u64, timeout_ms: u64) -> SolverAnswer {
    if let Err(msg) = validate_solver_bin_path(cvc5_bin) {
        return SolverAnswer::Unavailable(msg);
    }
    let eff_rlimit = clamp_rlimit(rlimit);
    let eff_timeout = clamp_timeout_ms(timeout_ms);
    let rlimit_arg = if is_z3_binary(cvc5_bin) {
        format!("rlimit={eff_rlimit}")
    } else {
        format!("--rlimit={eff_rlimit}")
    };
    let mut cmd = Command::new(cvc5_bin);
    if is_z3_binary(cvc5_bin) {
        cmd.args(["-smt2", "-in", &rlimit_arg, "sat.random_seed=0"]);
    } else {
        cmd.args(["--lang=smt2", "--seed=0", &rlimit_arg]);
    }
    let child = match cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return SolverAnswer::Unavailable(scrub_and_strip_terminal_escapes(&e.to_string()));
        }
    };

    let Ok((status, bytes)) = wait_with_bounded_stdout(
        child,
        MAX_STDOUT_BYTES,
        eff_timeout,
        Some(script.as_bytes()),
    ) else {
        return SolverAnswer::Timeout;
    };
    let text = String::from_utf8_lossy(&bytes);
    parse_solver_output(script, status.code(), &text)
}

fn is_expected_get_model_error(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("(error \"") && lower.ends_with("\")") && lower.contains("model")
}

fn parse_solver_output(script: &str, exit_code: Option<i32>, stdout: &str) -> SolverAnswer {
    let mut lines = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("");
    let remaining: Vec<&str> = lines.collect();
    if exit_code == Some(0) {
        return match first {
            "unsat" => {
                if remaining.is_empty()
                    || (script.contains("(get-model)")
                        && remaining.iter().all(|l| is_expected_get_model_error(l)))
                {
                    SolverAnswer::Unsat
                } else {
                    SolverAnswer::Unknown
                }
            }
            "sat" => SolverAnswer::Sat(parse_smt2_model(stdout)),
            _ => SolverAnswer::Unknown,
        };
    }
    if exit_code == Some(1)
        && first == "unsat"
        && script.contains("(get-model)")
        && !remaining.is_empty()
        && remaining.into_iter().all(is_expected_get_model_error)
    {
        return SolverAnswer::Unsat;
    }
    SolverAnswer::Unknown
}

/// Parses `(define-fun <name> () <sort> <value>)` entries from `cvc5` `(get-model)` output.
pub fn parse_smt2_model(output: &str) -> BTreeMap<String, i128> {
    let tokens = tokenize_sexp(output);
    let mut out = BTreeMap::new();
    let mut i = 0usize;
    while i + 5 < tokens.len() && out.len() < MAX_MODEL_ENTRIES {
        if tokens[i] == "(" && tokens[i + 1] == "define-fun" {
            let raw_name = tokens[i + 2].as_str();
            if raw_name.starts_with('|') && (raw_name.len() < 2 || !raw_name.ends_with('|')) {
                i += 1;
                continue;
            }
            let name = raw_name
                .strip_prefix('|')
                .and_then(|s| s.strip_suffix('|'))
                .unwrap_or(raw_name);
            if tokens[i + 3] == "(" && tokens[i + 4] == ")" {
                // Skip sort S-expression.
                let mut pos = i + 5;
                if let Some(after_sort) = skip_sexp(&tokens, pos) {
                    pos = after_sort;
                    if let Some((val, after_val)) = parse_model_value(&tokens, pos)
                        && tokens.get(after_val).map(String::as_str) == Some(")")
                    {
                        out.insert(name.to_owned(), val);
                        i = after_val + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn tokenize_sexp(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quoted = false;
    let mut in_string = false;
    let mut in_comment = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            continue;
        }
        if in_string {
            cur.push(ch);
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    if let Some(escaped) = chars.next() {
                        cur.push(escaped);
                    }
                } else {
                    in_string = false;
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            continue;
        }
        if in_quoted {
            cur.push(ch);
            if ch == '|' {
                in_quoted = false;
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        match ch {
            ';' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                in_comment = true;
            }
            '"' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                cur.push('"');
                in_string = true;
            }
            '|' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                cur.push('|');
                in_quoted = true;
            }
            '(' | ')' => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
                tokens.push(ch.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn skip_sexp(tokens: &[String], start: usize) -> Option<usize> {
    let tok = tokens.get(start)?;
    if tok != "(" {
        return Some(start + 1);
    }
    let mut depth = 0usize;
    let mut i = start;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_model_value(tokens: &[String], start: usize) -> Option<(i128, usize)> {
    parse_model_value_depth(tokens, start, 0)
}

fn parse_model_value_depth(tokens: &[String], start: usize, depth: usize) -> Option<(i128, usize)> {
    if depth >= MAX_MODEL_EXPR_DEPTH {
        return None;
    }
    let tok = tokens.get(start)?;
    if tok == "(" {
        let op = tokens.get(start + 1)?.as_str();
        if op == "_" {
            let lit = tokens.get(start + 2)?;
            let bv_digits = lit.strip_prefix("bv")?;
            let width = tokens.get(start + 3)?.parse::<u32>().ok()?;
            if width == 0 || width > 128 {
                return None;
            }
            if tokens.get(start + 4).map(String::as_str) != Some(")") {
                return None;
            }
            let u = bv_digits.parse::<u128>().ok()?;
            return Some((i128::from_le_bytes(u.to_le_bytes()), start + 5));
        }
        if op == "bvneg" {
            let (inner, after) = parse_model_value_depth(tokens, start + 2, depth + 1)?;
            if tokens.get(after).map(String::as_str) != Some(")") {
                return None;
            }
            return Some((inner.wrapping_neg(), after + 1));
        }
        if op == "-" {
            let (inner, after) = parse_model_value_depth(tokens, start + 2, depth + 1)?;
            if tokens.get(after).map(String::as_str) != Some(")") {
                return None;
            }
            return Some((inner.checked_neg()?, after + 1));
        }
        return None;
    }
    if tok == "true" {
        return Some((1, start + 1));
    }
    if tok == "false" {
        return Some((0, start + 1));
    }
    if let Some(hex) = tok.strip_prefix("#x") {
        let u = u128::from_str_radix(hex, 16).ok()?;
        return Some((i128::from_le_bytes(u.to_le_bytes()), start + 1));
    }
    if let Some(bin) = tok.strip_prefix("#b") {
        let u = u128::from_str_radix(bin, 2).ok()?;
        return Some((i128::from_le_bytes(u.to_le_bytes()), start + 1));
    }
    let val = tok.parse::<i128>().ok()?;
    Some((val, start + 1))
}

/// Result of refining `Verify Lane V1` obligations with `Verify Lane V2`.
#[cfg(feature = "in-process-oracle")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V2RefineOutcome {
    pub analysis: FnAnalysis,
    pub cacheable: bool,
}

/// Refines `unknown` obligations from `Verify Lane V1` using out-of-process `cvc5`.
///
/// An obligation upgrades to `Proved` only when every emitted path query returns `Unsat`.
/// An obligation upgrades to `Refuted` only when concrete `falsify::replay_smt_model` reproduces it.
#[cfg(feature = "in-process-oracle")]
pub fn refine_function_with_v2(
    module: &ModuleIr,
    func: &FnIr,
    v1: FnAnalysis,
    cvc5_bin: &Path,
    rlimit: u64,
    timeout_ms: u64,
) -> FnAnalysis {
    refine_function_with_v2_outcome(module, func, v1, cvc5_bin, rlimit, timeout_ms).analysis
}

/// Same as [`refine_function_with_v2`], plus whether the verdict is safe to cache.
///
/// Returns `cacheable: false` if any solver query timed out or failed to launch,
/// or if the resulting verdict is [`VerifyVerdict::Unavailable`].
#[cfg(feature = "in-process-oracle")]
pub fn refine_function_with_v2_outcome(
    module: &ModuleIr,
    func: &FnIr,
    mut v1: FnAnalysis,
    cvc5_bin: &Path,
    rlimit: u64,
    timeout_ms: u64,
) -> V2RefineOutcome {
    if v1.vacuous || !matches!(v1.verdict, VerifyVerdict::Proved | VerifyVerdict::Unknown) {
        let cacheable = v1.verdict != VerifyVerdict::Unavailable;
        return V2RefineOutcome {
            analysis: v1,
            cacheable,
        };
    }

    if let Some(req_script) = emit_requires_sat_smt2(module, func) {
        match run_smt2_query(cvc5_bin, &req_script, rlimit, timeout_ms) {
            SolverAnswer::Sat(_) => {}
            SolverAnswer::Unsat => {
                let (line, col) = func
                    .contracts
                    .iter()
                    .find(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
                    .or_else(|| {
                        func.contracts
                            .iter()
                            .find(|c| c.kind == ContractKind::Requires)
                    })
                    .map(|c| (c.span.line, c.span.col))
                    .unwrap_or((func.span.line, func.span.col));
                v1.vacuous = true;
                v1.verdict = VerifyVerdict::Unknown;
                v1.proved = 0;
                v1.refuted = 0;
                v1.unknown = 1;
                v1.cex.clear();
                v1.obligations = vec![ObligationReport {
                    kind: ObligationKind::VacuousRequires,
                    line,
                    col,
                    status: ObligationStatus::Unknown,
                    detail: "plain requires preconditions are unsatisfiable in QF_BV (vacuous)"
                        .to_owned(),
                }];
                return V2RefineOutcome {
                    analysis: v1,
                    cacheable: true,
                };
            }
            SolverAnswer::Unknown => {
                return V2RefineOutcome {
                    analysis: v1,
                    cacheable: true,
                };
            }
            SolverAnswer::Timeout => {
                return V2RefineOutcome {
                    analysis: v1,
                    cacheable: false,
                };
            }
            SolverAnswer::Unavailable(_) => {
                if v1.verdict == VerifyVerdict::Unknown {
                    v1.verdict = VerifyVerdict::Unavailable;
                }
                return V2RefineOutcome {
                    analysis: v1,
                    cacheable: false,
                };
            }
        }
    }

    if v1.verdict == VerifyVerdict::Proved {
        if v1.obligations.is_empty() {
            return V2RefineOutcome {
                analysis: v1,
                cacheable: true,
            };
        }
        let proved_coords: BTreeSet<(&'static str, usize, usize)> = v1
            .obligations
            .iter()
            .filter(|o| o.status == ObligationStatus::Proved)
            .map(|o| (o.kind.as_str(), o.line, o.col))
            .collect();
        if proved_coords.is_empty() {
            return V2RefineOutcome {
                analysis: v1,
                cacheable: true,
            };
        }
        let smt_res = emit_function_smt2(module, func, Some(proved_coords));
        if !smt_res.trap_checks.iter().any(Option::is_some) {
            return V2RefineOutcome {
                analysis: v1,
                cacheable: true,
            };
        }
        let mut had_transient_failure = false;
        let mut downgraded: BTreeSet<(&'static str, usize, usize)> = BTreeSet::new();
        for (idx, q) in smt_res.obligations.iter().enumerate() {
            if let Some(Some(tc)) = smt_res.trap_checks.get(idx) {
                match run_smt2_query(cvc5_bin, &tc.non_trapping_sat, rlimit, timeout_ms) {
                    SolverAnswer::Sat(_) | SolverAnswer::Unknown => {}
                    SolverAnswer::Unsat => {
                        match run_smt2_query(cvc5_bin, &tc.base_path_sat, rlimit, timeout_ms) {
                            SolverAnswer::Sat(_) => {
                                downgraded.insert((q.kind.as_str(), q.line, q.col));
                            }
                            SolverAnswer::Unsat | SolverAnswer::Unknown => {}
                            SolverAnswer::Timeout | SolverAnswer::Unavailable(_) => {
                                had_transient_failure = true;
                            }
                        }
                    }
                    SolverAnswer::Timeout | SolverAnswer::Unavailable(_) => {
                        had_transient_failure = true;
                    }
                }
            }
        }
        if !downgraded.is_empty() {
            for obl in &mut v1.obligations {
                if obl.status == ObligationStatus::Proved
                    && downgraded.contains(&(obl.kind.as_str(), obl.line, obl.col))
                {
                    obl.status = ObligationStatus::Unknown;
                    obl.detail =
                        "trapping arithmetic or bounds guard is unsatisfiable on a reachable path"
                            .to_owned();
                }
            }
            v1.proved = v1
                .obligations
                .iter()
                .filter(|o| o.status == ObligationStatus::Proved)
                .count();
            v1.unknown = v1
                .obligations
                .iter()
                .filter(|o| o.status == ObligationStatus::Unknown)
                .count();
            v1.verdict = VerifyVerdict::Unknown;
        }
        return V2RefineOutcome {
            analysis: v1,
            cacheable: !had_transient_failure,
        };
    }

    if v1.verdict != VerifyVerdict::Unknown {
        return V2RefineOutcome {
            analysis: v1,
            cacheable: true,
        };
    }
    let unknown_coords: BTreeSet<(&'static str, usize, usize)> = v1
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Unknown)
        .map(|o| (o.kind.as_str(), o.line, o.col))
        .collect();
    if unknown_coords.is_empty() {
        return V2RefineOutcome {
            analysis: v1,
            cacheable: true,
        };
    }

    let smt_res = emit_function_smt2(module, func, Some(unknown_coords));
    let queries = smt_res.obligations;
    if queries.is_empty() {
        return V2RefineOutcome {
            analysis: v1,
            cacheable: true,
        };
    }

    let consts = eval_module_consts(module);

    let mut total_per_coord: BTreeMap<(&'static str, usize, usize), usize> = BTreeMap::new();
    for q in &queries {
        *total_per_coord
            .entry((q.kind.as_str(), q.line, q.col))
            .or_insert(0) += 1;
    }

    let mut had_transient_failure = false;
    let mut saw_non_unavailable = false;
    let mut unsat_per_coord: BTreeMap<(&'static str, usize, usize), usize> = BTreeMap::new();
    for (idx, q) in queries.iter().enumerate() {
        let coord = (q.kind.as_str(), q.line, q.col);
        match run_smt2_query(cvc5_bin, &q.script, rlimit, timeout_ms) {
            SolverAnswer::Unsat => {
                saw_non_unavailable = true;
                let non_vacuous = if let Some(Some(tc)) = smt_res.trap_checks.get(idx) {
                    match run_smt2_query(cvc5_bin, &tc.non_trapping_sat, rlimit, timeout_ms) {
                        SolverAnswer::Sat(_) => true,
                        SolverAnswer::Unsat => {
                            match run_smt2_query(cvc5_bin, &tc.base_path_sat, rlimit, timeout_ms) {
                                SolverAnswer::Unsat => true,
                                SolverAnswer::Sat(_) | SolverAnswer::Unknown => false,
                                SolverAnswer::Timeout | SolverAnswer::Unavailable(_) => {
                                    had_transient_failure = true;
                                    false
                                }
                            }
                        }
                        SolverAnswer::Unknown => false,
                        SolverAnswer::Timeout | SolverAnswer::Unavailable(_) => {
                            had_transient_failure = true;
                            false
                        }
                    }
                } else {
                    true
                };
                if non_vacuous {
                    *unsat_per_coord.entry(coord).or_insert(0) += 1;
                }
            }
            SolverAnswer::Sat(model) => {
                saw_non_unavailable = true;
                if let Some(hit) = falsify::replay_smt_model_with_syms(
                    module,
                    func,
                    &consts,
                    &model,
                    Some(&smt_res.initial_syms),
                ) {
                    let target_idx = v1
                        .obligations
                        .iter()
                        .position(|o| {
                            o.status == ObligationStatus::Unknown
                                && (o.kind.as_str(), o.line, o.col) == (hit.kind, hit.line, hit.col)
                        })
                        .or_else(|| {
                            v1.obligations.iter().position(|o| {
                                o.status == ObligationStatus::Unknown
                                    && (o.kind.as_str(), o.line) == (hit.kind, hit.line)
                            })
                        })
                        .or_else(|| {
                            v1.obligations.iter().position(|o| {
                                o.status == ObligationStatus::Unknown
                                    && (o.kind.as_str(), o.line, o.col) == coord
                            })
                        });
                    if let Some(idx) = target_idx {
                        let obl = &mut v1.obligations[idx];
                        obl.status = ObligationStatus::Refuted;
                        obl.detail = hit.cex.clone();
                    }
                    v1.cex = scrub_secret_text(&hit.cex);
                    break;
                }
            }
            SolverAnswer::Unknown => {
                saw_non_unavailable = true;
            }
            SolverAnswer::Timeout => {
                saw_non_unavailable = true;
                had_transient_failure = true;
            }
            SolverAnswer::Unavailable(_) => {
                had_transient_failure = true;
            }
        }
    }

    for obl in &mut v1.obligations {
        if obl.status != ObligationStatus::Unknown {
            continue;
        }
        let coord = (obl.kind.as_str(), obl.line, obl.col);
        if let (Some(&total), Some(&unsat)) =
            (total_per_coord.get(&coord), unsat_per_coord.get(&coord))
            && total > 0
            && unsat == total
            && !smt_res.skipped_coords.contains(&coord)
        {
            obl.status = ObligationStatus::Proved;
            obl.detail = "proved by cvc5 QF_BV (unsat)".to_owned();
        }
    }

    v1.proved = v1
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Proved)
        .count();
    v1.refuted = v1
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Refuted)
        .count();
    v1.unknown = v1
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Unknown)
        .count();
    v1.verdict = if v1.refuted > 0 {
        VerifyVerdict::Refuted
    } else if v1.unknown > 0 {
        VerifyVerdict::Unknown
    } else {
        VerifyVerdict::Proved
    };
    if v1.verdict == VerifyVerdict::Unknown && had_transient_failure && !saw_non_unavailable {
        v1.verdict = VerifyVerdict::Unavailable;
    }
    let cacheable = !had_transient_failure && v1.verdict != VerifyVerdict::Unavailable;
    V2RefineOutcome {
        analysis: v1,
        cacheable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_timeout_ms_bounds_zero_and_u64_max() {
        assert_eq!(clamp_timeout_ms(0), DEFAULT_TIMEOUT_MS);
        assert_eq!(clamp_timeout_ms(500), 500);
        assert_eq!(clamp_timeout_ms(u64::MAX), MAX_TIMEOUT_MS);
    }

    #[test]
    fn parse_smt2_model_handles_quoted_symbols_negative_ints_and_deep_nesting() {
        let model = "\
(
  (define-fun |foo bar; (x)| () Int (- 42))
  (define-fun y () (_ BitVec 32) (_ bv7 32))
  (define-fun z () Bool true)
)
";
        let parsed = parse_smt2_model(model);
        assert_eq!(parsed.get("foo bar; (x)"), Some(&-42));
        assert_eq!(parsed.get("y"), Some(&7));
        assert_eq!(parsed.get("z"), Some(&1));

        // Deeply nested bvneg must fail cleanly without stack overflow.
        let deep_open = "(bvneg ".repeat(200);
        let deep_close = ")".repeat(200);
        let deep = format!("((define-fun bad () (_ BitVec 32) {deep_open}#x00000001{deep_close}))");
        let parsed_deep = parse_smt2_model(&deep);
        assert!(!parsed_deep.contains_key("bad"));
    }

    #[cfg(unix)]
    #[test]
    fn run_smt2_query_rejects_nonzero_exit_even_if_stdout_says_unsat() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-verify-cvc5-exit-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let script = dir.join("fake-cvc5.sh");
        fs::write(&script, "#!/bin/sh\necho unsat\nexit 1\n").map_err(|e| e.to_string())?;
        let mut perms = fs::metadata(&script)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms.clone()).map_err(|e| e.to_string())?;

        let ans = run_smt2_query(&script, "(check-sat)\n", 1000, u64::MAX);
        assert_eq!(ans, SolverAnswer::Unknown);
        let bare_get_model = run_smt2_query(&script, "(check-sat)\n(get-model)\n", 1000, u64::MAX);
        assert_eq!(bare_get_model, SolverAnswer::Unknown);

        let z3_script = dir.join("fake-z3-unsat.sh");
        fs::write(
            &z3_script,
            "#!/bin/sh\necho unsat\necho '(error \"line 4 column 10: model is not available\")'\nexit 1\n",
        )
        .map_err(|e| e.to_string())?;
        fs::set_permissions(&z3_script, perms).map_err(|e| e.to_string())?;

        let z3_ans = run_smt2_query(&z3_script, "(check-sat)\n(get-model)\n", 1000, u64::MAX);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(z3_ans, SolverAnswer::Unsat);
        Ok(())
    }

    #[test]
    fn parse_solver_output_handles_z3_unsat_get_model_exit_1_fail_closed() {
        let with_model = "(check-sat)\n(get-model)\n";
        let without_model = "(check-sat)\n";
        let z3_out = "unsat\n(error \"line 14 column 10: model is not available\")\n";
        let cvc5_out =
            "unsat\n(error \"cannot get model unless immediately preceded by SAT response.\")\n";
        let syntax_err = "unsat\n(error \"line 2 column 1: unexpected token\")\n";

        assert_eq!(
            parse_solver_output(with_model, Some(1), z3_out),
            SolverAnswer::Unsat
        );
        assert_eq!(
            parse_solver_output(with_model, Some(1), cvc5_out),
            SolverAnswer::Unsat
        );
        assert_eq!(
            parse_solver_output(without_model, Some(1), z3_out),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(with_model, Some(1), syntax_err),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(with_model, None, z3_out),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(with_model, Some(2), z3_out),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(with_model, Some(1), "sat\n"),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(with_model, Some(1), "unsat\n"),
            SolverAnswer::Unknown
        );
    }

    #[test]
    fn cvc5_rejects_control_invisible_or_oversized_bin_paths() {
        let huge = "c".repeat(MAX_SOLVER_PATH_BYTES + 1);
        for bad in [
            "",
            "   ",
            " cvc5",
            "cvc5 ",
            "cvc5\nbad",
            "cvc5\0bad",
            "cvc5\u{202E}",
            "cvc5\u{3164}",
            "dir/CON",
            "dir/NUL.exe",
            "dir/cvc5*",
            "dir/cvc5.",
            "dir/ads:cvc5",
            huge.as_str(),
        ] {
            let p = Path::new(bad);
            assert!(probe_cvc5_version(p).is_none(), "probe must reject {bad:?}");
            assert!(
                matches!(
                    run_smt2_query(p, "(check-sat)", 0, 0),
                    SolverAnswer::Unavailable(_)
                ),
                "run_smt2_query must reject {bad:?}"
            );
        }
    }

    #[test]
    fn parse_solver_output_rejects_trailing_errors_on_exit_0_and_model_parser_is_strict() {
        let with_model = "(check-sat)\n(get-model)\n";
        let without_model = "(check-sat)\n";
        assert_eq!(
            parse_solver_output(without_model, Some(0), "unsat\n"),
            SolverAnswer::Unsat
        );
        assert_eq!(
            parse_solver_output(
                with_model,
                Some(0),
                "unsat\n(error \"line 4: model is not available\")\n"
            ),
            SolverAnswer::Unsat
        );
        assert_eq!(
            parse_solver_output(
                without_model,
                Some(0),
                "unsat\n(error \"line 2: unexpected token\")\n"
            ),
            SolverAnswer::Unknown
        );
        assert_eq!(
            parse_solver_output(without_model, Some(0), "unsat\nsat\n"),
            SolverAnswer::Unknown
        );

        let model = "\
(
  (define-fun msg () String \"a);(b\"\"c\")
  (define-fun good () (_ BitVec 32) (_ bv9 32))
  (define-fun bad_sub () Int (- 10 3))
  (define-fun bad_bv () (_ BitVec 32) (_ bv7 0))
  (define-fun bad_extra () Int 5 extra)
)
";
        let parsed = parse_smt2_model(model);
        assert_eq!(parsed.get("good"), Some(&9));
        assert!(!parsed.contains_key("bad_sub"));
        assert!(!parsed.contains_key("bad_bv"));
        assert!(!parsed.contains_key("bad_extra"));

        let mut many = String::from("(\n");
        for idx in 0..(MAX_MODEL_ENTRIES + 32) {
            many.push_str(&format!("  (define-fun x{idx} () Int {idx})\n"));
        }
        many.push_str(")\n");
        assert_eq!(parse_smt2_model(&many).len(), MAX_MODEL_ENTRIES);
    }

    #[test]
    fn validate_solver_bin_path_rejects_leading_dash_and_mixed_separator_unsafe_segments() {
        assert!(validate_solver_bin_path(Path::new("cvc5")).is_ok());
        assert!(validate_solver_bin_path(Path::new("/usr/local/bin/cvc5")).is_ok());
        for bad in [
            "-cvc5",
            "--version",
            " cvc5",
            "cvc5 ",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\cvc5",
            r"dir\sub \cvc5",
            r"dir\out:ads",
        ] {
            assert!(
                validate_solver_bin_path(Path::new(bad)).is_err(),
                "expected validate_solver_bin_path rejection for {bad:?}"
            );
        }
    }
}
