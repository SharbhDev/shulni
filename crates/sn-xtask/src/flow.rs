//! Thin delegator forwarding `flow` and `agents render|check` to canonical `srx-flow`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MIN_SRX_FLOW_VERSION: (u64, u64, u64) = (0, 0, 1);

const INSTALL_HINT: &str = "Install canonical srx-flow: cargo install --path crates/srx-flow --locked --force --root ~/.local";

const fn is_invisible_or_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

fn has_unsafe_path_chars(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_control() || is_invisible_or_bidi(c))
}

fn sanitize_terminal_snippet(raw: &str) -> String {
    const MAX_CHARS: usize = 96;
    let mut out = String::new();
    for (idx, ch) in raw.chars().enumerate() {
        if idx >= MAX_CHARS {
            out.push_str("...");
            break;
        }
        if ch.is_control() || is_invisible_or_bidi(ch) {
            out.push_str(&format!("\\u{{{:04X}}}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
    !has_unsafe_path_chars(path)
        && fs::symlink_metadata(path)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        is_regular_non_symlink_file(path)
            && fs::symlink_metadata(path).is_ok_and(|m| {
                let mode = m.permissions().mode();
                (mode & 0o111) != 0 && (mode & 0o002) == 0
            })
    }
    #[cfg(not(unix))]
    {
        is_regular_non_symlink_file(path)
    }
}

fn flow_bin_name() -> &'static str {
    if cfg!(windows) {
        "srx-flow.exe"
    } else {
        "srx-flow"
    }
}

/// Resolve canonical `srx-flow` binary: `$SRX_FLOW_BIN` -> `~/.local/bin/srx-flow` -> `~/.cargo/bin/srx-flow`.
pub fn resolve_srx_flow_bin() -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    resolve_srx_flow_bin_with(env::var_os("SRX_FLOW_BIN").map(PathBuf::from), home)
}

pub fn resolve_srx_flow_bin_with(
    env_override: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Result<PathBuf, String> {
    if let Some(candidate) = env_override
        && !candidate.as_os_str().is_empty()
    {
        if candidate.is_absolute() && is_executable_file(&candidate) {
            return Ok(candidate);
        }
        return Err(format!(
            "SRX_FLOW_BIN '{}' must be an absolute regular non-symlink, non-world-writable executable. {INSTALL_HINT}",
            sanitize_terminal_snippet(&candidate.display().to_string())
        ));
    }
    if let Some(home_dir) = home {
        let bin_name = flow_bin_name();
        let local_bin = home_dir.join(".local").join("bin").join(bin_name);
        if is_executable_file(&local_bin) {
            return Ok(local_bin);
        }
        let cargo_bin = home_dir.join(".cargo").join("bin").join(bin_name);
        if is_executable_file(&cargo_bin) {
            return Ok(cargo_bin);
        }
    }
    Err(format!(
        "Canonical srx-flow binary not found. {INSTALL_HINT}"
    ))
}

/// Parse `srx-flow [v]X.Y.Z[-prerelease][+build]` into `(major, minor, patch)`.
pub fn parse_srx_flow_semver(output: &str) -> Option<(u64, u64, u64)> {
    let token = output.split_whitespace().find(|t| {
        let stripped = t.strip_prefix('v').unwrap_or(t);
        stripped.as_bytes().first().is_some_and(u8::is_ascii_digit)
    })?;
    let stripped = token.strip_prefix('v').unwrap_or(token);
    let core = stripped
        .split_once(['-', '+'])
        .map_or(stripped, |(prefix, _)| prefix);
    let mut parts = core.split('.');
    let major_s = parts.next()?;
    let minor_s = parts.next()?;
    let patch_s = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if [major_s, minor_s, patch_s]
        .iter()
        .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let major = major_s.parse::<u64>().ok()?;
    let minor = minor_s.parse::<u64>().ok()?;
    let patch = patch_s.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

fn check_version(bin: &Path) -> Result<(), String> {
    let out = Command::new(bin).arg("--version").output().map_err(|e| {
        format!(
            "Failed executing '{} --version': {e}",
            sanitize_terminal_snippet(&bin.display().to_string())
        )
    })?;
    if !out.status.success() {
        return Err(format!(
            "'{} --version' failed ({}). {INSTALL_HINT}",
            sanitize_terminal_snippet(&bin.display().to_string()),
            out.status
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(ver) = parse_srx_flow_semver(&stdout) else {
        return Err(format!(
            "Could not parse srx-flow version from '{}'. {INSTALL_HINT}",
            sanitize_terminal_snippet(stdout.trim())
        ));
    };
    if ver < MIN_SRX_FLOW_VERSION {
        return Err(format!(
            "srx-flow {}.{}.{} < required {}.{}.{}. {INSTALL_HINT}",
            ver.0,
            ver.1,
            ver.2,
            MIN_SRX_FLOW_VERSION.0,
            MIN_SRX_FLOW_VERSION.1,
            MIN_SRX_FLOW_VERSION.2
        ));
    }
    Ok(())
}

/// Return `true` only when appending `--repo <root>` is valid for the subcommand.
pub fn should_append_repo(args: &[String]) -> bool {
    let Some(first) = args.first().map(String::as_str) else {
        return false;
    };
    if matches!(
        first,
        "-h" | "--help" | "help" | "-V" | "--version" | "check-ref-tx"
    ) {
        return false;
    }
    if first == "report" && args.get(1).map(String::as_str) == Some("schema") {
        return false;
    }
    for arg in args {
        if arg == "--" {
            return false;
        }
        if matches!(
            arg.as_str(),
            "-h" | "--help" | "-V" | "--version" | "--repo"
        ) || arg.starts_with("--repo=")
        {
            return false;
        }
    }
    true
}

/// Execute canonical `srx-flow` with safe `--repo <repo_root>` forwarding.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let bin = resolve_srx_flow_bin()?;
    check_version(&bin)?;
    let mut final_args = args.to_vec();
    if should_append_repo(args) {
        final_args.push("--repo".to_owned());
        final_args.push(repo_root.to_string_lossy().into_owned());
    }
    let status = Command::new(&bin)
        .args(&final_args)
        .status()
        .map_err(|e| format!("Failed executing '{}': {e}", bin.display()))?;
    if !status.success() {
        return Err(format!(
            "srx-flow exited with status {}.",
            status.code().unwrap_or(1)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{parse_srx_flow_semver, resolve_srx_flow_bin_with, should_append_repo};
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::time::{SystemTime, UNIX_EPOCH};

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn parses_srx_flow_version_including_prerelease() {
        assert_eq!(parse_srx_flow_semver("srx-flow 0.0.1"), Some((0, 0, 1)));
        assert_eq!(parse_srx_flow_semver("srx-flow v0.2.3"), Some((0, 2, 3)));
        assert_eq!(
            parse_srx_flow_semver("srx-flow 0.1.0-alpha.1"),
            Some((0, 1, 0))
        );
        assert_eq!(
            parse_srx_flow_semver("srx-flow v1.2.3+build.9"),
            Some((1, 2, 3))
        );
        assert_eq!(parse_srx_flow_semver("srx-flow 0.1"), None);
        assert_eq!(parse_srx_flow_semver("srx-flow 0.1.2.3"), None);
        assert_eq!(parse_srx_flow_semver("srx-flow 0.1.2foo"), None);
        assert_eq!(parse_srx_flow_semver("invalid"), None);
    }

    #[test]
    fn forwards_repo_only_when_supported() {
        assert!(should_append_repo(&s(&["issue", "fetch"])));
        assert!(should_append_repo(&s(&["agents", "check"])));
        assert!(!should_append_repo(&s(&[])));
        assert!(!should_append_repo(&s(&["--help"])));
        assert!(!should_append_repo(&s(&["--version"])));
        assert!(!should_append_repo(&s(&["issue", "--help"])));
        assert!(!should_append_repo(&s(&["check-ref-tx", "prepared"])));
        assert!(!should_append_repo(&s(&["report", "schema", "bug"])));
        assert!(!should_append_repo(&s(&[
            "issue", "fetch", "--repo", "/tmp/x"
        ])));
        assert!(!should_append_repo(&s(&[
            "issue",
            "fetch",
            "--repo=/tmp/x"
        ])));
        assert!(!should_append_repo(&s(&["issue", "fetch", "--", "arg"])));
    }

    #[test]
    fn rejects_relative_and_control_char_srx_flow_bin_override() {
        let rel = std::path::PathBuf::from("./srx-flow");
        assert!(resolve_srx_flow_bin_with(Some(rel), None).is_err());
        let bad = std::path::PathBuf::from("/tmp/srx-flow\u{202E}");
        let err = match resolve_srx_flow_bin_with(Some(bad), None) {
            Err(e) => e,
            Ok(p) => panic!("expected error, got {p:?}"),
        };
        assert!(!err.contains('\u{202E}'));
        assert!(err.contains("\\u{202E}"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_override_for_srx_flow_bin() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!(
            "sn-flow-sym-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let real = dir.join("real-srx-flow");
        fs::write(&real, "#!/bin/sh\necho ok\n")?;
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755))?;
        let link = dir.join("link-srx-flow");
        symlink(&real, &link)?;

        assert!(resolve_srx_flow_bin_with(Some(real.clone()), None).is_ok());
        assert!(resolve_srx_flow_bin_with(Some(link), None).is_err());

        // World-writable binary must be rejected.
        fs::set_permissions(&real, fs::Permissions::from_mode(0o777))?;
        assert!(resolve_srx_flow_bin_with(Some(real), None).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
