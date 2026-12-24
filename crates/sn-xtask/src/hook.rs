//! Git hook installer and pre-commit / commit-msg / pre-tool runners.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;
use std::process::Command;

const MAX_COMMIT_MSG_BYTES: u64 = 256 * 1024;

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

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8: {e}"))
}

pub const HOOK_NAMES: &[&str] = &["pre-commit", "commit-msg"];

pub fn install_hooks(repo_root: &Path) -> Result<(), String> {
    // Submodule `.git` is a pointer file, not a directory; set core.hooksPath cleanly.
    let status = Command::new("git")
        .current_dir(repo_root)
        .args(["config", "core.hooksPath", ".githooks"])
        .status()
        .map_err(|e| format!("Failed running git config core.hooksPath: {e}"))?;
    if !status.success() {
        return Err(format!("git config core.hooksPath exited with {status}."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in HOOK_NAMES {
            let path = repo_root.join(".githooks").join(name);
            if fs::symlink_metadata(&path)
                .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
            {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("Cannot chmod 0755 {}: {e}", path.display()))?;
            }
        }
    }
    println!("OK: configured core.hooksPath = .githooks.");
    Ok(())
}

fn is_bidi_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

pub fn validate_dco_message(text: &str) -> Result<(), String> {
    let mut has_valid_sob = false;
    for line in text.lines() {
        if line == "# ------------------------ >8 ------------------------" {
            break;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Signed-off-by:") {
            let value = rest.trim();
            if value.chars().any(is_bidi_or_control) {
                return Err("Signed-off-by trailer contains control or BiDi characters.".to_owned());
            }
            if let Some((name, email_part)) = value.rsplit_once('<')
                && let Some(email) = email_part.strip_suffix('>')
            {
                let name = name.trim();
                let email = email.trim();
                if !name.is_empty() && email.contains('@') && !email.contains(' ') {
                    has_valid_sob = true;
                }
            }
        }
    }
    if !has_valid_sob {
        return Err(
            "Missing valid DCO 1.1 `Signed-off-by: Name <email>` trailer. Commit with `git commit -s`."
                .to_owned(),
        );
    }
    Ok(())
}

pub fn commit_msg(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let Some(msg_path) = args.first() else {
        return Err("Missing commit message file path for commit-msg hook.".to_owned());
    };
    let path = if Path::new(msg_path).is_absolute() {
        Path::new(msg_path).to_path_buf()
    } else {
        repo_root.join(msg_path)
    };
    let content = read_regular_utf8_capped(&path, MAX_COMMIT_MSG_BYTES)
        .map_err(|e| format!("Failed reading commit message '{}': {e}", path.display()))?;
    validate_dco_message(&content)
}

pub fn pre_commit(repo_root: &Path) -> Result<(), String> {
    crate::docs::check(repo_root)?;
    crate::plan::check(repo_root)?;
    crate::agents::check(repo_root)?;
    crate::gates::check(repo_root)?;
    crate::changelog::check(repo_root)?;

    let status = Command::new("cargo")
        .current_dir(repo_root)
        .args(["fmt", "--all", "--", "--check"])
        .status()
        .map_err(|e| format!("Failed running cargo fmt: {e}"))?;
    if !status.success() {
        return Err("cargo fmt --all -- --check failed.".to_owned());
    }
    println!("OK: pre-commit checks passed.");
    Ok(())
}

pub fn pre_tool() -> Result<(), String> {
    // Best-effort UX hygiene hook: allow tool execution cleanly.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_dco_message;

    #[test]
    fn dco_accepts_valid_and_noreply_trailers() {
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: Dev <dev@example.com>\n").is_ok());
        assert!(
            validate_dco_message(
                "fix: y\n\nSigned-off-by: Dev <123+dev@users.noreply.github.com>\n# comment\n"
            )
            .is_ok()
        );
    }

    #[test]
    fn dco_rejects_missing_or_commented_trailer() {
        assert!(validate_dco_message("feat: x\n").is_err());
        assert!(validate_dco_message("feat: x\n# Signed-off-by: Dev <dev@example.com>\n").is_err());
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: <dev@example.com>\n").is_err());
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: Dev <invalid>\n").is_err());
    }

    #[test]
    fn commit_msg_enforces_size_cap_and_rejects_symlinks() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-hook-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let msg = dir.join("COMMIT_EDITMSG");
        let _ = fs::write(&msg, "feat: ok\n\nSigned-off-by: Dev <dev@example.com>\n");
        assert!(super::commit_msg(&dir, &["COMMIT_EDITMSG".to_owned()]).is_ok());

        let big = dir.join("BIG_MSG");
        let _ = fs::write(&big, vec![b'a'; (super::MAX_COMMIT_MSG_BYTES as usize) + 1]);
        assert!(super::commit_msg(&dir, &["BIG_MSG".to_owned()]).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("LINK_MSG");
            let _ = symlink(&msg, &link);
            assert!(super::commit_msg(&dir, &["LINK_MSG".to_owned()]).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
