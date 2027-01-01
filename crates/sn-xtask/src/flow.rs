//! Thin delegator forwarding `flow` and `agents render|check` to canonical `srx-flow`.

use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const MIN_SRX_FLOW_VERSION: (u64, u64, u64) = (0, 0, 1);

const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_VERSION_STDOUT_BYTES: usize = 8 * 1024;
const MAX_ERROR_SNIPPET_CHARS: usize = 96;

#[cfg(windows)]
const SRX_FLOW_BIN_NAME: &str = "srx-flow.exe";
#[cfg(not(windows))]
const SRX_FLOW_BIN_NAME: &str = "srx-flow";

const INSTALL_HINT: &str = "Install canonical srx-flow: cargo install --path tools/srx-flow --locked --force --root ~/.local";

const VALUE_FLAGS: &[&str] = &[
    "--body",
    "--body-file",
    "--summary",
    "--target-repo",
    "--repo",
    "--file",
    "--owner",
    "--base",
    "--target",
    "--assignee",
    "--commit",
    "--class",
    "--surface",
    "--crate",
    "--profile",
    "--offline-out",
    "--confirm-body-sha256",
    "--head-sha",
    "--event",
    "--issue",
    "--label",
    "--type",
    "--verify-cmd",
    "--max-batch",
    "--max-bisect-depth",
    "--max-age-hours",
    "--stale-hours",
    "--max-diff-bytes",
    "--runtime",
    "--session",
    "--wait",
    "--ref",
    "--mode",
];

fn is_unsafe_control_or_bidi(c: char) -> bool {
    crate::is_control_or_invisible(c)
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn has_unsafe_path_chars(path: &Path) -> bool {
    path.to_string_lossy()
        .chars()
        .any(is_unsafe_control_or_bidi)
}

fn sanitize_terminal_snippet(raw: &str, max_chars: usize) -> String {
    let max_scan = max_chars.saturating_mul(16).max(4_096);
    let scrubbed = crate::scrub_terminal_text(raw, max_scan, false);
    let source = if scrubbed.contains("[REDACTED:K-INV-12]") {
        scrubbed.as_str()
    } else {
        raw
    };
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for c in source.chars() {
        let piece = if is_unsafe_control_or_bidi(c) {
            format!("\\u{{{:04X}}}", c as u32)
        } else {
            c.to_string()
        };
        let piece_len = piece.chars().count();
        if count + piece_len > max_chars {
            truncated = true;
            break;
        }
        out.push_str(&piece);
        count += piece_len;
    }
    if truncated {
        out.push_str("...");
    }
    out
}

fn is_executable_file(path: &Path) -> bool {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty()
                || ancestor.parent().is_none()
                || is_system_root_symlink(ancestor)
            {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(ancestor) else {
                return false;
            };
            if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return false;
            }
        }
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    let is_regular = !crate::is_symlink_or_reparse(&meta) && meta.file_type().is_file();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        is_regular && (mode & 0o111) != 0 && (mode & 0o022) == 0
    }
    #[cfg(not(unix))]
    {
        is_regular
    }
}

fn invalid_override_error(candidate: &Path) -> String {
    let shown = sanitize_terminal_snippet(&candidate.to_string_lossy(), MAX_ERROR_SNIPPET_CHARS);
    #[cfg(unix)]
    {
        format!(
            "SRX_FLOW_BIN '{shown}' must point to a regular executable file (no symlink, group-writable, or world-writable mode). {INSTALL_HINT}"
        )
    }
    #[cfg(not(unix))]
    {
        format!(
            "SRX_FLOW_BIN '{shown}' must point to a regular executable file (no symlink). {INSTALL_HINT}"
        )
    }
}

/// Resolve canonical `srx-flow` binary from `$SRX_FLOW_BIN`, `~/.local/bin/srx-flow`, or `~/.cargo/bin/srx-flow`.
/// On Windows, also check `USERPROFILE` and `srx-flow.exe`.
pub fn resolve_srx_flow_bin() -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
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
        let shown =
            sanitize_terminal_snippet(&candidate.to_string_lossy(), MAX_ERROR_SNIPPET_CHARS);
        if has_unsafe_path_chars(&candidate) {
            return Err(format!(
                "SRX_FLOW_BIN '{shown}' contains unsafe control characters. {INSTALL_HINT}"
            ));
        }
        if !candidate.is_absolute() {
            return Err(format!(
                "SRX_FLOW_BIN '{shown}' must be an absolute path. {INSTALL_HINT}"
            ));
        }
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
        return Err(invalid_override_error(&candidate));
    }
    if let Some(home_dir) = home
        && !home_dir.as_os_str().is_empty()
        && home_dir.is_absolute()
        && !has_unsafe_path_chars(&home_dir)
    {
        let local_bin = home_dir.join(".local").join("bin").join(SRX_FLOW_BIN_NAME);
        if is_executable_file(&local_bin) {
            return Ok(local_bin);
        }
        let cargo_bin = home_dir.join(".cargo").join("bin").join(SRX_FLOW_BIN_NAME);
        if is_executable_file(&cargo_bin) {
            return Ok(cargo_bin);
        }
    }
    Err(format!(
        "Canonical srx-flow binary not found. {INSTALL_HINT}"
    ))
}

fn parse_strict_semver_token(token: &str) -> Option<(u64, u64, u64)> {
    let trimmed = token.strip_prefix('v').unwrap_or(token);
    if trimmed.is_empty() {
        return None;
    }
    let suffix_start = trimmed.find(['-', '+']);
    let (core, suffix) = match suffix_start {
        Some(idx) => (&trimmed[..idx], Some(&trimmed[idx..])),
        None => (trimmed, None),
    };
    if let Some(mut rest) = suffix {
        if let Some(pre_and_build) = rest.strip_prefix('-') {
            let (pre, build_opt) = match pre_and_build.find('+') {
                Some(idx) => (&pre_and_build[..idx], Some(&pre_and_build[idx + 1..])),
                None => (pre_and_build, None),
            };
            if pre.is_empty()
                || !pre.split('.').all(|id| {
                    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return None;
            }
            if let Some(build) = build_opt
                && (build.is_empty()
                    || !build.split('.').all(|id| {
                        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    }))
            {
                return None;
            }
        } else {
            let build = rest.strip_prefix('+')?;
            if build.is_empty()
                || !build.split('.').all(|id| {
                    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return None;
            }
        }
        rest = "";
        let _ = rest;
    }
    let mut parts = core.split('.');
    let major_s = parts.next()?;
    let minor_s = parts.next()?;
    let patch_s = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if major_s.is_empty() || minor_s.is_empty() || patch_s.is_empty() {
        return None;
    }
    if !major_s.bytes().all(|b| b.is_ascii_digit())
        || !minor_s.bytes().all(|b| b.is_ascii_digit())
        || !patch_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if (major_s.len() > 1 && major_s.starts_with('0'))
        || (minor_s.len() > 1 && minor_s.starts_with('0'))
        || (patch_s.len() > 1 && patch_s.starts_with('0'))
    {
        return None;
    }
    let major = major_s.parse::<u64>().ok()?;
    let minor = minor_s.parse::<u64>().ok()?;
    let patch = patch_s.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Parse strict `[v]X.Y.Z[-pre][+build]` from `srx-flow --version` output.
pub fn parse_srx_flow_semver(output: &str) -> Option<(u64, u64, u64)> {
    output
        .split_whitespace()
        .find_map(parse_strict_semver_token)
}

fn read_stdout_capped(mut pipe: impl Read, max_bytes: usize) -> Result<Vec<u8>, String> {
    let cap = max_bytes.saturating_add(1);
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < cap {
        let want = chunk.len().min(cap - buf.len());
        match pipe.read(&mut chunk[..want]) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(buf)
}

pub fn check_version_with_limits(
    bin: &Path,
    timeout: Duration,
    max_bytes: usize,
) -> Result<(), String> {
    let bin_shown = sanitize_terminal_snippet(&bin.to_string_lossy(), MAX_ERROR_SNIPPET_CHARS);
    let mut child = Command::new(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot run '{bin_shown} --version': {e}."))?;
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| format!("Cannot capture '{bin_shown} --version' stdout. {INSTALL_HINT}"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let res = read_stdout_capped(stdout_pipe, max_bytes);
        let _ = tx.send(res);
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "Command '{bin_shown} --version' timed out after {}s. {INSTALL_HINT}",
                        timeout.as_secs().max(1)
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Cannot wait for '{bin_shown} --version': {e}."));
            }
        }
    };

    let remaining = deadline.saturating_duration_since(Instant::now());
    let raw = match rx.recv_timeout(remaining) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(e)) => {
            return Err(format!(
                "Cannot read '{bin_shown} --version' stdout: {e}. {INSTALL_HINT}"
            ));
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return Err(format!(
                "Command '{bin_shown} --version' timed out after {}s. {INSTALL_HINT}",
                timeout.as_secs().max(1)
            ));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(format!(
                "Reader thread stopped for '{bin_shown} --version'. {INSTALL_HINT}"
            ));
        }
    };

    if raw.len() > max_bytes {
        return Err(format!(
            "Output of '{bin_shown} --version' exceeded {max_bytes} byte limit. {INSTALL_HINT}"
        ));
    }
    if !status.success() {
        return Err(format!(
            "Command '{bin_shown} --version' failed ({status}). {INSTALL_HINT}"
        ));
    }
    let stdout = String::from_utf8_lossy(&raw);
    let Some(ver) = parse_srx_flow_semver(&stdout) else {
        let shown = sanitize_terminal_snippet(stdout.trim(), MAX_ERROR_SNIPPET_CHARS);
        return Err(format!(
            "Cannot parse srx-flow version from '{shown}'. {INSTALL_HINT}"
        ));
    };
    if ver < MIN_SRX_FLOW_VERSION {
        return Err(format!(
            "srx-flow {}.{}.{} is below required {}.{}.{}. {INSTALL_HINT}",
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

fn check_version(bin: &Path) -> Result<(), String> {
    check_version_with_limits(bin, VERSION_CHECK_TIMEOUT, MAX_VERSION_STDOUT_BYTES)
}

/// Return `true` only when appending `--repo <root>` is valid for the subcommand.
pub fn should_append_repo(args: &[String]) -> bool {
    let Some(first) = args.first().map(String::as_str) else {
        return false;
    };
    if matches!(
        first,
        "-h" | "--help" | "help" | "-V" | "--version" | "check-ref-tx" | "cargo" | "xtask"
    ) {
        return false;
    }
    if first == "report" && args.get(1).map(String::as_str) == Some("schema") {
        return false;
    }
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        let s = arg.as_str();
        if s == "--" || s == "--repo" || s.starts_with("--repo=") {
            return false;
        }
        if matches!(s, "-h" | "--help" | "-V" | "--version") {
            return false;
        }
        if VALUE_FLAGS.contains(&s) {
            skip_next = true;
        }
    }
    true
}

/// Execute canonical `srx-flow` with safe `--repo <repo_root>` forwarding.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    if has_unsafe_path_chars(repo_root) {
        return Err("Repository root contains unsafe control or invisible characters.".to_owned());
    }
    let bin = resolve_srx_flow_bin()?;
    check_version(&bin)?;
    let mut final_args = args.to_vec();
    if should_append_repo(args) {
        final_args.push("--repo".to_owned());
        final_args.push(repo_root.to_string_lossy().into_owned());
    }
    let bin_shown = sanitize_terminal_snippet(&bin.to_string_lossy(), MAX_ERROR_SNIPPET_CHARS);
    let status = Command::new(&bin)
        .args(&final_args)
        .status()
        .map_err(|e| format!("Cannot run '{bin_shown}': {e}."))?;
    if !status.success() {
        // Keep the child exit code. The `/fix` door branches on `issue validate-intake` exit codes.
        let code = status.code().unwrap_or(1);
        eprintln!("ERROR: srx-flow exited with status {code}.");
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        parse_srx_flow_semver, resolve_srx_flow_bin_with, sanitize_terminal_snippet,
        should_append_repo,
    };
    use std::path::PathBuf;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn parses_strict_srx_flow_semver() {
        assert_eq!(parse_srx_flow_semver("srx-flow 0.0.1"), Some((0, 0, 1)));
        assert_eq!(parse_srx_flow_semver("srx-flow v0.1.0"), Some((0, 1, 0)));
        assert_eq!(
            parse_srx_flow_semver("srx-flow 0.1.0-alpha.1+build.7"),
            Some((0, 1, 0))
        );
        assert_eq!(parse_srx_flow_semver("prefix2 0.2.3"), Some((0, 2, 3)));
        for bad in [
            "0.1", "0.1.2.3", "0.1.2foo", "0.1.2-", "0.1.2+", "0.1.2-+x", "0.1.2-a+", "vv0.1.0",
            "01.0.0", "0.01.0", "0.0.01", "invalid",
        ] {
            assert_eq!(parse_srx_flow_semver(bad), None, "expected None for {bad}");
        }
    }

    #[test]
    fn forwards_repo_only_when_supported() {
        assert!(should_append_repo(&s(&["issue", "fetch"])));
        assert!(should_append_repo(&s(&["agents", "check"])));
        assert!(should_append_repo(&s(&[
            "issue", "comment", "1", "--body", "--help"
        ])));
        assert!(!should_append_repo(&s(&[])));
        assert!(!should_append_repo(&s(&["--help"])));
        assert!(!should_append_repo(&s(&["--version"])));
        assert!(!should_append_repo(&s(&["issue", "--help"])));
        assert!(!should_append_repo(&s(&["check-ref-tx", "prepared"])));
        assert!(!should_append_repo(&s(&["cargo", "check"])));
        assert!(!should_append_repo(&s(&["xtask", "docs", "check"])));
        assert!(!should_append_repo(&s(&["report", "schema", "bug"])));
        assert!(!should_append_repo(&s(&[
            "issue", "fetch", "--repo", "/tmp/x"
        ])));
        assert!(!should_append_repo(&s(&[
            "issue",
            "fetch",
            "--repo=/tmp/x",
        ])));
        assert!(!should_append_repo(&s(&["issue", "fetch", "--", "arg"])));
    }

    #[test]
    fn sanitizes_control_bidi_and_truncates_snippets() {
        let dirty = "ok\u{202E}\x1b[31m\u{3164}\u{00AD}";
        let clean = sanitize_terminal_snippet(dirty, 96);
        assert!(!clean.contains('\u{202E}'));
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\u{3164}'));
        assert!(!clean.contains('\u{00AD}'));
        assert!(clean.contains("\\u{202E}"));
        assert!(clean.contains("\\u{001B}"));
        assert!(clean.contains("\\u{3164}"));
        assert!(clean.contains("\\u{00AD}"));

        let long = "x".repeat(120);
        let trunc = sanitize_terminal_snippet(&long, 96);
        assert_eq!(trunc.chars().count(), 99);
        assert!(trunc.ends_with("..."));

        for (sample, leak) in [
            ("SRX-PQC-SK1:flow_canary", "flow_canary"),
            ("SRX-PQC-\x1b[31mSK1:flow_split", "flow_split"),
            ("\u{009B}SRX-PQC-SK1:flow_csi", "flow_csi"),
            ("Authorization: Bearer Bearer flow_jwt", "flow_jwt"),
        ] {
            let clean = sanitize_terminal_snippet(sample, 96);
            assert!(
                clean.contains("[REDACTED:K-INV-12]") && !clean.contains(leak),
                "expected secret redaction for {sample:?}, got {clean:?}"
            );
        }
    }

    #[test]
    fn rejects_relative_and_empty_home_paths() {
        let rel = PathBuf::from("./srx-flow");
        assert!(resolve_srx_flow_bin_with(Some(rel), None).is_err());
        assert!(resolve_srx_flow_bin_with(None, Some(PathBuf::from(""))).is_err());
        assert!(resolve_srx_flow_bin_with(None, Some(PathBuf::from("."))).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn validates_executable_modes_symlinks_home_and_bidi_filename()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "sn-flow-sym-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let real = dir.join("real-srx-flow");
        fs::write(&real, "#!/bin/sh\necho srx-flow 0.0.1\n")?;
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755))?;
        let link = dir.join("link-srx-flow");
        symlink(&real, &link)?;

        assert!(resolve_srx_flow_bin_with(Some(real.clone()), None).is_ok());
        assert!(resolve_srx_flow_bin_with(Some(link), None).is_err());

        // Reject binary under a symlinked parent directory.
        let link_dir = dir.join("link_parent");
        let real_parent = dir.join("real_parent");
        fs::create_dir_all(&real_parent)?;
        let nested_bin = real_parent.join("srx-flow");
        fs::write(&nested_bin, "#!/bin/sh\necho srx-flow 0.0.1\n")?;
        fs::set_permissions(&nested_bin, fs::Permissions::from_mode(0o755))?;
        symlink(&real_parent, &link_dir)?;
        assert!(resolve_srx_flow_bin_with(Some(link_dir.join("srx-flow")), None).is_err());
        assert!(
            resolve_srx_flow_bin_with(Some(PathBuf::from("/tmp/x\u{3164}")), None)
                .is_err_and(|e| e.contains("unsafe control characters"))
        );

        // Reject an existing executable whose path contains an invisible BiDi control.
        let short_dir = std::env::temp_dir().join(format!("sf{}", std::process::id()));
        fs::create_dir_all(&short_dir)?;
        let bidi_path = short_dir.join("x\u{202E}");
        fs::write(&bidi_path, "#!/bin/sh\necho srx-flow 0.0.1\n")?;
        fs::set_permissions(&bidi_path, fs::Permissions::from_mode(0o755))?;
        let err = match resolve_srx_flow_bin_with(Some(bidi_path), None) {
            Err(e) => e,
            Ok(p) => panic!("expected error, got {p:?}"),
        };
        let _ = fs::remove_dir_all(&short_dir);
        assert!(err.contains("unsafe control characters"));
        assert!(!err.contains('\u{202E}'));
        assert!(err.contains("\\u{202E}"));

        // Reject group-writable and world-writable binaries.
        fs::set_permissions(&real, fs::Permissions::from_mode(0o775))?;
        assert!(resolve_srx_flow_bin_with(Some(real.clone()), None).is_err());
        fs::set_permissions(&real, fs::Permissions::from_mode(0o777))?;
        assert!(resolve_srx_flow_bin_with(Some(real), None).is_err());

        // Resolve from HOME/.local/bin and HOME/.cargo/bin.
        let local_dir = dir.join(".local/bin");
        fs::create_dir_all(&local_dir)?;
        let local_bin = local_dir.join("srx-flow");
        fs::write(&local_bin, "#!/bin/sh\necho srx-flow 0.0.1\n")?;
        fs::set_permissions(&local_bin, fs::Permissions::from_mode(0o755))?;
        assert_eq!(
            resolve_srx_flow_bin_with(None, Some(dir.clone()))?,
            local_bin
        );
        fs::remove_file(&local_bin)?;

        let cargo_dir = dir.join(".cargo/bin");
        fs::create_dir_all(&cargo_dir)?;
        let cargo_bin = cargo_dir.join("srx-flow");
        fs::write(&cargo_bin, "#!/bin/sh\necho srx-flow 0.0.1\n")?;
        fs::set_permissions(&cargo_bin, fs::Permissions::from_mode(0o755))?;
        assert_eq!(
            resolve_srx_flow_bin_with(None, Some(dir.clone()))?,
            cargo_bin
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn check_version_bounds_output_timeout_and_grandchild_stdout()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::check_version_with_limits;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "sn-flow-ver-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;

        let ok_bin = dir.join("ok.sh");
        fs::write(&ok_bin, "#!/bin/sh\necho 'srx-flow 0.0.1'\n")?;
        fs::set_permissions(&ok_bin, fs::Permissions::from_mode(0o755))?;
        assert!(check_version_with_limits(&ok_bin, Duration::from_secs(2), 1024).is_ok());

        let slow_bin = dir.join("slow.sh");
        fs::write(&slow_bin, "#!/bin/sh\nsleep 2\necho 'srx-flow 0.0.1'\n")?;
        fs::set_permissions(&slow_bin, fs::Permissions::from_mode(0o755))?;
        let slow_err = check_version_with_limits(&slow_bin, Duration::from_millis(150), 1024);
        assert!(slow_err.is_err_and(|e| e.contains("timed out")));

        let big_bin = dir.join("big.sh");
        let pad = "a".repeat(128);
        fs::write(
            &big_bin,
            format!("#!/bin/sh\necho 'srx-flow 0.0.1 {pad}'\n"),
        )?;
        fs::set_permissions(&big_bin, fs::Permissions::from_mode(0o755))?;
        let big_err = check_version_with_limits(&big_bin, Duration::from_secs(2), 64);
        assert!(big_err.is_err_and(|e| e.contains("byte limit")));

        let child_bin = dir.join("grandchild.sh");
        fs::write(
            &child_bin,
            "#!/bin/sh\n(sleep 2) &\necho 'srx-flow 0.0.1'\n",
        )?;
        fs::set_permissions(&child_bin, fs::Permissions::from_mode(0o755))?;
        let child_err = check_version_with_limits(&child_bin, Duration::from_millis(200), 1024);
        assert!(child_err.is_err_and(|e| e.contains("timed out")));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
