//! Delegates static website verification to standalone `crates/sn-site`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn shared_tools_target_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("CARGO_TARGET_DIR")
        && !explicit.is_empty()
    {
        return PathBuf::from(explicit);
    }
    let state_root = std::env::var_os("SRX_STATE_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".local").join("state").join("srx"))
        })
        .unwrap_or_else(|| PathBuf::from(".srx-state"));
    state_root.join("tools-target").join("shulni")
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    let status = Command::new("cargo")
        .current_dir(repo_root)
        .env("CARGO_TARGET_DIR", shared_tools_target_dir())
        .args([
            "run",
            "--release",
            "--manifest-path",
            "crates/sn-site/Cargo.toml",
            "--",
            "check",
            "--repo",
            ".",
            "--verify-target",
            "website",
            "--verify-target",
            "gh-pages",
        ])
        .status()
        .map_err(|e| format!("Failed invoking sn-site: {e}"))?;
    if !status.success() {
        return Err(format!("sn-site check exited with {status}."));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Sync,
    Check,
    Help,
}

pub fn parse_sync_args(args: &[String]) -> Result<SyncMode, String> {
    let mut check = false;
    for arg in args {
        match arg.as_str() {
            "--check" => {
                if check {
                    return Err("Duplicate site sync argument: '--check'.".to_owned());
                }
                check = true;
            }
            "-h" | "--help" | "help" => return Ok(SyncMode::Help),
            other => {
                return Err(format!(
                    "Unknown site sync argument: '{}'.",
                    crate::scrub_terminal_text(other, 128, false)
                ));
            }
        }
    }
    if check {
        Ok(SyncMode::Check)
    } else {
        Ok(SyncMode::Sync)
    }
}

pub fn sync(repo_root: &Path, args: &[String]) -> Result<(), String> {
    match parse_sync_args(args)? {
        SyncMode::Help => {
            println!("Usage: cargo xtask site sync [--check]");
            println!(
                "  (default)  Sync docs and plan, verify gates, and build website plus gh-pages"
            );
            println!("  --check    Verify docs, plan, gates, and both static site targets");
            Ok(())
        }
        SyncMode::Check => {
            crate::docs::check(repo_root)?;
            crate::plan::check(repo_root)?;
            crate::gates::check(repo_root)?;
            check(repo_root)?;
            println!("OK: site sync --check passed.");
            Ok(())
        }
        SyncMode::Sync => {
            crate::docs::sync(repo_root)?;
            crate::plan::sync(repo_root)?;
            crate::docs::check(repo_root)?;
            crate::gates::check(repo_root)?;
            for (target, out, origin, base_path) in [
                ("website", "dist/website", "https://shulni.dev", "/"),
                (
                    "gh-pages",
                    "dist/gh-pages",
                    "https://tantrh.github.io",
                    "/shulni",
                ),
            ] {
                let status = Command::new("cargo")
                    .current_dir(repo_root)
                    .env("CARGO_TARGET_DIR", shared_tools_target_dir())
                    .args([
                        "run",
                        "--release",
                        "--manifest-path",
                        "crates/sn-site/Cargo.toml",
                        "--",
                        "build",
                        "--target",
                        target,
                        "--repo",
                        ".",
                        "--out",
                        out,
                        "--origin",
                        origin,
                        "--base-path",
                        base_path,
                    ])
                    .status()
                    .map_err(|e| format!("Failed invoking sn-site build ({target}): {e}"))?;
                if !status.success() {
                    return Err(format!(
                        "sn-site build --target {target} exited with {status}."
                    ));
                }
            }
            check(repo_root)?;
            println!("OK: site sync updated docs, plan, dist/website, and dist/gh-pages.");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sync_args_handles_modes_and_rejects_unknown() {
        assert_eq!(parse_sync_args(&[]), Ok(SyncMode::Sync));
        assert_eq!(
            parse_sync_args(&["--check".to_owned()]),
            Ok(SyncMode::Check)
        );
        assert_eq!(parse_sync_args(&["--help".to_owned()]), Ok(SyncMode::Help));
        assert!(parse_sync_args(&["--check".to_owned(), "--check".to_owned()]).is_err());
        assert!(parse_sync_args(&["--bogus".to_owned()]).is_err());
        let bad = parse_sync_args(&["\x1b[31m\u{202E}SRX-PQC-SK1:canary".to_owned()])
            .err()
            .unwrap_or_default();
        assert!(bad.contains("[REDACTED:K-INV-12]"), "{bad}");
        assert!(!bad.contains('\x1b'), "{bad}");
        assert!(!bad.contains('\u{202E}'), "{bad}");
        assert!(!bad.contains("canary"), "{bad}");
    }
}
