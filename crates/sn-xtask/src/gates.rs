//! Validates `.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, and `bench/llm/tasks.yaml`.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

const EXPECTED_PRIMARY_GATES: usize = 18;
const EXPECTED_PQC_SUBGATES: usize = 7;
const EXPECTED_TOOLCHAINS: usize = 6;
const EXPECTED_G2_TASKS: usize = 30;
const VALID_STATUSES: &[&str] = &["planned", "scaffold", "harness_ready", "pass", "blocked"];
const MAX_GATE_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_GATE_SCAN_ENTRIES: usize = 16_384;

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

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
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

pub fn check(repo_root: &Path) -> Result<(), String> {
    let gates_raw =
        read_regular_utf8_capped(&repo_root.join(".srx/gates.yaml"), MAX_GATE_FILE_BYTES)
            .map_err(|e| format!("Failed reading .srx/gates.yaml: {e}"))?;
    let (primary, pqc, bad_statuses, missing_evidence) = inspect_gates(&gates_raw, repo_root);
    if primary != EXPECTED_PRIMARY_GATES || pqc != EXPECTED_PQC_SUBGATES {
        return Err(format!(
            ".srx/gates.yaml expected {EXPECTED_PRIMARY_GATES} primary + {EXPECTED_PQC_SUBGATES} PQC sub-gates, got {primary} + {pqc}."
        ));
    }
    if !bad_statuses.is_empty() {
        return Err(format!(
            ".srx/gates.yaml has invalid status value(s): {}",
            bad_statuses.join(", ")
        ));
    }
    if !missing_evidence.is_empty() {
        return Err(format!(
            ".srx/gates.yaml references missing local evidence path(s): {}",
            missing_evidence.join(", ")
        ));
    }

    let tc_raw = read_regular_utf8_capped(
        &repo_root.join(".srx/c11-toolchains.yaml"),
        MAX_GATE_FILE_BYTES,
    )
    .map_err(|e| format!("Failed reading .srx/c11-toolchains.yaml: {e}"))?;
    let tc_count = tc_raw
        .lines()
        .filter(|l| l.trim_start().starts_with("- target:"))
        .count();
    if tc_count != EXPECTED_TOOLCHAINS {
        return Err(format!(
            ".srx/c11-toolchains.yaml expected {EXPECTED_TOOLCHAINS} targets, got {tc_count}."
        ));
    }

    let tasks_raw = read_regular_utf8_capped(
        &repo_root.join("crates/srx-sn/bench/llm/tasks.yaml"),
        MAX_GATE_FILE_BYTES,
    )
    .map_err(|e| format!("Failed reading crates/srx-sn/bench/llm/tasks.yaml: {e}"))?;
    let task_count = tasks_raw
        .lines()
        .filter(|l| {
            l.trim_start().starts_with("- id: \"T") || l.trim_start().starts_with("- id: T")
        })
        .count();
    if task_count != EXPECTED_G2_TASKS {
        return Err(format!(
            "crates/srx-sn/bench/llm/tasks.yaml expected {EXPECTED_G2_TASKS} G2 tasks, got {task_count}."
        ));
    }

    check_zero_entitlement_boundary(repo_root)?;

    println!(
        "OK: gates check passed ({primary} primary + {pqc} PQC gates, {tc_count} toolchains, {task_count} G2 tasks, zero-entitlement boundary)."
    );
    Ok(())
}

const MAX_WALK_DEPTH: usize = 64;

const PROHIBITED_ENTITLEMENT_TOKENS: &[&str] = &[
    "sharbh-enterprise",
    "check_entitlement",
    "license_expiry",
    "license_key_expired",
    "LicenseEnforcer",
    "MeterUsage",
    "RegisterUsage",
];

pub fn check_zero_entitlement_boundary(repo_root: &Path) -> Result<(), String> {
    let mut errors = Vec::new();
    let root_manifest = repo_root.join("Cargo.toml");
    if is_real_file(&root_manifest)
        && let Ok(text) = read_regular_utf8_capped(&root_manifest, MAX_GATE_FILE_BYTES)
        && text.contains("sharbh-enterprise")
    {
        errors.push("Prohibited reference to 'sharbh-enterprise' in Cargo.toml.".to_owned());
    }

    let crates_dir = repo_root.join("crates");
    if is_real_dir(&crates_dir) {
        for manifest in read_crate_manifests(&crates_dir) {
            if let Ok(text) = read_regular_utf8_capped(&manifest, MAX_GATE_FILE_BYTES)
                && text.contains("sharbh-enterprise")
            {
                let rel = manifest
                    .strip_prefix(repo_root)
                    .unwrap_or(&manifest)
                    .display();
                errors.push(format!(
                    "Prohibited reference to 'sharbh-enterprise' in {rel}."
                ));
            }
        }
        let mut visited = 0usize;
        walk_zero_entitlement_rs(repo_root, &crates_dir, 0, &mut visited, &mut errors);
    }

    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(())
}

fn read_crate_manifests(crates_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut manifests = Vec::new();
    let Ok(entries) = fs::read_dir(crates_dir) else {
        return manifests;
    };
    for entry in entries.take(MAX_GATE_SCAN_ENTRIES).flatten() {
        let path = entry.path();
        if is_real_dir(&path) {
            let manifest = path.join("Cargo.toml");
            if is_real_file(&manifest) {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort();
    manifests
}

fn walk_zero_entitlement_rs(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    errors: &mut Vec<String>,
) {
    if depth > MAX_WALK_DEPTH || *visited >= MAX_GATE_SCAN_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        if *visited >= MAX_GATE_SCAN_ENTRIES {
            break;
        }
        *visited += 1;
        paths.push(entry.path());
    }
    paths.sort();

    let self_validator = repo_root.join("crates/sn-xtask/src/gates.rs");
    let crates_dir = repo_root.join("crates");

    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                continue;
            }
            walk_zero_entitlement_rs(repo_root, &path, depth + 1, visited, errors);
            continue;
        }
        if !meta.is_file() || path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        if path == self_validator {
            continue;
        }
        let Ok(rel) = path.strip_prefix(&crates_dir) else {
            continue;
        };
        if !rel.components().any(|c| c.as_os_str() == "src") {
            continue;
        }
        let Ok(text) = read_regular_utf8_capped(&path, MAX_GATE_FILE_BYTES) else {
            continue;
        };
        for token in PROHIBITED_ENTITLEMENT_TOKENS {
            if text.contains(token) {
                let display = path.strip_prefix(repo_root).unwrap_or(&path).display();
                errors.push(format!(
                    "Prohibited commercial entitlement token '{token}' in {display}."
                ));
            }
        }
    }
}

fn inspect_gates(raw: &str, repo_root: &Path) -> (usize, usize, Vec<String>, Vec<String>) {
    let mut section = "";
    let mut primary = 0usize;
    let mut pqc = 0usize;
    let mut bad_statuses = Vec::new();
    let mut missing_evidence = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "gates:" {
            section = "primary";
            continue;
        }
        if trimmed == "pqc_subgates:" {
            section = "pqc";
            continue;
        }
        if trimmed.starts_with("- id:") {
            if section == "primary" {
                primary += 1;
            } else if section == "pqc" {
                pqc += 1;
            }
        } else if let Some(val) = trimmed.strip_prefix("status:") {
            let st = val.trim().trim_matches('"').trim_matches('\'');
            if !VALID_STATUSES.contains(&st) {
                bad_statuses.push(st.to_owned());
            }
        } else if let Some(val) = trimmed.strip_prefix("evidence:") {
            let ev = val.trim().trim_matches('"').trim_matches('\'');
            if !ev.starts_with("http://") && !ev.starts_with("https://") {
                let rel = ev.split(" (").next().unwrap_or(ev).trim();
                if !rel.is_empty() && !repo_root.join(rel).exists() {
                    missing_evidence.push(rel.to_owned());
                }
            }
        }
    }
    (primary, pqc, bad_statuses, missing_evidence)
}

#[cfg(test)]
mod zero_entitlement_tests {
    use super::check_zero_entitlement_boundary;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn enforces_zero_entitlement_boundary() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sn-ze-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        let clean_src = dir.join("crates/sn-clean/src");
        let self_src = dir.join("crates/sn-xtask/src");
        fs::create_dir_all(&clean_src)?;
        fs::create_dir_all(&self_src)?;
        fs::write(dir.join("Cargo.toml"), "[workspace]\nmembers = []\n")?;
        fs::write(
            dir.join("crates/sn-clean/Cargo.toml"),
            "[package]\nname = \"sn-clean\"\n",
        )?;
        fs::write(clean_src.join("lib.rs"), "pub fn ok() -> bool { true }\n")?;
        fs::write(
            self_src.join("gates.rs"),
            "const X: &str = \"sharbh-enterprise check_entitlement MeterUsage\";\n",
        )?;

        assert!(check_zero_entitlement_boundary(&dir).is_ok());

        let foo_src = dir.join("crates/sn-foo/src");
        fs::create_dir_all(&foo_src)?;
        fs::write(
            dir.join("crates/sn-foo/Cargo.toml"),
            "[dependencies]\nsharbh-enterprise = \"0.1\"\n",
        )?;
        fs::write(
            foo_src.join("lib.rs"),
            "pub fn check_entitlement() {}\npub struct MeterUsage;\n",
        )?;

        let err = match check_zero_entitlement_boundary(&dir) {
            Ok(()) => return Err("expected zero-entitlement check to fail".into()),
            Err(e) => e,
        };
        assert_eq!(err.lines().count(), 3, "unexpected errors:\n{err}");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn read_regular_utf8_capped_enforces_limit_and_rejects_symlinks()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sn-gates-cap-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let f = dir.join("gates.yaml");
        fs::write(&f, "gates: []\n")?;
        assert!(super::read_regular_utf8_capped(&f, 64).is_ok());
        assert!(super::read_regular_utf8_capped(&f, 4).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.yaml");
            symlink(&f, &link)?;
            assert!(super::read_regular_utf8_capped(&link, 64).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
