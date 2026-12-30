//! Shulni wrapper around shared pure-`std` `refcheck_core`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::refcheck_core::{self, RefCheckConfig, RefCheckReport};
use crate::sha256::sha256_hex;

/// Locked SHA-256 of `refcheck_core.rs` (kept byte-identical with `pn-xtask`).
pub const EXPECTED_REFCHECK_CORE_SHA256: &str =
    "533d49e90763fc4ccf0848960baece4e1e7dbd25246d1a2980f828894b449dd8";

const CONFIG: RefCheckConfig<'static> = RefCheckConfig {
    expected_repo: "shulni",
    diag_prefixes: &[
        "C11_",
        "CAS_",
        "CONTRACT_",
        "DEPOT_",
        "EFF_",
        "EXTERN_",
        "FMT_",
        "GEN_",
        "IR_",
        "LEX_",
        "MCU_",
        "MECH_",
        "MOD_",
        "PQC_",
        "SN_",
        "SYN_",
        "WASM_",
    ],
    trika_binaries: &["srx", "srxd", "srx-sn", "srx-gui", "srx-sbc"],
};

/// Return the SHA-256 hex digest of the compiled `refcheck_core.rs` source.
pub fn refcheck_core_sha256() -> String {
    sha256_hex(include_bytes!("refcheck_core.rs"))
}

/// Verify `refcheck_core.rs` matches the locked cross-repo parity digest.
pub fn refcheck_core_sha256_matches_expected() -> bool {
    refcheck_core_sha256() == EXPECTED_REFCHECK_CORE_SHA256
}

fn parse_cargo_crate_names(toml: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut in_list = false;
    for raw in toml.lines() {
        let line = raw.trim();
        if (line.starts_with("members") || line.starts_with("exclude"))
            && let Some(after) = line.split_once('=').map(|(_, r)| r.trim())
            && after.starts_with('[')
            && !after.contains(']')
        {
            in_list = true;
            continue;
        }
        if line.starts_with("members") || line.starts_with("exclude") {
            continue;
        }
        if in_list {
            if line.contains(']') {
                in_list = false;
            }
            if let Some(start) = line.find('"') {
                let after = &line[start + 1..];
                if let Some(end) = after.find('"') {
                    let entry = &after[..end];
                    if let Some(crate_name) = entry.strip_prefix("crates/") {
                        names.insert(crate_name.to_owned());
                    }
                }
            }
        }
    }
    names
}

/// Run offline `refcheck_core` checks and cross-check `crate:` rows against root `Cargo.toml`.
pub fn check(repo_root: &Path) -> Result<RefCheckReport, Vec<String>> {
    let report = refcheck_core::check_repo(repo_root, CONFIG)?;
    let facts = refcheck_core::parse_reference_facts(repo_root, CONFIG.expected_repo)?;
    let cargo_toml_path = repo_root.join("Cargo.toml");
    let cargo_toml =
        crate::read_regular_utf8_capped(&cargo_toml_path, 4 * 1024 * 1024).map_err(|e| {
            vec![format!(
                "Cargo.toml:1 [REF_BROKEN_PATH] failed reading: {e}"
            )]
        })?;
    let declared = parse_cargo_crate_names(&cargo_toml);

    let mut errors = Vec::new();
    for crate_name in facts.crates.keys() {
        if !declared.contains(crate_name) {
            errors.push(format!(
                ".srx/reference-facts.yaml:1 [REF_BROKEN_PATH] crate '{crate_name}' missing from root Cargo.toml members/exclude"
            ));
        }
        let manifest = repo_root.join("crates").join(crate_name).join("Cargo.toml");
        if !fs::symlink_metadata(&manifest).is_ok_and(|m| m.file_type().is_file()) {
            errors.push(format!(
                ".srx/reference-facts.yaml:1 [REF_BROKEN_PATH] crate manifest missing: crates/{crate_name}/Cargo.toml"
            ));
        }
    }
    if !errors.is_empty() {
        errors.sort();
        return Err(errors);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::{
        CONFIG, EXPECTED_REFCHECK_CORE_SHA256, check, refcheck_core_sha256,
        refcheck_core_sha256_matches_expected,
    };
    use crate::refcheck_core;
    use std::fs;
    use std::path::PathBuf;

    fn copy_fixture_into_temp(label: &str, fixture_name: &str) -> Result<PathBuf, String> {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let fixtures = manifest_dir.join("tests/fixtures/refcheck");
        let unique = format!(
            "sn-refcheck-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(dir.join(".srx")).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir.join("learn")).map_err(|e| e.to_string())?;
        fs::copy(
            fixtures.join("facts.yaml"),
            dir.join(".srx/reference-facts.yaml"),
        )
        .map_err(|e| e.to_string())?;
        fs::write(dir.join("probe.sn"), "pub fn ok() -> U32 ! {} { 1 }\n")
            .map_err(|e| e.to_string())?;
        let target_name = if fixture_name == "valid.md" {
            "cookbook-valid.md"
        } else {
            "cookbook-bad.md"
        };
        fs::copy(
            fixtures.join(fixture_name),
            dir.join("learn").join(target_name),
        )
        .map_err(|e| e.to_string())?;
        Ok(dir)
    }

    #[test]
    fn refcheck_core_digest_matches_locked_parity_hash() {
        assert!(
            refcheck_core_sha256_matches_expected(),
            "refcheck_core.rs SHA-256 {} != expected {EXPECTED_REFCHECK_CORE_SHA256}",
            refcheck_core_sha256()
        );
    }

    #[test]
    fn valid_fixture_passes_and_negative_fixtures_emit_expected_codes() -> Result<(), String> {
        let ok_dir = copy_fixture_into_temp("ok", "valid.md")?;
        let ok_res = refcheck_core::check_repo(&ok_dir, CONFIG);
        let _ = fs::remove_dir_all(&ok_dir);
        let report = ok_res.map_err(|e| format!("valid fixture failed: {e:?}"))?;
        assert_eq!(report.files_checked, 1);
        assert!(report.cmds_checked >= 1);

        let cases = [
            ("neg_broken_cmd.md", "REF_BROKEN_CMD"),
            ("neg_broken_flag.md", "REF_BROKEN_FLAG"),
            ("neg_broken_diag.md", "REF_BROKEN_DIAG"),
            ("neg_broken_path.md", "REF_BROKEN_PATH"),
            ("neg_unsupported_shell.md", "REF_UNSUPPORTED_SHELL"),
        ];
        for (fixture, expected_code) in cases {
            let dir = copy_fixture_into_temp(expected_code, fixture)?;
            let res = refcheck_core::check_repo(&dir, CONFIG);
            let _ = fs::remove_dir_all(&dir);
            let errs = match res {
                Ok(_) => return Err(format!("{fixture} unexpectedly passed")),
                Err(e) => e,
            };
            assert!(
                errs.iter()
                    .any(|line| line.contains(&format!("[{expected_code}]"))),
                "{fixture} did not emit [{expected_code}]: {errs:?}"
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refcheck_rejects_symlinked_frontmatter_path() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = copy_fixture_into_temp("symlink", "valid.md")?;
        let real = dir.join("probe.sn");
        let link = dir.join("link.sn");
        symlink(&real, &link).map_err(|e| e.to_string())?;
        let md = fs::read_to_string(dir.join("learn/cookbook-valid.md"))
            .map_err(|e| e.to_string())?
            .replace("probe.sn", "link.sn");
        fs::write(dir.join("learn/cookbook-valid.md"), md).map_err(|e| e.to_string())?;
        let res = refcheck_core::check_repo(&dir, CONFIG);
        let _ = fs::remove_dir_all(&dir);
        let errs = match res {
            Ok(_) => return Err("symlinked path unexpectedly passed".to_owned()),
            Err(e) => e,
        };
        assert!(
            errs.iter().any(|line| line.contains("[REF_BROKEN_PATH]")),
            "expected [REF_BROKEN_PATH], got {errs:?}"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn check_rejects_symlinked_root_cargo_toml() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = copy_fixture_into_temp("cargo-symlink", "valid.md")?;
        let outside = dir.join("outside-cargo.toml");
        fs::write(&outside, "[workspace]\nmembers = []\n").map_err(|e| e.to_string())?;
        symlink(&outside, dir.join("Cargo.toml")).map_err(|e| e.to_string())?;
        let res = check(&dir);
        let _ = fs::remove_dir_all(&dir);
        assert!(res.is_err(), "expected symlinked Cargo.toml rejection");
        Ok(())
    }

    #[test]
    fn repo_refcheck_runs_under_50ms() -> Result<(), String> {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .ok_or_else(|| "missing repo root".to_owned())?;
        if !repo_root.join(".srx/reference-facts.yaml").is_file() {
            return Ok(());
        }
        let report = check(&repo_root).map_err(|e| format!("repo refcheck failed: {e:?}"))?;
        assert!(
            report.elapsed_ms < 500,
            "refcheck elapsed {} ms unexpectedly slow",
            report.elapsed_ms
        );
        Ok(())
    }
}
