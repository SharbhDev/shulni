//! `sn-verify` CLI — Verify Lane V1 static checker and Verify Lane V2 `cvc5` / `emit-smt2`.

use sn_verify::{
    DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, VerifyConfig, VerifyLane, emit_package_smt2,
    emit_source_smt2, to_sarif_multi, verify_package, verify_source, write_smt2_report,
};
use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MAX_SN_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0x1_0000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x2_0000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(target_os = "linux")]
    {
        0x0800
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, io::Error> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a regular non-symlink file",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    if !fmeta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    if fmeta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte limit"),
        ));
    }
    String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn parse_lane(raw: &str) -> Option<VerifyLane> {
    match raw {
        "v1" | "V1" => Some(VerifyLane::V1),
        "v2" | "V2" => Some(VerifyLane::V2),
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "usage: sn-verify <check <file.sn> | pkg-check <sn.toml> | emit-smt2 <file.sn|sn.toml> --out-dir <dir>> [--lane=v1|v2] [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap] [--all]"
        );
        return ExitCode::from(2);
    }

    let cmd = args[0].as_str();
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut out_dir: Option<PathBuf> = None;
    let mut json = false;
    let mut sarif = false;
    let mut summary = false;
    let mut all = false;
    let mut strict_no_trap = false;
    let mut cache_dir: Option<PathBuf> = None;
    let mut lane = VerifyLane::V1;
    let mut cvc5_path: Option<PathBuf> = None;
    let mut rlimit = DEFAULT_RLIMIT;
    let mut timeout_ms = DEFAULT_TIMEOUT_MS;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--sarif" => sarif = true,
            "--summary" => summary = true,
            "--all" => all = true,
            "--strict-no-trap" => strict_no_trap = true,
            "--lane" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --lane");
                    return ExitCode::from(2);
                };
                let Some(parsed) = parse_lane(val) else {
                    eprintln!("error: invalid --lane '{val}' (expected v1 or v2)");
                    return ExitCode::from(2);
                };
                lane = parsed;
            }
            arg if arg.starts_with("--lane=") => {
                let val = &arg["--lane=".len()..];
                let Some(parsed) = parse_lane(val) else {
                    eprintln!("error: invalid --lane '{val}' (expected v1 or v2)");
                    return ExitCode::from(2);
                };
                lane = parsed;
            }
            "--cvc5" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --cvc5");
                    return ExitCode::from(2);
                };
                cvc5_path = Some(PathBuf::from(val));
            }
            "--rlimit" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --rlimit");
                    return ExitCode::from(2);
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprintln!("error: invalid --rlimit '{val}'");
                    return ExitCode::from(2);
                };
                rlimit = n;
            }
            "--timeout-ms" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --timeout-ms");
                    return ExitCode::from(2);
                };
                let Ok(n) = val.parse::<u64>() else {
                    eprintln!("error: invalid --timeout-ms '{val}'");
                    return ExitCode::from(2);
                };
                timeout_ms = n;
            }
            "--cache-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --cache-dir");
                    return ExitCode::from(2);
                };
                cache_dir = Some(PathBuf::from(val));
            }
            "--out-dir" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --out-dir");
                    return ExitCode::from(2);
                };
                out_dir = Some(PathBuf::from(val));
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown flag '{other}'");
                return ExitCode::from(2);
            }
            path => targets.push(PathBuf::from(path)),
        }
        i += 1;
    }

    if targets.is_empty() {
        eprintln!("error: missing input path");
        return ExitCode::from(2);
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
            return ExitCode::from(2);
        }
        let target_path = &targets[0];
        let Some(dir) = out_dir else {
            eprintln!("error: missing --out-dir <dir> for emit-smt2");
            return ExitCode::from(2);
        };
        let only_unknown = !all;
        let smt_res = if target_path.file_name() == Some(OsStr::new("sn.toml")) {
            emit_package_smt2(target_path, config.profile, only_unknown)
        } else {
            match read_regular_utf8_capped(target_path, MAX_SN_FILE_BYTES) {
                Ok(src) => emit_source_smt2(
                    &target_path.display().to_string(),
                    &src,
                    config.profile,
                    only_unknown,
                ),
                Err(e) => {
                    eprintln!("error: read failed: {e}");
                    return ExitCode::from(2);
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
                eprintln!("error: {msg}");
                return ExitCode::from(2);
            }
        };
        if let Err(msg) = write_smt2_report(&report, &dir) {
            eprintln!("error: {msg}");
            return ExitCode::from(2);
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
        return ExitCode::SUCCESS;
    }

    let mut results: Vec<(String, sn_verify::ModuleVerifyReport)> =
        Vec::with_capacity(targets.len());
    let mut any_failed = false;
    for target_path in &targets {
        let report = match cmd {
            "check" => run_check(target_path, &config),
            "pkg-check" => verify_package(target_path, &config).map_err(|diags| {
                diags
                    .into_iter()
                    .map(|d| d.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            }),
            other => {
                eprintln!("error: unknown subcommand '{other}'");
                return ExitCode::from(2);
            }
        };
        let report = match report {
            Ok(r) => r,
            Err(msg) => {
                eprintln!("error: {msg}");
                return ExitCode::from(2);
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
                    println!(
                        "{} {}{tag}: {} (proved={}, refuted={}, unknown={}, cache_hit={}){}",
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

    if any_failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn run_check(path: &Path, config: &VerifyConfig) -> Result<sn_verify::ModuleVerifyReport, String> {
    let src = read_regular_utf8_capped(path, MAX_SN_FILE_BYTES)
        .map_err(|e| format!("read failed: {e}"))?;
    let label = path.display().to_string();
    verify_source(&label, &src, config).map_err(|diags| {
        diags
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("; ")
    })
}
