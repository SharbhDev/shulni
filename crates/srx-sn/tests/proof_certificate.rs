//! Integration tests for `ProofCertificateV1` depot packaging (`RFC-H4`).

use srx_sn::depot::{
    PROOF_CERTIFICATE_SCHEMA_VER, ProofCertificateV1, SN_ASSURE_CONTROLS, read_proof_certificate,
    write_proof_certificate,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "srx-sn-proof-cert-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

fn valid_cert() -> ProofCertificateV1 {
    let mut receipts = BTreeMap::new();
    for (idx, ctrl) in SN_ASSURE_CONTROLS.iter().enumerate() {
        receipts.insert((*ctrl).to_owned(), format!("{:x}", idx + 1).repeat(64));
    }
    ProofCertificateV1 {
        schema_ver: PROOF_CERTIFICATE_SCHEMA_VER,
        artifact_blake3_hex: "a".repeat(64),
        graph_root_blake3_hex: "b".repeat(64),
        check_tier0_passed: true,
        effect_row: vec!["Timer".to_owned(), "Io".to_owned()],
        sn_assure_receipts: receipts,
        cvc5_witness_blake3_hex: Some("c".repeat(64)),
        summary: "Tier 0 checks passed cleanly.".to_owned(),
    }
}

#[test]
fn proof_certificate_roundtrips_and_rejects_bad_inputs() -> Result<(), String> {
    let dir = temp_dir("roundtrip");
    let depot = dir.join(".srx-depot");
    let cert = valid_cert();

    let path = write_proof_certificate(&depot, &cert)?;
    assert!(path.exists());
    let loaded = read_proof_certificate(&depot, &cert.artifact_blake3_hex)?;
    assert_eq!(
        loaded.certificate_blake3_hex()?,
        cert.certificate_blake3_hex()?
    );
    assert_eq!(loaded.effect_row, vec!["Io".to_owned(), "Timer".to_owned()]);

    // Failed Tier 0 rejected.
    let mut bad = cert.clone();
    bad.check_tier0_passed = false;
    assert!(write_proof_certificate(&depot, &bad).is_err());

    // Zero digest rejected.
    let mut zero = cert.clone();
    zero.artifact_blake3_hex = "0".repeat(64);
    assert!(write_proof_certificate(&depot, &zero).is_err());

    // Missing SN-ASSURE control rejected.
    let mut missing = cert.clone();
    missing.sn_assure_receipts.remove("SN-ASSURE-06");
    assert!(write_proof_certificate(&depot, &missing).is_err());

    // Secret or BiDi in summary rejected.
    let mut secret = cert.clone();
    secret.summary = "leaked SRX-PQC-SK1:canary".to_owned();
    assert!(write_proof_certificate(&depot, &secret).is_err());
    let mut bidi = cert.clone();
    bidi.summary = "ok \u{202E} bad".to_owned();
    assert!(write_proof_certificate(&depot, &bidi).is_err());

    // Symlinked certificate file rejected on read.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_hex = "d".repeat(64);
        let sym_path = depot.join("proofs").join(format!("{sym_hex}.toml"));
        symlink(&path, &sym_path).map_err(|e| e.to_string())?;
        assert!(read_proof_certificate(&depot, &sym_hex).is_err());
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn proof_certificate_hardens_receipts_effects_toml_and_error_scrubbing() -> Result<(), String> {
    let dir = temp_dir("hardening");
    let depot = dir.join(".srx-depot");
    let cert = valid_cert();

    // Unknown/extra sn_assure_receipts keys fail validate/write and scrub secrets.
    let mut injected_rcpt = cert.clone();
    injected_rcpt
        .sn_assure_receipts
        .insert("FOO = \"bar\"".to_owned(), "e".repeat(64));
    assert!(injected_rcpt.validate().is_err());
    assert!(write_proof_certificate(&depot, &injected_rcpt).is_err());

    let mut secret_rcpt = cert.clone();
    secret_rcpt
        .sn_assure_receipts
        .insert("sk_live_rcpt_canary".to_owned(), "e".repeat(64));
    let rcpt_err = secret_rcpt.validate().err().unwrap_or_default();
    assert!(rcpt_err.contains("[REDACTED:K-INV-12]"), "{rcpt_err}");
    assert!(!rcpt_err.contains("rcpt_canary"), "{rcpt_err}");

    // Untrimmed, unknown, and secret+escape effect_row entries fail validate and scrub.
    for bad_eff in [" Io ", "Bogus"] {
        let mut eff_cert = cert.clone();
        eff_cert.effect_row = vec![bad_eff.to_owned()];
        assert!(
            eff_cert.validate().is_err(),
            "expected rejection for effect {bad_eff:?}"
        );
    }
    let mut secret_eff = cert.clone();
    secret_eff.effect_row = vec!["\x1b[31m\u{202E}sk_live_eff_canary".to_owned()];
    let eff_err = secret_eff.validate().err().unwrap_or_default();
    assert!(eff_err.contains("[REDACTED:K-INV-12]"), "{eff_err}");
    assert!(!eff_err.contains("eff_canary"), "{eff_err}");
    assert!(!eff_err.contains('\x1b') && !eff_err.contains('\u{202E}'));

    // parse_canonical_toml rejects signed schema_ver, interior quotes, and unknown receipt keys.
    let canonical = cert.to_canonical_toml()?;
    let signed_ver = canonical.replace("schema_ver = 1", "schema_ver = +1");
    assert!(ProofCertificateV1::parse_canonical_toml(&signed_ver).is_err());

    let interior_quote = canonical.replace(
        "summary = \"Tier 0 checks passed cleanly.\"",
        "summary = \"a\" \"b\"",
    );
    assert!(ProofCertificateV1::parse_canonical_toml(&interior_quote).is_err());

    let unknown_rcpt_toml = format!(
        "{canonical}receipt_SRX-PQC-SK1:rcpt_toml_canary = \"{}\"\n",
        "e".repeat(64)
    );
    let unknown_rcpt_err = ProofCertificateV1::parse_canonical_toml(&unknown_rcpt_toml)
        .err()
        .unwrap_or_default();
    assert!(
        unknown_rcpt_err.contains("[REDACTED:K-INV-12]"),
        "{unknown_rcpt_err}"
    );
    assert!(
        !unknown_rcpt_err.contains("rcpt_toml_canary"),
        "{unknown_rcpt_err}"
    );

    // parse_canonical_toml scrubs secrets in malformed lines, unquoted values, and unknown keys.
    for (label, bad_toml) in [
        ("malformed_line", "SRX-PQC-SK1:toml_canary\n".to_owned()),
        (
            "unquoted_val",
            "summary = SRX-PQC-SK1:toml_canary\n".to_owned(),
        ),
        (
            "unknown_key",
            "SRX-PQC-SK1:toml_canary = \"x\"\n".to_owned(),
        ),
    ] {
        let err = ProofCertificateV1::parse_canonical_toml(&bad_toml)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("[REDACTED:K-INV-12]"),
            "{label}: expected redaction in {err:?}"
        );
        assert!(
            !err.contains("toml_canary"),
            "{label}: leaked canary in {err:?}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
