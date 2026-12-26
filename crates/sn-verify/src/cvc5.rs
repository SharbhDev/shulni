//! Optional out-of-process `cvc5` subprocess driver for `Verify Lane V2` Phase 2.
//!
//! Uses `std::process::Command` with zero shell invocation, stdin pipes only,
//! bounded `--rlimit` and wall-clock timeouts, a `64 KiB` stdout cap, `K-INV-12`
//! hygiene scrubbing, and concrete `falsify.rs` model replay.

use crate::analyzer::{
    FnAnalysis, ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict,
    eval_module_consts,
};
use crate::falsify;
use crate::smt2::{emit_function_smt2, emit_requires_sat_smt2};
use srx_sn::inspect::scrub_secret_text;
use srx_sn::ir::{ContractKind, FnIr, ModuleIr};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_RLIMIT: u64 = 100_000;
pub const MAX_RLIMIT: u64 = 1_000_000;
pub const DEFAULT_TIMEOUT_MS: u64 = 2_000;
const MAX_STDOUT_BYTES: u64 = 64 * 1024;
const VERSION_TIMEOUT_MS: u64 = 2_000;
const MAX_VERSION_BYTES: u64 = 4 * 1024;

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

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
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
    Some(scrub_secret_text(line))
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
    let eff_rlimit = clamp_rlimit(rlimit);
    let eff_timeout = if timeout_ms == 0 {
        DEFAULT_TIMEOUT_MS
    } else {
        timeout_ms
    };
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
        Err(e) => return SolverAnswer::Unavailable(scrub_secret_text(&e.to_string())),
    };

    let Ok((_status, bytes)) = wait_with_bounded_stdout(
        child,
        MAX_STDOUT_BYTES,
        eff_timeout,
        Some(script.as_bytes()),
    ) else {
        return SolverAnswer::Timeout;
    };

    let text = String::from_utf8_lossy(&bytes);
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    match first {
        "unsat" => SolverAnswer::Unsat,
        "sat" => SolverAnswer::Sat(parse_smt2_model(&text)),
        _ => SolverAnswer::Unknown,
    }
}

/// Parses `(define-fun <name> () <sort> <value>)` entries from `cvc5` `(get-model)` output.
pub fn parse_smt2_model(output: &str) -> BTreeMap<String, i128> {
    let tokens = tokenize_sexp(output);
    let mut out = BTreeMap::new();
    let mut i = 0usize;
    while i + 5 < tokens.len() {
        if tokens[i] == "(" && tokens[i + 1] == "define-fun" {
            let raw_name = tokens[i + 2].as_str();
            let name = raw_name
                .strip_prefix('|')
                .and_then(|s| s.strip_suffix('|'))
                .unwrap_or(raw_name);
            if tokens[i + 3] == "(" && tokens[i + 4] == ")" {
                // Skip sort S-expression.
                let mut pos = i + 5;
                if let Some(after_sort) = skip_sexp(&tokens, pos) {
                    pos = after_sort;
                    if let Some((val, after_val)) = parse_model_value(&tokens, pos) {
                        out.insert(name.to_owned(), val);
                        i = after_val;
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
    for line in input.lines() {
        let code = line.split(';').next().unwrap_or("");
        let mut cur = String::new();
        for ch in code.chars() {
            match ch {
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
    let tok = tokens.get(start)?;
    if tok == "(" {
        let op = tokens.get(start + 1)?.as_str();
        if op == "_" {
            let lit = tokens.get(start + 2)?;
            let bv_digits = lit.strip_prefix("bv")?;
            let u = bv_digits.parse::<u128>().ok()?;
            let close = skip_sexp(tokens, start)?;
            return Some((i128::from_le_bytes(u.to_le_bytes()), close));
        }
        if op == "bvneg" {
            let (inner, _after) = parse_model_value(tokens, start + 2)?;
            let close = skip_sexp(tokens, start)?;
            return Some((inner.wrapping_neg(), close));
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V2RefineOutcome {
    pub analysis: FnAnalysis,
    pub cacheable: bool,
}

/// Refines `unknown` obligations from `Verify Lane V1` using out-of-process `cvc5`.
///
/// An obligation upgrades to `Proved` only when every emitted path query returns `Unsat`.
/// An obligation upgrades to `Refuted` only when concrete `falsify::replay_smt_model` reproduces it.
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
pub fn refine_function_with_v2_outcome(
    module: &ModuleIr,
    func: &FnIr,
    mut v1: FnAnalysis,
    cvc5_bin: &Path,
    rlimit: u64,
    timeout_ms: u64,
) -> V2RefineOutcome {
    if v1.vacuous || v1.verdict != VerifyVerdict::Unknown {
        let cacheable = v1.verdict != VerifyVerdict::Unavailable;
        return V2RefineOutcome {
            analysis: v1,
            cacheable,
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

    if let Some(req_script) = emit_requires_sat_smt2(module, func) {
        match run_smt2_query(cvc5_bin, &req_script, rlimit, timeout_ms) {
            SolverAnswer::Sat(_) => {}
            SolverAnswer::Unsat => {
                let (line, col) = func
                    .contracts
                    .iter()
                    .find(|c| c.kind == ContractKind::Requires && c.fallback.is_none())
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
                v1.verdict = VerifyVerdict::Unavailable;
                return V2RefineOutcome {
                    analysis: v1,
                    cacheable: false,
                };
            }
        }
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
    for q in &queries {
        let coord = (q.kind.as_str(), q.line, q.col);
        match run_smt2_query(cvc5_bin, &q.script, rlimit, timeout_ms) {
            SolverAnswer::Unsat => {
                saw_non_unavailable = true;
                *unsat_per_coord.entry(coord).or_insert(0) += 1;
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
                    for obl in &mut v1.obligations {
                        if obl.status == ObligationStatus::Unknown
                            && (obl.kind.as_str(), obl.line, obl.col) == coord
                        {
                            obl.status = ObligationStatus::Refuted;
                            obl.detail = hit.cex.clone();
                            break;
                        }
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
