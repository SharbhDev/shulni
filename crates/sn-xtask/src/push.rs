//! `pre-push` guard for direct-to-`main` landings.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

const MAIN_REF: &str = "refs/heads/main";
const MAX_PUSH_STDIN_BYTES: u64 = 256 * 1024;

/// Reject a push that deletes `main` or moves `main` without a fast-forward.
///
/// Git writes one `<local-ref> <local-oid> <remote-ref> <remote-oid>` line for each pushed ref.
pub fn pre_push(repo_root: &Path) -> Result<(), String> {
    let mut text = String::new();
    std::io::stdin()
        .take(MAX_PUSH_STDIN_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("Failed reading pre-push input: {e}"))?;
    if text.len() as u64 > MAX_PUSH_STDIN_BYTES {
        return Err(format!(
            "pre-push input exceeds {MAX_PUSH_STDIN_BYTES} bytes."
        ));
    }
    check_push_lines(&text, |old, new| is_ancestor(repo_root, old, new))
}

fn check_push_lines(
    text: &str,
    is_ancestor: impl Fn(&str, &str) -> Result<bool, String>,
) -> Result<(), String> {
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let [_, local_oid, remote_ref, remote_oid] = cols.as_slice() else {
            return Err("pre-push input line must hold four fields.".to_owned());
        };
        if !is_oid(local_oid) || !is_oid(remote_oid) {
            return Err("pre-push input line holds an invalid object id.".to_owned());
        }
        if *remote_ref != MAIN_REF {
            continue;
        }
        if is_zero(local_oid) {
            return Err(format!("Deletion of {MAIN_REF} is blocked."));
        }
        if !is_zero(remote_oid) && !is_ancestor(remote_oid, local_oid)? {
            return Err(format!(
                "Non-fast-forward push to {MAIN_REF} is blocked. Fetch and rebase onto origin/main first."
            ));
        }
    }
    Ok(())
}

fn is_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_zero(oid: &str) -> bool {
    oid.bytes().all(|b| b == b'0')
}

/// An unknown remote commit counts as "not an ancestor", because local history does not hold it.
fn is_ancestor(repo_root: &Path, old: &str, new: &str) -> Result<bool, String> {
    Command::new("git")
        .current_dir(repo_root)
        .args(["merge-base", "--is-ancestor", old, new])
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .map_err(|e| format!("Failed running git merge-base: {e}"))
}

#[cfg(test)]
mod tests {
    use super::check_push_lines;

    const ZERO: &str = "0000000000000000000000000000000000000000";
    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";

    fn push(local: &str, remote_ref: &str, remote: &str, ancestor: bool) -> Result<(), String> {
        check_push_lines(&format!("HEAD {local} {remote_ref} {remote}\n"), |_, _| {
            Ok(ancestor)
        })
    }

    #[test]
    fn accepts_fast_forward_new_main_and_other_refs() {
        assert!(push(NEW, "refs/heads/main", OLD, true).is_ok());
        assert!(push(NEW, "refs/heads/main", ZERO, false).is_ok());
        assert!(push(ZERO, "refs/heads/old", OLD, false).is_ok());
        assert!(check_push_lines("", |_, _| Ok(false)).is_ok());
    }

    #[test]
    fn rejects_deletion_rewrite_and_malformed_input() {
        assert!(push(ZERO, "refs/heads/main", OLD, true).is_err());
        assert!(push(NEW, "refs/heads/main", OLD, false).is_err());
        assert!(push("--help", "refs/heads/main", OLD, true).is_err());
        assert!(check_push_lines("one two\n", |_, _| Ok(true)).is_err());
    }
}
