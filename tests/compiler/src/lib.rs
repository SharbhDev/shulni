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

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn check_regular_candidate_nofollow(path: &Path, label: &str) -> Result<Option<PathBuf>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "{label} '{}' must be a regular non-symlink file.",
                    path.display()
                ));
            }
            Ok(Some(path.to_path_buf()))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("failed inspecting '{}': {err}", path.display())),
    }
}

fn resolve_srx_sn_candidate(
    repo_root: &Path,
    env_bin: Option<&std::ffi::OsStr>,
    cur_exe: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if let Some(raw) = env_bin {
        if raw.is_empty() {
            return Err("SRX_SN_BIN must not be empty".to_owned());
        }
        let Some(s) = raw.to_str() else {
            return Err("SRX_SN_BIN must be valid UTF-8".to_owned());
        };
        if s.trim().is_empty() || s.chars().any(char::is_control) {
            return Err("SRX_SN_BIN must not be blank or contain control characters".to_owned());
        }
        let p = PathBuf::from(s);
        return match check_regular_candidate_nofollow(&p, "SRX_SN_BIN")? {
            Some(found) => Ok(Some(found)),
            None => Err(format!(
                "SRX_SN_BIN '{}' is not an existing regular file",
                p.display()
            )),
        };
    }

    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    if let Some(found) = check_regular_candidate_nofollow(
        &repo_root.join("target/bootstrap").join(&exe_name),
        "Bootstrap srx-sn",
    )? {
        return Ok(Some(found));
    }
    if let Some(exe) = cur_exe
        && let Some(profile_dir) = exe.parent().and_then(Path::parent)
        && let Some(found) =
            check_regular_candidate_nofollow(&profile_dir.join(&exe_name), "Sibling srx-sn")?
    {
        return Ok(Some(found));
    }
    for (dir, label) in [
        ("target/debug", "Debug srx-sn"),
        ("target/release", "Release srx-sn"),
    ] {
        if let Some(found) =
            check_regular_candidate_nofollow(&repo_root.join(dir).join(&exe_name), label)?
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Resolves (or builds once) the `srx-sn` CLI binary without linking `crates/srx-sn`.
pub fn srx_sn_bin(repo_root: &Path) -> Result<PathBuf, String> {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    let env_bin = std::env::var_os("SRX_SN_BIN");
    if env_bin.is_some() {
        return resolve_srx_sn_candidate(repo_root, env_bin.as_deref(), None)?
            .ok_or_else(|| "SRX_SN_BIN resolution failed".to_owned());
    }
    if let Some(cached) = BIN.get() {
        return Ok(cached.clone());
    }
    let cur_exe = std::env::current_exe().ok();
    if let Some(found) = resolve_srx_sn_candidate(repo_root, None, cur_exe.as_deref())? {
        let _ = BIN.set(found.clone());
        return Ok(found);
    }
    if !is_regular_non_symlink(&repo_root.join("crates/srx-sn/Cargo.toml")) {
        return Err(
            "srx-sn binary not found (crates/srx-sn retired per ADR-0009; set SRX_SN_BIN or build target/bootstrap/srx-sn via `cargo xtask compiler build`)."
                .to_owned(),
        );
    }

    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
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
    if !is_regular_non_symlink(&built) {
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

    #[test]
    fn resolve_srx_sn_candidate_prefers_bootstrap_validates_env_and_rejects_symlinks()
    -> Result<(), String> {
        let root = super::temp_dir("resolve-bin")?;
        let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
        let dbg = root.join("target/debug").join(&exe_name);
        let boot = root.join("target/bootstrap").join(&exe_name);
        std::fs::create_dir_all(root.join("target/debug")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("target/bootstrap")).map_err(|e| e.to_string())?;
        std::fs::write(&dbg, b"dbg").map_err(|e| e.to_string())?;

        assert!(super::resolve_srx_sn_candidate(&root, Some("".as_ref()), None).is_err());
        assert!(
            super::resolve_srx_sn_candidate(&root, Some(root.join("missing").as_os_str()), None)
                .is_err()
        );
        assert_eq!(
            super::resolve_srx_sn_candidate(&root, Some(dbg.as_os_str()), None)?,
            Some(dbg.clone())
        );
        assert_eq!(
            super::resolve_srx_sn_candidate(&root, None, None)?,
            Some(dbg.clone())
        );
        std::fs::write(&boot, b"boot").map_err(|e| e.to_string())?;
        assert_eq!(
            super::resolve_srx_sn_candidate(&root, None, None)?,
            Some(boot.clone())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            std::fs::remove_file(&boot).map_err(|e| e.to_string())?;
            symlink(&dbg, &boot).map_err(|e| e.to_string())?;
            assert!(super::resolve_srx_sn_candidate(&root, None, None).is_err());
            assert!(super::resolve_srx_sn_candidate(&root, Some(boot.as_os_str()), None).is_err());
        }

        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }
}
