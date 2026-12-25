//! Hardening tests for `sn-verify` cache, `.smt2` export, CLI file ingestion, and SARIF hygiene.

use sn_verify::cache::{self, CachedVerdict};
use sn_verify::report::sanitize_sarif_uri;
use sn_verify::{
    FnVerifyReport, ModuleVerifyReport, ObligationKind, Smt2EmitReport, Smt2Obligation, VerifyLane,
    VerifyVerdict, to_sarif, write_smt2_report,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "shulni-sn-verify-harden-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sample_entry(cex: &str) -> CachedVerdict {
    CachedVerdict {
        is_no_trap: false,
        verdict: "refuted".to_owned(),
        proved: 0,
        refuted: 1,
        unknown: 0,
        vacuous: false,
        cex: cex.to_owned(),
    }
}

#[test]
fn cache_rejects_traversal_keys_corrupt_verdict_oversized_and_scrubs_cex() -> Result<(), String> {
    let tmp = TempDir::new("cache-keys")?;
    let cache_dir = tmp.path.join("cache");
    let valid_key = "a".repeat(64);
    let upper_key = "A".repeat(64);

    for bad_key in ["../escape", "short", upper_key.as_str()] {
        assert!(
            cache::store(&cache_dir, bad_key, &sample_entry("boom")).is_err(),
            "expected store to reject bad key '{bad_key}'"
        );
        assert!(
            cache::load(&cache_dir, bad_key).is_none(),
            "expected load to reject bad key '{bad_key}'"
        );
    }

    cache::store(&cache_dir, &valid_key, &sample_entry("ok")).map_err(|e| e.to_string())?;
    let entry_path = cache_dir.join(format!("{valid_key}.v1"));

    // Corrupt verdict must be rejected on load.
    fs::write(
        &entry_path,
        "no_trap=false\nverdict=bogus\nproved=0\nrefuted=0\nunknown=0\ncex=\n",
    )
    .map_err(|e| e.to_string())?;
    assert!(cache::load(&cache_dir, &valid_key).is_none());

    // Oversized (> 16 KiB) cache file must be rejected on load.
    let big_cex = "x".repeat(20 * 1024);
    fs::write(
        &entry_path,
        format!("no_trap=false\nverdict=refuted\nproved=0\nrefuted=1\nunknown=0\ncex={big_cex}\n"),
    )
    .map_err(|e| e.to_string())?;
    assert!(cache::load(&cache_dir, &valid_key).is_none());

    // Tampered secret token in cex must be scrubbed on load (`K-INV-12`).
    fs::write(
        &entry_path,
        "no_trap=false\nverdict=refuted\nproved=0\nrefuted=1\nunknown=0\ncex=OBL_DIV token=ghp_1234567890abcdef1234567890abcdef1234\n",
    )
    .map_err(|e| e.to_string())?;
    let loaded = cache::load(&cache_dir, &valid_key).ok_or("expected valid scrubbed cache load")?;
    assert!(
        !loaded.cex.contains("ghp_"),
        "expected secret token scrubbed from cex, got '{}'",
        loaded.cex
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn cache_and_smt2_and_cli_reject_symlinks() -> Result<(), String> {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new("symlinks")?;
    let real_dir = tmp.path.join("real");
    fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
    let link_dir = tmp.path.join("link_dir");
    symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;

    let valid_key = "b".repeat(64);
    // Symlink cache directory rejected.
    assert!(cache::store(&link_dir, &valid_key, &sample_entry("ok")).is_err());
    assert!(cache::load(&link_dir, &valid_key).is_none());

    // Symlink cache entry rejected.
    let target_file = tmp.path.join("target.txt");
    fs::write(
        &target_file,
        "no_trap=false\nverdict=proved\nproved=1\nrefuted=0\nunknown=0\ncex=\n",
    )
    .map_err(|e| e.to_string())?;
    let cache_dir = tmp.path.join("cache");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let link_entry = cache_dir.join(format!("{valid_key}.v1"));
    symlink(&target_file, &link_entry).map_err(|e| e.to_string())?;
    assert!(cache::load(&cache_dir, &valid_key).is_none());
    assert!(cache::store(&cache_dir, &valid_key, &sample_entry("ok")).is_err());

    // Symlink smt2 out_dir, symlink destination, and traversal filename rejected.
    let valid_report = Smt2EmitReport {
        obligations: vec![Smt2Obligation {
            fn_name: "f".to_owned(),
            kind: ObligationKind::DivZero,
            line: 1,
            col: 1,
            filename: "f_0.smt2".to_owned(),
            script: "(set-logic QF_BV)\n(check-sat)\n".to_owned(),
        }],
        skipped_secret_fns: 0,
        skipped_unsupported_obligations: 0,
    };
    assert!(write_smt2_report(&valid_report, &link_dir).is_err());

    let smt_dir = tmp.path.join("smt");
    fs::create_dir_all(&smt_dir).map_err(|e| e.to_string())?;
    symlink(&target_file, smt_dir.join("f_0.smt2")).map_err(|e| e.to_string())?;
    assert!(write_smt2_report(&valid_report, &smt_dir).is_err());

    let bad_name_report = Smt2EmitReport {
        obligations: vec![Smt2Obligation {
            fn_name: "f".to_owned(),
            kind: ObligationKind::DivZero,
            line: 1,
            col: 1,
            filename: "../evil.smt2".to_owned(),
            script: "(set-logic QF_BV)\n".to_owned(),
        }],
        skipped_secret_fns: 0,
        skipped_unsupported_obligations: 0,
    };
    let clean_smt_dir = tmp.path.join("clean_smt");
    assert!(write_smt2_report(&bad_name_report, &clean_smt_dir).is_err());

    // Valid write leaves zero `.tmp` files behind.
    let written = write_smt2_report(&valid_report, &clean_smt_dir)?;
    assert_eq!(written.len(), 1);
    for entry in fs::read_dir(&clean_smt_dir).map_err(|e| e.to_string())? {
        let name = entry
            .map_err(|e| e.to_string())?
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(!name.ends_with(".tmp"), "leftover temp file: {name}");
    }

    // CLI check and emit-smt2 reject symlinked `.sn` files with exit code 2.
    let real_sn = tmp.path.join("real.sn");
    fs::write(&real_sn, "pub fn ok(x: U32) -> U32 ! {} {\n    x\n}\n")
        .map_err(|e| e.to_string())?;
    let link_sn = tmp.path.join("link.sn");
    symlink(&real_sn, &link_sn).map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_sn-verify");

    let chk = Command::new(bin)
        .args(["check"])
        .arg(&link_sn)
        .output()
        .map_err(|e| format!("spawn failed: {e}"))?;
    assert_eq!(chk.status.code(), Some(2));

    let emt = Command::new(bin)
        .args(["emit-smt2"])
        .arg(&link_sn)
        .args(["--out-dir"])
        .arg(tmp.path.join("out_emit"))
        .output()
        .map_err(|e| format!("spawn failed: {e}"))?;
    assert_eq!(emt.status.code(), Some(2));
    Ok(())
}

#[test]
fn sarif_uri_sanitizes_macos_private_paths_and_fallback_rules() {
    assert_eq!(
        sanitize_sarif_uri("/private/var/folders/xx/yy/T/foo.sn"),
        "foo.sn"
    );
    assert_eq!(
        sanitize_sarif_uri("/private/tmp/work/stdlib/sn-base/src/math.sn"),
        "stdlib/sn-base/src/math.sn"
    );
    assert_eq!(sanitize_sarif_uri("/root/secret/app.sn"), "app.sn");

    let mk_rep = |name: &str, cex: &str| FnVerifyReport {
        handle: "@fn:0".to_owned(),
        name: name.to_owned(),
        lane: VerifyLane::V1,
        solver_rlimit: 0,
        is_no_trap: false,
        verdict: VerifyVerdict::Refuted,
        proved: 0,
        refuted: 1,
        unknown: 0,
        vacuous: false,
        verify_ms: 0,
        cache_hit: true,
        cex: cex.to_owned(),
        obligations: Vec::new(),
    };
    let report = ModuleVerifyReport {
        functions: vec![
            mk_rep("f_bounds", "OBL_BOUNDS failure"),
            mk_rep("f_div", "OBL_DIV failure"),
            mk_rep("f_shift", "OBL_SHIFT failure"),
            mk_rep("f_ensures", "OBL_ENSURES failure"),
        ],
        trusted_extern_fns: 0,
        crypto_leaf_fns: 0,
        assumed_requires_fns: 0,
    };
    let sarif = to_sarif(&report, "/private/var/folders/a/b/c.sn");
    assert!(sarif.contains("\"ruleId\":\"OBL_BOUNDS\""));
    assert!(sarif.contains("\"ruleId\":\"OBL_DIV\""));
    assert!(sarif.contains("\"ruleId\":\"OBL_SHIFT\""));
    assert!(sarif.contains("\"ruleId\":\"OBL_ENSURES\""));
    assert!(!sarif.contains("/private/"));
}
