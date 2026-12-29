//! Clean-twin and planted-positive liveness fixtures for `sn-verify` (`SN-ASSURE-06`, `V-INV-04`).

#![forbid(unsafe_code)]

use crate::ModuleVerifyReport;
use crate::report::{SarifAttestationMeta, sanitize_sarif_uri, to_attested_sarif};
use crate::scrub::scrub_secret_text;
use crate::sha256::sha256_hex;
use core::fmt;

/// Exit code emitted when any verifier liveness fixture detects an inert check (`V-INV-04`).
pub const EXIT_DETECTOR_INERT: u8 = 1;

/// Fail-closed error returned by [`run_liveness_suite`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivenessError {
    DetectorInert {
        fixture: &'static str,
        reason: &'static str,
    },
    CleanTwinFalsePositive {
        fixture: &'static str,
        reason: &'static str,
    },
}

impl fmt::Display for LivenessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DetectorInert { fixture, reason } => {
                write!(f, "DetectorInert({fixture}): {reason}")
            }
            Self::CleanTwinFalsePositive { fixture, reason } => {
                write!(f, "CleanTwinFalsePositive({fixture}): {reason}")
            }
        }
    }
}

/// Outcome for one clean-twin and planted-positive fixture pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LivenessFixtureResult {
    pub fixture: &'static str,
    pub clean_twin_passed: bool,
    pub planted_positive_caught: bool,
}

/// Aggregate result emitted by `sn-verify self-test`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivenessReport {
    pub fixtures: Vec<LivenessFixtureResult>,
    pub digest_sha256: String,
    pub all_passed: bool,
}

impl LivenessReport {
    /// Renders the liveness report as compact deterministic JSON.
    pub fn to_json(&self) -> String {
        let items: Vec<String> = self
            .fixtures
            .iter()
            .map(|f| {
                format!(
                    "{{\"fixture\":\"{}\",\"clean_twin_passed\":{},\"planted_positive_caught\":{}}}",
                    f.fixture, f.clean_twin_passed, f.planted_positive_caught
                )
            })
            .collect();
        format!(
            "{{\"all_passed\":{},\"digest_sha256\":\"{}\",\"fixtures\":[{}]}}",
            self.all_passed,
            self.digest_sha256,
            items.join(",")
        )
    }
}

fn eval_pair(
    fixture: &'static str,
    clean_ok: bool,
    planted_caught: bool,
    clean_reason: &'static str,
    inert_reason: &'static str,
) -> Result<LivenessFixtureResult, LivenessError> {
    if !clean_ok {
        return Err(LivenessError::CleanTwinFalsePositive {
            fixture,
            reason: clean_reason,
        });
    }
    if !planted_caught {
        return Err(LivenessError::DetectorInert {
            fixture,
            reason: inert_reason,
        });
    }
    Ok(LivenessFixtureResult {
        fixture,
        clean_twin_passed: true,
        planted_positive_caught: true,
    })
}

/// Executes all `SN-ASSURE-06` clean-twin and planted-positive verifier liveness fixtures.
pub fn run_liveness_suite() -> Result<LivenessReport, LivenessError> {
    let mut fixtures = Vec::new();

    let clean_uri = sanitize_sarif_uri("crates/demo/src/lib.sn");
    let bad_uri = sanitize_sarif_uri("../../secret/a\u{202E}b.sn");
    fixtures.push(eval_pair(
        "sarif-uri-hygiene",
        clean_uri == "crates/demo/src/lib.sn",
        !bad_uri.contains("..") && !bad_uri.contains('\u{202E}'),
        "clean relative URI altered",
        "traversal or BiDi character bypassed sanitize_sarif_uri",
    )?);

    let empty_rep = ModuleVerifyReport {
        functions: Vec::new(),
        trusted_extern_fns: 0,
        crypto_leaf_fns: 0,
        assumed_requires_fns: 0,
    };
    let good_meta = SarifAttestationMeta {
        target_tree_oid: "a".repeat(40),
        expires_at_unix_secs: 1_900_000_000,
        replay_nonce: "b".repeat(32),
    };
    let bad_meta = SarifAttestationMeta {
        target_tree_oid: "invalid".to_owned(),
        expires_at_unix_secs: 0,
        replay_nonce: String::new(),
    };
    let bundle_ok = to_attested_sarif(&empty_rep, "crates/demo/src/lib.sn", &good_meta)
        .is_ok_and(|b| b.report_sha256_hex.len() == 64);
    let bad_rejected = to_attested_sarif(&empty_rep, "lib.sn", &bad_meta).is_err();
    fixtures.push(eval_pair(
        "sarif-attestation-meta",
        bundle_ok,
        bad_rejected,
        "valid SarifAttestationMeta rejected",
        "invalid SarifAttestationMeta accepted",
    )?);

    let clean_txt = "module ok: zero findings";
    let planted_secret = "token=sk-proj-1234567890abcdef1234567890";
    fixtures.push(eval_pair(
        "secret-scrubbing",
        scrub_secret_text(clean_txt) == clean_txt,
        !scrub_secret_text(planted_secret).contains("1234567890abcdef"),
        "clean text altered by secret scrubber",
        "planted secret bypassed scrub_secret_text",
    )?);

    #[cfg(feature = "in-process-oracle")]
    {
        let cfg = crate::VerifyConfig::default();
        let clean_sn = "pub fn safe_div(a: U32, b: U32) -> U32 ! {} requires b > 0 { a / b }\n";
        let bad_sn = "pub fn bad_div(a: U32, b: U32) -> U32 ! {} { a / b }\n";
        let clean_proved = crate::verify_source("clean.sn", clean_sn, &cfg).is_ok_and(|r| {
            r.functions
                .iter()
                .all(|f| f.verdict == crate::VerifyVerdict::Proved)
        });
        let bad_caught = crate::verify_source("bad.sn", bad_sn, &cfg).is_ok_and(|r| {
            r.functions
                .iter()
                .any(|f| f.verdict != crate::VerifyVerdict::Proved)
        });
        fixtures.push(eval_pair(
            "oracle-div-safety",
            clean_proved,
            bad_caught,
            "guarded safe_div was not proved",
            "unguarded bad_div was falsely proved",
        )?);
    }

    fixtures.sort_by(|a, b| a.fixture.cmp(b.fixture));
    let mut preimage = String::new();
    for f in &fixtures {
        preimage.push_str(f.fixture);
        preimage.push(':');
        preimage.push(if f.clean_twin_passed { '1' } else { '0' });
        preimage.push(if f.planted_positive_caught { '1' } else { '0' });
        preimage.push('\n');
    }
    let digest_sha256 = sha256_hex(preimage.as_bytes());
    let all_passed = fixtures
        .iter()
        .all(|f| f.clean_twin_passed && f.planted_positive_caught);
    Ok(LivenessReport {
        fixtures,
        digest_sha256,
        all_passed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sn_assure_06_liveness_suite_passes_and_detects_inert_pair() -> Result<(), LivenessError> {
        let report = run_liveness_suite()?;
        assert!(report.all_passed);
        assert!(report.fixtures.len() >= 3);
        assert_eq!(report.digest_sha256.len(), 64);
        assert!(report.to_json().contains("\"all_passed\":true"));
        assert!(matches!(
            eval_pair("synthetic", true, false, "clean", "inert"),
            Err(LivenessError::DetectorInert {
                fixture: "synthetic",
                ..
            })
        ));
        assert!(matches!(
            eval_pair("synthetic", false, true, "fp", "inert"),
            Err(LivenessError::CleanTwinFalsePositive {
                fixture: "synthetic",
                ..
            })
        ));
        Ok(())
    }
}
