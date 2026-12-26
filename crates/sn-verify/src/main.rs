//! `sn-verify` CLI — Verify Lane V1 static checker and Verify Lane V2 `cvc5` / `emit-smt2`.

use sn_verify::{
    DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, SoundnessConfig, VerifyConfig, VerifyLane,
    emit_package_smt2, emit_source_smt2, run_differential_soundness, soundness, to_sarif_multi,
    verify_package, verify_source, write_smt2_report,
};
use srx_sn::inspect::scrub_secret_text;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MAX_SN_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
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
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn read_regular_sn_file(path: &Path) -> Result<String, String> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("input path must be a regular file, not a symlink".to_owned());
    }
    if meta.len() > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    let post = file
        .metadata()
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if !post.file_type().is_file() {
        return Err("input path must be a regular file, not a symlink".to_owned());
    }
    if post.len() > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != post.dev() || meta.ino() != post.ino() {
            return Err("input file changed identity while opening".to_owned());
        }
    }
    let mut buf = Vec::new();
    file.take(MAX_SN_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| scrub_secret_text(&format!("read failed: {e}")))?;
    if (buf.len() as u64) > MAX_SN_FILE_BYTES {
        return Err(format!("input file exceeds {MAX_SN_FILE_BYTES} byte limit"));
    }
    String::from_utf8(buf).map_err(|e| scrub_secret_text(&format!("invalid UTF-8 input: {e}")))
}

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

fn run() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "usage: sn-verify <check <file.sn> | pkg-check <sn.toml> | emit-smt2 <file.sn|sn.toml> --out-dir <dir> | soundness [--count <n>]> [--lane=v1|v2] [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--solver-samples <n>] [--no-solver] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap] [--all]"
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
    let mut no_solver = false;
    let mut soundness_count: usize = 500;
    let mut solver_samples: usize = 2;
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
            "--no-solver" => no_solver = true,
            "--count" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --count");
                    return ExitCode::from(2);
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprintln!("error: invalid --count '{val}'");
                    return ExitCode::from(2);
                };
                soundness_count = n;
            }
            "--solver-samples" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("error: missing value for --solver-samples");
                    return ExitCode::from(2);
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprintln!("error: invalid --solver-samples '{val}'");
                    return ExitCode::from(2);
                };
                solver_samples = n;
            }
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

    if cmd == "soundness" {
        if !targets.is_empty() {
            eprintln!("error: soundness does not accept positional input paths");
            return ExitCode::from(2);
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
                if rep.disagreements == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(msg) => {
                eprintln!("error: {}", scrub_secret_text(&msg));
                ExitCode::from(1)
            }
        };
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
            match read_regular_sn_file(target_path) {
                Ok(src) => emit_source_smt2(
                    &target_path.display().to_string(),
                    &src,
                    config.profile,
                    only_unknown,
                ),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::from(2);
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

    if any_failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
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
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
