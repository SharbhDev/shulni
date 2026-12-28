//! Zero-dependency wrapper invoking the excluded `crates/sn-verify` static checker.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const STDLIB_MANIFESTS: &[&str] = &[
    "stdlib/sn-base/sn.toml",
    "stdlib/sn-sys/sn.toml",
    "stdlib/sn-bridge/sn.toml",
    "stdlib/prangri-core/sn.toml",
    "stdlib/sharbh-core/sn.toml",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyBackend {
    RustDefault,
    RustExplicit,
    Shulni,
}

/// Resolves `SRX_BACKEND_SN_VERIFY` per `ADR-0009` rollback semantics.
pub fn resolve_verify_backend_from(val: Option<&str>) -> Result<VerifyBackend, String> {
    match val {
        None | Some("") => Ok(VerifyBackend::RustDefault),
        Some("rust") => Ok(VerifyBackend::RustExplicit),
        Some("sn") => Ok(VerifyBackend::Shulni),
        Some(other) => {
            let safe: String = other
                .chars()
                .take(64)
                .map(|c| {
                    if crate::is_control_or_invisible(c) {
                        '?'
                    } else {
                        c
                    }
                })
                .collect();
            Err(format!(
                "Invalid SRX_BACKEND_SN_VERIFY value '{safe}' (expected 'rust' or 'sn')."
            ))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyAction {
    Help,
    Check {
        path: PathBuf,
    },
    PkgCheck {
        path: PathBuf,
    },
    Stdlib,
    EmitSmt2 {
        path: PathBuf,
        out_dir: PathBuf,
        all: bool,
    },
    Soundness {
        count: usize,
        solver_samples: Option<usize>,
        no_solver: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyArgs {
    pub action: VerifyAction,
    pub json: bool,
    pub sarif: bool,
    pub summary: bool,
    pub cache_dir: Option<PathBuf>,
    pub strict_no_trap: bool,
    pub lane: Option<String>,
    pub cvc5: Option<PathBuf>,
    pub rlimit: Option<u64>,
    pub timeout_ms: Option<u64>,
}

pub fn print_usage() {
    println!("Usage: cargo xtask verify <subcommand> [flags]");
    println!("  check <file.sn>         Run Verify Lane V1/V2 on a single .sn file");
    println!("  pkg-check <sn.toml>     Run Verify Lane V1/V2 on a sn.toml package");
    println!("  stdlib                  Run Verify Lane V1/V2 on all 5 stdlib/ packages");
    println!("  emit-smt2 <file|sn.toml> --out-dir <dir> [--all]");
    println!("                          Export QF_BV SMT-LIB 2.6 queries (Verify Lane V2 Phase 1)");
    println!("  soundness [--count <n>] [--solver-samples <n>] [--no-solver]");
    println!(
        "                          Run batched C11+UBSan differential soundness gate (default: 500)"
    );
    println!("  --lane=v1|v2            Select verification lane (default: v1)");
    println!("  --cvc5 <path>           Path to optional out-of-process cvc5 binary");
    println!("  --rlimit <n>            Deterministic cvc5 resource limit (default: 100000)");
    println!("  --timeout-ms <ms>       Per-obligation cvc5 wall-clock timeout (default: 2000)");
    println!("  --json                  Emit K-INV-12 scrubbed JSONL lines");
    println!("  --sarif                 Emit SARIF 2.1.0 JSON report");
    println!("  --summary               Emit compact module/package summary");
    println!("  --cache-dir <dir>       Enable opt-in SHA-256 verdict cache");
    println!("  --strict-no-trap        Exit 1 if any @no_trap function is unknown or refuted");
}

const MAX_VERIFY_PATH_BYTES: usize = 4_096;

fn validate_path_flag(flag: &str, val: &str) -> Result<PathBuf, String> {
    if val.trim().is_empty()
        || val.len() > MAX_VERIFY_PATH_BYTES
        || val.starts_with('-')
        || val.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!("Invalid {flag} path value."));
    }
    Ok(PathBuf::from(val))
}

fn parse_unsigned_usize(flag: &str, val: &str) -> Result<usize, String> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid {flag} value '{val}'."));
    }
    val.parse::<usize>()
        .map_err(|_| format!("Invalid {flag} value '{val}'."))
}

fn parse_unsigned_u64(flag: &str, val: &str) -> Result<u64, String> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid {flag} value '{val}'."));
    }
    val.parse::<u64>()
        .map_err(|_| format!("Invalid {flag} value '{val}'."))
}

pub fn parse_args(args: &[String]) -> Result<VerifyArgs, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err("Missing verify subcommand (expected check, pkg-check, or stdlib).".to_owned());
    };
    if matches!(first, "-h" | "--help" | "help") {
        if args.len() > 1 {
            return Err(format!("Unexpected arguments after '{first}'."));
        }
        return Ok(VerifyArgs {
            action: VerifyAction::Help,
            json: false,
            sarif: false,
            summary: false,
            cache_dir: None,
            strict_no_trap: false,
            lane: None,
            cvc5: None,
            rlimit: None,
            timeout_ms: None,
        });
    }

    let mut json = false;
    let mut sarif = false;
    let mut summary = false;
    let mut all = false;
    let mut no_solver = false;
    let mut count: Option<usize> = None;
    let mut solver_samples: Option<usize> = None;
    let mut cache_dir: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut strict_no_trap = false;
    let mut lane: Option<String> = None;
    let mut cvc5: Option<PathBuf> = None;
    let mut rlimit: Option<u64> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut target: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                if json {
                    return Err("Duplicate --json flag.".to_owned());
                }
                json = true;
            }
            "--sarif" => {
                if sarif {
                    return Err("Duplicate --sarif flag.".to_owned());
                }
                sarif = true;
            }
            "--summary" => {
                if summary {
                    return Err("Duplicate --summary flag.".to_owned());
                }
                summary = true;
            }
            "--all" => {
                if all {
                    return Err("Duplicate --all flag.".to_owned());
                }
                all = true;
            }
            "--no-solver" => {
                if no_solver {
                    return Err("Duplicate --no-solver flag.".to_owned());
                }
                no_solver = true;
            }
            "--strict-no-trap" => {
                if strict_no_trap {
                    return Err("Duplicate --strict-no-trap flag.".to_owned());
                }
                strict_no_trap = true;
            }
            "--count" => {
                if count.is_some() {
                    return Err("Duplicate --count flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --count.".to_owned());
                };
                let n = parse_unsigned_usize("--count", val)?;
                if n == 0 {
                    return Err("--count must be >= 1.".to_owned());
                }
                count = Some(n);
            }
            "--solver-samples" => {
                if solver_samples.is_some() {
                    return Err("Duplicate --solver-samples flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --solver-samples.".to_owned());
                };
                solver_samples = Some(parse_unsigned_usize("--solver-samples", val)?);
            }
            "--lane" => {
                if lane.is_some() {
                    return Err("Duplicate --lane flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --lane.".to_owned());
                };
                if !matches!(val.as_str(), "v1" | "v2") {
                    return Err(format!("Invalid --lane value '{val}' (expected v1 or v2)."));
                }
                lane = Some(val.clone());
            }
            arg if arg.starts_with("--lane=") => {
                if lane.is_some() {
                    return Err("Duplicate --lane flag.".to_owned());
                }
                let val = &arg["--lane=".len()..];
                if !matches!(val, "v1" | "v2") {
                    return Err(format!("Invalid --lane value '{val}' (expected v1 or v2)."));
                }
                lane = Some(val.to_owned());
            }
            "--cvc5" => {
                if cvc5.is_some() {
                    return Err("Duplicate --cvc5 flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --cvc5.".to_owned());
                };
                cvc5 = Some(validate_path_flag("--cvc5", val)?);
            }
            "--rlimit" => {
                if rlimit.is_some() {
                    return Err("Duplicate --rlimit flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --rlimit.".to_owned());
                };
                let n = parse_unsigned_u64("--rlimit", val)?;
                if n == 0 {
                    return Err("Invalid --rlimit value '0' (must be > 0).".to_owned());
                }
                rlimit = Some(n);
            }
            "--timeout-ms" => {
                if timeout_ms.is_some() {
                    return Err("Duplicate --timeout-ms flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --timeout-ms.".to_owned());
                };
                let n = parse_unsigned_u64("--timeout-ms", val)?;
                if n == 0 {
                    return Err("Invalid --timeout-ms value '0' (must be > 0).".to_owned());
                }
                timeout_ms = Some(n);
            }
            "--cache-dir" => {
                if cache_dir.is_some() {
                    return Err("Duplicate --cache-dir flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --cache-dir.".to_owned());
                };
                cache_dir = Some(validate_path_flag("--cache-dir", val)?);
            }
            "--out-dir" => {
                if out_dir.is_some() {
                    return Err("Duplicate --out-dir flag.".to_owned());
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("Missing value for --out-dir.".to_owned());
                };
                out_dir = Some(validate_path_flag("--out-dir", val)?);
            }
            "-h" | "--help" => {
                if args.len() != 2 {
                    return Err("Unexpected arguments alongside --help.".to_owned());
                }
                return Ok(VerifyArgs {
                    action: VerifyAction::Help,
                    json: false,
                    sarif: false,
                    summary: false,
                    cache_dir: None,
                    strict_no_trap: false,
                    lane: None,
                    cvc5: None,
                    rlimit: None,
                    timeout_ms: None,
                });
            }
            other if other.starts_with('-') => {
                return Err(format!("Unknown verify flag: '{other}'."));
            }
            path => {
                if path.trim().is_empty()
                    || path.len() > MAX_VERIFY_PATH_BYTES
                    || path.chars().any(crate::is_control_or_invisible)
                {
                    return Err("Invalid target path argument.".to_owned());
                }
                if target.is_some() {
                    return Err(format!("Unexpected extra argument: '{path}'."));
                }
                target = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let action = match first {
        "check" | "pkg-check" | "stdlib" => {
            if out_dir.is_some() || all || count.is_some() || solver_samples.is_some() || no_solver
            {
                return Err(format!(
                    "Incompatible emit-smt2/soundness flag for 'verify {first}'."
                ));
            }
            match first {
                "check" => {
                    let Some(path) = target else {
                        return Err("Missing <file.sn> path for 'verify check'.".to_owned());
                    };
                    VerifyAction::Check { path }
                }
                "pkg-check" => {
                    let Some(path) = target else {
                        return Err("Missing <sn.toml> path for 'verify pkg-check'.".to_owned());
                    };
                    VerifyAction::PkgCheck { path }
                }
                _ => {
                    if let Some(extra) = target {
                        return Err(format!(
                            "Unexpected path argument '{}' for 'verify stdlib'.",
                            extra.display()
                        ));
                    }
                    VerifyAction::Stdlib
                }
            }
        }
        "emit-smt2" => {
            if sarif
                || summary
                || cache_dir.is_some()
                || strict_no_trap
                || lane.is_some()
                || cvc5.is_some()
                || rlimit.is_some()
                || timeout_ms.is_some()
                || count.is_some()
                || solver_samples.is_some()
                || no_solver
            {
                return Err("Incompatible flag for 'verify emit-smt2'.".to_owned());
            }
            let Some(path) = target else {
                return Err("Missing <file.sn|sn.toml> path for 'verify emit-smt2'.".to_owned());
            };
            let Some(out_dir) = out_dir else {
                return Err("Missing --out-dir <dir> for 'verify emit-smt2'.".to_owned());
            };
            VerifyAction::EmitSmt2 { path, out_dir, all }
        }
        "soundness" => {
            if sarif
                || summary
                || cache_dir.is_some()
                || strict_no_trap
                || lane.is_some()
                || out_dir.is_some()
                || all
            {
                return Err("Incompatible flag for 'verify soundness'.".to_owned());
            }
            if let Some(extra) = target {
                return Err(format!(
                    "Unexpected path argument '{}' for 'verify soundness'.",
                    extra.display()
                ));
            }
            VerifyAction::Soundness {
                count: count.unwrap_or(500),
                solver_samples,
                no_solver,
            }
        }
        other => return Err(format!("Unknown verify subcommand: '{other}'.")),
    };

    Ok(VerifyArgs {
        action,
        json,
        sarif,
        summary,
        cache_dir,
        strict_no_trap,
        lane,
        cvc5,
        rlimit,
        timeout_ms,
    })
}

fn build_sn_verify(repo_root: &Path) -> Result<PathBuf, String> {
    let manifest = repo_root.join("crates/sn-verify/Cargo.toml");
    if !manifest.is_file() {
        return Err(format!(
            "Missing sn-verify manifest at '{}'.",
            manifest.display()
        ));
    }
    let status = Command::new("cargo")
        .args(["build", "--quiet", "--manifest-path"])
        .arg(&manifest)
        .status()
        .map_err(|e| format!("Failed spawning cargo build for sn-verify: {e}"))?;
    if !status.success() {
        return Err(format!(
            "Failed building crates/sn-verify (exit {:?}).",
            status.code()
        ));
    }
    Ok(manifest)
}

fn invoke_sn_verify_multi(
    manifest: &Path,
    subcmd: &str,
    targets: &[PathBuf],
    args: &VerifyArgs,
) -> Result<bool, String> {
    let mut cmd = Command::new("cargo");
    cmd.args(["run", "--quiet", "--manifest-path"])
        .arg(manifest)
        .arg("--")
        .arg(subcmd);
    for t in targets {
        cmd.arg(t);
    }
    if args.json {
        cmd.arg("--json");
    }
    if args.sarif {
        cmd.arg("--sarif");
    }
    if args.summary {
        cmd.arg("--summary");
    }
    if let Some(dir) = &args.cache_dir {
        cmd.arg("--cache-dir").arg(dir);
    }
    if args.strict_no_trap {
        cmd.arg("--strict-no-trap");
    }
    if let Some(ref lane) = args.lane {
        cmd.arg(format!("--lane={lane}"));
    }
    if let Some(ref cvc5) = args.cvc5 {
        cmd.arg("--cvc5").arg(cvc5);
    }
    if let Some(rlimit) = args.rlimit {
        cmd.arg("--rlimit").arg(rlimit.to_string());
    }
    if let Some(timeout_ms) = args.timeout_ms {
        cmd.arg("--timeout-ms").arg(timeout_ms.to_string());
    }
    let status = cmd
        .status()
        .map_err(|e| format!("Failed spawning sn-verify: {e}"))?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        other => Err(format!("sn-verify {subcmd} failed with exit {other:?}.")),
    }
}

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn validate_env_bin_path(raw: &OsStr, label: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err(format!("{label} must not be empty."));
    }
    let Some(s) = raw.to_str() else {
        return Err(format!("{label} must be valid UTF-8."));
    };
    if s.trim().is_empty()
        || s.len() > MAX_VERIFY_PATH_BYTES
        || s.chars().any(crate::is_control_or_invisible)
    {
        return Err(format!(
            "{label} must not be whitespace-only, oversized, or contain control/invisible characters."
        ));
    }
    let p = PathBuf::from(s);
    if !is_regular_non_symlink(&p) {
        return Err(format!(
            "{label} path '{}' is not a regular non-symlink file.",
            p.display()
        ));
    }
    Ok(p)
}

fn ensure_safe_subdir(base: &Path, rel: &Path) -> Result<PathBuf, String> {
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to traverse symlink or non-directory '{}'.",
                        cur.display()
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur)
                    .map_err(|e| format!("Failed creating '{}': {e}", cur.display()))?;
            }
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    Ok(cur)
}

fn write_regular_bytes_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(format!(
            "Refusing to overwrite symlink or non-regular '{}'.",
            path.display()
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("Missing parent directory for '{}'.", path.display()))?;
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| format!("Invalid file name for '{}'.", path.display()))?;
    let tmp = parent.join(format!(".{name}.tmp.{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("Failed creating temp file '{}': {e}", tmp.display()))?;
    if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed writing '{}': {e}", tmp.display()));
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Failed renaming '{}' to '{}': {e}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}

fn resolve_srx_sn_for_probe(repo_root: &Path) -> Result<PathBuf, String> {
    if let Some(env_bin) = std::env::var_os("SRX_SN_BIN") {
        return validate_env_bin_path(&env_bin, "SRX_SN_BIN");
    }
    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    let debug_bin = repo_root.join("target/debug").join(&exe_name);
    if is_regular_non_symlink(&debug_bin) {
        return Ok(debug_bin);
    }
    let out = Command::new("cargo")
        .args(["build", "--quiet", "--manifest-path"])
        .arg(repo_root.join("Cargo.toml"))
        .args(["-p", "srx-sn", "--bin", "srx-sn"])
        .output()
        .map_err(|e| format!("Failed spawning cargo build -p srx-sn: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Failed building srx-sn (exit {:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if !is_regular_non_symlink(&debug_bin) {
        return Err(format!(
            "Built srx-sn missing or non-regular at '{}'.",
            debug_bin.display()
        ));
    }
    Ok(debug_bin)
}

fn detect_c11_cc_for_probe() -> Result<(String, bool), String> {
    if let Some(raw) = std::env::var_os("SRX_SN_CC") {
        let Some(s) = raw.to_str() else {
            return Err("SRX_SN_CC must be valid UTF-8.".to_owned());
        };
        if s.trim().is_empty()
            || s.starts_with('-')
            || s.chars().any(crate::is_control_or_invisible)
        {
            return Err("Invalid SRX_SN_CC compiler token.".to_owned());
        }
        let lower = s.to_ascii_lowercase();
        let is_msvc = lower == "cl" || lower.ends_with("cl.exe");
        return Ok((s.to_owned(), is_msvc));
    }
    if cfg!(target_env = "msvc") && Command::new("cl").output().is_ok() {
        return Ok(("cl".to_owned(), true));
    }
    for cand in ["clang", "gcc", "cc"] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Ok((cand.to_owned(), false));
        }
    }
    Err("No ISO C11 compiler found for SRX_BACKEND_SN_VERIFY=sn probe.".to_owned())
}

fn run_sn_verify_tool_probe(repo_root: &Path) -> Result<(), String> {
    let tool_manifest = repo_root.join("tools/sn-verify/sn.toml");
    let tool_lock = repo_root.join("tools/sn-verify/sn.lock");
    let tracked_h = repo_root.join("tools/sn-verify/abi/sn_verify.h");
    if !is_regular_non_symlink(&tool_manifest) {
        return Err(format!(
            "SRX_BACKEND_SN_VERIFY=sn requested, but '{}' is not yet available (ADR-0009 Phase 1).",
            tool_manifest.display()
        ));
    }
    if !is_regular_non_symlink(&tool_lock) || !is_regular_non_symlink(&tracked_h) {
        return Err("Missing tools/sn-verify/sn.lock or abi/sn_verify.h.".to_owned());
    }

    let srx_sn = resolve_srx_sn_for_probe(repo_root)?;
    let check_out = Command::new(&srx_sn)
        .args(["pkg-check", "--profile", "host", "--locked"])
        .arg(&tool_manifest)
        .output()
        .map_err(|e| format!("Failed spawning srx-sn pkg-check: {e}"))?;
    if !check_out.status.success() {
        return Err(format!(
            "tools/sn-verify pkg-check failed ({:?}): {}",
            check_out.status.code(),
            String::from_utf8_lossy(&check_out.stderr).trim()
        ));
    }

    let cache_dir = ensure_safe_subdir(repo_root, Path::new("target/sn-verify-sn"))?;
    let abi_dir = ensure_safe_subdir(&cache_dir, Path::new("abi"))?;
    let lock_bytes =
        fs::read(&tool_lock).map_err(|e| format!("Failed reading tools/sn-verify/sn.lock: {e}"))?;
    let stamp_path = cache_dir.join("sn_lock.stamp");
    let probe_bin = cache_dir.join(if cfg!(windows) {
        "sn_verify_sn_probe.exe"
    } else {
        "sn_verify_sn_probe"
    });
    let cache_hit = is_regular_non_symlink(&probe_bin)
        && is_regular_non_symlink(&stamp_path)
        && fs::read(&stamp_path).is_ok_and(|b| b == lock_bytes);

    if !cache_hit {
        let emit_out = Command::new(&srx_sn)
            .args([
                "pkg-emit-c11",
                "--profile",
                "host",
                "--trap-sink",
                "inline",
                "--locked",
                "--out-dir",
            ])
            .arg(&cache_dir)
            .arg("--abi-dir")
            .arg(&abi_dir)
            .arg(&tool_manifest)
            .output()
            .map_err(|e| format!("Failed spawning srx-sn pkg-emit-c11: {e}"))?;
        if !emit_out.status.success() {
            return Err(format!(
                "tools/sn-verify pkg-emit-c11 failed ({:?}): {}",
                emit_out.status.code(),
                String::from_utf8_lossy(&emit_out.stderr).trim()
            ));
        }
        let emitted_h = fs::read(abi_dir.join("sn_verify.h"))
            .map_err(|e| format!("Failed reading emitted sn_verify.h: {e}"))?;
        let tracked_h_bytes =
            fs::read(&tracked_h).map_err(|e| format!("Failed reading tracked sn_verify.h: {e}"))?;
        if emitted_h != tracked_h_bytes {
            return Err(
                "Tracked tools/sn-verify/abi/sn_verify.h drifted from pkg-emit-c11.".to_owned(),
            );
        }

        let driver_path = cache_dir.join("probe_driver.c");
        write_regular_bytes_nofollow(
            &driver_path,
            b"#include \"sn_verify.h\"\nint main(void) {\n    return sn_verify_tools_sn_verify_self_check() == 0u ? 0 : 1;\n}\n",
        )?;

        let (cc, is_msvc) = detect_c11_cc_for_probe()?;
        let c11_src = cache_dir.join("sn_verify.c");
        let mut cmd = Command::new(&cc);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
                .arg(format!("/I{}", abi_dir.display()))
                .arg(&c11_src)
                .arg(&driver_path)
                .arg(format!("/Fe:{}", probe_bin.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
            ])
            .arg("-I")
            .arg(&abi_dir)
            .arg(&c11_src)
            .arg(&driver_path)
            .arg("-o")
            .arg(&probe_bin);
        }
        let cc_out = cmd
            .output()
            .map_err(|e| format!("Failed compiling tools/sn-verify probe with '{cc}': {e}"))?;
        if !cc_out.status.success() {
            return Err(format!(
                "tools/sn-verify C11 probe compile failed ({:?}): {}",
                cc_out.status.code(),
                String::from_utf8_lossy(&cc_out.stderr).trim()
            ));
        }
        write_regular_bytes_nofollow(&stamp_path, &lock_bytes)?;
    }

    let run_out = Command::new(&probe_bin)
        .output()
        .map_err(|e| format!("Failed running tools/sn-verify probe: {e}"))?;
    if !run_out.status.success() {
        return Err(format!(
            "tools/sn-verify self-check failed with exit {:?}.",
            run_out.status.code()
        ));
    }
    Ok(())
}

fn invoke_sn_verify(
    manifest: &Path,
    subcmd: &str,
    target: &Path,
    args: &VerifyArgs,
) -> Result<bool, String> {
    invoke_sn_verify_multi(manifest, subcmd, &[target.to_path_buf()], args)
}

pub fn run(repo_root: &Path, raw_args: &[String]) -> Result<(), String> {
    let parsed = parse_args(raw_args)?;
    if matches!(parsed.action, VerifyAction::Help) {
        print_usage();
        return Ok(());
    }
    let env_val = std::env::var("SRX_BACKEND_SN_VERIFY").ok();
    match resolve_verify_backend_from(env_val.as_deref())? {
        VerifyBackend::RustDefault => {}
        VerifyBackend::RustExplicit => {
            eprintln!(
                "warning: SRX_BACKEND_SN_VERIFY=rust is deprecated per ADR-0009 (soak rollback override); stdout remains clean."
            );
        }
        VerifyBackend::Shulni => {
            run_sn_verify_tool_probe(repo_root)?;
        }
    }
    match &parsed.action {
        VerifyAction::Help => {
            print_usage();
            Ok(())
        }
        VerifyAction::Check { path } => {
            let manifest = build_sn_verify(repo_root)?;
            if !invoke_sn_verify(&manifest, "check", path, &parsed)? {
                return Err(format!(
                    "sn-verify reported refutations or strict @no_trap failures in '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        VerifyAction::PkgCheck { path } => {
            let manifest = build_sn_verify(repo_root)?;
            if !invoke_sn_verify(&manifest, "pkg-check", path, &parsed)? {
                return Err(format!(
                    "sn-verify reported refutations or strict @no_trap failures in '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        VerifyAction::Stdlib => {
            let manifest = build_sn_verify(repo_root)?;
            if parsed.sarif || parsed.summary || parsed.json {
                let pkg_manifests: Vec<PathBuf> = STDLIB_MANIFESTS
                    .iter()
                    .map(|rel| repo_root.join(rel))
                    .collect();
                if !invoke_sn_verify_multi(&manifest, "pkg-check", &pkg_manifests, &parsed)? {
                    return Err(
                        "sn-verify reported refutations or strict @no_trap failures across stdlib packages."
                            .to_owned(),
                    );
                }
                return Ok(());
            }
            let mut failed = Vec::new();
            for rel in STDLIB_MANIFESTS {
                if !parsed.json && !parsed.summary {
                    println!("=== {rel} ===");
                }
                let pkg_manifest = repo_root.join(rel);
                if !invoke_sn_verify(&manifest, "pkg-check", &pkg_manifest, &parsed)? {
                    failed.push(*rel);
                }
            }
            if !failed.is_empty() {
                return Err(format!(
                    "sn-verify reported refutations or strict @no_trap failures in: {}",
                    failed.join(", ")
                ));
            }
            if !parsed.json && !parsed.summary {
                println!("Verified {} stdlib packages.", STDLIB_MANIFESTS.len());
            }
            Ok(())
        }
        VerifyAction::EmitSmt2 { path, out_dir, all } => {
            let manifest = build_sn_verify(repo_root)?;
            let mut cmd = Command::new("cargo");
            cmd.args(["run", "--quiet", "--manifest-path"])
                .arg(&manifest)
                .args(["--", "emit-smt2"])
                .arg(path)
                .arg("--out-dir")
                .arg(out_dir);
            if *all {
                cmd.arg("--all");
            }
            if parsed.json {
                cmd.arg("--json");
            }
            let status = cmd
                .status()
                .map_err(|e| format!("Failed spawning sn-verify emit-smt2: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!(
                    "sn-verify emit-smt2 '{}' failed with exit {:?}.",
                    path.display(),
                    status.code()
                ))
            }
        }
        VerifyAction::Soundness {
            count,
            solver_samples,
            no_solver,
        } => {
            let manifest = build_sn_verify(repo_root)?;
            let mut cmd = Command::new("cargo");
            cmd.args(["run", "--quiet", "--manifest-path"])
                .arg(&manifest)
                .args(["--", "soundness", "--count"])
                .arg(count.to_string());
            if let Some(samples) = solver_samples {
                cmd.arg("--solver-samples").arg(samples.to_string());
            }
            if *no_solver {
                cmd.arg("--no-solver");
            }
            if let Some(ref cvc5) = parsed.cvc5 {
                cmd.arg("--cvc5").arg(cvc5);
            }
            if let Some(rlimit) = parsed.rlimit {
                cmd.arg("--rlimit").arg(rlimit.to_string());
            }
            if let Some(timeout_ms) = parsed.timeout_ms {
                cmd.arg("--timeout-ms").arg(timeout_ms.to_string());
            }
            if parsed.json {
                cmd.arg("--json");
            }
            let status = cmd
                .status()
                .map_err(|e| format!("Failed spawning sn-verify soundness: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!(
                    "sn-verify soundness failed with exit {:?}.",
                    status.code()
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{VerifyAction, parse_args};
    use std::path::PathBuf;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_check_pkg_check_stdlib_and_flags() {
        let chk = parse_args(&strs(&[
            "check",
            "foo.sn",
            "--json",
            "--cache-dir",
            ".cache",
            "--strict-no-trap",
        ]));
        assert_eq!(
            chk.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::Check {
                path: PathBuf::from("foo.sn")
            })
        );
        if let Ok(a) = chk {
            assert!(a.json);
            assert!(a.strict_no_trap);
            assert_eq!(a.cache_dir, Some(PathBuf::from(".cache")));
        }

        let pkg = parse_args(&strs(&["pkg-check", "stdlib/sn-base/sn.toml"]));
        assert_eq!(
            pkg.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::PkgCheck {
                path: PathBuf::from("stdlib/sn-base/sn.toml")
            })
        );

        let stdlib = parse_args(&strs(&["stdlib", "--json"]));
        assert_eq!(
            stdlib.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::Stdlib)
        );

        let help = parse_args(&strs(&["--help"]));
        assert_eq!(
            help.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::Help)
        );

        let smt = parse_args(&strs(&[
            "emit-smt2",
            "foo.sn",
            "--out-dir",
            "out",
            "--all",
            "--json",
        ]));
        assert_eq!(
            smt.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::EmitSmt2 {
                path: PathBuf::from("foo.sn"),
                out_dir: PathBuf::from("out"),
                all: true,
            })
        );

        let v2 = parse_args(&strs(&[
            "check",
            "foo.sn",
            "--lane=v2",
            "--cvc5",
            "/opt/cvc5",
            "--rlimit",
            "50000",
            "--timeout-ms",
            "1500",
        ]));
        if let Ok(a) = v2 {
            assert_eq!(a.lane.as_deref(), Some("v2"));
            assert_eq!(a.cvc5, Some(PathBuf::from("/opt/cvc5")));
            assert_eq!(a.rlimit, Some(50_000));
            assert_eq!(a.timeout_ms, Some(1_500));
        } else {
            panic!("expected valid v2 parse");
        }

        let rep = parse_args(&strs(&["stdlib", "--sarif", "--summary", "--json"]));
        if let Ok(a) = rep {
            assert!(a.sarif);
            assert!(a.summary);
            assert!(a.json);
        } else {
            panic!("expected valid sarif/summary parse");
        }

        let snd_default = parse_args(&strs(&["soundness"]));
        assert_eq!(
            snd_default.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::Soundness {
                count: 500,
                solver_samples: None,
                no_solver: false,
            })
        );

        let snd = parse_args(&strs(&[
            "soundness",
            "--count",
            "10000",
            "--solver-samples",
            "1",
            "--no-solver",
            "--json",
        ]));
        assert_eq!(
            snd.as_ref().ok().map(|a| &a.action),
            Some(&VerifyAction::Soundness {
                count: 10_000,
                solver_samples: Some(1),
                no_solver: true,
            })
        );
    }

    #[test]
    fn rejects_invalid_args() {
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&strs(&["check"])).is_err());
        assert!(parse_args(&strs(&["pkg-check"])).is_err());
        assert!(parse_args(&strs(&["stdlib", "extra.toml"])).is_err());
        assert!(parse_args(&strs(&["soundness", "extra.sn"])).is_err());
        assert!(parse_args(&strs(&["soundness", "--count", "0"])).is_err());
        assert!(parse_args(&strs(&["soundness", "--count", "abc"])).is_err());
        assert!(parse_args(&strs(&["soundness", "--solver-samples"])).is_err());
        assert!(parse_args(&strs(&["emit-smt2"])).is_err());
        assert!(parse_args(&strs(&["emit-smt2", "a.sn"])).is_err());
        assert!(parse_args(&strs(&["emit-smt2", "a.sn", "--out-dir"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--lane=v3"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--lane"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--rlimit", "abc"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--timeout-ms", "abc"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--bogus"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--cache-dir"])).is_err());
        assert!(parse_args(&strs(&["unknown", "a.sn"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--rlimit", "0"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--timeout-ms", "0"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--cvc5", "--json"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--cache-dir", ""])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--cache-dir", "   "])).is_err());
        let too_long = "a".repeat(super::MAX_VERIFY_PATH_BYTES + 1);
        assert!(parse_args(&strs(&["check", "a.sn", "--cache-dir", &too_long])).is_err());
        assert!(parse_args(&strs(&["check", "   "])).is_err());
        assert!(parse_args(&strs(&["check", &too_long])).is_err());
        assert!(parse_args(&strs(&["emit-smt2", "a.sn", "--out-dir", "-bad"])).is_err());
        assert!(parse_args(&strs(&["check", "a\0b.sn"])).is_err());
    }

    #[test]
    fn rejects_duplicate_incompatible_signed_and_bidi_args() {
        assert!(parse_args(&strs(&["--help", "extra"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--json", "--json"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--lane=v1", "--lane=v2"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--rlimit", "+100"])).is_err());
        assert!(parse_args(&strs(&["soundness", "--count", "+5"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--out-dir", "out"])).is_err());
        assert!(parse_args(&strs(&["emit-smt2", "a.sn", "--out-dir", "out", "--sarif"])).is_err());
        assert!(parse_args(&strs(&["soundness", "--sarif"])).is_err());
        assert!(parse_args(&strs(&["check", "bad\u{202E}.sn"])).is_err());
        assert!(parse_args(&strs(&["check", "a.sn", "--cache-dir", "dir\x1b"])).is_err());
    }

    #[test]
    fn resolves_verify_backend_override_branches() {
        use super::{VerifyBackend, resolve_verify_backend_from};
        assert_eq!(
            resolve_verify_backend_from(None),
            Ok(VerifyBackend::RustDefault)
        );
        assert_eq!(
            resolve_verify_backend_from(Some("")),
            Ok(VerifyBackend::RustDefault)
        );
        assert_eq!(
            resolve_verify_backend_from(Some("rust")),
            Ok(VerifyBackend::RustExplicit)
        );
        assert_eq!(
            resolve_verify_backend_from(Some("sn")),
            Ok(VerifyBackend::Shulni)
        );
        assert!(resolve_verify_backend_from(Some("bogus\u{202E}")).is_err());
    }

    #[test]
    fn sn_verify_probe_validates_bin_and_fails_closed_when_missing() {
        use super::{run_sn_verify_tool_probe, validate_env_bin_path};
        use std::ffi::OsStr;

        assert!(validate_env_bin_path(OsStr::new(""), "SRX_SN_BIN").is_err());
        assert!(validate_env_bin_path(OsStr::new("   "), "SRX_SN_BIN").is_err());
        let too_long = "b".repeat(super::MAX_VERIFY_PATH_BYTES + 1);
        assert!(validate_env_bin_path(OsStr::new(&too_long), "SRX_SN_BIN").is_err());
        assert!(validate_env_bin_path(OsStr::new("bad\u{202E}bin"), "SRX_SN_BIN").is_err());
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-verify-probe-miss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let res = run_sn_verify_tool_probe(&dir);
        assert!(res.is_err());
        if let Err(msg) = res {
            assert!(msg.contains("tools/sn-verify/sn.toml"), "got: {msg}");
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let _ = std::fs::create_dir_all(&dir);
            let reg = dir.join("srx-sn");
            let link = dir.join("srx-sn-link");
            let _ = std::fs::write(&reg, b"stub");
            let _ = symlink(&reg, &link);
            assert!(validate_env_bin_path(reg.as_os_str(), "SRX_SN_BIN").is_ok());
            assert!(validate_env_bin_path(link.as_os_str(), "SRX_SN_BIN").is_err());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
