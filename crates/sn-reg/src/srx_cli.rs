//! Subprocess CLI bridge invoking `srx-sn pkg-check` / `pkg-lock` without linking `crates/srx-sn`.

use crate::profile::TargetProfile;
use crate::scrub;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static SRX_SN_BIN: OnceLock<PathBuf> = OnceLock::new();

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn find_workspace_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.to_path_buf());
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    for start in candidates {
        for anc in start.ancestors() {
            if is_regular_file(&anc.join("Cargo.toml"))
                && is_regular_file(&anc.join("crates/srx-sn/Cargo.toml"))
            {
                return Some(anc.to_path_buf());
            }
        }
    }
    None
}

fn resolve_srx_sn_bin() -> Result<PathBuf, String> {
    if let Some(cached) = SRX_SN_BIN.get() {
        return Ok(cached.clone());
    }
    let exe_name = format!("srx-sn{}", env::consts::EXE_SUFFIX);
    let resolved = if let Some(val) = env::var_os("SRX_SN_BIN").filter(|v| !v.is_empty()) {
        PathBuf::from(val)
    } else if let Ok(cur) = env::current_exe()
        && let Some(sibling) = cur.parent().map(|p| p.join(&exe_name))
        && is_regular_file(&sibling)
    {
        sibling
    } else if let Ok(cur) = env::current_exe()
        && let Some(parent_sib) = cur
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join(&exe_name))
        && is_regular_file(&parent_sib)
    {
        parent_sib
    } else if let Some(root) = find_workspace_root() {
        let rel = root.join("target/release").join(&exe_name);
        let dbg = root.join("target/debug").join(&exe_name);
        if is_regular_file(&rel) {
            rel
        } else if is_regular_file(&dbg) {
            dbg
        } else {
            let status = Command::new("cargo")
                .args(["build", "--manifest-path"])
                .arg(root.join("Cargo.toml"))
                .args(["-p", "srx-sn"])
                .status()
                .map_err(|e| format!("Failed invoking cargo build -p srx-sn: {e}"))?;
            if !status.success() {
                return Err("cargo build -p srx-sn failed.".to_owned());
            }
            if !is_regular_file(&dbg) {
                return Err(format!(
                    "Built srx-sn binary missing at '{}'.",
                    dbg.display()
                ));
            }
            dbg
        }
    } else {
        PathBuf::from("srx-sn")
    };
    let _ = SRX_SN_BIN.set(resolved.clone());
    Ok(resolved)
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let bin = resolve_srx_sn_bin()?;
    let output = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed spawning '{}': {e}", bin.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = scrub::scrub_secret_text(&String::from_utf8_lossy(&output.stderr));
    let stdout = scrub::scrub_secret_text(&String::from_utf8_lossy(&output.stdout));
    let detail = if !stderr.trim().is_empty() {
        stderr.trim().to_owned()
    } else {
        stdout.trim().to_owned()
    };
    Err(format!(
        "srx-sn {} failed ({:?}): {detail}",
        args.first().map(String::as_str).unwrap_or(""),
        output.status.code()
    ))
}

/// Validates a `.sn` package via `srx-sn pkg-check`.
pub fn pkg_check(
    manifest_path: &Path,
    profile: TargetProfile,
    locked: bool,
    depot_dir: Option<&Path>,
    strict_caps: bool,
) -> Result<(), String> {
    let mut args = vec![
        "pkg-check".to_owned(),
        "--profile".to_owned(),
        profile.as_str().to_owned(),
    ];
    if locked {
        args.push("--locked".to_owned());
    }
    if let Some(dir) = depot_dir {
        args.push("--depot".to_owned());
        args.push(dir.display().to_string());
    }
    if strict_caps {
        args.push("--strict-caps".to_owned());
    }
    args.push(manifest_path.display().to_string());
    run_cli(&args)
}

/// Generates or refreshes `sn.lock` next to `manifest_path` via `srx-sn pkg-lock`.
pub fn pkg_lock(manifest_path: &Path) -> Result<(), String> {
    let args = vec!["pkg-lock".to_owned(), manifest_path.display().to_string()];
    run_cli(&args)
}
