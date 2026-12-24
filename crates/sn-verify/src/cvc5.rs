//! Optional out-of-process `cvc5` subprocess driver for `Verify Lane V2` Phase 2.
//!
//! Uses `std::process::Command` with zero shell invocation, stdin pipes only,
//! bounded `--rlimit` and wall-clock timeouts, a `64 KiB` stdout cap, `K-INV-12`
//! hygiene scrubbing, and concrete `falsify.rs` model replay.

use crate::analyzer::{FnAnalysis, ObligationStatus, VerifyVerdict, eval_const_i128};
use crate::falsify;
use crate::smt2::emit_function_smt2;
use srx_sn::inspect::scrub_secret_text;
use srx_sn::ir::{FnIr, ModuleIr};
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
const MAX_MODEL_DEPTH: usize = 64;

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

    let writer = if let Some(payload) = stdin_payload
        && let Some(mut stdin) = child.stdin.take()
    {
        let owned = payload.to_vec();
        Some(thread::spawn(move || {
            // Ignore BrokenPipe if the solver exits early before draining stdin.
            let _ = stdin.write_all(&owned);
            drop(stdin);
        }))
    } else {
        None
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
    if let Some(handle) = writer {
        let _ = handle.join();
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

/// Runs a single `SMT-LIB 2.6` query against an out-of-process `cvc5` binary.
pub fn run_smt2_query(cvc5_bin: &Path, script: &str, rlimit: u64, timeout_ms: u64) -> SolverAnswer {
    let eff_rlimit = clamp_rlimit(rlimit);
    let eff_timeout = if timeout_ms == 0 {
        DEFAULT_TIMEOUT_MS
    } else {
        timeout_ms
    };
    let child = match Command::new(cvc5_bin)
        .args(["--lang=smt2", "--seed=0", &format!("--rlimit={eff_rlimit}")])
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
            let name = &tokens[i + 2];
            if tokens[i + 3] == "(" && tokens[i + 4] == ")" {
                // Skip sort S-expression.
                let mut pos = i + 5;
                if let Some(after_sort) = skip_sexp(&tokens, pos) {
                    pos = after_sort;
                    if let Some((val, after_val)) = parse_model_value(&tokens, pos, 0) {
                        out.insert(name.clone(), val);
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

fn parse_model_value(tokens: &[String], start: usize, depth: usize) -> Option<(i128, usize)> {
    if depth > MAX_MODEL_DEPTH {
        return None;
    }
    let tok = tokens.get(start)?;
    if tok == "(" {
        let op = tokens.get(start + 1)?.as_str();
        if op == "_" {
            let lit = tokens.get(start + 2)?;
            let bv_digits = lit.strip_prefix("bv")?;
            if bv_digits.is_empty() || !bv_digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let u = bv_digits.parse::<u128>().ok()?;
            let close = skip_sexp(tokens, start)?;
            return Some((i128::from_le_bytes(u.to_le_bytes()), close));
        }
        if op == "bvneg" {
            let (inner, _after) = parse_model_value(tokens, start + 2, depth + 1)?;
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
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let u = u128::from_str_radix(hex, 16).ok()?;
        return Some((i128::from_le_bytes(u.to_le_bytes()), start + 1));
    }
    if let Some(bin) = tok.strip_prefix("#b") {
        if bin.is_empty() || !bin.bytes().all(|b| b == b'0' || b == b'1') {
            return None;
        }
        let u = u128::from_str_radix(bin, 2).ok()?;
        return Some((i128::from_le_bytes(u.to_le_bytes()), start + 1));
    }
    let val = tok.parse::<i128>().ok()?;
    Some((val, start + 1))
}

/// Refines `unknown` obligations from `Verify Lane V1` using out-of-process `cvc5`.
///
/// An obligation upgrades to `Proved` only when every emitted path query returns `Unsat`.
/// An obligation upgrades to `Refuted` only when concrete `falsify::replay_smt_model` reproduces it.
pub fn refine_function_with_v2(
    module: &ModuleIr,
    func: &FnIr,
    mut v1: FnAnalysis,
    cvc5_bin: &Path,
    rlimit: u64,
    timeout_ms: u64,
) -> FnAnalysis {
    if v1.verdict != VerifyVerdict::Unknown {
        return v1;
    }
    let unknown_coords: BTreeSet<(&'static str, usize, usize)> = v1
        .obligations
        .iter()
        .filter(|o| o.status == ObligationStatus::Unknown)
        .map(|o| (o.kind.as_str(), o.line, o.col))
        .collect();
    if unknown_coords.is_empty() {
        return v1;
    }

    let smt_res = emit_function_smt2(module, func, Some(unknown_coords));
    let queries = smt_res.obligations;
    if queries.is_empty() {
        return v1;
    }

    let mut consts = BTreeMap::new();
    for c in &module.consts {
        if let Some(v) = eval_const_i128(&c.value, &consts) {
            consts.insert(c.name.clone(), v);
        }
    }

    let mut total_per_coord: BTreeMap<(&'static str, usize, usize), usize> = BTreeMap::new();
    for q in &queries {
        *total_per_coord
            .entry((q.kind.as_str(), q.line, q.col))
            .or_insert(0) += 1;
    }

    let mut unsat_per_coord: BTreeMap<(&'static str, usize, usize), usize> = BTreeMap::new();
    for q in &queries {
        let coord = (q.kind.as_str(), q.line, q.col);
        match run_smt2_query(cvc5_bin, &q.script, rlimit, timeout_ms) {
            SolverAnswer::Unsat => {
                *unsat_per_coord.entry(coord).or_insert(0) += 1;
            }
            SolverAnswer::Sat(model) => {
                if let Some(hit) = falsify::replay_smt_model(module, func, &consts, &model) {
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
            SolverAnswer::Unknown | SolverAnswer::Timeout | SolverAnswer::Unavailable(_) => {}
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
    v1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_smt2_model_bounds_bvneg_depth_and_rejects_signed_radices() {
        let depth = MAX_MODEL_DEPTH + 32;
        let deep = format!(
            "sat\n(model (define-fun x () (_ BitVec 64) {}1{}))",
            "(bvneg ".repeat(depth),
            ")".repeat(depth)
        );
        assert!(parse_smt2_model(&deep).is_empty());

        let signed = "sat\n(model\n\
            (define-fun a () (_ BitVec 8) #x+10)\n\
            (define-fun b () (_ BitVec 8) #b+10)\n\
            (define-fun c () (_ BitVec 8) (_ bv+7 8))\n\
            (define-fun ok () (_ BitVec 8) #x0a)\n\
        )";
        let model = parse_smt2_model(signed);
        assert!(!model.contains_key("a"));
        assert!(!model.contains_key("b"));
        assert!(!model.contains_key("c"));
        assert_eq!(model.get("ok"), Some(&10));
    }
}
