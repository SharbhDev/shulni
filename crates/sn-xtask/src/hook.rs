//! Git hook installer and pre-commit / commit-msg / pre-tool runners.

use std::path::Path;
use std::process::Command;

const MAX_COMMIT_MSG_BYTES: u64 = 256 * 1024;

pub const HOOK_NAMES: &[&str] = &["pre-commit", "commit-msg", "pre-push"];

fn chmod_hooks_nofollow(hooks_dir: &Path) -> Result<(), String> {
    use std::fs;

    crate::reject_symlink_ancestors(hooks_dir)?;
    if !crate::is_real_dir(hooks_dir) {
        return Err(format!(
            "Hooks directory '{}' must be a regular non-symlink directory.",
            hooks_dir.display()
        ));
    }
    for name in HOOK_NAMES {
        let path = hooks_dir.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                    return Err(format!(
                        "Refusing symlink or non-regular hook '{}'.",
                        path.display()
                    ));
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::{
                        MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
                    };
                    let file = fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock())
                        .open(&path)
                        .map_err(|e| format!("Cannot open hook '{}': {e}", path.display()))?;
                    let fmeta = file
                        .metadata()
                        .map_err(|e| format!("Cannot stat hook '{}': {e}", path.display()))?;
                    if crate::is_symlink_or_reparse(&fmeta)
                        || !fmeta.file_type().is_file()
                        || fmeta.dev() != meta.dev()
                        || fmeta.ino() != meta.ino()
                    {
                        return Err(format!(
                            "Refusing symlink or replaced hook '{}'.",
                            path.display()
                        ));
                    }
                    file.set_permissions(fs::Permissions::from_mode(0o755))
                        .map_err(|e| format!("Cannot chmod 0755 {}: {e}", path.display()))?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!("Failed inspecting hook '{}': {e}", path.display()));
            }
        }
    }
    Ok(())
}

pub fn install_hooks(repo_root: &Path) -> Result<(), String> {
    chmod_hooks_nofollow(&repo_root.join(".githooks"))?;
    // Submodule `.git` is a pointer file, not a directory; set core.hooksPath cleanly.
    let status = Command::new("git")
        .current_dir(repo_root)
        .args(["config", "core.hooksPath", ".githooks"])
        .status()
        .map_err(|e| format!("Failed running git config core.hooksPath: {e}"))?;
    if !status.success() {
        return Err(format!("git config core.hooksPath exited with {status}."));
    }
    println!("OK: configured core.hooksPath = .githooks.");
    Ok(())
}

fn is_valid_dco_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !email.chars().any(|c| {
            c.is_whitespace() || matches!(c, '<' | '>') || crate::is_control_or_invisible(c)
        })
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
            if value.chars().any(crate::is_control_or_invisible) {
                return Err(
                    "Signed-off-by trailer contains control or invisible characters.".to_owned(),
                );
            }
            if let Some((name, email_part)) = value.rsplit_once('<')
                && let Some(email) = email_part.strip_suffix('>')
            {
                let name = name.trim();
                let email = email.trim();
                if !name.is_empty() && is_valid_dco_email(email) {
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
    let [msg_path] = args else {
        return Err(
            "Expected exactly one commit message file path for commit-msg hook.".to_owned(),
        );
    };
    if msg_path.is_empty() || msg_path.chars().any(crate::is_control_or_invisible) {
        return Err("Invalid commit message file path for commit-msg hook.".to_owned());
    }
    let path = if Path::new(msg_path).is_absolute() {
        Path::new(msg_path).to_path_buf()
    } else {
        repo_root.join(msg_path)
    };
    let content = crate::read_regular_utf8_capped(&path, MAX_COMMIT_MSG_BYTES)
        .map_err(|e| format!("Failed reading commit message '{}': {e}", path.display()))?;
    validate_dco_message(&content)
}

/// Path-scoped execution plan for local `pre-commit` checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreCommitPlan {
    pub docs: bool,
    pub plan: bool,
    pub agents: bool,
    pub gates: bool,
    pub changelog: bool,
    pub sn_locks: bool,
    pub fmt: bool,
}

impl PreCommitPlan {
    pub const fn all() -> Self {
        Self {
            docs: true,
            plan: true,
            agents: true,
            gates: true,
            changelog: true,
            sn_locks: true,
            fmt: true,
        }
    }

    pub const fn none() -> Self {
        Self {
            docs: false,
            plan: false,
            agents: false,
            gates: false,
            changelog: false,
            sn_locks: false,
            fmt: false,
        }
    }
}

const SN_LOCK_MANIFESTS: &[&str] = &[
    "wave4/selfhost/sn.lock",
    "compiler/studio-wasm/sn.lock",
    "tools/sn-verify-worker/sn.lock",
    "compiler/srx-sn/sn.lock",
    "tools/sn-verify/sn.lock",
    "tools/sn-cli/sn.lock",
    "stdlib/sn-base/sn.lock",
    "stdlib/sn-sys/sn.lock",
    "stdlib/sn-bridge/sn.lock",
    "stdlib/prangri-core/sn.lock",
    "stdlib/sharbh-core/sn.lock",
];

fn extract_quoted_toml_value(line: &str) -> Option<&str> {
    let (_, rhs) = line.split_once('=')?;
    let trimmed = rhs.trim();
    let rest = trimmed.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_dep_paths(manifest_text: &str) -> std::collections::BTreeMap<String, String> {
    let mut deps = std::collections::BTreeMap::new();
    let mut in_deps = false;
    for raw in manifest_text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if !in_deps {
            continue;
        }
        let Some((name_raw, rhs_raw)) = line.split_once('=') else {
            continue;
        };
        let name = name_raw.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(path_idx) = rhs_raw.find("path")
            && let Some(val) = extract_quoted_toml_value(&rhs_raw[path_idx..])
        {
            deps.insert(name.to_owned(), val.to_owned());
        }
    }
    deps
}

fn check_one_sn_lock(repo_root: &Path, lock_rel: &str) -> Result<(), String> {
    let lock_path = repo_root.join(lock_rel);
    let Some(pkg_dir) = lock_path.parent() else {
        return Err(format!("Invalid sn.lock path '{lock_rel}'."));
    };
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_bytes = crate::read_regular_bytes_capped(&manifest_path, 1024 * 1024)
        .map_err(|e| format!("Failed reading manifest for '{lock_rel}': {e}"))?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|e| format!("Manifest for '{lock_rel}' is not valid UTF-8: {e}"))?;
    let actual_manifest_sha = crate::sha256::sha256_hex(&manifest_bytes);
    let deps = parse_dep_paths(manifest_text);

    let lock_text = crate::read_regular_utf8_capped(&lock_path, 4 * 1024 * 1024)
        .map_err(|e| format!("Failed reading '{lock_rel}': {e}"))?;
    let fix_rel = manifest_path
        .strip_prefix(repo_root)
        .map(crate::to_posix)
        .unwrap_or_else(|_| "sn.toml".to_owned());

    let mut cur_mod_path: Option<String> = None;
    for raw in lock_text.lines() {
        let line = raw.trim();
        if line == "[[module]]" {
            cur_mod_path = None;
            continue;
        }
        if let Some(key) = line.split_once('=').map(|(k, _)| k.trim())
            && let Some(val) = extract_quoted_toml_value(line)
        {
            match key {
                "manifest_sha256" => {
                    if val != actual_manifest_sha {
                        return Err(format!(
                            "sn.lock drift in '{lock_rel}': manifest_sha256 mismatch (run `srx-sn pkg-lock {fix_rel}`)."
                        ));
                    }
                }
                "path" => {
                    cur_mod_path = Some(val.to_owned());
                }
                "sha256" => {
                    let Some(mod_rel) = cur_mod_path.as_deref() else {
                        return Err(format!(
                            "Malformed '{lock_rel}': sha256 appeared before module path."
                        ));
                    };
                    let resolved = if mod_rel.starts_with("src/") {
                        pkg_dir.join(mod_rel)
                    } else if let Some((dep_name, rest)) = mod_rel.split_once('/') {
                        let Some(dep_rel) = deps.get(dep_name) else {
                            return Err(format!(
                                "sn.lock drift in '{lock_rel}': unknown dependency '{dep_name}' for '{mod_rel}'."
                            ));
                        };
                        pkg_dir.join(dep_rel).join(rest)
                    } else {
                        return Err(format!(
                            "Malformed '{lock_rel}': unexpected module path '{mod_rel}'."
                        ));
                    };
                    let mod_bytes = crate::read_regular_bytes_capped(&resolved, 16 * 1024 * 1024)
                        .map_err(|e| {
                            format!(
                                "sn.lock drift in '{lock_rel}': failed reading '{mod_rel}': {e} (run `srx-sn pkg-lock {fix_rel}`)."
                            )
                        })?;
                    let actual_sha = crate::sha256::sha256_hex(&mod_bytes);
                    if val != actual_sha {
                        return Err(format!(
                            "sn.lock drift in '{lock_rel}': module '{mod_rel}' hash mismatch (run `srx-sn pkg-lock {fix_rel}`)."
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Verifies manifest and module SHA-256 hashes for all tracked `sn.lock` files.
pub fn check_sn_locks(repo_root: &Path) -> Result<(), String> {
    for lock_rel in SN_LOCK_MANIFESTS {
        check_one_sn_lock(repo_root, lock_rel)?;
    }
    Ok(())
}

fn git_staged_files(repo_root: &Path) -> Vec<String> {
    let Ok(output) = Command::new("git")
        .current_dir(repo_root)
        .args(["diff", "--cached", "--name-only", "--diff-filter=ACMRD"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8(output.stdout)
        .map(|text| {
            text.lines()
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Select `pre-commit` checks needed for the staged path list.
///
/// An empty staged list runs every check. `commit_msg` DCO validation stays unconditional.
pub fn select_pre_commit_checks(staged: &[String]) -> PreCommitPlan {
    if staged.is_empty() {
        return PreCommitPlan::all();
    }
    let mut plan = PreCommitPlan::none();
    for raw in staged {
        let path = raw.replace('\\', "/");
        let is_md = path.ends_with(".md") || path == "VERSION";
        let is_rs_or_toml = path.ends_with(".rs") || path.ends_with("Cargo.toml");
        if is_md
            || path.starts_with("docs/")
            || path.starts_with("design/")
            || path.starts_with("specs/")
            || path.starts_with("adr/")
            || path.starts_with("learn/")
            || path.starts_with("principles/")
            || path.starts_with("dossiers/")
            || path.starts_with("brand/")
            || path == ".srx/reference-facts.yaml"
            || path.starts_with("crates/sn-xtask/src/refcheck")
            || path == "crates/sn-xtask/src/docs.rs"
        {
            plan.docs = true;
        }
        if path.starts_with("plan/") || path == "crates/sn-xtask/src/plan.rs" {
            plan.plan = true;
        }
        if path.starts_with(".agents/")
            || path.starts_with(".claude/")
            || path.starts_with(".codex/")
            || path.starts_with(".cursor/")
            || path.starts_with(".gemini/")
            || path.starts_with(".grok/")
            || path.starts_with(".opencode/")
            || path == "AGENTS.md"
            || path == "GEMINI.md"
            || path.starts_with("crates/sn-xtask/src/agents")
        {
            plan.agents = true;
        }
        if path.starts_with(".srx/gates") || path == "crates/sn-xtask/src/gates.rs" {
            plan.gates = true;
        }
        if path.starts_with("CHANGELOG") || path == "crates/sn-xtask/src/changelog.rs" {
            plan.changelog = true;
        }
        if path.ends_with(".sn")
            || path.ends_with("/sn.toml")
            || path == "sn.toml"
            || path.ends_with("/sn.lock")
            || path == "sn.lock"
            || path == "crates/sn-xtask/src/hook.rs"
        {
            plan.sn_locks = true;
        }
        if is_rs_or_toml {
            plan.fmt = true;
        }
    }
    plan
}

pub fn pre_commit(repo_root: &Path) -> Result<(), String> {
    let staged = git_staged_files(repo_root);
    let plan = select_pre_commit_checks(&staged);

    crate::version::check(repo_root)?;
    if plan.docs {
        crate::docs::check(repo_root)?;
    }
    if plan.plan {
        crate::plan::check(repo_root)?;
    }
    if plan.agents {
        crate::agents::check(repo_root)?;
    }
    if plan.gates {
        crate::gates::check(repo_root)?;
    }
    if plan.changelog {
        crate::changelog::check(repo_root)?;
    }
    if plan.sn_locks {
        check_sn_locks(repo_root)?;
    }

    if plan.fmt {
        let status = Command::new("cargo")
            .current_dir(repo_root)
            .args(["fmt", "--all", "--", "--check"])
            .status()
            .map_err(|e| format!("Failed running cargo fmt: {e}"))?;
        if !status.success() {
            return Err("cargo fmt --all -- --check failed.".to_owned());
        }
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
    use super::{PreCommitPlan, select_pre_commit_checks, validate_dco_message};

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
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: Dev <@>\n").is_err());
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: Dev <a@@b.com>\n").is_err());
        assert!(validate_dco_message("feat: x\n\nSigned-off-by: Dev <a@b\t.com>\n").is_err());
        assert!(
            validate_dco_message("feat: x\n\nSigned-off-by: Dev\u{200B} <dev@example.com>\n")
                .is_err()
        );
        assert!(
            validate_dco_message("feat: x\n\nSigned-off-by: Dev <dev\u{E0041}@example.com>\n")
                .is_err()
        );
    }

    #[test]
    fn commit_msg_rejects_extra_empty_and_control_arguments() {
        let dir = std::env::temp_dir();
        assert!(super::commit_msg(&dir, &[]).is_err());
        assert!(super::commit_msg(&dir, &["a".to_owned(), "b".to_owned()]).is_err());
        assert!(super::commit_msg(&dir, &[String::new()]).is_err());
        assert!(super::commit_msg(&dir, &["bad\x1bmsg".to_owned()]).is_err());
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

    #[test]
    fn path_scoped_pre_commit_selects_expected_checks() {
        assert_eq!(select_pre_commit_checks(&[]), PreCommitPlan::all());

        let doc_only = select_pre_commit_checks(&["learn/quickstart.md".to_owned()]);
        assert!(doc_only.docs);
        assert!(!doc_only.fmt);
        assert!(!doc_only.agents);
        assert!(!doc_only.gates);

        let door_only = select_pre_commit_checks(&[".agents/doors/start.md".to_owned()]);
        assert!(door_only.agents);
        assert!(door_only.docs);
        assert!(!door_only.fmt);

        let rust_only = select_pre_commit_checks(&["crates/srx-sn/src/lib.rs".to_owned()]);
        assert!(rust_only.fmt);
        assert!(!rust_only.docs);
        assert!(!rust_only.agents);

        let gates_and_log = select_pre_commit_checks(&[
            ".srx/gates.yaml".to_owned(),
            "CHANGELOG.d/item.md".to_owned(),
        ]);
        assert!(gates_and_log.gates);
        assert!(gates_and_log.changelog);
        assert!(gates_and_log.docs);
        assert!(!gates_and_log.fmt);

        let facts_only = select_pre_commit_checks(&[".srx/reference-facts.yaml".to_owned()]);
        assert!(facts_only.docs);
        assert!(!facts_only.fmt);
        assert!(!facts_only.sn_locks);

        let sn_only = select_pre_commit_checks(&["wave4/selfhost/src/emit.sn".to_owned()]);
        assert!(sn_only.sn_locks);
        assert!(!sn_only.fmt);
    }

    #[test]
    fn check_sn_locks_passes_live_repo_and_detects_drift() -> Result<(), String> {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        super::check_sn_locks(&repo_root)?;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-sn-lock-{}-{nanos}", std::process::id()));
        let pkg_src = dir.join("pkg/src");
        fs::create_dir_all(&pkg_src).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let mod_src = "pub fn f() -> U32 ! {} { 1 }\n";
        fs::write(dir.join("pkg/sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(pkg_src.join("lib.sn"), mod_src).map_err(|e| e.to_string())?;
        let m_sha = crate::sha256::sha256_hex(manifest.as_bytes());
        let f_sha = crate::sha256::sha256_hex(mod_src.as_bytes());
        let good_lock = format!(
            "schema_version = 1\npackage_name = \"demo\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n\n[[module]]\nname = \"demo\"\npath = \"src/lib.sn\"\nsha256 = \"{f_sha}\"\nimports = []\n"
        );
        fs::write(dir.join("pkg/sn.lock"), &good_lock).map_err(|e| e.to_string())?;
        super::check_one_sn_lock(&dir, "pkg/sn.lock")?;

        fs::write(pkg_src.join("lib.sn"), "pub fn f() -> U32 ! {} { 2 }\n")
            .map_err(|e| e.to_string())?;
        let err = match super::check_one_sn_lock(&dir, "pkg/sn.lock") {
            Ok(()) => return Err("expected drift error".to_owned()),
            Err(e) => e,
        };
        assert!(err.contains("pkg-lock pkg/sn.toml"), "err={err}");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn chmod_hooks_nofollow_checks_real_dir_and_rejects_symlinks() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-hook-chmod-{}-{nanos}",
            std::process::id()
        ));
        let real_hooks = dir.join("real_hooks");
        fs::create_dir_all(&real_hooks).map_err(|e| e.to_string())?;
        let pre_commit = real_hooks.join("pre-commit");
        let commit_msg = real_hooks.join("commit-msg");
        fs::write(&pre_commit, "#!/bin/sh\n").map_err(|e| e.to_string())?;
        fs::write(&commit_msg, "#!/bin/sh\n").map_err(|e| e.to_string())?;
        fs::set_permissions(&pre_commit, fs::Permissions::from_mode(0o644))
            .map_err(|e| e.to_string())?;
        fs::set_permissions(&commit_msg, fs::Permissions::from_mode(0o644))
            .map_err(|e| e.to_string())?;

        super::chmod_hooks_nofollow(&real_hooks)?;
        let mode = fs::metadata(&pre_commit)
            .map_err(|e| e.to_string())?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);

        let link_hooks = dir.join("link_hooks");
        symlink(&real_hooks, &link_hooks).map_err(|e| e.to_string())?;
        assert!(super::chmod_hooks_nofollow(&link_hooks).is_err());

        let sym_hook_dir = dir.join("sym_hook_dir");
        fs::create_dir_all(&sym_hook_dir).map_err(|e| e.to_string())?;
        symlink(&pre_commit, sym_hook_dir.join("pre-commit")).map_err(|e| e.to_string())?;
        assert!(super::chmod_hooks_nofollow(&sym_hook_dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn install_hooks_preserves_git_config_on_symlink_failure() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;
        use std::process::Command;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("sn-xtask-hook-cfg-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".githooks")).map_err(|e| e.to_string())?;
        let init = Command::new("git")
            .current_dir(&dir)
            .args(["init", "-q"])
            .status()
            .map_err(|e| e.to_string())?;
        assert!(init.success());

        let target = dir.join("outside-hook");
        fs::write(&target, "#!/bin/sh\n").map_err(|e| e.to_string())?;
        symlink(&target, dir.join(".githooks/pre-commit")).map_err(|e| e.to_string())?;

        assert!(super::install_hooks(&dir).is_err());
        let cfg = Command::new("git")
            .current_dir(&dir)
            .args(["config", "--local", "--get", "core.hooksPath"])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(!cfg.status.success());
        assert!(cfg.stdout.is_empty());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
