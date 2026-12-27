//! `sn-verify` CLI — Verify Lane V1 static checker and Verify Lane V2 `cvc5` / `emit-smt2`.

use sn_verify::{
    DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, SoundnessConfig, VerifyConfig, VerifyLane,
    emit_package_smt2, emit_source_smt2, read_regular_sn_file, run_differential_soundness,
    soundness, to_sarif_multi, verify_package, verify_source, write_smt2_report,
};
use srx_sn::inspect::scrub_secret_text;
use std::env;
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

/// Worker thread stack matching `srx_sn::frontend::MAX_TREE_DEPTH` (512) and
/// `crates/srx-sn/src/main.rs` so deep valid `.sn` ASTs do not overflow the default main stack.
const MAIN_STACK_BYTES: usize = 64 * 1024 * 1024;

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
    if raw.is_empty() {
        return Err(format!("empty path for {flag}"));
    }
    set_once_val(slot, PathBuf::from(raw), flag)
}

fn run() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    ExitCode::from(run_args(&args))
}

fn run_args(args: &[String]) -> u8 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "usage: sn-verify <check <file.sn> | pkg-check <sn.toml> | emit-smt2 <file.sn|sn.toml> --out-dir <dir> | soundness [--count <n>]> [--lane=v1|v2] [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--solver-samples <n>] [--no-solver] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap] [--all]"
        );
        return 2;
    }

    let cmd = args[0].as_str();
    if !matches!(cmd, "check" | "pkg-check" | "emit-smt2" | "soundness") {
        eprintln!("error: unknown subcommand '{cmd}'");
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
    let mut rlimit_opt: Option<u64> = None;
    let mut timeout_ms_opt: Option<u64> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if let Err(err) = set_once_flag(&mut json, "--json") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--sarif" => {
                if let Err(err) = set_once_flag(&mut sarif, "--sarif") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--summary" => {
                if let Err(err) = set_once_flag(&mut summary, "--summary") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--all" => {
                if let Err(err) = set_once_flag(&mut all, "--all") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--strict-no-trap" => {
                if let Err(err) = set_once_flag(&mut strict_no_trap, "--strict-no-trap") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--no-solver" => {
                if let Err(err) = set_once_flag(&mut no_solver, "--no-solver") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--count" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --count");
                    return 2;
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprintln!("error: invalid --count '{val}'");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut soundness_count_opt, n, "--count") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--solver-samples" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --solver-samples");
                    return 2;
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprintln!("error: invalid --solver-samples '{val}'");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut solver_samples_opt, n, "--solver-samples") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--lane" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --lane");
                    return 2;
                };
                let Some(parsed) = parse_lane(val) else {
                    eprintln!("error: invalid --lane '{val}' (expected v1 or v2)");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut lane_opt, parsed, "--lane") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            arg if arg.starts_with("--lane=") => {
                let val = &arg["--lane=".len()..];
                let Some(parsed) = parse_lane(val) else {
                    eprintln!("error: invalid --lane '{val}' (expected v1 or v2)");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut lane_opt, parsed, "--lane") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--cvc5" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --cvc5");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut cvc5_path, val, "--cvc5") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--rlimit" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --rlimit");
                    return 2;
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprintln!("error: invalid --rlimit '{val}'");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut rlimit_opt, n, "--rlimit") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--timeout-ms" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --timeout-ms");
                    return 2;
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprintln!("error: invalid --timeout-ms '{val}'");
                    return 2;
                };
                if let Err(err) = set_once_val(&mut timeout_ms_opt, n, "--timeout-ms") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--cache-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --cache-dir");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut cache_dir, val, "--cache-dir") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            "--out-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --out-dir");
                    return 2;
                };
                if let Err(err) = set_once_path(&mut out_dir, val, "--out-dir") {
                    eprintln!("error: {err}");
                    return 2;
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown flag '{other}'");
                return 2;
            }
            "" => {
                eprintln!("error: empty input path");
                return 2;
            }
            path => targets.push(PathBuf::from(path)),
        }
        i += 1;
    }

    if sarif && (json || summary) {
        eprintln!("error: --sarif cannot be combined with --json or --summary");
        return 2;
    }

    let soundness_count = soundness_count_opt.unwrap_or(500);
    let solver_samples = solver_samples_opt.unwrap_or(2);
    let lane = lane_opt.unwrap_or(VerifyLane::V1);
    let rlimit = rlimit_opt.unwrap_or(DEFAULT_RLIMIT);
    let timeout_ms = timeout_ms_opt.unwrap_or(DEFAULT_TIMEOUT_MS);

    if cmd == "soundness" {
        if !targets.is_empty() {
            eprintln!("error: soundness does not accept positional input paths");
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
                eprintln!("error: {}", scrub_secret_text(&msg));
                1
            }
        };
    }

    if targets.is_empty() {
        eprintln!("error: missing input path");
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
            eprintln!("error: emit-smt2 accepts exactly one input path");
            return 2;
        }
        let target_path = &targets[0];
        let Some(dir) = out_dir else {
            eprintln!("error: missing --out-dir <dir> for emit-smt2");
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
                    eprintln!("error: {msg}");
                    return 2;
                }
            }
        };
        let report = match smt_res {
            Ok(r) => r,
            Err(diags) => {
                let msg = scrub_secret_text(
                    &diags
                        .into_iter()
                        .map(|d| d.message)
                        .collect::<Vec<_>>()
                        .join("; "),
                );
                eprintln!("error: {msg}");
                return 2;
            }
        };
        if let Err(msg) = write_smt2_report(&report, &dir) {
            eprintln!("error: {msg}");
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
                dir.display(),
                report.skipped_secret_fns,
                report.skipped_unsupported_obligations
            );
        }
        return 0;
    }

    let mut results: Vec<(String, sn_verify::ModuleVerifyReport)> =
        Vec::with_capacity(targets.len());
    let mut any_failed = false;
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
                eprintln!("error: unknown subcommand '{other}'");
                return 2;
            }
        };
        let report = match report {
            Ok(r) => r,
            Err(msg) => {
                eprintln!("error: {msg}");
                return 2;
            }
        };
        if report.has_refuted() || (config.strict_no_trap && report.has_strict_no_trap_failure()) {
            any_failed = true;
        }
        results.push((target_path.display().to_string(), report));
    }

    if sarif {
        let refs: Vec<(&sn_verify::ModuleVerifyReport, &str)> = results
            .iter()
            .map(|(label, rep)| (rep, label.as_str()))
            .collect();
        println!("{}", to_sarif_multi(&refs));
    } else if summary {
        for (label, report) in &results {
            let sum = report.summary();
            if json {
                println!("{}", sum.to_json(label));
            } else {
                println!("{}", sum.to_text(label));
            }
        }
    } else {
        for (_, report) in &results {
            for f in &report.functions {
                if json {
                    println!("{}", f.to_jsonl());
                } else {
                    let tag = if f.is_no_trap { " [no_trap]" } else { "" };
                    let vac = if f.vacuous { " [vacuous]" } else { "" };
                    println!(
                        "{} {}{tag}{vac}: {} (proved={}, refuted={}, unknown={}, cache_hit={}){}",
                        f.handle,
                        f.name,
                        f.verdict.as_str(),
                        f.proved,
                        f.refuted,
                        f.unknown,
                        f.cache_hit,
                        if f.cex.is_empty() {
                            String::new()
                        } else {
                            format!(" cex={}", f.cex)
                        }
                    );
                }
            }
        }
    }

    if any_failed { 1 } else { 0 }
}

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
    }
}
