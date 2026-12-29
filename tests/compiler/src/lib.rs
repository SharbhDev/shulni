//! Shared CLI harness helpers for `tests/compiler` (`ADR-0009`).

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the repository root (`tests/compiler/../..`).
pub fn repo_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "failed locating repo root from tests/compiler".to_owned())
}

/// Resolves (or builds once) the `srx-sn` CLI binary without linking `crates/srx-sn`.
pub fn srx_sn_bin(repo_root: &Path) -> Result<PathBuf, String> {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    if let Some(cached) = BIN.get() {
        return Ok(cached.clone());
    }
    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    if let Some(env_p) = std::env::var_os("SRX_SN_BIN") {
        let p = PathBuf::from(env_p);
        if p.is_file() {
            let _ = BIN.set(p.clone());
            return Ok(p);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(profile_dir) = cur_exe.parent().and_then(Path::parent)
    {
        candidates.push(profile_dir.join(&exe_name));
    }
    candidates.push(repo_root.join("target/debug").join(&exe_name));
    candidates.push(repo_root.join("target/release").join(&exe_name));

    for cand in candidates {
        if cand.is_file() {
            let _ = BIN.set(cand.clone());
            return Ok(cand);
        }
    }

    let status = Command::new("cargo")
        .args(["build", "--manifest-path"])
        .arg(repo_root.join("Cargo.toml"))
        .args(["-p", "srx-sn"])
        .status()
        .map_err(|e| format!("failed invoking cargo build -p srx-sn: {e}"))?;
    if !status.success() {
        return Err("cargo build -p srx-sn failed".to_owned());
    }
    let built = repo_root.join("target/debug").join(&exe_name);
    if !built.is_file() {
        return Err(format!(
            "built srx-sn binary missing at {}",
            built.display()
        ));
    }
    let _ = BIN.set(built.clone());
    Ok(built)
}

/// Runs `srx-sn` with `args` and returns `(exit_code, stdout, stderr)`.
pub fn run_srx_sn_raw(bin: &Path, args: &[&str]) -> Result<(Option<i32>, String, String), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {} {:?}: {e}", bin.display(), args))?;
    Ok((
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// Runs `srx-sn` with `args`, returning stdout on exit 0 or a formatted error otherwise.
pub fn run_srx_sn(bin: &Path, args: &[&str]) -> Result<String, String> {
    let (code, stdout, stderr) = run_srx_sn_raw(bin, args)?;
    if code != Some(0) {
        return Err(format!(
            "srx-sn {args:?} failed ({code:?}):\nstdout: {stdout}\nstderr: {stderr}"
        ));
    }
    Ok(stdout)
}

/// Extracts an unsigned integer field value for `key` from `srx-sn budget` JSON output.
pub fn extract_json_usize(json: &str, key: &str) -> Result<usize, String> {
    let needle = format!("\"{key}\":");
    let start = json
        .find(&needle)
        .ok_or_else(|| format!("JSON missing key '{key}'"))?
        + needle.len();
    let rest = json[start..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if end == 0 {
        return Err(format!("JSON key '{key}' is not an unsigned integer"));
    }
    rest[..end]
        .parse::<usize>()
        .map_err(|e| format!("failed parsing JSON key '{key}': {e}"))
}

/// Detects a strict ISO C11 compiler (`(binary, is_msvc)`), honoring `SRX_SN_CC`.
pub fn detect_c11_cc() -> Option<(String, bool)> {
    if let Ok(explicit) = std::env::var("SRX_SN_CC")
        && !explicit.trim().is_empty()
    {
        let bin = explicit.trim().to_owned();
        let lower = bin.to_ascii_lowercase();
        return Some((bin, lower == "cl" || lower.ends_with("cl.exe")));
    }
    if cfg!(target_env = "msvc") && Command::new("cl").output().is_ok() {
        return Some(("cl".to_owned(), true));
    }
    for cand in ["clang", "gcc", "cc"] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Some((cand.to_owned(), false));
        }
    }
    None
}

fn parse_c_std_value(raw: Option<&str>) -> Result<&'static str, String> {
    match raw {
        None | Some("") | Some("c11") => Ok("c11"),
        Some("c23") => Ok("c23"),
        Some(other) => Err(format!(
            "Unsupported SRX_SN_C_STD '{other}' (expected 'c11' or 'c23')."
        )),
    }
}

fn selected_c_std() -> Result<&'static str, String> {
    match std::env::var("SRX_SN_C_STD") {
        Ok(val) => parse_c_std_value(Some(val.trim())),
        Err(std::env::VarError::NotPresent) => Ok("c11"),
        Err(std::env::VarError::NotUnicode(_)) => {
            Err("SRX_SN_C_STD must be valid UTF-8 ('c11' or 'c23').".to_owned())
        }
    }
}

/// Compiles and links C sources under strict ISO C11/C23 (`-pedantic-errors -Werror`, optional UBSan).
pub fn compile_and_link_c11(
    cc: &str,
    is_msvc: bool,
    cwd: &Path,
    abi_dir: &Path,
    sources: &[&Path],
    out_bin: &Path,
    enable_ubsan: bool,
) -> Result<(), String> {
    let c_std = selected_c_std()?;
    let mut cmd = Command::new(cc);
    cmd.current_dir(cwd);
    if is_msvc {
        if c_std == "c23" {
            return Err("MSVC cl.exe does not support -std=c23.".to_owned());
        }
        cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
            .arg(format!("/I{}", abi_dir.display()));
        for src in sources {
            cmd.arg(src);
        }
        cmd.arg(format!("/Fe:{}", out_bin.display()));
    } else {
        cmd.args([
            format!("-std={c_std}"),
            "-pedantic-errors".to_owned(),
            "-Wall".to_owned(),
            "-Wextra".to_owned(),
            "-Werror".to_owned(),
        ]);
        if enable_ubsan && cfg!(unix) {
            cmd.arg("-fsanitize=undefined");
        }
        cmd.arg("-I").arg(abi_dir);
        for src in sources {
            cmd.arg(src);
        }
        cmd.arg("-o").arg(out_bin);
    }
    let out = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{c_std} compile failed ({cc}):\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// Creates a unique temporary directory under `std::env::temp_dir()`.
pub fn temp_dir(label: &str) -> Result<PathBuf, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sn-compiler-tests-{label}-{}-{nanos}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| format!("create temp dir {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::parse_c_std_value;

    #[test]
    fn parse_c_std_supports_c11_c23_and_rejects_invalid() {
        assert_eq!(parse_c_std_value(None), Ok("c11"));
        assert_eq!(parse_c_std_value(Some("")), Ok("c11"));
        assert_eq!(parse_c_std_value(Some("c11")), Ok("c11"));
        assert_eq!(parse_c_std_value(Some("c23")), Ok("c23"));
        assert!(parse_c_std_value(Some("c99")).is_err());
        assert!(parse_c_std_value(Some("c++23")).is_err());
    }
}
