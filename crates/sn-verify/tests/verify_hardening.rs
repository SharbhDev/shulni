//! Hardening tests for `sn-verify` cache, `.smt2` export, CLI file ingestion, and SARIF hygiene.

use sn_verify::cache::{self, CachedVerdict};
use sn_verify::report::sanitize_sarif_uri;
use sn_verify::{FnVerifyReport, ModuleVerifyReport, VerifyLane, VerifyVerdict, to_sarif};
#[cfg(unix)]
use sn_verify::{ObligationKind, Smt2EmitReport, Smt2Obligation, write_smt2_report};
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

#[test]
fn cli_text_reports_vacuous_and_scrubs_error_diagnostics() -> Result<(), String> {
    let tmp = TempDir::new("cli-hygiene")?;
    let bin = env!("CARGO_BIN_EXE_sn-verify");

    let vac_sn = tmp.path.join("vac.sn");
    fs::write(
        &vac_sn,
        "pub fn vac_cli(x: U64) -> U64 ! {} requires x > 10 requires x < 5 {\n    10 / 0\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let vac_out = Command::new(bin)
        .args(["check"])
        .arg(&vac_sn)
        .output()
        .map_err(|e| format!("spawn failed: {e}"))?;
    assert_eq!(vac_out.status.code(), Some(0));
    let vac_stdout = String::from_utf8_lossy(&vac_out.stdout);
    assert!(
        vac_stdout.contains("[vacuous]") && vac_stdout.contains("unknown"),
        "expected [vacuous] and unknown in stdout, got: {vac_stdout}"
    );

    let secret_tok = "ghp_1234567890abcdef1234567890abcdef1234";
    let bad_sn = tmp.path.join("bad.sn");
    fs::write(
        &bad_sn,
        format!("pub fn bad() -> U64 ! {{}} {{\n    let x: U64 = {secret_tok}\n    x\n}}\n"),
    )
    .map_err(|e| e.to_string())?;
    let bad_out = Command::new(bin)
        .args(["check"])
        .arg(&bad_sn)
        .output()
        .map_err(|e| format!("spawn failed: {e}"))?;
    assert_eq!(bad_out.status.code(), Some(2));
    let bad_stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        !bad_stderr.contains(secret_tok),
        "secret token leaked into stderr: {bad_stderr}"
    );
    assert!(
        bad_stderr.contains("[REDACTED:K-INV-12]"),
        "expected [REDACTED:K-INV-12] in stderr, got: {bad_stderr}"
    );
    Ok(())
}

#[test]
fn sn_verify_binary_handles_max_tree_depth_without_stack_overflow() -> Result<(), String> {
    use srx_sn::frontend::MAX_TREE_DEPTH;

    let tmp = TempDir::new("deep-stack")?;
    let valid_file = tmp.path.join("deep_ok.sn");
    let over_file = tmp.path.join("deep_over.sn");
    let ok_src = format!(
        "pub fn deep_ok(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(MAX_TREE_DEPTH - 2)
    );
    let over_src = format!(
        "pub fn deep_over(v: U64) -> U64 ! {{}} {{\n    v{}\n}}\n",
        " + v".repeat(MAX_TREE_DEPTH + 2)
    );
    fs::write(&valid_file, ok_src).map_err(|e| e.to_string())?;
    fs::write(&over_file, over_src).map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let ok_out = Command::new(bin)
        .args(["check", "--summary"])
        .arg(&valid_file)
        .output()
        .map_err(|e| format!("spawn sn-verify ok: {e}"))?;
    assert!(
        ok_out.status.success(),
        "sn-verify failed on valid MAX_TREE_DEPTH-2 file ({:?}):\n{}\n{}",
        ok_out.status,
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );

    let over_out = Command::new(bin)
        .args(["check"])
        .arg(&over_file)
        .output()
        .map_err(|e| format!("spawn sn-verify over: {e}"))?;
    assert!(
        !over_out.status.success() && over_out.status.code().is_some(),
        "expected clean non-zero exit on over-limit file, got {:?}",
        over_out.status
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&over_out.stdout),
        String::from_utf8_lossy(&over_out.stderr)
    );
    assert!(
        combined.contains("Tree depth exceeds the limit of 512 levels"),
        "expected depth-limit error in output, got:\n{combined}"
    );
    Ok(())
}

#[test]
fn sn_verify_binary_sanitizes_stderr_enforces_bounds_and_rejects_non_utf8() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");

    let evil_cmd = "\x1b[31m\x1b]0;t\x07\rspoof\u{202E}SRX-PQC-SK1:verify_canary_888";
    let bad = Command::new(bin)
        .arg(evil_cmd)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains('\u{202E}'));
    assert!(!stderr.contains("verify_canary_888"));

    let split_cmd = "SRX-PQC-\x1b[31mSK1:split_verify_ansi";
    let split_arg = "SRX-PQC-\u{009B}31mSK1:split_verify_c1";
    let split_bad = Command::new(bin)
        .args([split_cmd, split_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(split_bad.status.code(), Some(2));
    let split_stderr = String::from_utf8_lossy(&split_bad.stderr);
    assert!(!split_stderr.contains('\x1b'));
    assert!(!split_stderr.contains('\u{009B}'));
    assert!(!split_stderr.contains("split_verify_ansi"));
    assert!(!split_stderr.contains("split_verify_c1"));
    assert!(split_stderr.contains("[REDACTED:K-INV-12]"));

    let huge = "x".repeat(4_097);
    let long_path = Command::new(bin)
        .args(["check", &huge])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(long_path.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&long_path.stderr).contains("exceeds maximum length"));

    let many_args: Vec<String> = (0..257).map(|i| format!("arg{i}")).collect();
    let too_many = Command::new(bin)
        .args(&many_args)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(too_many.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&too_many.stderr).contains("too many CLI arguments"));

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
        let res = Command::new(bin)
            .arg(non_utf8)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(res.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&res.stderr).contains("CLI arguments must be valid UTF-8.")
        );
    }
    Ok(())
}

#[test]
fn cache_tampering_cannot_bypass_strict_no_trap_or_forge_verdict() -> Result<(), String> {
    let tmp = TempDir::new("cache-tamper")?;
    let cache_dir = tmp.path.join("cache");
    let src = "\
@trusted_extern
@no_trap
extern fn ext(x: U64) -> U64 ! {}

@no_trap
pub fn unk(x: U64) -> U64 ! {}
    ensures result > 0
{
    ext(x)
}
";
    let cfg = sn_verify::VerifyConfig {
        cache_dir: Some(cache_dir.clone()),
        ..sn_verify::VerifyConfig::default()
    };

    let rep1 = sn_verify::verify_source("tamper.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let f1 = rep1.find_fn("unk").ok_or("missing unk")?;
    assert!(!f1.cache_hit);
    assert!(f1.is_no_trap);
    assert_eq!(f1.verdict, VerifyVerdict::Unknown);

    let entries: Vec<PathBuf> = fs::read_dir(&cache_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("v1"))
        .collect();
    assert_eq!(entries.len(), 1, "expected one .v1 cache entry");
    let entry_path = &entries[0];

    let rep2 = sn_verify::verify_source("tamper.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let f2 = rep2.find_fn("unk").ok_or("missing unk")?;
    assert!(f2.cache_hit);
    assert!(f2.is_no_trap);
    assert!(rep2.has_strict_no_trap_failure());

    // Tamper `no_trap=true` -> `no_trap=false`: cache hit must be rejected and overwritten.
    let orig = fs::read_to_string(entry_path).map_err(|e| e.to_string())?;
    let forged_no_trap = orig.replace("no_trap=true", "no_trap=false");
    assert_ne!(forged_no_trap, orig);
    fs::write(entry_path, &forged_no_trap).map_err(|e| e.to_string())?;

    let rep3 = sn_verify::verify_source("tamper.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let f3 = rep3.find_fn("unk").ok_or("missing unk")?;
    assert!(!f3.cache_hit, "tampered no_trap=false entry must miss");
    assert!(f3.is_no_trap);
    assert!(rep3.has_strict_no_trap_failure());
    let healed = fs::read_to_string(entry_path).map_err(|e| e.to_string())?;
    assert!(healed.contains("no_trap=true"));

    // Tamper `verdict=unknown` -> `verdict=proved` while keeping `unknown=1`: must miss.
    let forged_verdict = healed.replace("verdict=unknown", "verdict=proved");
    assert_ne!(forged_verdict, healed);
    fs::write(entry_path, &forged_verdict).map_err(|e| e.to_string())?;

    let rep4 = sn_verify::verify_source("tamper.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let f4 = rep4.find_fn("unk").ok_or("missing unk")?;
    assert!(
        !f4.cache_hit,
        "inconsistent verdict=proved/unknown=1 entry must miss"
    );
    assert_eq!(f4.verdict, VerifyVerdict::Unknown);

    // `FnVerifyReport::to_jsonl` must strip/escape DEL, C1, astral invisible chars, and secrets in name.
    let dirty = FnVerifyReport {
        handle: "@fn:0".to_owned(),
        name: "f\u{007F}\u{009B}\u{E0100} SRX-PQC-SK1:name_canary_99".to_owned(),
        lane: VerifyLane::V1,
        solver_rlimit: 0,
        is_no_trap: false,
        verdict: VerifyVerdict::Unknown,
        proved: 0,
        refuted: 0,
        unknown: 1,
        vacuous: false,
        verify_ms: 0,
        cache_hit: false,
        cex: String::new(),
        obligations: Vec::new(),
    };
    let jsonl = dirty.to_jsonl();
    assert!(!jsonl.contains("name_canary_99"), "{jsonl}");
    assert!(jsonl.contains("[REDACTED:K-INV-12]"), "{jsonl}");
    assert!(!jsonl.contains('\u{007F}'), "{jsonl}");
    assert!(!jsonl.contains('\u{009B}'), "{jsonl}");
    assert!(!jsonl.contains('\u{E0100}'), "{jsonl}");
    Ok(())
}
