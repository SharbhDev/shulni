//! `sn-verify` CLI — Verify Lane V1 static checker and Verify Lane V2 `cvc5` / `emit-smt2`.

use sn_verify::read_regular_sn_file;
#[cfg(feature = "in-process-oracle")]
use sn_verify::scrub::scrub_secret_text;
use sn_verify::scrub::{is_disallowed_invisible, scrub_and_strip_terminal_escapes};
use sn_verify::{
    DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, SolverAnswer, VerifyLane, VerifyWorkerOp,
    VerifyWorkerRequest, detect_live_solver, invoke_verify_worker, resolve_verify_worker_bin,
    run_smt2_query, to_sarif_multi,
};
#[cfg(feature = "in-process-oracle")]
use sn_verify::{
    SoundnessConfig, VerifyConfig, emit_package_smt2, emit_source_smt2, run_differential_soundness,
    soundness, verify_package, verify_source, write_smt2_report,
};
use std::env;
#[cfg(feature = "in-process-oracle")]
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn parse_lane(raw: &str) -> Option<VerifyLane> {
    match raw {
        "v1" | "V1" => Some(VerifyLane::V1),
        "v2" | "V2" => Some(VerifyLane::V2),
        _ => None,
    }
}

/// Worker thread stack matching `srx-sn`'s `MAX_TREE_DEPTH` (512) and
/// `crates/srx-sn/src/main.rs` so deep valid `.sn` ASTs do not overflow the default main stack.
const MAIN_STACK_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLI_ARGS: usize = 256;
const MAX_CLI_ARG_BYTES: usize = 4_096;
const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_STDERR_SCAN_BYTES: usize = MAX_STDERR_SANITIZE_BYTES * 8;
const EXIT_ORACLE_RETIRED: u8 = 4;
const SRX_ERR_ORACLE_RETIRED: &str = "SRX_ERR_ORACLE_RETIRED";

fn validate_backend_env_var(
    var_name: &str,
    raw: Result<String, env::VarError>,
    has_in_process_oracle: bool,
) -> Result<bool, (u8, String)> {
    match raw {
        Err(env::VarError::NotPresent) => Ok(false),
        Err(env::VarError::NotUnicode(_)) => Err((
            2,
            format!("invalid {var_name} value: must be valid UTF-8 (expected 'rust' or 'sn')"),
        )),
        Ok(val) if val.is_empty() || val == "sn" => Ok(false),
        Ok(val) if val == "rust" => {
            if !has_in_process_oracle {
                return Err((
                    EXIT_ORACLE_RETIRED,
                    format!(
                        "{SRX_ERR_ORACLE_RETIRED}: {var_name}=rust is retired in zero-oracle sn-verify builds (ADR-0009)."
                    ),
                ));
            }
            Ok(true)
        }
        Ok(other) => Err((
            2,
            format!(
                "invalid {var_name} value '{}' (expected 'rust' or 'sn')",
                sanitize_terminal_text(&other)
            ),
        )),
    }
}

fn check_backend_env() -> Option<u8> {
    for var_name in ["SRX_BACKEND_SN_VERIFY", "SRX_SN_BACKEND"] {
        match validate_backend_env_var(
            var_name,
            env::var(var_name),
            cfg!(feature = "in-process-oracle"),
        ) {
            Ok(true) => {
                eprintln!("warning: {var_name}=rust is deprecated during ADR-0009 soak.");
            }
            Ok(false) => {}
            Err((code, msg)) => {
                eprint_error(&msg);
                return Some(code);
            }
        }
    }
    None
}

fn is_invisible_or_control(ch: char) -> bool {
    ch.is_control() || is_disallowed_invisible(ch)
}

fn sanitize_terminal_text(raw: &str) -> String {
    let mut scan_end = raw.len().min(MAX_STDERR_SCAN_BYTES);
    while scan_end > 0 && !raw.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let mut truncated = raw.len() > scan_end;
    let scrubbed = scrub_and_strip_terminal_escapes(&raw[..scan_end]);
    let mut out = if scrubbed.len() > MAX_STDERR_SANITIZE_BYTES {
        truncated = true;
        let mut end = MAX_STDERR_SANITIZE_BYTES;
        while end > 0 && !scrubbed.is_char_boundary(end) {
            end -= 1;
        }
        scrubbed[..end].to_owned()
    } else {
        scrubbed
    };
    if truncated {
        out.push_str(" ... [truncated]");
    }
    out
}

fn eprint_error(msg: &str) {
    eprintln!("error: {}", sanitize_terminal_text(msg));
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

fn validate_cli_path(raw: &str, label: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() || raw != raw.trim() {
        return Err(format!("empty or untrimmed path for {label}"));
    }
    if raw.len() > MAX_CLI_ARG_BYTES {
        return Err(format!(
            "{label} exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes"
        ));
    }
    if raw.chars().any(is_invisible_or_control) {
        return Err(format!(
            "{label} must not contain control or invisible characters"
        ));
    }
    let path = Path::new(raw);
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp
            && let Some(seg) = os.to_str()
            && seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with('.')
                    || sub.ends_with(' ')
                    || is_windows_reserved_device_name(sub)
            })
        {
            return Err(format!(
                "{label} contains an unsafe Windows device name, ADS colon, or trailing dot/space"
            ));
        }
    }
    Ok(path.to_path_buf())
}

fn collect_cli_args<I: IntoIterator<Item = std::ffi::OsString>>(
    raw: I,
) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = Vec::new();
    for item in raw {
        if args.len() >= MAX_CLI_ARGS {
            return Err(format!("too many CLI arguments (max {MAX_CLI_ARGS})"));
        }
        if item.len() > MAX_CLI_ARG_BYTES {
            return Err(format!(
                "CLI argument exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes"
            ));
        }
        let s = item
            .into_string()
            .map_err(|_| "CLI arguments must be valid UTF-8.".to_owned())?;
        args.push(s);
    }
    Ok(args)
}

fn main() -> ExitCode {
    match std::thread::Builder::new()
        .name("sn-verify-main".to_owned())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(run)
    {
        Ok(handle) => match handle.join() {
            Ok(code) => code,
            Err(_) => {
                eprintln!("ERROR: sn-verify worker thread panicked.");
                ExitCode::from(3)
            }
        },
        Err(_) => run(),
    }
}

fn set_once_flag(slot: &mut bool, flag: &str) -> Result<(), String> {
    if *slot {
        return Err(format!("duplicate flag {flag}"));
    }
    *slot = true;
    Ok(())
}

fn set_once_val<T>(slot: &mut Option<T>, val: T, flag: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("duplicate flag {flag}"));
    }
    *slot = Some(val);
    Ok(())
}

fn set_once_path(slot: &mut Option<PathBuf>, raw: &str, flag: &str) -> Result<(), String> {
    let path = validate_cli_path(raw, flag)?;
    set_once_val(slot, path, flag)
}

fn run() -> ExitCode {
    let args = match collect_cli_args(env::args_os().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprint_error(&err);
            return ExitCode::from(2);
        }
    };
    ExitCode::from(run_args(&args))
}

fn run_args(args: &[String]) -> u8 {
    if args.len() > MAX_CLI_ARGS {
        eprint_error(&format!("too many CLI arguments (max {MAX_CLI_ARGS})"));
        return 2;
    }
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "usage: sn-verify <check <file.sn> | pkg-check <sn.toml> | emit-smt2 <file.sn|sn.toml> --out-dir <dir> | solve-smt2 <file.smt2>... | soundness [--count <n>] | self-test [--json] | worker --stdio> [--lane=v1|v2] [--cvc5 <path>] [--worker-bin <path>] [--rlimit <n>] [--timeout-ms <ms>] [--solver-samples <n>] [--no-solver] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap] [--all]"
        );
        return 2;
    }

    let cmd = args[0].as_str();
    if cmd == "worker" {
        if args.len() != 2 || args[1] != "--stdio" {
            eprint_error("usage: sn-verify worker --stdio");
            return 2;
        }
        if let Some(code) = check_backend_env() {
            return code;
        }
        return run_worker_stdio();
    }
    if cmd == "self-test" {
        if args.len() > 2 || (args.len() == 2 && args[1] != "--json") {
            eprint_error("usage: sn-verify self-test [--json]");
            return 2;
        }
        let want_json = args.len() == 2;
        return match sn_verify::run_liveness_suite() {
            Ok(report) => {
                if want_json {
                    println!("{}", report.to_json());
                } else {
                    println!(
                        "self-test: {} ({} fixtures, digest={})",
                        if report.all_passed { "pass" } else { "fail" },
                        report.fixtures.len(),
                        report.digest_sha256
                    );
                }
                if report.all_passed {
                    0
                } else {
                    sn_verify::EXIT_DETECTOR_INERT
                }
            }
            Err(err) => {
                eprint_error(&format!("{err}"));
                sn_verify::EXIT_DETECTOR_INERT
            }
        };
    }
    if !matches!(
        cmd,
        "check" | "pkg-check" | "emit-smt2" | "solve-smt2" | "soundness"
    ) {
        eprint_error(&format!("unknown subcommand '{cmd}'"));
        return 2;
    }

    let mut targets: Vec<PathBuf> = Vec::new();
    let mut out_dir: Option<PathBuf> = None;
    let mut json = false;
    let mut sarif = false;
    let mut summary = false;
    let mut all = false;
    let mut strict_no_trap = false;
    let mut no_solver = false;
    let mut soundness_count_opt: Option<usize> = None;
    let mut solver_samples_opt: Option<usize> = None;
    let mut cache_dir: Option<PathBuf> = None;
    let mut lane_opt: Option<VerifyLane> = None;
    let mut cvc5_path: Option<PathBuf> = None;
    let mut worker_bin: Option<PathBuf> = None;
    let mut rlimit_opt: Option<u64> = None;
    let mut timeout_ms_opt: Option<u64> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if let Err(err) = set_once_flag(&mut json, "--json") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--sarif" => {
                if let Err(err) = set_once_flag(&mut sarif, "--sarif") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--summary" => {
                if let Err(err) = set_once_flag(&mut summary, "--summary") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--all" => {
                if let Err(err) = set_once_flag(&mut all, "--all") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--strict-no-trap" => {
                if let Err(err) = set_once_flag(&mut strict_no_trap, "--strict-no-trap") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--no-solver" => {
                if let Err(err) = set_once_flag(&mut no_solver, "--no-solver") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--count" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --count");
                    return 2;
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprint_error(&format!("invalid --count '{val}'"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut soundness_count_opt, n, "--count") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--solver-samples" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --solver-samples");
                    return 2;
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprint_error(&format!("invalid --solver-samples '{val}'"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut solver_samples_opt, n, "--solver-samples") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--lane" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --lane");
                    return 2;
                };
                let Some(parsed) = parse_lane(val) else {
                    eprint_error(&format!("invalid --lane '{val}' (expected v1 or v2)"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut lane_opt, parsed, "--lane") {
                    eprint_error(&err);
                    return 2;
                }
            }
            arg if arg.starts_with("--lane=") => {
                let val = &arg["--lane=".len()..];
                let Some(parsed) = parse_lane(val) else {
                    eprint_error(&format!("invalid --lane '{val}' (expected v1 or v2)"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut lane_opt, parsed, "--lane") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--cvc5" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --cvc5");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut cvc5_path, val, "--cvc5") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--rlimit" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --rlimit");
                    return 2;
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprint_error(&format!("invalid --rlimit '{val}'"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut rlimit_opt, n, "--rlimit") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--timeout-ms" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --timeout-ms");
                    return 2;
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprint_error(&format!("invalid --timeout-ms '{val}'"));
                    return 2;
                };
                if let Err(err) = set_once_val(&mut timeout_ms_opt, n, "--timeout-ms") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--cache-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --cache-dir");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut cache_dir, val, "--cache-dir") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--worker-bin" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --worker-bin");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut worker_bin, val, "--worker-bin") {
                    eprint_error(&err);
                    return 2;
                }
            }
            "--out-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprint_error("missing value for --out-dir");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut out_dir, val, "--out-dir") {
                    eprint_error(&err);
                    return 2;
                }
            }
            other if other.starts_with('-') => {
                eprint_error(&format!("unknown flag '{other}'"));
                return 2;
            }
            "" => {
                eprint_error("empty input path");
                return 2;
            }
            path => match validate_cli_path(path, "input path") {
                Ok(p) => targets.push(p),
                Err(err) => {
                    eprint_error(&err);
                    return 2;
                }
            },
        }
        i += 1;
    }

    if sarif && (json || summary) {
        eprint_error("--sarif cannot be combined with --json or --summary");
        return 2;
    }

    let opts = CliOptions {
        targets,
        out_dir,
        json,
        sarif,
        summary,
        all,
        strict_no_trap,
        no_solver,
        soundness_count: soundness_count_opt.unwrap_or(500),
        solver_samples: solver_samples_opt.unwrap_or(2),
        cache_dir,
        lane: lane_opt.unwrap_or(VerifyLane::V1),
        cvc5_path,
        worker_bin,
        rlimit: rlimit_opt.unwrap_or(DEFAULT_RLIMIT),
        timeout_ms: timeout_ms_opt.unwrap_or(DEFAULT_TIMEOUT_MS),
    };
    if let Some(code) = check_backend_env() {
        return code;
    }
    if cmd == "solve-smt2" {
        return run_solve_smt2(&opts);
    }
    dispatch_cli(cmd, opts)
}

fn escape_json_sanitized(clean: &str) -> String {
    let mut out = String::with_capacity(clean.len() + 2);
    out.push('"');
    for ch in clean.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{007F}' || ('\u{0080}'..='\u{009F}').contains(&c) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if is_disallowed_invisible(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn escape_json_str(raw: &str) -> String {
    escape_json_sanitized(&sanitize_terminal_text(raw))
}

fn deduplicated_model_entries(
    model: &std::collections::BTreeMap<String, i128>,
) -> std::collections::BTreeMap<String, i128> {
    use std::collections::btree_map::Entry;
    let mut out = std::collections::BTreeMap::new();
    for (raw_k, &val) in model {
        let base = sanitize_terminal_text(raw_k);
        if let Entry::Vacant(e) = out.entry(base.clone()) {
            e.insert(val);
            continue;
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base}#{suffix}");
            if let Entry::Vacant(e) = out.entry(candidate) {
                e.insert(val);
                break;
            }
            suffix += 1;
        }
    }
    out
}

fn format_solve_smt2_line(file: &str, answer: &SolverAnswer, json: bool) -> String {
    if json {
        let f_json = escape_json_str(file);
        match answer {
            SolverAnswer::Unsat => format!("{{\"file\":{f_json},\"status\":\"unsat\"}}"),
            SolverAnswer::Sat(model) => {
                let dedup = deduplicated_model_entries(model);
                let pairs = dedup
                    .iter()
                    .map(|(k, v)| format!("{}:{v}", escape_json_sanitized(k)))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{{\"file\":{f_json},\"status\":\"sat\",\"model\":{{{pairs}}}}}")
            }
            SolverAnswer::Unknown => format!("{{\"file\":{f_json},\"status\":\"unknown\"}}"),
            SolverAnswer::Timeout => format!("{{\"file\":{f_json},\"status\":\"timeout\"}}"),
            SolverAnswer::Unavailable(msg) => {
                let d_json = escape_json_str(msg);
                format!("{{\"file\":{f_json},\"status\":\"unavailable\",\"detail\":{d_json}}}")
            }
        }
    } else {
        let clean_file = sanitize_terminal_text(file);
        match answer {
            SolverAnswer::Unsat => format!("{clean_file}: unsat"),
            SolverAnswer::Sat(model) => {
                if model.is_empty() {
                    format!("{clean_file}: sat")
                } else {
                    let dedup = deduplicated_model_entries(model);
                    let pairs = dedup
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{clean_file}: sat ({pairs})")
                }
            }
            SolverAnswer::Unknown => format!("{clean_file}: unknown"),
            SolverAnswer::Timeout => format!("{clean_file}: timeout"),
            SolverAnswer::Unavailable(msg) => {
                format!(
                    "{clean_file}: unavailable ({})",
                    sanitize_terminal_text(msg)
                )
            }
        }
    }
}

fn run_solve_smt2(opts: &CliOptions) -> u8 {
    if opts.targets.is_empty() {
        eprint_error("missing input path");
        return 2;
    }
    if opts.sarif {
        eprint_error("--sarif is not supported with solve-smt2");
        return 2;
    }
    if opts.no_solver {
        eprint_error("solve-smt2 cannot be combined with --no-solver");
        return 2;
    }
    let Some(solver_bin) = opts.cvc5_path.clone().or_else(detect_live_solver) else {
        eprint_error("no SMT solver found (install cvc5 or z3, or pass --cvc5 <path>)");
        return 2;
    };
    let mut any_not_unsat = false;
    let mut any_unavailable = false;
    for target in &opts.targets {
        let script = match read_regular_sn_file(target) {
            Ok(s) => s,
            Err(err) => {
                eprint_error(&err);
                return 2;
            }
        };
        let ans = run_smt2_query(&solver_bin, &script, opts.rlimit, opts.timeout_ms);
        println!(
            "{}",
            format_solve_smt2_line(&target.display().to_string(), &ans, opts.json)
        );
        match ans {
            SolverAnswer::Unsat => {}
            SolverAnswer::Sat(_) | SolverAnswer::Unknown | SolverAnswer::Timeout => {
                any_not_unsat = true;
            }
            SolverAnswer::Unavailable(_) => {
                any_unavailable = true;
            }
        }
    }
    if any_unavailable {
        2
    } else if any_not_unsat {
        1
    } else {
        0
    }
}

#[cfg_attr(not(feature = "in-process-oracle"), allow(dead_code))]
struct CliOptions {
    targets: Vec<PathBuf>,
    out_dir: Option<PathBuf>,
    json: bool,
    sarif: bool,
    summary: bool,
    all: bool,
    strict_no_trap: bool,
    no_solver: bool,
    soundness_count: usize,
    solver_samples: usize,
    cache_dir: Option<PathBuf>,
    lane: VerifyLane,
    cvc5_path: Option<PathBuf>,
    worker_bin: Option<PathBuf>,
    rlimit: u64,
    timeout_ms: u64,
}

#[cfg_attr(not(feature = "in-process-oracle"), allow(dead_code))]
const MAX_WORKER_REQUESTS: usize = 1024;

#[cfg(not(feature = "in-process-oracle"))]
fn run_worker_stdio() -> u8 {
    eprint_error(
        "sn-verify worker --stdio requires an oracle-enabled or canonical tools/sn-verify worker binary (ADR-0009).",
    );
    2
}

#[cfg(feature = "in-process-oracle")]
fn run_worker_stdio() -> u8 {
    use sn_verify::worker_bridge::{
        decode_verify_request, encode_verify_response, read_framed_message, write_framed_message,
    };
    use std::io::BufReader;

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();

    for _ in 0..MAX_WORKER_REQUESTS {
        let frame = match read_framed_message(&mut reader) {
            Ok(Some(msg)) => msg,
            Ok(None) => return 0,
            Err(err) => {
                let _ = write_framed_message(&mut writer, &encode_verify_response(&Err(err)));
                return 2;
            }
        };
        let res = match decode_verify_request(&frame) {
            Ok(req) => {
                let config = VerifyConfig {
                    cache_dir: req.cache_dir,
                    strict_no_trap: req.strict_no_trap,
                    lane: req.lane,
                    cvc5_path: req.cvc5_path,
                    rlimit: req.rlimit,
                    timeout_ms: req.timeout_ms,
                    ..VerifyConfig::default()
                };
                match req.op {
                    VerifyWorkerOp::Check => run_check(&req.path, &config),
                    VerifyWorkerOp::PkgCheck => {
                        verify_package(&req.path, &config).map_err(|diags| {
                            scrub_secret_text(
                                &diags
                                    .into_iter()
                                    .map(|d| d.message)
                                    .collect::<Vec<_>>()
                                    .join("; "),
                            )
                        })
                    }
                }
            }
            Err(err) => Err(err),
        };
        if let Err(err) = write_framed_message(&mut writer, &encode_verify_response(&res)) {
            eprint_error(&err);
            return 2;
        }
    }
    0
}

fn render_and_exit_reports(
    results: &[(String, sn_verify::ModuleVerifyReport)],
    strict_no_trap: bool,
    sarif: bool,
    summary: bool,
    json: bool,
) -> u8 {
    let any_failed = results
        .iter()
        .any(|(_, rep)| rep.has_refuted() || (strict_no_trap && rep.has_strict_no_trap_failure()));

    if sarif {
        let refs: Vec<(&sn_verify::ModuleVerifyReport, &str)> = results
            .iter()
            .map(|(label, rep)| (rep, label.as_str()))
            .collect();
        println!("{}", to_sarif_multi(&refs));
    } else if summary {
        for (label, report) in results {
            let sum = report.summary();
            if json {
                println!("{}", sum.to_json(label));
            } else {
                println!("{}", sum.to_text(label));
            }
        }
    } else {
        for (_, report) in results {
            for f in &report.functions {
                if json {
                    println!("{}", f.to_jsonl());
                } else {
                    let tag = if f.is_no_trap { " [no_trap]" } else { "" };
                    let vac = if f.vacuous { " [vacuous]" } else { "" };
                    println!(
                        "{} {}{tag}{vac}: {} (proved={}, refuted={}, unknown={}, cache_hit={}){}",
                        f.handle,
                        sanitize_terminal_text(&f.name),
                        f.verdict.as_str(),
                        f.proved,
                        f.refuted,
                        f.unknown,
                        f.cache_hit,
                        if f.cex.is_empty() {
                            String::new()
                        } else {
                            format!(" cex={}", sanitize_terminal_text(&f.cex))
                        }
                    );
                }
            }
        }
    }

    if any_failed { 1 } else { 0 }
}

fn run_via_worker_bridge(cmd: &str, worker_bin: &Path, opts: &CliOptions) -> u8 {
    let op = match cmd {
        "check" => VerifyWorkerOp::Check,
        "pkg-check" => VerifyWorkerOp::PkgCheck,
        other => {
            eprint_error(&format!("unknown subcommand '{other}'"));
            return 2;
        }
    };
    let rpc_timeout_ms = opts.timeout_ms.saturating_mul(15).max(30_000);
    let mut results: Vec<(String, sn_verify::ModuleVerifyReport)> =
        Vec::with_capacity(opts.targets.len());
    for target_path in &opts.targets {
        let req = VerifyWorkerRequest {
            op,
            path: target_path.clone(),
            lane: opts.lane,
            strict_no_trap: opts.strict_no_trap,
            rlimit: opts.rlimit,
            timeout_ms: opts.timeout_ms,
            cache_dir: opts.cache_dir.clone(),
            cvc5_path: opts.cvc5_path.clone(),
        };
        let report = match invoke_verify_worker(worker_bin, &req, rpc_timeout_ms) {
            Ok(r) => r,
            Err(msg) => {
                eprint_error(&msg);
                return 2;
            }
        };
        results.push((target_path.display().to_string(), report));
    }
    render_and_exit_reports(
        &results,
        opts.strict_no_trap,
        opts.sarif,
        opts.summary,
        opts.json,
    )
}

#[cfg(not(feature = "in-process-oracle"))]
fn dispatch_cli(cmd: &str, opts: CliOptions) -> u8 {
    if cmd == "soundness" && !opts.targets.is_empty() {
        eprint_error("soundness does not accept positional input paths");
        return 2;
    }
    if cmd != "soundness" && opts.targets.is_empty() {
        eprint_error("missing input path");
        return 2;
    }
    if matches!(cmd, "check" | "pkg-check") {
        return match resolve_verify_worker_bin(opts.worker_bin.as_deref()) {
            Ok(Some(worker)) => run_via_worker_bridge(cmd, &worker, &opts),
            Ok(None) => {
                eprint_error(
                    "no verify worker found (pass --worker-bin <path>, set SRX_VERIFY_WORKER_BIN, use `solve-smt2`, or run `SRX_BACKEND_SN_VERIFY=sn cargo xtask verify ...`)",
                );
                2
            }
            Err(err) => {
                eprint_error(&err);
                2
            }
        };
    }
    eprint_error(
        "in-process Rust oracle disabled (use `solve-smt2`, build with --features in-process-oracle, or run `SRX_BACKEND_SN_VERIFY=sn cargo xtask verify ...`)",
    );
    2
}

#[cfg(feature = "in-process-oracle")]
fn dispatch_cli(cmd: &str, opts: CliOptions) -> u8 {
    let has_worker_override = opts.worker_bin.is_some()
        || env::var_os("SRX_VERIFY_WORKER_BIN").is_some_and(|v| !v.is_empty());
    if matches!(cmd, "check" | "pkg-check") && has_worker_override {
        if opts.targets.is_empty() {
            eprint_error("missing input path");
            return 2;
        }
        return match resolve_verify_worker_bin(opts.worker_bin.as_deref()) {
            Ok(Some(worker)) => run_via_worker_bridge(cmd, &worker, &opts),
            Ok(None) => {
                eprint_error("configured verify worker binary not found");
                2
            }
            Err(err) => {
                eprint_error(&err);
                2
            }
        };
    }

    let CliOptions {
        targets,
        out_dir,
        json,
        sarif,
        summary,
        all,
        strict_no_trap,
        no_solver,
        soundness_count,
        solver_samples,
        cache_dir,
        lane,
        cvc5_path,
        worker_bin: _,
        rlimit,
        timeout_ms,
    } = opts;

    if cmd == "soundness" {
        if !targets.is_empty() {
            eprint_error("soundness does not accept positional input paths");
            return 2;
        }
        let solver_path = if no_solver {
            None
        } else {
            cvc5_path.or_else(soundness::detect_live_solver)
        };
        let cfg = SoundnessConfig {
            count: soundness_count,
            solver_path,
            solver_samples_per_kind: solver_samples,
            rlimit,
            timeout_ms,
        };
        return match run_differential_soundness(&cfg) {
            Ok(rep) => {
                if json {
                    println!("{}", rep.to_json());
                } else {
                    println!("{}", rep.to_summary());
                }
                if rep.disagreements == 0 { 0 } else { 1 }
            }
            Err(msg) => {
                eprint_error(&msg);
                1
            }
        };
    }

    if targets.is_empty() {
        eprint_error("missing input path");
        return 2;
    }
    let config = VerifyConfig {
        cache_dir,
        strict_no_trap,
        lane,
        cvc5_path,
        rlimit,
        timeout_ms,
        ..VerifyConfig::default()
    };

    if cmd == "emit-smt2" {
        if targets.len() > 1 {
            eprint_error("emit-smt2 accepts exactly one input path");
            return 2;
        }
        let target_path = &targets[0];
        let Some(dir) = out_dir else {
            eprint_error("missing --out-dir <dir> for emit-smt2");
            return 2;
        };
        let only_unknown = !all;
        let smt_res = if target_path.file_name() == Some(OsStr::new("sn.toml")) {
            emit_package_smt2(target_path, config.profile, only_unknown)
        } else {
            match read_regular_sn_file(target_path) {
                Ok(src) => emit_source_smt2(
                    &target_path.display().to_string(),
                    &src,
                    config.profile,
                    only_unknown,
                ),
                Err(msg) => {
                    eprint_error(&msg);
                    return 2;
                }
            }
        };
        let report = match smt_res {
            Ok(r) => r,
            Err(diags) => {
                let msg = diags
                    .into_iter()
                    .map(|d| d.message)
                    .collect::<Vec<_>>()
                    .join("; ");
                eprint_error(&msg);
                return 2;
            }
        };
        if let Err(msg) = write_smt2_report(&report, &dir) {
            eprint_error(&msg);
            return 2;
        }
        if json {
            for obl in &report.obligations {
                println!("{}", obl.to_jsonl());
            }
        } else {
            println!(
                "emitted {} .smt2 obligation(s) to {} (skipped_secret_fns={}, skipped_unsupported={})",
                report.obligations.len(),
                sanitize_terminal_text(&dir.display().to_string()),
                report.skipped_secret_fns,
                report.skipped_unsupported_obligations
            );
        }
        return 0;
    }

    let mut results: Vec<(String, sn_verify::ModuleVerifyReport)> =
        Vec::with_capacity(targets.len());
    for target_path in &targets {
        let report = match cmd {
            "check" => run_check(target_path, &config),
            "pkg-check" => verify_package(target_path, &config).map_err(|diags| {
                scrub_secret_text(
                    &diags
                        .into_iter()
                        .map(|d| d.message)
                        .collect::<Vec<_>>()
                        .join("; "),
                )
            }),
            other => {
                eprint_error(&format!("unknown subcommand '{other}'"));
                return 2;
            }
        };
        let report = match report {
            Ok(r) => r,
            Err(msg) => {
                eprint_error(&msg);
                return 2;
            }
        };
        results.push((target_path.display().to_string(), report));
    }

    render_and_exit_reports(&results, config.strict_no_trap, sarif, summary, json)
}

#[cfg(feature = "in-process-oracle")]
fn run_check(path: &Path, config: &VerifyConfig) -> Result<sn_verify::ModuleVerifyReport, String> {
    let src = read_regular_sn_file(path)?;
    let label = path.display().to_string();
    verify_source(&label, &src, config).map_err(|diags| {
        scrub_secret_text(
            &diags
                .into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sn_verify::MAX_SN_FILE_BYTES;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-verify-main-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_regular_sn_file_reads_regular_and_rejects_oversize_and_symlink() -> Result<(), String> {
        let dir = unique_temp_dir("read");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let good = dir.join("ok.sn");
        fs::write(&good, "fn f() -> U64 { 1 }\n").map_err(|e| e.to_string())?;
        assert_eq!(read_regular_sn_file(&good)?, "fn f() -> U64 { 1 }\n");

        let big = dir.join("big.sn");
        fs::write(&big, vec![b' '; (MAX_SN_FILE_BYTES as usize) + 1]).map_err(|e| e.to_string())?;
        assert!(read_regular_sn_file(&big).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.sn");
            symlink(&good, &link).map_err(|e| e.to_string())?;
            assert!(read_regular_sn_file(&link).is_err());

            let outside = dir.join("outside_dir");
            fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
            fs::write(outside.join("ok.sn"), "fn f() -> U64 { 1 }\n").map_err(|e| e.to_string())?;
            let dir_link = dir.join("dir_link");
            symlink(&outside, &dir_link).map_err(|e| e.to_string())?;
            assert!(read_regular_sn_file(&dir_link.join("ok.sn")).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cli_rejects_unknown_subcommand_duplicate_flags_empty_paths_and_conflicting_modes() {
        let mk = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(run_args(&mk(&["bogus"])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--json", "--json"])), 2);
        assert_eq!(
            run_args(&mk(&["check", "a.sn", "--lane=v1", "--lane", "v2"])),
            2
        );
        assert_eq!(run_args(&mk(&["check", "a.sn", "--cvc5", ""])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--cache-dir", ""])), 2);
        assert_eq!(run_args(&mk(&["emit-smt2", "a.sn", "--out-dir", ""])), 2);
        assert_eq!(run_args(&mk(&["check", ""])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--sarif", "--json"])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--sarif", "--summary"])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--worker-bin", ""])), 2);
        assert_eq!(
            run_args(&mk(&[
                "check",
                "a.sn",
                "--worker-bin",
                "w1",
                "--worker-bin",
                "w2"
            ])),
            2
        );
        assert_eq!(run_args(&mk(&["check", "a.sn", "--worker-bin"])), 2);
        assert_eq!(run_args(&mk(&["worker"])), 2);
        assert_eq!(run_args(&mk(&["worker", "--bogus"])), 2);
        assert_eq!(run_args(&mk(&["worker", "--stdio", "--extra"])), 2);
        assert_eq!(run_args(&mk(&["self-test", "--json"])), 0);
        assert_eq!(run_args(&mk(&["self-test", "--bogus"])), 2);
    }

    #[test]
    fn cli_enforces_arg_count_path_length_whitespace_and_control_chars() {
        let mk = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let too_many: Vec<String> = (0..=MAX_CLI_ARGS).map(|i| format!("a{i}.sn")).collect();
        assert_eq!(run_args(&too_many), 2);

        let huge = "p".repeat(MAX_CLI_ARG_BYTES + 1);
        assert_eq!(run_args(&mk(&["check", &huge])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--cvc5", &huge])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--cache-dir", &huge])), 2);
        assert_eq!(run_args(&mk(&["emit-smt2", "a.sn", "--out-dir", &huge])), 2);
        assert_eq!(run_args(&mk(&["check", "   "])), 2);
        assert_eq!(run_args(&mk(&["check", "a.sn", "--cvc5", "\t "])), 2);
        assert_eq!(run_args(&mk(&["check", "a\0b.sn"])), 2);
        assert_eq!(run_args(&mk(&["check", "a\u{202E}b.sn"])), 2);
        let too_many_os: Vec<std::ffi::OsString> = (0..=MAX_CLI_ARGS)
            .map(|i| std::ffi::OsString::from(format!("a{i}.sn")))
            .collect();
        assert!(collect_cli_args(too_many_os).is_err());
        assert!(
            collect_cli_args(vec![std::ffi::OsString::from(
                "p".repeat(MAX_CLI_ARG_BYTES + 1)
            )])
            .is_err()
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            assert!(
                collect_cli_args(vec![std::ffi::OsString::from_vec(vec![0xFF, 0xFE])]).is_err()
            );
        }
        for bad in [
            "CONIN$",
            "COM0",
            "dir/con .sn",
            "dir/file.sn:ads",
            "dir/file.sn.",
            "dir/sub /file.sn",
            " a.sn ",
        ] {
            assert_eq!(run_args(&mk(&["check", bad])), 2, "bad={bad:?}");
            assert_eq!(
                run_args(&mk(&["check", "a.sn", "--cvc5", bad])),
                2,
                "bad={bad:?}"
            );
            assert_eq!(
                run_args(&mk(&["check", "a.sn", "--cache-dir", bad])),
                2,
                "bad={bad:?}"
            );
            assert_eq!(
                run_args(&mk(&["emit-smt2", "a.sn", "--out-dir", bad])),
                2,
                "bad={bad:?}"
            );
        }
    }

    #[test]
    fn sanitize_terminal_text_strips_escapes_cr_bidi_redacts_secrets_and_truncates_utf8() {
        let raw = "bad\x1b[31m\x1b]0;t\x07\u{009B}2J\rline\n\t\u{202E}SRX-PQC-SK1:secret123";
        let clean = sanitize_terminal_text(raw);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains("secret123"));
        assert!(clean.contains('\n'));
        assert!(clean.contains('\t'));
        assert!(clean.contains("[REDACTED:K-INV-12]"));

        let long_utf8 = "é".repeat(MAX_STDERR_SANITIZE_BYTES);
        let trunc = sanitize_terminal_text(&long_utf8);
        assert!(trunc.ends_with(" ... [truncated]"));
        assert!(trunc.len() <= MAX_STDERR_SANITIZE_BYTES + " ... [truncated]".len());
    }

    #[test]
    fn sanitize_terminal_text_blocks_escape_split_secret_reassembly() {
        let raw = "SRX-PQC-\x1b[31mSK1:split_ansi SRX-PQC-\u{009B}31mSK1:split_c1 SRX-PQC-\x1b]0;title\x07SK1:split_osc SRX-PQC-\rSK1:split_cr";
        let clean = sanitize_terminal_text(raw);
        assert!(!clean.contains("split_ansi"));
        assert!(!clean.contains("split_c1"));
        assert!(!clean.contains("split_osc"));
        assert!(!clean.contains("split_cr"));
        assert!(!clean.contains("title"));
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\u{009B}'));
        assert!(!clean.contains('\r'));
        assert_eq!(
            clean,
            "[REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12] [REDACTED:K-INV-12]"
        );
    }

    #[cfg(not(feature = "in-process-oracle"))]
    #[test]
    fn thin_runner_fails_closed_without_in_process_oracle() {
        let mk = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(run_args(&mk(&["check", "a.sn"])), 2);
        assert_eq!(run_args(&mk(&["soundness"])), 2);
    }

    #[test]
    fn validate_backend_env_enforces_oracle_retired_and_scrubs_errors() {
        for var_name in ["SRX_BACKEND_SN_VERIFY", "SRX_SN_BACKEND"] {
            assert_eq!(
                validate_backend_env_var(var_name, Err(env::VarError::NotPresent), false),
                Ok(false)
            );
            assert_eq!(
                validate_backend_env_var(var_name, Ok(String::new()), false),
                Ok(false)
            );
            assert_eq!(
                validate_backend_env_var(var_name, Ok("sn".to_owned()), false),
                Ok(false)
            );
            assert_eq!(
                validate_backend_env_var(var_name, Ok("rust".to_owned()), true),
                Ok(true)
            );
            let retired = validate_backend_env_var(var_name, Ok("rust".to_owned()), false);
            assert!(matches!(
                retired,
                Err((EXIT_ORACLE_RETIRED, ref msg)) if msg.contains(SRX_ERR_ORACLE_RETIRED)
            ));
            let bad = validate_backend_env_var(
                var_name,
                Ok("bad\x1b[31mSRX-PQC-SK1:verify_canary".to_owned()),
                false,
            );
            match bad {
                Err((2, msg)) => {
                    assert!(msg.contains("[REDACTED:K-INV-12]"), "{msg}");
                    assert!(!msg.contains("verify_canary"), "{msg}");
                    assert!(!msg.contains('\x1b'), "{msg}");
                }
                other => panic!("unexpected result: {other:?}"),
            }
            assert!(matches!(
                validate_backend_env_var(
                    var_name,
                    Err(env::VarError::NotUnicode("x".into())),
                    false
                ),
                Err((2, _))
            ));
        }
    }

    #[test]
    fn solve_smt2_formatting_scrubs_secrets_and_escapes_json() {
        let mut model = std::collections::BTreeMap::new();
        model.insert("x\x1b[31mSRX-PQC-SK1:tok".to_owned(), 7_i128);

        let u_txt = format_solve_smt2_line("a.smt2", &SolverAnswer::Unsat, false);
        let u_json = format_solve_smt2_line("a\"b\n.smt2", &SolverAnswer::Unsat, true);
        assert_eq!(u_txt, "a.smt2: unsat");
        assert_eq!(u_json, "{\"file\":\"a\\\"b\\n.smt2\",\"status\":\"unsat\"}");

        let s_txt = format_solve_smt2_line("a.smt2", &SolverAnswer::Sat(model.clone()), false);
        let s_json = format_solve_smt2_line("a.smt2", &SolverAnswer::Sat(model), true);
        assert!(s_txt.contains("[REDACTED:K-INV-12]=7"), "{s_txt}");
        assert!(!s_txt.contains("tok"), "{s_txt}");
        assert!(s_json.contains("\"status\":\"sat\""), "{s_json}");
        assert!(s_json.contains("[REDACTED:K-INV-12]\":7"), "{s_json}");
        assert!(!s_json.contains("tok"), "{s_json}");

        let unk_json = format_solve_smt2_line("a.smt2", &SolverAnswer::Unknown, true);
        assert_eq!(unk_json, "{\"file\":\"a.smt2\",\"status\":\"unknown\"}");
        let to_txt = format_solve_smt2_line("a.smt2", &SolverAnswer::Timeout, false);
        assert_eq!(to_txt, "a.smt2: timeout");
        let unav = format_solve_smt2_line(
            "a.smt2",
            &SolverAnswer::Unavailable("err SRX-PQC-SK1:sec".to_owned()),
            true,
        );
        assert!(unav.contains("[REDACTED:K-INV-12]"), "{unav}");
        assert!(!unav.contains("sec"), "{unav}");
    }

    #[test]
    fn format_solve_smt2_line_deduplicates_colliding_sanitized_model_keys() {
        let mut model = std::collections::BTreeMap::new();
        model.insert("x".to_owned(), 1_i128);
        model.insert("x\u{200B}".to_owned(), 2_i128);
        model.insert("x#2".to_owned(), 99_i128);
        model.insert("SRX-PQC-SK1:a".to_owned(), 10_i128);
        model.insert("SRX-PQC-SK1:b".to_owned(), 20_i128);

        let out = format_solve_smt2_line("a.smt2", &SolverAnswer::Sat(model), true);
        assert!(out.contains("\"x\":1"), "{out}");
        assert!(out.contains("\"x#2\":99"), "{out}");
        assert!(out.contains("\"x#3\":2"), "{out}");
        assert!(out.contains("\"[REDACTED:K-INV-12]\":10"), "{out}");
        assert!(out.contains("\"[REDACTED:K-INV-12]#2\":20"), "{out}");
        assert!(!out.contains(":a"), "{out}");
        assert!(!out.contains(":b"), "{out}");
        assert_eq!(out.matches("\"x\":").count(), 1, "{out}");
        assert_eq!(out.matches("\"x#2\":").count(), 1, "{out}");
        assert_eq!(out.matches("\"x#3\":").count(), 1, "{out}");
        assert_eq!(out.matches("\"[REDACTED:K-INV-12]\":").count(), 1, "{out}");
        assert_eq!(
            out.matches("\"[REDACTED:K-INV-12]#2\":").count(),
            1,
            "{out}"
        );

        let mut long_model = std::collections::BTreeMap::new();
        let prefix = "k".repeat(MAX_STDERR_SANITIZE_BYTES + 10);
        long_model.insert(format!("{prefix}A"), 1_i128);
        long_model.insert(format!("{prefix}B"), 2_i128);
        let long_out = format_solve_smt2_line("a.smt2", &SolverAnswer::Sat(long_model), true);
        assert!(long_out.contains(" ... [truncated]\":1"), "{long_out}");
        assert!(long_out.contains(" ... [truncated]#2\":2"), "{long_out}");

        let escaped = escape_json_sanitized("a\u{007F}\u{009B}\u{202E}\u{E0100}b");
        assert_eq!(escaped, "\"a\\u007f\\u009b\\u202e\\udb40\\udd00b\"");
    }

    #[test]
    fn solve_smt2_cli_validates_flags_missing_file_and_unavailable_solver() -> Result<(), String> {
        let mk = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(run_args(&mk(&["solve-smt2"])), 2);
        assert_eq!(run_args(&mk(&["solve-smt2", "a.smt2", "--no-solver"])), 2);
        assert_eq!(run_args(&mk(&["solve-smt2", "a.smt2", "--sarif"])), 2);

        let dir = unique_temp_dir("solve-smt2");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let unsat_file = dir.join("unsat.smt2");
        let sat_file = dir.join("sat.smt2");
        fs::write(
            &unsat_file,
            "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (not (= x x)))\n(check-sat)\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            &sat_file,
            "(set-logic QF_BV)\n(declare-const x (_ BitVec 8))\n(assert (= x #x07))\n(check-sat)\n(get-model)\n",
        )
        .map_err(|e| e.to_string())?;

        let missing_solver = dir.join("no-such-solver").display().to_string();
        let unsat_str = unsat_file.display().to_string();
        let sat_str = sat_file.display().to_string();
        assert_eq!(
            run_args(&mk(&["solve-smt2", &unsat_str, "--cvc5", &missing_solver])),
            2
        );
        assert_eq!(
            run_args(&mk(&[
                "solve-smt2",
                &dir.join("missing.smt2").display().to_string(),
                "--cvc5",
                &missing_solver
            ])),
            2
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.smt2");
            symlink(&unsat_file, &link).map_err(|e| e.to_string())?;
            let link_str = link.display().to_string();
            assert_eq!(
                run_args(&mk(&["solve-smt2", &link_str, "--cvc5", &missing_solver])),
                2
            );
        }

        if let Some(solver) = detect_live_solver() {
            let solver_str = solver.display().to_string();
            assert_eq!(
                run_args(&mk(&["solve-smt2", &unsat_str, "--cvc5", &solver_str])),
                0
            );
            assert_eq!(
                run_args(&mk(&[
                    "solve-smt2",
                    &sat_str,
                    "--cvc5",
                    &solver_str,
                    "--json"
                ])),
                1
            );
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn validate_cli_path_rejects_mixed_separator_reserved_and_ads_segments() {
        for bad in [
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\leaf",
            r"dir\sub \leaf",
            r"dir\out:ads",
        ] {
            assert!(
                validate_cli_path(bad, "input").is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }
}
