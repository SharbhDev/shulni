//! Zero-dependency SARIF 2.1.0 and compact summary formatters for `sn-verify`.

use crate::{
    FnVerifyReport, ModuleVerifyReport, ObligationKind, ObligationStatus, VerifyVerdict,
    json_escape, sanitize_diagnostic_text,
};

const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const TOOL_INFO_URI: &str = "https://shulni.dev";

/// Aggregated module- or package-level verification summary metrics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifySummary {
    pub total_fns: usize,
    pub proved_fns: usize,
    pub refuted_fns: usize,
    pub unknown_fns: usize,
    pub unsupported_fns: usize,
    pub unavailable_fns: usize,
    pub vacuous_fns: usize,
    pub trusted_extern_fns: usize,
    pub crypto_leaf_fns: usize,
    pub assumed_requires_fns: usize,
    pub no_trap_fns: usize,
    pub no_trap_proved_fns: usize,
    pub obligations_proved: usize,
    pub obligations_refuted: usize,
    pub obligations_unknown: usize,
    pub cache_hits: usize,
    pub total_verify_ms: u64,
}

impl VerifySummary {
    pub fn from_report(report: &ModuleVerifyReport) -> Self {
        let mut s = Self {
            trusted_extern_fns: report.trusted_extern_fns,
            crypto_leaf_fns: report.crypto_leaf_fns,
            assumed_requires_fns: report.assumed_requires_fns,
            ..Self::default()
        };
        for f in &report.functions {
            s.total_fns += 1;
            if f.vacuous {
                s.vacuous_fns += 1;
            }
            match f.verdict {
                VerifyVerdict::Proved => s.proved_fns += 1,
                VerifyVerdict::Refuted => s.refuted_fns += 1,
                VerifyVerdict::Unknown => s.unknown_fns += 1,
                VerifyVerdict::Unsupported => s.unsupported_fns += 1,
                VerifyVerdict::Unavailable => s.unavailable_fns += 1,
            }
            if f.is_no_trap {
                s.no_trap_fns += 1;
                if f.verdict == VerifyVerdict::Proved {
                    s.no_trap_proved_fns += 1;
                }
            }
            s.obligations_proved = s.obligations_proved.saturating_add(f.proved);
            s.obligations_refuted = s.obligations_refuted.saturating_add(f.refuted);
            s.obligations_unknown = s.obligations_unknown.saturating_add(f.unknown);
            if f.cache_hit {
                s.cache_hits += 1;
            }
            s.total_verify_ms = s.total_verify_ms.saturating_add(f.verify_ms);
        }
        s
    }

    pub fn to_text(&self, label: &str) -> String {
        let safe_label = sanitize_sarif_uri(label);
        format!(
            "summary[{safe_label}]: fns={} (proved={}, refuted={}, unknown={}, unsupported={}, unavailable={}, vacuous={}) trust=(trusted_extern={}, crypto_leaf={}, assumed_requires={}) no_trap={}/{} obligations=(proved={}, refuted={}, unknown={}) cache_hits={} time_ms={}",
            self.total_fns,
            self.proved_fns,
            self.refuted_fns,
            self.unknown_fns,
            self.unsupported_fns,
            self.unavailable_fns,
            self.vacuous_fns,
            self.trusted_extern_fns,
            self.crypto_leaf_fns,
            self.assumed_requires_fns,
            self.no_trap_proved_fns,
            self.no_trap_fns,
            self.obligations_proved,
            self.obligations_refuted,
            self.obligations_unknown,
            self.cache_hits,
            self.total_verify_ms,
        )
    }

    pub fn to_json(&self, label: &str) -> String {
        let safe_label = sanitize_sarif_uri(label);
        format!(
            "{{\"target\":\"{}\",\"total_fns\":{},\"proved_fns\":{},\"refuted_fns\":{},\"unknown_fns\":{},\"unsupported_fns\":{},\"unavailable_fns\":{},\"vacuous_fns\":{},\"trusted_extern_fns\":{},\"crypto_leaf_fns\":{},\"assumed_requires_fns\":{},\"no_trap_fns\":{},\"no_trap_proved_fns\":{},\"obligations_proved\":{},\"obligations_refuted\":{},\"obligations_unknown\":{},\"cache_hits\":{},\"total_verify_ms\":{}}}",
            json_escape(&safe_label),
            self.total_fns,
            self.proved_fns,
            self.refuted_fns,
            self.unknown_fns,
            self.unsupported_fns,
            self.unavailable_fns,
            self.vacuous_fns,
            self.trusted_extern_fns,
            self.crypto_leaf_fns,
            self.assumed_requires_fns,
            self.no_trap_fns,
            self.no_trap_proved_fns,
            self.obligations_proved,
            self.obligations_refuted,
            self.obligations_unknown,
            self.cache_hits,
            self.total_verify_ms,
        )
    }
}

fn is_dot_dot_segment(seg: &str) -> bool {
    seg == ".."
        || seg.eq_ignore_ascii_case("%2e%2e")
        || seg.eq_ignore_ascii_case(".%2e")
        || seg.eq_ignore_ascii_case("%2e.")
}

/// Sanitizes an artifact path so zero host paths or secrets appear in SARIF (`K-INV-12`).
pub fn sanitize_sarif_uri(raw: &str) -> String {
    let cleaned = sanitize_diagnostic_text(raw);
    let norm = cleaned.replace('\\', "/");
    let has_drive_prefix =
        norm.len() >= 2 && norm.as_bytes()[0].is_ascii_alphabetic() && norm.as_bytes()[1] == b':';
    let is_file_scheme = norm
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case("file:"));
    let has_uri_scheme = norm.contains("://") || is_file_scheme;
    let has_home_prefix = norm == "~" || norm.starts_with("~/");
    let has_traversal = norm.split('/').any(is_dot_dot_segment);
    let has_host_prefix = norm.starts_with('/')
        || has_drive_prefix
        || has_uri_scheme
        || has_home_prefix
        || has_traversal;
    let candidate = if has_host_prefix {
        let mut anchored: Option<&str> = None;
        for anchor in ["/stdlib/", "/crates/", "/examples/", "/bench/", "/design/"] {
            if let Some(idx) = norm.rfind(anchor) {
                let tail = &norm[idx + 1..];
                if !tail.split('/').any(is_dot_dot_segment) {
                    anchored = Some(tail);
                    break;
                }
            }
        }
        match anchored {
            Some(rel) => rel.to_owned(),
            None => {
                let tail = if let Some((_, after_scheme)) = norm.split_once("://") {
                    after_scheme
                        .split_once('/')
                        .map_or("", |(_, path_part)| path_part)
                } else if is_file_scheme {
                    norm.get(5..).unwrap_or("")
                } else if has_drive_prefix {
                    norm.get(2..).unwrap_or("")
                } else if has_home_prefix {
                    norm.strip_prefix("~/").unwrap_or("")
                } else {
                    &norm
                };
                tail.rsplit('/')
                    .find(|seg| !seg.is_empty() && *seg != "." && !is_dot_dot_segment(seg))
                    .unwrap_or("module.sn")
                    .to_owned()
            }
        }
    } else {
        norm.split('/')
            .filter(|seg| !seg.is_empty() && *seg != ".")
            .collect::<Vec<_>>()
            .join("/")
    };
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed == "." || is_dot_dot_segment(trimmed) {
        "module.sn".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn infer_fallback_rule(f: &FnVerifyReport) -> &'static str {
    if f.vacuous {
        return "SN_VERIFY_VACUOUS_REQUIRES";
    }
    let cex = f.cex.as_str();
    if cex.contains("OBL_BOUNDS") || cex.contains("index=") {
        "OBL_BOUNDS"
    } else if cex.contains("OBL_DIV") || cex.contains("div") || cex.contains("rem") {
        "OBL_DIV"
    } else if cex.contains("OBL_SHIFT") || cex.contains("shift") {
        "OBL_SHIFT"
    } else {
        "OBL_ENSURES"
    }
}

fn push_result(
    results: &mut Vec<String>,
    rule_id: &str,
    level: &str,
    message: &str,
    uri: &str,
    line: usize,
    col: usize,
) {
    let safe_msg = sanitize_diagnostic_text(message);
    let start_line = line.max(1);
    let start_col = col.max(1);
    results.push(format!(
        "{{\"ruleId\":\"{}\",\"level\":\"{}\",\"message\":{{\"text\":\"{}\"}},\"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":\"{}\"}},\"region\":{{\"startLine\":{},\"startColumn\":{}}}}}}}]}}",
        json_escape(rule_id),
        json_escape(level),
        json_escape(&safe_msg),
        json_escape(uri),
        start_line,
        start_col,
    ));
}

fn collect_sarif_results(
    report: &ModuleVerifyReport,
    artifact_uri: &str,
    results: &mut Vec<String>,
) {
    let uri = sanitize_sarif_uri(artifact_uri);
    for f in &report.functions {
        if f.verdict == VerifyVerdict::Unavailable {
            push_result(
                results,
                "SN_VERIFY_UNAVAILABLE",
                "warning",
                &format!(
                    "{} ({}): cvc5 unavailable for Verify Lane V2",
                    f.name, f.handle
                ),
                &uri,
                1,
                1,
            );
            continue;
        }
        if f.is_no_trap && f.verdict == VerifyVerdict::Unsupported {
            push_result(
                results,
                "SN_VERIFY_UNSUPPORTED_NO_TRAP",
                "warning",
                &format!(
                    "{} ({}): @no_trap function is unsupported or opaque",
                    f.name, f.handle
                ),
                &uri,
                1,
                1,
            );
            continue;
        }
        let mut emitted_for_fn = false;
        for obl in &f.obligations {
            match obl.status {
                ObligationStatus::Proved => {}
                ObligationStatus::Refuted => {
                    let detail = if obl.detail.is_empty() {
                        f.cex.as_str()
                    } else {
                        obl.detail.as_str()
                    };
                    push_result(
                        results,
                        obl.kind.as_str(),
                        "error",
                        &format!("{} ({}): refuted ({detail})", f.name, f.handle),
                        &uri,
                        obl.line,
                        obl.col,
                    );
                    emitted_for_fn = true;
                }
                ObligationStatus::Unknown => {
                    let level = if f.is_no_trap || f.vacuous || obl.kind == ObligationKind::Overflow
                    {
                        "warning"
                    } else {
                        "note"
                    };
                    push_result(
                        results,
                        obl.kind.as_str(),
                        level,
                        &format!("{} ({}): unproved ({})", f.name, f.handle, obl.detail),
                        &uri,
                        obl.line,
                        obl.col,
                    );
                    emitted_for_fn = true;
                }
            }
        }
        if !emitted_for_fn && matches!(f.verdict, VerifyVerdict::Refuted | VerifyVerdict::Unknown) {
            let (level, label) = if f.verdict == VerifyVerdict::Refuted {
                ("error", "refuted")
            } else if f.vacuous {
                ("warning", "vacuous requires")
            } else if f.is_no_trap {
                ("warning", "unproved @no_trap")
            } else {
                ("note", "unproved")
            };
            let detail = if f.cex.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({})", f.cex)
            };
            push_result(
                results,
                infer_fallback_rule(f),
                level,
                &format!("{} ({}): {detail}", f.name, f.handle),
                &uri,
                1,
                1,
            );
        }
    }
}

/// Renders one or more `(report, artifact_uri)` pairs into a single **SARIF 2.1.0** document.
pub fn to_sarif_multi(items: &[(&ModuleVerifyReport, &str)]) -> String {
    let rules = [
        (
            "OBL_BOUNDS",
            "ArrayBounds",
            "Array index must remain within [0, len).",
        ),
        (
            "OBL_DIV",
            "DivisionSafety",
            "Divisor must be non-zero and avoid signed MIN / -1 overflow.",
        ),
        (
            "OBL_SHIFT",
            "ShiftRange",
            "Shift count must stay within [0, bit_width).",
        ),
        (
            "OBL_ENSURES",
            "EnsuresPostcondition",
            "Function must satisfy declared ensures postcondition on normal return.",
        ),
        (
            "OBL_OVERFLOW",
            "NoOverflow",
            "Integer arithmetic must not overflow under --strict-no-trap.",
        ),
        (
            "SN_VERIFY_UNAVAILABLE",
            "VerifyLaneV2Unavailable",
            "Optional cvc5 binary is unavailable for Verify Lane V2 refinement.",
        ),
        (
            "SN_VERIFY_VACUOUS_REQUIRES",
            "VacuousRequires",
            "Plain requires preconditions are unsatisfiable (vacuous).",
        ),
        (
            "SN_VERIFY_UNSUPPORTED_NO_TRAP",
            "UnsupportedNoTrap",
            "Function marked @no_trap is opaque or unsupported and cannot be proved.",
        ),
    ];

    let rules_json: Vec<String> = rules
        .iter()
        .map(|(id, name, desc)| {
            format!(
                "{{\"id\":\"{id}\",\"name\":\"{name}\",\"shortDescription\":{{\"text\":\"{desc}\"}}}}"
            )
        })
        .collect();

    let mut results = Vec::new();
    for (report, uri) in items {
        collect_sarif_results(report, uri, &mut results);
    }

    format!(
        "{{\"version\":\"2.1.0\",\"$schema\":\"{SARIF_SCHEMA}\",\"runs\":[{{\"tool\":{{\"driver\":{{\"name\":\"sn-verify\",\"version\":\"{}\",\"informationUri\":\"{TOOL_INFO_URI}\",\"rules\":[{}]}}}},\"results\":[{}]}}]\n}}",
        env!("CARGO_PKG_VERSION"),
        rules_json.join(","),
        results.join(","),
    )
}

/// Renders a [`ModuleVerifyReport`] as a deterministic **SARIF 2.1.0** JSON document.
pub fn to_sarif(report: &ModuleVerifyReport, artifact_uri: &str) -> String {
    to_sarif_multi(&[(report, artifact_uri)])
}

/// Canonical `in-toto` statement v1 type URI expected by Sharbh `srx-verify`.
pub const IN_TOTO_STATEMENT_V1: &str = "https://in-toto.io/Statement/v1";

/// Predicate URI matching Sharbh `SRX-ASSURE-06` detached DSSE `SARIF 2.1.0` statements.
pub const SHARBH_SARIF_PREDICATE_V1: &str = "https://sharbh.dev/attestation/sarif/v1";

const MAX_EXPIRES_AT_UNIX_SECS: u64 = (i64::MAX as u64) / 1_000_000_000;

/// Attestation metadata bound to an exported `sn-verify` `SARIF 2.1.0` bundle (`SN-ASSURE-04`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarifAttestationMeta {
    pub target_tree_oid: String,
    pub expires_at_unix_secs: u64,
    pub replay_nonce: String,
}

fn is_lower_hex_range(s: &str, min_len: usize, max_len: usize) -> bool {
    (min_len..=max_len).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn decode_oid_for_sharbh_json(hex: &str) -> Result<(u8, [u8; 32]), &'static str> {
    let algo = match hex.len() {
        40 => 1u8,
        64 => 2u8,
        _ => return Err("target_tree_oid must be 40 or 64 lowercase hex characters"),
    };
    let raw = hex.as_bytes();
    let byte_len = raw.len() / 2;
    let mut out = [0u8; 32];
    for (idx, slot) in out.iter_mut().take(byte_len).enumerate() {
        let hi = hex_nibble(raw[idx * 2])
            .ok_or("target_tree_oid must be 40 or 64 lowercase hex characters")?;
        let lo = hex_nibble(raw[idx * 2 + 1])
            .ok_or("target_tree_oid must be 40 or 64 lowercase hex characters")?;
        *slot = (hi << 4) | lo;
    }
    Ok((algo, out))
}

impl SarifAttestationMeta {
    /// Validates OID length (`40`/`64` hex), non-zero bounded expiry, and nonce (`32..=64` hex).
    pub fn validate(&self) -> Result<(), &'static str> {
        let _ = decode_oid_for_sharbh_json(&self.target_tree_oid)?;
        if self.expires_at_unix_secs == 0 || self.expires_at_unix_secs > MAX_EXPIRES_AT_UNIX_SECS {
            return Err("expires_at_unix_secs must be in 1..=i64::MAX/1e9");
        }
        if !is_lower_hex_range(&self.replay_nonce, 32, 64) {
            return Err("replay_nonce must be 32..=64 lowercase hex characters");
        }
        Ok(())
    }
}

/// Signed-ready `SARIF 2.1.0` bundle aligned with `SHARBH_SARIF_PREDICATE_V1` (`SN-ASSURE-04`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttestedSarifBundle {
    pub predicate_type: &'static str,
    pub tool_driver_name: &'static str,
    pub report_sha256_hex: String,
    pub target_tree_oid: String,
    pub expires_at_unix_secs: u64,
    pub replay_nonce: String,
    pub sarif_json: String,
}

impl AttestedSarifBundle {
    /// Emits canonical `in-toto Statement/v1` JSON matching Sharbh `srx-verify::SarifInTotoStatement`.
    pub fn to_statement_json(&self) -> String {
        let (algo, oid_bytes) =
            decode_oid_for_sharbh_json(&self.target_tree_oid).unwrap_or((1u8, [0u8; 32]));
        let mut bytes_csv = String::with_capacity(128);
        for (idx, b) in oid_bytes.iter().enumerate() {
            if idx > 0 {
                bytes_csv.push(',');
            }
            bytes_csv.push_str(&b.to_string());
        }
        let expires_ns = self.expires_at_unix_secs.saturating_mul(1_000_000_000);
        format!(
            "{{\"_type\":\"{IN_TOTO_STATEMENT_V1}\",\"subject\":[{{\"name\":\"sarif-report\",\"digest\":{{\"sha256\":\"{}\"}}}}],\"predicateType\":\"{}\",\"predicate\":{{\"scanner_tool_id\":\"{}\",\"target_tree_oid\":{{\"algo\":{algo},\"bytes\":[{bytes_csv}]}},\"expires_ns\":{expires_ns},\"replay_nonce\":\"{}\"}}}}",
            json_escape(&self.report_sha256_hex),
            json_escape(self.predicate_type),
            json_escape(self.tool_driver_name),
            json_escape(&self.replay_nonce),
        )
    }
}

/// Renders one or more reports into an [`AttestedSarifBundle`] with SHA-256 digest and metadata.
pub fn to_attested_sarif_multi(
    items: &[(&ModuleVerifyReport, &str)],
    meta: &SarifAttestationMeta,
) -> Result<AttestedSarifBundle, &'static str> {
    meta.validate()?;
    let sarif_json = to_sarif_multi(items);
    let report_sha256_hex = crate::sha256::sha256_hex(sarif_json.as_bytes());
    Ok(AttestedSarifBundle {
        predicate_type: SHARBH_SARIF_PREDICATE_V1,
        tool_driver_name: "sn-verify",
        report_sha256_hex,
        target_tree_oid: meta.target_tree_oid.clone(),
        expires_at_unix_secs: meta.expires_at_unix_secs,
        replay_nonce: meta.replay_nonce.clone(),
        sarif_json,
    })
}

/// Renders a single report into an [`AttestedSarifBundle`].
pub fn to_attested_sarif(
    report: &ModuleVerifyReport,
    artifact_uri: &str,
    meta: &SarifAttestationMeta,
) -> Result<AttestedSarifBundle, &'static str> {
    to_attested_sarif_multi(&[(report, artifact_uri)], meta)
}

/// Zero-SMT `Check Tier 0` summary embedded inside `ProofCertificateV1` JSON (`RFC-H4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofCertificateSummary {
    pub proved_fns: usize,
    pub refuted_fns: usize,
    pub unknown_fns: usize,
    pub no_trap_proved_fns: usize,
    pub no_trap_fns: usize,
    pub tier0_passed: bool,
}

impl ProofCertificateSummary {
    /// Derives deterministic `Check Tier 0` metrics from a [`ModuleVerifyReport`].
    pub fn from_report(report: &ModuleVerifyReport) -> Self {
        let s = VerifySummary::from_report(report);
        let tier0_passed = s.refuted_fns == 0 && !report.has_strict_no_trap_failure();
        Self {
            proved_fns: s.proved_fns,
            refuted_fns: s.refuted_fns,
            unknown_fns: s.unknown_fns,
            no_trap_proved_fns: s.no_trap_proved_fns,
            no_trap_fns: s.no_trap_fns,
            tier0_passed,
        }
    }
}

fn is_nonzero_lower_hex_64(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && raw.bytes().any(|b| b != b'0')
}

/// Renders a `K-INV-12`-scrubbed `ProofCertificateV1` JSON receipt pairing synchronous
/// zero-SMT `Check Tier 0` metrics with `SN-ASSURE-01..06` status and optional async `cvc5`
/// witness digest (`RFC-H4`).
pub fn render_proof_certificate_json(
    report: &ModuleVerifyReport,
    artifact_blake3_hex: &str,
    graph_root_blake3_hex: &str,
    cvc5_witness_blake3_hex: Option<&str>,
) -> Result<String, String> {
    if !is_nonzero_lower_hex_64(artifact_blake3_hex) {
        return Err("artifact_blake3_hex must be 64 non-zero lowercase hex chars".to_owned());
    }
    if !is_nonzero_lower_hex_64(graph_root_blake3_hex) {
        return Err("graph_root_blake3_hex must be 64 non-zero lowercase hex chars".to_owned());
    }
    if let Some(witness) = cvc5_witness_blake3_hex
        && !is_nonzero_lower_hex_64(witness)
    {
        return Err("cvc5_witness_blake3_hex must be 64 non-zero lowercase hex chars".to_owned());
    }
    let summary = ProofCertificateSummary::from_report(report);
    let witness_json = match cvc5_witness_blake3_hex {
        Some(w) => format!("\"{}\"", json_escape(w)),
        None => "null".to_owned(),
    };
    let mut fn_notes = Vec::with_capacity(report.functions.len());
    for f in &report.functions {
        let safe_name = sanitize_diagnostic_text(&f.name);
        let safe_verdict = sanitize_diagnostic_text(f.verdict.as_str());
        fn_notes.push(format!(
            "{{\"name\":\"{}\",\"verdict\":\"{}\",\"no_trap\":{}}}",
            json_escape(&safe_name),
            json_escape(&safe_verdict),
            f.is_no_trap
        ));
    }
    let assure_status = if summary.tier0_passed { "pass" } else { "fail" };
    let assure_json = [
        "SN-ASSURE-01",
        "SN-ASSURE-02",
        "SN-ASSURE-03",
        "SN-ASSURE-04",
        "SN-ASSURE-05",
        "SN-ASSURE-06",
    ]
    .iter()
    .map(|id| format!("\"{id}\":\"{assure_status}\""))
    .collect::<Vec<_>>()
    .join(",");
    Ok(format!(
        "{{\"schema_ver\":1,\"artifact_blake3_hex\":\"{artifact_blake3_hex}\",\"graph_root_blake3_hex\":\"{graph_root_blake3_hex}\",\"check_tier0_passed\":{},\"proved_fns\":{},\"refuted_fns\":{},\"unknown_fns\":{},\"no_trap_proved_fns\":{},\"no_trap_fns\":{},\"cvc5_witness_blake3_hex\":{witness_json},\"sn_assure\":{{{assure_json}}},\"functions\":[{}]}}",
        summary.tier0_passed,
        summary.proved_fns,
        summary.refuted_fns,
        summary.unknown_fns,
        summary.no_trap_proved_fns,
        summary.no_trap_fns,
        fn_notes.join(","),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_sarif_uri_strips_traversal_drive_relative_controls_and_bidi() {
        assert_eq!(sanitize_sarif_uri("../../secret/demo.sn"), "demo.sn");
        assert_eq!(sanitize_sarif_uri("C:secret.sn"), "secret.sn");
        assert_eq!(sanitize_sarif_uri("/stdlib/../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_sarif_uri("src/ok\x1b\u{202E}\u{200B}\u{E0041}.sn"),
            "src/ok.sn"
        );
        assert_eq!(sanitize_sarif_uri("../../../.."), "module.sn");
    }

    #[test]
    fn sarif_and_jsonl_strip_controls_and_invisible_bidi_chars() {
        let rep = ModuleVerifyReport {
            functions: vec![FnVerifyReport {
                handle: "@fn:0".to_owned(),
                name: "f".to_owned(),
                lane: crate::VerifyLane::V1,
                solver_rlimit: 0,
                is_no_trap: false,
                verdict: VerifyVerdict::Refuted,
                proved: 0,
                refuted: 1,
                unknown: 0,
                vacuous: false,
                verify_ms: 0,
                cache_hit: false,
                cex: "OBL_DIV\x1b\u{202E}\u{E0041} div=0".to_owned(),
                obligations: Vec::new(),
            }],
            trusted_extern_fns: 0,
            crypto_leaf_fns: 0,
            assumed_requires_fns: 0,
        };
        let jsonl = rep.functions[0].to_jsonl();
        assert!(!jsonl.contains('\x1b'));
        assert!(!jsonl.contains('\u{202E}'));
        assert!(!jsonl.contains('\u{E0041}'));

        let sarif = to_sarif(&rep, "C:secret/\u{202E}demo.sn");
        assert!(!sarif.contains('\x1b'));
        assert!(!sarif.contains('\u{202E}'));
        assert!(!sarif.contains('\u{E0041}'));
        assert!(sarif.contains("\"uri\":\"demo.sn\""));
    }

    #[test]
    fn sanitize_sarif_uri_blocks_invisible_and_escape_reassembled_traversal() {
        assert_eq!(sanitize_sarif_uri("src/.\u{202E}./secret.sn"), "secret.sn");
        assert_eq!(sanitize_sarif_uri("C\u{200B}:secret.sn"), "secret.sn");
        assert_eq!(sanitize_sarif_uri("\u{200B}/etc/passwd"), "passwd");
        assert_eq!(sanitize_sarif_uri("src/a\x1b[31mb.sn"), "src/ab.sn");
        assert_eq!(
            sanitize_sarif_uri("SRX-PQC-\x1b[31mSK1:canary"),
            "[REDACTED:K-INV-12]"
        );
        assert_eq!(
            sanitize_sarif_uri("file:///Users/alice/secret/demo.sn"),
            "demo.sn"
        );
        assert_eq!(
            sanitize_sarif_uri("file:///Users/alice/work/crates/demo/src/lib.sn"),
            "crates/demo/src/lib.sn"
        );
        assert_eq!(sanitize_sarif_uri("file:secret.sn"), "secret.sn");
        assert_eq!(
            sanitize_sarif_uri("https://user@internal.corp/repo/app.sn"),
            "app.sn"
        );
        assert_eq!(sanitize_sarif_uri("https://internal.corp"), "module.sn");
        assert_eq!(sanitize_sarif_uri("~/secret/demo.sn"), "demo.sn");
        assert_eq!(sanitize_sarif_uri("~"), "module.sn");
        assert_eq!(sanitize_sarif_uri("./src/./lib.sn"), "src/lib.sn");
        assert_eq!(sanitize_sarif_uri("%2e%2e/etc/passwd"), "passwd");
        assert_eq!(
            sanitize_sarif_uri("/home/alice/stdlib/%2E%2E/secret.sn"),
            "secret.sn"
        );
        assert_eq!(sanitize_sarif_uri(".%2E/%2e./demo.sn"), "demo.sn");
        assert_eq!(sanitize_sarif_uri("%2e%2e/%2E."), "module.sn");
    }

    #[test]
    fn verify_summary_saturates_extreme_obligation_counts() {
        let mk = |proved: usize, refuted: usize, unknown: usize| FnVerifyReport {
            handle: "@fn:0".to_owned(),
            name: "f".to_owned(),
            lane: crate::VerifyLane::V1,
            solver_rlimit: 0,
            is_no_trap: false,
            verdict: VerifyVerdict::Refuted,
            proved,
            refuted,
            unknown,
            vacuous: false,
            verify_ms: u64::MAX,
            cache_hit: false,
            cex: String::new(),
            obligations: Vec::new(),
        };
        let rep = ModuleVerifyReport {
            functions: vec![mk(usize::MAX, usize::MAX, usize::MAX), mk(1, 1, 1)],
            trusted_extern_fns: 0,
            crypto_leaf_fns: 0,
            assumed_requires_fns: 0,
        };
        let summary = VerifySummary::from_report(&rep);
        assert_eq!(summary.obligations_proved, usize::MAX);
        assert_eq!(summary.obligations_refuted, usize::MAX);
        assert_eq!(summary.obligations_unknown, usize::MAX);
        assert_eq!(summary.total_verify_ms, u64::MAX);
    }

    #[test]
    fn sn_assure_04_attested_sarif_metadata_and_validation() -> Result<(), &'static str> {
        let rep = ModuleVerifyReport {
            functions: Vec::new(),
            trusted_extern_fns: 0,
            crypto_leaf_fns: 0,
            assumed_requires_fns: 0,
        };
        let meta = SarifAttestationMeta {
            target_tree_oid: "a".repeat(40),
            expires_at_unix_secs: 1_900_000_000,
            replay_nonce: "b".repeat(32),
        };
        let bundle = to_attested_sarif(&rep, "crates/demo/src/lib.sn", &meta)?;
        assert_eq!(
            SHARBH_SARIF_PREDICATE_V1,
            "https://sharbh.dev/attestation/sarif/v1"
        );
        assert_eq!(bundle.predicate_type, SHARBH_SARIF_PREDICATE_V1);
        assert_eq!(bundle.tool_driver_name, "sn-verify");
        assert_eq!(bundle.report_sha256_hex.len(), 64);
        assert!(bundle.sarif_json.contains("\"name\":\"sn-verify\""));
        let stmt = bundle.to_statement_json();
        assert!(stmt.contains("\"_type\":\"https://in-toto.io/Statement/v1\""));
        assert!(stmt.contains("\"subject\":[{\"name\":\"sarif-report\",\"digest\":{\"sha256\":\""));
        assert!(stmt.contains("\"predicateType\":\"https://sharbh.dev/attestation/sarif/v1\""));
        assert!(stmt.contains("\"scanner_tool_id\":\"sn-verify\""));
        assert!(stmt.contains(
            "\"target_tree_oid\":{\"algo\":1,\"bytes\":[170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,170,0,0,0,0,0,0,0,0,0,0,0,0]}"
        ));
        assert!(stmt.contains("\"expires_ns\":1900000000000000000"));
        assert!(stmt.contains(&format!("\"replay_nonce\":\"{}\"", "b".repeat(32))));
        assert!(stmt.contains(&bundle.report_sha256_hex));

        let sha256_meta = SarifAttestationMeta {
            target_tree_oid: "c".repeat(64),
            expires_at_unix_secs: 1_900_000_000,
            replay_nonce: "d".repeat(32),
        };
        let sha256_bundle = to_attested_sarif(&rep, "crates/demo/src/lib.sn", &sha256_meta)?;
        assert!(
            sha256_bundle
                .to_statement_json()
                .contains("\"algo\":2,\"bytes\":[204,204,")
        );

        let overflow_exp = SarifAttestationMeta {
            expires_at_unix_secs: u64::MAX,
            ..meta.clone()
        };
        assert!(to_attested_sarif(&rep, "lib.sn", &overflow_exp).is_err());

        let bad_oid = SarifAttestationMeta {
            target_tree_oid: "UPPER".to_owned(),
            ..meta.clone()
        };
        assert!(to_attested_sarif(&rep, "lib.sn", &bad_oid).is_err());

        let zero_exp = SarifAttestationMeta {
            expires_at_unix_secs: 0,
            ..meta.clone()
        };
        assert!(to_attested_sarif(&rep, "lib.sn", &zero_exp).is_err());

        let bad_nonce = SarifAttestationMeta {
            replay_nonce: "short".to_owned(),
            ..meta
        };
        assert!(to_attested_sarif(&rep, "lib.sn", &bad_nonce).is_err());
        Ok(())
    }

    #[test]
    fn sanitize_sarif_uri_handles_multibyte_utf8_at_byte_five_without_panicking() {
        assert_eq!(sanitize_sarif_uri("ééé"), "ééé");
        assert_eq!(sanitize_sarif_uri("😀a.sn"), "😀a.sn");
        assert_eq!(
            sanitize_sarif_uri("FILE:///home/dev/crates/demo/src/lib.sn"),
            "crates/demo/src/lib.sn"
        );
    }
}
