//! Unconditional zero-oracle integration tests for `sn_verify::worker_bridge` (`ADR-0009` §5).

use sn_verify::worker_bridge::{
    MAX_FRAME_BYTES, MAX_HEADERS, VerifyWorkerOp, VerifyWorkerRequest, decode_verify_request,
    decode_verify_response, encode_verify_request, encode_verify_response, read_framed_message,
    resolve_verify_worker_bin, validate_worker_binary_path, write_framed_message,
};
use sn_verify::{
    FnVerifyReport, ModuleVerifyReport, ObligationKind, ObligationReport, ObligationStatus,
    VerifyLane, VerifyVerdict,
};
use std::fs;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "sn-verify-bridge-{tag}-{}-{nanos}-{seq}",
        std::process::id()
    ))
}

#[test]
fn framing_round_trip_and_rejects_malformed_headers() -> Result<(), String> {
    let mut wire = Vec::new();
    let msg = r#"{"schema_version":1,"ok":true}"#;
    write_framed_message(&mut wire, msg)?;
    let mut reader = BufReader::new(wire.as_slice());
    assert_eq!(read_framed_message(&mut reader)?, Some(msg.to_owned()));
    assert_eq!(read_framed_message(&mut reader)?, None);

    let dup = b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(dup.as_slice())).is_err());

    let non_digit = b"Content-Length: abc\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(non_digit.as_slice())).is_err());

    let zero_len = b"Content-Length: 0\r\n\r\n";
    assert!(read_framed_message(&mut BufReader::new(zero_len.as_slice())).is_err());

    let too_big = format!("Content-Length: {}\r\n\r\n", MAX_FRAME_BYTES + 1);
    assert!(read_framed_message(&mut BufReader::new(too_big.as_bytes())).is_err());

    let mut many_headers = String::new();
    for i in 0..=MAX_HEADERS {
        many_headers.push_str(&format!("X-H{i}: v\r\n"));
    }
    many_headers.push_str("Content-Length: 2\r\n\r\n{}");
    assert!(read_framed_message(&mut BufReader::new(many_headers.as_bytes())).is_err());

    let ctrl_hdr = b"X-\x01Bad: 1\r\nContent-Length: 2\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(ctrl_hdr.as_slice())).is_err());

    let leading_zero = b"Content-Length: 02\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(leading_zero.as_slice())).is_err());

    let embedded_cr = b"X-Info: a\rb\r\nContent-Length: 2\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(embedded_cr.as_slice())).is_err());

    let ctrl_val = b"X-Info: \x1b[31mred\r\nContent-Length: 2\r\n\r\n{}";
    assert!(read_framed_message(&mut BufReader::new(ctrl_val.as_slice())).is_err());
    Ok(())
}

#[test]
fn request_and_response_json_round_trip_and_scrubs_secrets() -> Result<(), String> {
    let req = VerifyWorkerRequest {
        op: VerifyWorkerOp::PkgCheck,
        path: PathBuf::from("stdlib/sn-base/sn.toml"),
        lane: VerifyLane::V2,
        strict_no_trap: true,
        rlimit: 123_456,
        timeout_ms: 4_500,
        cache_dir: Some(PathBuf::from("target/cache")),
        cvc5_path: None,
    };
    let encoded_req = encode_verify_request(&req);
    assert_eq!(decode_verify_request(&encoded_req)?, req);

    let report = ModuleVerifyReport {
        trusted_extern_fns: 1,
        crypto_leaf_fns: 2,
        assumed_requires_fns: 3,
        functions: vec![
            FnVerifyReport {
                handle: "h1".to_owned(),
                name: "f_all".to_owned(),
                lane: VerifyLane::V2,
                solver_rlimit: 100_000,
                is_no_trap: true,
                verdict: VerifyVerdict::Refuted,
                proved: 2,
                refuted: 1,
                unknown: 3,
                vacuous: true,
                verify_ms: 7,
                cache_hit: false,
                cex: "SRX-PQC-SK1:topsecret".to_owned(),
                obligations: vec![
                    ObligationReport {
                        kind: ObligationKind::Bounds,
                        line: 1,
                        col: 2,
                        status: ObligationStatus::Proved,
                        detail: "ok".to_owned(),
                    },
                    ObligationReport {
                        kind: ObligationKind::DivZero,
                        line: 3,
                        col: 4,
                        status: ObligationStatus::Refuted,
                        detail: "div0".to_owned(),
                    },
                    ObligationReport {
                        kind: ObligationKind::DivOverflow,
                        line: 5,
                        col: 6,
                        status: ObligationStatus::Unknown,
                        detail: "divov".to_owned(),
                    },
                    ObligationReport {
                        kind: ObligationKind::ShiftRange,
                        line: 7,
                        col: 8,
                        status: ObligationStatus::Proved,
                        detail: "sh".to_owned(),
                    },
                    ObligationReport {
                        kind: ObligationKind::Ensures,
                        line: 9,
                        col: 10,
                        status: ObligationStatus::Unknown,
                        detail: "ens".to_owned(),
                    },
                    ObligationReport {
                        kind: ObligationKind::VacuousRequires,
                        line: 11,
                        col: 12,
                        status: ObligationStatus::Unknown,
                        detail: "vac".to_owned(),
                    },
                ],
            },
            FnVerifyReport {
                handle: "h2".to_owned(),
                name: "f_other".to_owned(),
                lane: VerifyLane::V1,
                solver_rlimit: 0,
                is_no_trap: false,
                verdict: VerifyVerdict::Unsupported,
                proved: 0,
                refuted: 0,
                unknown: 0,
                vacuous: false,
                verify_ms: 1,
                cache_hit: true,
                cex: String::new(),
                obligations: Vec::new(),
            },
            FnVerifyReport {
                handle: "h3".to_owned(),
                name: "f_unavail".to_owned(),
                lane: VerifyLane::V2,
                solver_rlimit: 10,
                is_no_trap: false,
                verdict: VerifyVerdict::Unavailable,
                proved: 0,
                refuted: 0,
                unknown: 0,
                vacuous: false,
                verify_ms: 0,
                cache_hit: false,
                cex: String::new(),
                obligations: Vec::new(),
            },
            FnVerifyReport {
                handle: "h4".to_owned(),
                name: "f_proved".to_owned(),
                lane: VerifyLane::V1,
                solver_rlimit: 0,
                is_no_trap: true,
                verdict: VerifyVerdict::Proved,
                proved: 1,
                refuted: 0,
                unknown: 0,
                vacuous: false,
                verify_ms: 0,
                cache_hit: false,
                cex: String::new(),
                obligations: Vec::new(),
            },
            FnVerifyReport {
                handle: "h5".to_owned(),
                name: "f_unknown".to_owned(),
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
            },
        ],
    };

    let encoded_ok = encode_verify_response(&Ok(report.clone()));
    assert!(!encoded_ok.contains("topsecret"));
    let decoded_ok = decode_verify_response(&encoded_ok)?
        .map_err(|e| format!("unexpected error response: {e}"))?;
    assert_eq!(decoded_ok.trusted_extern_fns, report.trusted_extern_fns);
    assert_eq!(decoded_ok.crypto_leaf_fns, report.crypto_leaf_fns);
    assert_eq!(decoded_ok.assumed_requires_fns, report.assumed_requires_fns);
    assert_eq!(decoded_ok.functions.len(), report.functions.len());
    assert_eq!(decoded_ok.functions[0].cex, "[REDACTED:K-INV-12]");
    assert_eq!(
        decoded_ok.functions[0].obligations,
        report.functions[0].obligations
    );
    assert_eq!(decoded_ok.functions[1].verdict, VerifyVerdict::Unsupported);
    assert_eq!(decoded_ok.functions[2].verdict, VerifyVerdict::Unavailable);
    assert_eq!(decoded_ok.functions[3].verdict, VerifyVerdict::Proved);
    assert_eq!(decoded_ok.functions[4].verdict, VerifyVerdict::Unknown);

    let encoded_err = encode_verify_response(&Err("boom ghp_secret123".to_owned()));
    assert!(!encoded_err.contains("secret123"));
    let decoded_err = decode_verify_response(&encoded_err)?;
    assert_eq!(decoded_err, Err("boom [REDACTED:K-INV-12]".to_owned()));
    Ok(())
}

#[test]
fn validate_and_resolve_worker_binary_rejects_bad_paths_and_symlinks() -> Result<(), String> {
    let dir = unique_temp_dir("paths");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let missing = dir.join("missing");
    assert!(validate_worker_binary_path(&missing).is_err());
    assert!(validate_worker_binary_path(&dir).is_err());
    assert!(validate_worker_binary_path(std::path::Path::new("bad\x01bin")).is_err());
    assert!(resolve_verify_worker_bin(Some(&missing)).is_err());

    let real = dir.join("worker");
    fs::write(&real, b"#!/bin/sh\n").map_err(|e| e.to_string())?;
    assert_eq!(resolve_verify_worker_bin(Some(&real))?, Some(real.clone()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = dir.join("worker-link");
        symlink(&real, &link).map_err(|e| e.to_string())?;
        assert!(validate_worker_binary_path(&link).is_err());
        assert!(resolve_verify_worker_bin(Some(&link)).is_err());
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[cfg(feature = "in-process-oracle")]
#[test]
fn worker_stdio_matches_in_process_oracle_for_check_and_pkg_check() -> Result<(), String> {
    use sn_verify::{
        DEFAULT_RLIMIT, DEFAULT_TIMEOUT_MS, VerifyConfig, invoke_verify_worker, to_sarif,
        verify_package, verify_source,
    };

    let worker_bin = PathBuf::from(env!("CARGO_BIN_EXE_sn-verify"));
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let math_path = repo_root.join("stdlib/sn-base/src/math.sn");
    let pkg_path = repo_root.join("stdlib/sn-base/sn.toml");
    let cfg = VerifyConfig::default();

    let math_src = fs::read_to_string(&math_path).map_err(|e| e.to_string())?;
    let expected_math = verify_source(&math_path.display().to_string(), &math_src, &cfg)
        .map_err(|d| format!("{d:?}"))?;
    let actual_math = invoke_verify_worker(
        &worker_bin,
        &VerifyWorkerRequest {
            op: VerifyWorkerOp::Check,
            path: math_path.clone(),
            lane: VerifyLane::V1,
            strict_no_trap: true,
            rlimit: DEFAULT_RLIMIT,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            cache_dir: None,
            cvc5_path: None,
        },
        30_000,
    )?;
    assert_eq!(actual_math.functions.len(), expected_math.functions.len());
    for (a, e) in actual_math.functions.iter().zip(&expected_math.functions) {
        assert_eq!(a.name, e.name);
        assert_eq!(a.verdict, e.verdict);
        assert_eq!(a.proved, e.proved);
        assert_eq!(a.refuted, e.refuted);
        assert_eq!(a.unknown, e.unknown);
        assert_eq!(a.obligations, e.obligations);
    }
    assert_eq!(
        to_sarif(&actual_math, "math.sn"),
        to_sarif(&expected_math, "math.sn")
    );

    let expected_pkg = verify_package(&pkg_path, &cfg).map_err(|d| format!("{d:?}"))?;
    let actual_pkg = invoke_verify_worker(
        &worker_bin,
        &VerifyWorkerRequest {
            op: VerifyWorkerOp::PkgCheck,
            path: pkg_path,
            lane: VerifyLane::V1,
            strict_no_trap: true,
            rlimit: DEFAULT_RLIMIT,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            cache_dir: None,
            cvc5_path: None,
        },
        30_000,
    )?;
    assert_eq!(actual_pkg.functions.len(), expected_pkg.functions.len());
    assert_eq!(
        actual_pkg.trusted_extern_fns,
        expected_pkg.trusted_extern_fns
    );
    assert_eq!(actual_pkg.crypto_leaf_fns, expected_pkg.crypto_leaf_fns);
    assert_eq!(
        actual_pkg.assumed_requires_fns,
        expected_pkg.assumed_requires_fns
    );
    Ok(())
}

#[test]
fn framing_rejects_control_and_invisible_header_values() {
    for bad in [
        b"X-Test: ok\x1b[31m\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
        b"X-Test: a\0b\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
        "X-Test: a\u{202E}b\r\nContent-Length: 2\r\n\r\n{}".as_bytes(),
    ] {
        assert!(read_framed_message(&mut BufReader::new(bad)).is_err());
    }
}

#[test]
fn wire_decoders_reject_unknown_keys_and_scrub_and_bound_enum_errors() {
    let extra_req = r#"{"schema_version":1,"op":"check","path":"a.sn","lane":"v1","strict_no_trap":false,"rlimit":1,"timeout_ms":1,"extra_SRX-PQC-SK1:secret1":true}"#;
    let err_req_key = match decode_verify_request(extra_req) {
        Ok(v) => panic!("expected error, got {v:?}"),
        Err(e) => e,
    };
    assert!(err_req_key.contains("[REDACTED:K-INV-12]"), "{err_req_key}");
    assert!(!err_req_key.contains("secret1"), "{err_req_key}");

    let extra_err_resp = r#"{"schema_version":1,"ok":false,"error":"nope","extra":1}"#;
    assert!(decode_verify_response(extra_err_resp).is_err());

    let extra_ok_resp = r#"{"schema_version":1,"ok":true,"report":{"trusted_extern_fns":0,"crypto_leaf_fns":0,"assumed_requires_fns":0,"functions":[]},"extra":1}"#;
    assert!(decode_verify_response(extra_ok_resp).is_err());

    let long_op = "x".repeat(500);
    let bad_op_req = format!(
        r#"{{"schema_version":1,"op":"{long_op}","path":"a.sn","lane":"v1","strict_no_trap":false,"rlimit":1,"timeout_ms":1}}"#
    );
    let err_op = match decode_verify_request(&bad_op_req) {
        Ok(v) => panic!("expected error, got {v:?}"),
        Err(e) => e,
    };
    assert!(err_op.len() < 160, "error too long: {}", err_op.len());
}

#[test]
fn invoke_verify_worker_validates_request_paths_before_spawn() -> Result<(), String> {
    let dir = unique_temp_dir("req-paths");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bin = dir.join("worker");
    fs::write(&bin, b"#!/bin/sh\nexit 0\n").map_err(|e| e.to_string())?;

    let huge = "a".repeat(sn_verify::worker_bridge::MAX_WORKER_PATH_BYTES + 1);
    for bad in [PathBuf::from("bad\x01.sn"), PathBuf::from(&huge)] {
        let req = VerifyWorkerRequest {
            op: VerifyWorkerOp::Check,
            path: bad,
            lane: VerifyLane::V1,
            strict_no_trap: false,
            rlimit: 1,
            timeout_ms: 1_000,
            cache_dir: None,
            cvc5_path: None,
        };
        assert!(sn_verify::worker_bridge::invoke_verify_worker(&bin, &req, 1_000).is_err());
    }

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let non_utf8 = PathBuf::from(OsString::from_vec(vec![0xFF, 0xFE]));
        let req = VerifyWorkerRequest {
            op: VerifyWorkerOp::Check,
            path: non_utf8,
            lane: VerifyLane::V1,
            strict_no_trap: false,
            rlimit: 1,
            timeout_ms: 1_000,
            cache_dir: None,
            cvc5_path: None,
        };
        assert!(sn_verify::worker_bridge::invoke_verify_worker(&bin, &req, 1_000).is_err());
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[cfg(unix)]
#[test]
fn invoke_verify_worker_reaps_worker_that_hangs_after_response() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    let dir = unique_temp_dir("reap-hang");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bin = dir.join("hang-worker.sh");
    let body = r#"{"schema_version":1,"ok":true,"report":{"trusted_extern_fns":0,"crypto_leaf_fns":0,"assumed_requires_fns":0,"functions":[]}}"#;
    let script = format!(
        "#!/bin/sh\ncat >/dev/null\nprintf 'Content-Length: %d\\r\\n\\r\\n%s' {} '{}'\nsleep 30\n",
        body.len(),
        body
    );
    fs::write(&bin, script).map_err(|e| e.to_string())?;
    let mut perms = fs::metadata(&bin).map_err(|e| e.to_string())?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms).map_err(|e| e.to_string())?;

    let req = VerifyWorkerRequest {
        op: VerifyWorkerOp::Check,
        path: PathBuf::from("a.sn"),
        lane: VerifyLane::V1,
        strict_no_trap: false,
        rlimit: 1,
        timeout_ms: 1_000,
        cache_dir: None,
        cvc5_path: None,
    };
    let start = Instant::now();
    let err = match sn_verify::worker_bridge::invoke_verify_worker(&bin, &req, 1_000) {
        Ok(report) => panic!("expected timeout error, got {report:?}"),
        Err(e) => e,
    };
    assert!(
        err.contains("did not exit within 1000 ms"),
        "unexpected error: {err}"
    );
    assert!(
        start.elapsed().as_secs() < 5,
        "worker wait hung for {:?}",
        start.elapsed()
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
