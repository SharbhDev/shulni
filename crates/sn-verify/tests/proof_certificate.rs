//! Integration tests for `sn-verify` `ProofCertificateV1` JSON emission (`RFC-H4`).

use sn_verify::{
    FnVerifyReport, ModuleVerifyReport, ProofCertificateSummary, VerifyLane, VerifyVerdict,
    render_proof_certificate_json,
};

fn sample_fn(name: &str, verdict: VerifyVerdict, is_no_trap: bool) -> FnVerifyReport {
    FnVerifyReport {
        handle: "@fn:0".to_owned(),
        name: name.to_owned(),
        lane: VerifyLane::V1,
        solver_rlimit: 0,
        is_no_trap,
        verdict,
        proved: usize::from(verdict == VerifyVerdict::Proved),
        refuted: usize::from(verdict == VerifyVerdict::Refuted),
        unknown: usize::from(verdict == VerifyVerdict::Unknown),
        vacuous: false,
        verify_ms: 1,
        cache_hit: false,
        cex: String::new(),
        obligations: Vec::new(),
    }
}

#[test]
fn proof_certificate_json_emits_tier0_witness_no_trap_and_scrubs_secrets() -> Result<(), String> {
    let report = ModuleVerifyReport {
        functions: vec![sample_fn("safe_add", VerifyVerdict::Proved, true)],
        trusted_extern_fns: 0,
        crypto_leaf_fns: 0,
        assumed_requires_fns: 0,
    };
    let art = "a".repeat(64);
    let root = "b".repeat(64);
    let wit = "c".repeat(64);

    let json = render_proof_certificate_json(&report, &art, &root, Some(&wit))?;
    assert!(json.contains("\"check_tier0_passed\":true"));
    assert!(json.contains(&format!("\"cvc5_witness_blake3_hex\":\"{wit}\"")));
    assert!(json.contains("\"SN-ASSURE-01\":\"pass\""));
    assert!(json.contains("\"SN-ASSURE-06\":\"pass\""));

    // Invalid / zero digests fail closed.
    assert!(render_proof_certificate_json(&report, &"0".repeat(64), &root, None).is_err());
    assert!(render_proof_certificate_json(&report, &art, "short", None).is_err());
    assert!(render_proof_certificate_json(&report, &art, &root, Some(&"0".repeat(64))).is_err());

    // Strict @no_trap failure marks check_tier0_passed false.
    let failing = ModuleVerifyReport {
        functions: vec![sample_fn(
            "leak_SRX-PQC-SK1:canary",
            VerifyVerdict::Unknown,
            true,
        )],
        trusted_extern_fns: 0,
        crypto_leaf_fns: 0,
        assumed_requires_fns: 0,
    };
    assert!(!ProofCertificateSummary::from_report(&failing).tier0_passed);
    let fail_json = render_proof_certificate_json(&failing, &art, &root, None)?;
    assert!(fail_json.contains("\"check_tier0_passed\":false"));
    assert!(fail_json.contains("\"SN-ASSURE-01\":\"fail\""));
    assert!(!fail_json.contains("canary"));
    assert!(fail_json.contains("[REDACTED:K-INV-12]"));
    Ok(())
}
