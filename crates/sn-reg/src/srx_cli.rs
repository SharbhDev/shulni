//! Subprocess CLI bridge invoking `srx-sn pkg-check` / `pkg-lock` without linking `crates/srx-sn`.

use crate::profile::TargetProfile;
use crate::scrub;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const MAX_CLI_ERROR_BYTES: usize = 4096;
const MAX_CLI_PATH_BYTES: usize = 4_096;

static SRX_SN_BIN: OnceLock<PathBuf> = OnceLock::new();

fn sanitize_path_display(path: &Path) -> String {
    scrub::sanitize_error_output(&path.display().to_string(), 256)
}

fn has_unsafe_path_segment(path: &Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let Some(seg) = os.to_str() else {
                return true;
            };
            if seg.split(['/', '\\']).any(|sub| {
                sub.contains(':')
                    || sub.ends_with(' ')
                    || (sub.ends_with('.') && sub != "." && sub != "..")
                    || crate::bundle::is_windows_reserved_device_name(sub)
            }) {
                return true;
            }
        }
    }
    false
}

fn validate_explicit_bin_path(raw: &OsStr) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("SRX_SN_BIN must not be empty.".to_owned());
    }
    let Some(s) = raw.to_str() else {
        return Err("SRX_SN_BIN must be valid UTF-8.".to_owned());
    };
    if s.len() > MAX_CLI_PATH_BYTES
        || s.trim().is_empty()
        || s != s.trim()
        || s.starts_with('-')
        || crate::has_control_or_invisible(s)
    {
        return Err(
            "SRX_SN_BIN exceeds max length or contains whitespace-only, untrimmed, flag-like, control, or invisible characters."
                .to_owned(),
        );
    }
    let path = PathBuf::from(s);
    if has_unsafe_path_segment(&path) {
        return Err(format!(
            "SRX_SN_BIN path '{}' contains an unsafe Windows device name, ADS colon, or trailing dot/space.",
            sanitize_path_display(&path)
        ));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::reject_symlink_dir(parent)?;
    }
    if !is_regular_file(&path) {
        return Err(format!(
            "SRX_SN_BIN path '{}' is not an existing regular file.",
            sanitize_path_display(&path)
        ));
    }
    Ok(path)
}

fn safe_cli_path_arg(path: &Path) -> Result<OsString, String> {
    if let Some(s) = path.to_str() {
        if s.trim().is_empty()
            || s != s.trim()
            || s.len() > MAX_CLI_PATH_BYTES
            || crate::has_control_or_invisible(s)
            || has_unsafe_path_segment(path)
        {
            return Err(
                "CLI path argument is empty, untrimmed, oversized, or contains disallowed characters."
                    .to_owned(),
            );
        }
        if path.is_relative() && s.starts_with('-') {
            return Ok(Path::new(".").join(path).into_os_string());
        }
    } else if path.as_os_str().is_empty() || path.as_os_str().len() > MAX_CLI_PATH_BYTES {
        return Err("CLI path argument is empty or exceeds max length.".to_owned());
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let bytes = path.as_os_str().as_bytes();
            if bytes.iter().any(|&b| b < 0x20 || b == 0x7f) {
                return Err("CLI path argument must not contain control bytes.".to_owned());
            }
            if path.is_relative() && bytes.starts_with(b"-") {
                return Ok(Path::new(".").join(path).into_os_string());
            }
        }
    }
    Ok(path.as_os_str().to_os_string())
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn is_shulni_workspace_root(dir: &Path) -> bool {
    is_regular_file(&dir.join("Cargo.toml"))
        && (is_regular_file(&dir.join("crates/srx-sn/Cargo.toml"))
            || is_regular_file(&dir.join("compiler/srx-sn/sn.toml")))
}

fn check_workspace_srx_sn_candidate(
    candidate: &Path,
    label: &str,
) -> Result<Option<PathBuf>, String> {
    if fs::symlink_metadata(candidate).is_ok() {
        if let Some(parent) = candidate.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::reject_symlink_dir(parent)?;
        }
        if !is_regular_file(candidate) {
            return Err(format!(
                "{label} srx-sn binary '{}' must be a regular non-symlink file.",
                candidate.display()
            ));
        }
        return Ok(Some(candidate.to_path_buf()));
    }
    Ok(None)
}

fn is_safe_regular_bin(path: &Path) -> bool {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .is_none_or(|p| crate::reject_symlink_dir(p).is_ok())
        && is_regular_file(path)
}

fn find_workspace_srx_sn(root: &Path, exe_name: &str) -> Result<Option<PathBuf>, String> {
    for (rel_dir, label) in [
        ("target/bootstrap", "Bootstrap"),
        ("target/release", "Release"),
        ("target/debug", "Debug"),
    ] {
        let candidate = root.join(rel_dir).join(exe_name);
        if let Some(found) = check_workspace_srx_sn_candidate(&candidate, label)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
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
            if is_shulni_workspace_root(anc) {
                return Some(anc.to_path_buf());
            }
        }
    }
    None
}

fn resolve_srx_sn_bin() -> Result<PathBuf, String> {
    if let Some(val) = env::var_os("SRX_SN_BIN") {
        return validate_explicit_bin_path(&val);
    }
    if let Some(cached) = SRX_SN_BIN.get() {
        return Ok(cached.clone());
    }
    let exe_name = format!("srx-sn{}", env::consts::EXE_SUFFIX);
    let resolved = if let Ok(cur) = env::current_exe()
        && let Some(sibling) = cur.parent().map(|p| p.join(&exe_name))
        && is_safe_regular_bin(&sibling)
    {
        sibling
    } else if let Ok(cur) = env::current_exe()
        && let Some(parent_sib) = cur
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join(&exe_name))
        && is_safe_regular_bin(&parent_sib)
    {
        parent_sib
    } else if let Some(root) = find_workspace_root() {
        if let Some(found) = find_workspace_srx_sn(&root, &exe_name)? {
            found
        } else if is_regular_file(&root.join("crates/srx-sn/Cargo.toml")) {
            let dbg = root.join("target/debug").join(&exe_name);
            let status = Command::new("cargo")
                .args(["build", "--manifest-path"])
                .arg(root.join("Cargo.toml"))
                .args(["-p", "srx-sn"])
                .status()
                .map_err(|e| format!("Failed invoking cargo build -p srx-sn: {e}"))?;
            if !status.success() {
                return Err("cargo build -p srx-sn failed.".to_owned());
            }
            if let Some(parent) = dbg.parent().filter(|p| !p.as_os_str().is_empty()) {
                crate::reject_symlink_dir(parent)?;
            }
            if !is_regular_file(&dbg) {
                return Err(format!(
                    "Built srx-sn binary missing at '{}'.",
                    dbg.display()
                ));
            }
            dbg
        } else {
            return Err(
                "srx-sn binary not found (crates/srx-sn retired per ADR-0009; set SRX_SN_BIN or place binary in target/bootstrap/srx-sn)."
                    .to_owned(),
            );
        }
    } else {
        PathBuf::from("srx-sn")
    };
    let _ = SRX_SN_BIN.set(resolved.clone());
    Ok(resolved)
}

fn run_cli(subcmd: &str, args: &[OsString]) -> Result<(), String> {
    let bin = resolve_srx_sn_bin()?;
    let output = Command::new(&bin)
        .arg(subcmd)
        .args(args)
        .output()
        .map_err(|e| format!("Failed spawning '{}': {e}", sanitize_path_display(&bin)))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = scrub::sanitize_error_output(
        &String::from_utf8_lossy(&output.stderr),
        MAX_CLI_ERROR_BYTES,
    );
    let stdout = scrub::sanitize_error_output(
        &String::from_utf8_lossy(&output.stdout),
        MAX_CLI_ERROR_BYTES,
    );
    let detail = if !stderr.is_empty() { stderr } else { stdout };
    Err(format!(
        "srx-sn {subcmd} failed ({:?}): {detail}",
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
        OsString::from("--profile"),
        OsString::from(profile.as_str()),
    ];
    if locked {
        args.push(OsString::from("--locked"));
    }
    if let Some(dir) = depot_dir {
        args.push(OsString::from("--depot"));
        args.push(safe_cli_path_arg(dir)?);
    }
    if strict_caps {
        args.push(OsString::from("--strict-caps"));
    } else {
        args.push(OsString::from("--legacy-permissive-caps"));
    }
    args.push(safe_cli_path_arg(manifest_path)?);
    run_cli("pkg-check", &args)
}

/// Generates or refreshes `sn.lock` next to `manifest_path` via `srx-sn pkg-lock`.
pub fn pkg_lock(manifest_path: &Path) -> Result<(), String> {
    let args = vec![safe_cli_path_arg(manifest_path)?];
    run_cli("pkg-lock", &args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_cli_path_arg_prefixes_leading_dash_and_rejects_disallowed_chars() -> Result<(), String>
    {
        assert_eq!(
            safe_cli_path_arg(Path::new("-flag.toml"))?,
            Path::new(".").join("-flag.toml").into_os_string()
        );
        assert_eq!(
            safe_cli_path_arg(Path::new("dir/sn.toml"))?,
            OsString::from("dir/sn.toml")
        );
        assert!(safe_cli_path_arg(Path::new("")).is_err());
        assert!(safe_cli_path_arg(Path::new("   ")).is_err());
        let oversized = "a".repeat(MAX_CLI_PATH_BYTES + 1);
        assert!(safe_cli_path_arg(Path::new(&oversized)).is_err());
        let bidi_err = safe_cli_path_arg(Path::new("bad\u{202E}sn.toml"))
            .err()
            .ok_or_else(|| "expected bidi error".to_owned())?;
        assert!(!bidi_err.contains('\u{202E}'));
        let esc_err = safe_cli_path_arg(Path::new("bad\x1bsn.toml"))
            .err()
            .ok_or_else(|| "expected esc error".to_owned())?;
        assert!(!esc_err.contains('\x1b'));
        Ok(())
    }

    #[test]
    fn validate_explicit_bin_path_checks_file_and_characters() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!(
            "sn-reg-srx-cli-{}-{}",
            std::process::id(),
            crate::next_temp_seq()
        ));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bin = dir.join("fake_srx_sn");
        fs::write(&bin, b"stub").map_err(|e| e.to_string())?;

        assert_eq!(validate_explicit_bin_path(bin.as_os_str())?, bin);
        assert!(validate_explicit_bin_path(OsStr::new("")).is_err());
        assert!(validate_explicit_bin_path(OsStr::new("   ")).is_err());
        assert!(validate_explicit_bin_path(OsStr::new("/no/such/srx-sn-bin")).is_err());
        assert!(validate_explicit_bin_path(dir.as_os_str()).is_err());
        assert!(validate_explicit_bin_path(OsStr::new("bin\u{200B}")).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn validate_explicit_bin_path_rejects_symlinks_oversized_and_non_utf8() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!(
            "sn-reg-srx-cli-hard-{}-{}",
            std::process::id(),
            crate::next_temp_seq()
        ));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bin = dir.join("fake_srx_sn");
        fs::write(&bin, b"stub").map_err(|e| e.to_string())?;

        assert!(validate_explicit_bin_path(OsStr::new("bin\u{3164}")).is_err());
        let oversized = "a".repeat(MAX_CLI_PATH_BYTES + 1);
        assert!(validate_explicit_bin_path(OsStr::new(&oversized)).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            use std::os::unix::fs::symlink;

            let link = dir.join("link_srx_sn");
            symlink(&bin, &link).map_err(|e| e.to_string())?;
            assert!(validate_explicit_bin_path(link.as_os_str()).is_err());

            let link_dir = dir.join("link_dir");
            symlink(&dir, &link_dir).map_err(|e| e.to_string())?;
            assert!(validate_explicit_bin_path(link_dir.join("fake_srx_sn").as_os_str()).is_err());

            let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
            assert!(validate_explicit_bin_path(non_utf8.as_os_str()).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn find_workspace_srx_sn_prefers_bootstrap_in_retired_root_and_rejects_symlinks()
    -> Result<(), String> {
        let root = std::env::temp_dir().join(format!(
            "sn-reg-bootstrap-root-{}-{}",
            std::process::id(),
            crate::next_temp_seq()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("compiler/srx-sn")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("target/bootstrap")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("target/release")).map_err(|e| e.to_string())?;
        fs::write(root.join("Cargo.toml"), "[workspace]\n").map_err(|e| e.to_string())?;
        fs::write(root.join("compiler/srx-sn/sn.toml"), "[package]\n")
            .map_err(|e| e.to_string())?;
        assert!(is_shulni_workspace_root(&root));

        let boot_bin = root.join("target/bootstrap/srx-sn");
        let rel_bin = root.join("target/release/srx-sn");
        fs::write(&boot_bin, b"boot").map_err(|e| e.to_string())?;
        fs::write(&rel_bin, b"rel").map_err(|e| e.to_string())?;
        assert_eq!(
            find_workspace_srx_sn(&root, "srx-sn")?,
            Some(boot_bin.clone())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::remove_file(&boot_bin).map_err(|e| e.to_string())?;
            symlink(&rel_bin, &boot_bin).map_err(|e| e.to_string())?;
            assert!(find_workspace_srx_sn(&root, "srx-sn").is_err());
        }

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn find_workspace_srx_sn_rejects_symlink_release_debug_and_symlink_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!(
            "sn-reg-cand-sym-{}-{}",
            std::process::id(),
            crate::next_temp_seq()
        ));
        let _ = fs::remove_dir_all(&root);
        let outside = root.join("outside");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        let outside_bin = outside.join("srx-sn");
        fs::write(&outside_bin, b"ext").map_err(|e| e.to_string())?;

        // Symlinked target/release/srx-sn binary.
        fs::create_dir_all(root.join("target/release")).map_err(|e| e.to_string())?;
        symlink(&outside_bin, root.join("target/release/srx-sn")).map_err(|e| e.to_string())?;
        assert!(find_workspace_srx_sn(&root, "srx-sn").is_err());

        // Symlinked target/debug/srx-sn binary.
        fs::remove_file(root.join("target/release/srx-sn")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("target/debug")).map_err(|e| e.to_string())?;
        symlink(&outside_bin, root.join("target/debug/srx-sn")).map_err(|e| e.to_string())?;
        assert!(find_workspace_srx_sn(&root, "srx-sn").is_err());

        // Symlinked target/release directory.
        fs::remove_file(root.join("target/debug/srx-sn")).map_err(|e| e.to_string())?;
        fs::remove_dir(root.join("target/release")).map_err(|e| e.to_string())?;
        symlink(&outside, root.join("target/release")).map_err(|e| e.to_string())?;
        assert!(find_workspace_srx_sn(&root, "srx-sn").is_err());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn explicit_bin_and_cli_path_reject_untrimmed_reserved_ads_mixed_separators_and_scrub_secrets()
    {
        for bad in [
            " /tmp/srx-sn",
            "/tmp/srx-sn ",
            "-srx-sn",
            "dir/CON",
            "dir/COM0",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /bin",
            r"dir\CON",
            r"dir\COM0",
            r"dir\out.\bin",
            r"dir\sub \bin",
            r"dir\out:ads",
        ] {
            assert!(
                validate_explicit_bin_path(OsStr::new(bad)).is_err(),
                "expected validate_explicit_bin_path rejection for {bad:?}"
            );
        }

        let err = validate_explicit_bin_path(OsStr::new("/nonexistent/SRX-SECRET:reg_cli_canary"))
            .err()
            .unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(!err.contains("reg_cli_canary"), "leaked secret: {err}");

        for bad in [
            " dir/sn.toml",
            "dir/sn.toml ",
            "dir/CON.toml",
            "dir/out:ads",
            "dir/out.",
            "dir/sub /sn.toml",
            r"dir\CON.toml",
            r"dir\COM0",
            r"dir\out.\sn.toml",
            r"dir\sub \sn.toml",
            r"dir\out:ads",
        ] {
            assert!(
                safe_cli_path_arg(Path::new(bad)).is_err(),
                "expected safe_cli_path_arg rejection for {bad:?}"
            );
        }
    }
}
