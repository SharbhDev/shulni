#![forbid(unsafe_code)]

//! Integration tests for `Shulni ADR-0006` offline `.srx-depot/` verification rules.

use srx_sn::depot::{
    DepotArtifactKind, DepotPolicyError, QuarantineLane, RP2350_MAX_FLASH_BYTES,
    RP2350_MAX_PQC_SRAM_BYTES, RP2350_MAX_STATIC_SRAM_BYTES, SN_CHANGE_BUNDLE_ID_MAX_LEN,
    SN_DTN_BEACON_TAG_BYTES, SN_DTN_BEACON_WIRE_BYTES, SN_DTN_BEACON_WIRE_VERSION,
    SN_DTN_CONTROL_MAX_BYTES, SN_DTN_HAVE_HEADER_BYTES, SN_DTN_HAVE_MAX_PREFIXES,
    SN_DTN_HAVE_PREFIX_BYTES, SN_DTN_HAVE_WIRE_VERSION, SN_DTN_TELEMETRY_WIRE_BYTES,
    SN_DTN_TOMBSTONE_WIRE_BYTES, SN_DTN_TOMBSTONE_WIRE_VERSION, SN_L2CAP_COC_MAX_BYTES,
    SN_PROXIMITY_HARD_BYTES, SN_PROXIMITY_LEN_PREFIX_BYTES, SN_PROXIMITY_PAD_BUCKETS,
    SnBleGattContract, SnDeliveryTombstoneContract, SnDtnBeaconWire, SnDtnHaveSummaryWire,
    SnDtnPriorityPool, SnDtnTelemetryWire, SnDtnTombstoneWire, SnDtnTransportMode,
    SnL2capCocContract, UNPINNED_DIGEST_SENTINEL, classify_dtn_priority_pool,
    classify_offline_artifact, decode_base45, decode_optical_frontier_qr_frames, encode_base45,
    encode_optical_frontier_qr_frames, is_valid_pinned_sha256, pad_proximity_envelope,
    parse_c11_toolchain_pins, sanitize_lane_b_diff, select_padding_bucket,
    unpad_proximity_envelope, validate_change_bundle_id, validate_delivery_tombstone_contract,
    validate_optical_frontier_qr_frame, validate_rp2350_offline_image,
    validate_xwing_rp2350_vault_budget, verify_g8_reproducible_pair,
    verify_shulni_depot_manifest_pins, verify_tier1_c11_crypto_exclusion,
};
use srx_sn::sha256::sha256_hex;

#[test]
fn c11_toolchain_candidates_do_not_count_as_pins() {
    let manifest = include_str!("../../../.srx/c11-toolchains.yaml");
    let entries = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("- target:"))
        .count();
    assert_eq!(entries, 6);
    let pins = parse_c11_toolchain_pins(manifest);
    let confirmed = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("sha256:"))
        .count();
    assert_eq!(pins.len(), confirmed);
    for (target, sha) in &pins {
        assert!(!target.is_empty());
        assert!(is_valid_pinned_sha256(sha));
    }
    let candidate = sha256_hex(b"cc-bin");
    let yaml = format!(
        "- target: \"linux\"\n  ci_receipt: pending\n  clang_candidate_sha256: \"{candidate}\"\n"
    );
    assert!(parse_c11_toolchain_pins(&yaml).is_empty());
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::C11Toolchain, b"cc-bin", None),
        QuarantineLane::Hardened
    );
    assert!(!is_valid_pinned_sha256(UNPINNED_DIGEST_SENTINEL));
    assert!(!is_valid_pinned_sha256(&"0".repeat(64)));
    assert!(!is_valid_pinned_sha256("abcd"));
}

#[test]
fn classifies_pinned_g8_oq1_lane_b_and_unpinned_c11() {
    let oq1 = b"pinned-clang-19";
    let oq1_sha = sha256_hex(oq1);
    assert!(is_valid_pinned_sha256(&oq1_sha));
    assert_eq!(
        classify_offline_artifact(
            DepotArtifactKind::C11Toolchain,
            oq1,
            Some(&oq1_sha.to_ascii_uppercase())
        ),
        QuarantineLane::AutoPinned
    );
    assert_eq!(
        classify_offline_artifact(
            DepotArtifactKind::C11Toolchain,
            b"pinned-clang-20",
            Some(&oq1_sha)
        ),
        QuarantineLane::Hardened
    );

    let g8 = b"stage2-repro-bin";
    let g8_sha = sha256_hex(g8);
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::G8Bootstrap, g8, Some(&g8_sha)),
        QuarantineLane::AutoPinned
    );
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::G8Bootstrap, g8, None),
        QuarantineLane::Hardened
    );
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::SourceDiff, b"diff", None),
        QuarantineLane::HumanReview
    );
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::EditCas, b"cas", None),
        QuarantineLane::HumanReview
    );
    assert_eq!(
        classify_offline_artifact(DepotArtifactKind::UnpinnedC11Emit, g8, Some(&g8_sha)),
        QuarantineLane::Hardened
    );
}

#[test]
fn verifies_g8_reproducible_pair_and_rejects_drift() {
    let a = b"deterministic-shulni-stage2";
    let b = b"deterministic-shulni-stage2";
    let c = b"deterministic-shulni-stage3";
    assert_eq!(verify_g8_reproducible_pair(a, b), Ok(sha256_hex(a)));
    assert!(matches!(
        verify_g8_reproducible_pair(a, c),
        Err(DepotPolicyError::Stage2ReproducibilityMismatch { .. })
    ));
}

#[test]
fn enforces_tier1_c11_crypto_exclusion_wall() {
    let clean = "int add_i32(int a, int b) { return a + b; }\n";
    assert_eq!(verify_tier1_c11_crypto_exclusion(clean), Ok(()));

    for forbidden in [
        "@crypto_leaf fn k() {}",
        "struct HostOsSlab s;",
        "McuStaticVault v;",
        "srx_pqc_compsig_sign()",
        "mlkem768_encapsulate()",
        "xwing_decapsulate()",
        "chacha20_poly1305_seal()",
        "ed25519_sign()",
    ] {
        assert!(matches!(
            verify_tier1_c11_crypto_exclusion(forbidden),
            Err(DepotPolicyError::CryptoExclusionViolation(_))
        ));
    }
}

#[test]
fn enforces_rp2350_offline_memory_budgets() {
    assert_eq!(
        validate_rp2350_offline_image(
            RP2350_MAX_STATIC_SRAM_BYTES,
            RP2350_MAX_PQC_SRAM_BYTES,
            RP2350_MAX_FLASH_BYTES
        ),
        Ok(())
    );
    assert!(matches!(
        validate_rp2350_offline_image(
            RP2350_MAX_STATIC_SRAM_BYTES + 1,
            RP2350_MAX_PQC_SRAM_BYTES,
            RP2350_MAX_FLASH_BYTES
        ),
        Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "static_sram_bytes",
            ..
        })
    ));
    assert!(matches!(
        validate_rp2350_offline_image(
            RP2350_MAX_STATIC_SRAM_BYTES,
            RP2350_MAX_PQC_SRAM_BYTES + 1,
            RP2350_MAX_FLASH_BYTES
        ),
        Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "pqc_sram_bytes",
            ..
        })
    ));
    assert!(matches!(
        validate_rp2350_offline_image(
            RP2350_MAX_STATIC_SRAM_BYTES,
            RP2350_MAX_PQC_SRAM_BYTES,
            RP2350_MAX_FLASH_BYTES + 1
        ),
        Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "flash_bytes",
            ..
        })
    ));
}

#[test]
fn sanitizes_lane_b_sn_diffs() {
    let raw = "\x1b[31m+fn main()\x1b[0m\t{}\n\x1b]0;spoof\x07\x1b]8;;https://evil\x1b\\ok\u{202E}rlo\u{200B}zw\x00\u{0085}sn";
    assert_eq!(sanitize_lane_b_diff(raw), "+fn main()\t{}\nokrlozwsn");
    assert_eq!(sanitize_lane_b_diff("\x1b[31\n+added"), "\n+added");
    assert_eq!(sanitize_lane_b_diff("\u{009B}31\n+added"), "\n+added");
    assert_eq!(sanitize_lane_b_diff("\x1b(B\x1b#8\x1b%Gclean"), "clean");
    assert_eq!(sanitize_lane_b_diff("\x1b\n+ok"), "\n+ok");
    assert_eq!(sanitize_lane_b_diff("\x1b ok"), " ok");
    assert_eq!(
        sanitize_lane_b_diff("a\u{0600}b\u{06DD}c\u{070F}d\u{08E2}e\u{180B}f\u{1BCA0}g\u{1D173}h"),
        "abcdefgh"
    );
}

#[test]
fn validates_sn_ble_gatt_contract_and_padding_buckets() {
    assert_eq!(SnBleGattContract::default().validate(), Ok(()));
    assert!(matches!(
        SnBleGattContract {
            service_uuid: "00000000-0000-0000-0000-000000000000".to_owned(),
            ..SnBleGattContract::default()
        }
        .validate(),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        SnBleGattContract {
            max_att_bytes: 1024,
            ..SnBleGattContract::default()
        }
        .validate(),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        SnBleGattContract {
            require_foreground_manual: false,
            ..SnBleGattContract::default()
        }
        .validate(),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        SnBleGattContract {
            min_leaf_bytes: 512,
            ..SnBleGattContract::default()
        }
        .validate(),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));

    assert_eq!(select_padding_bucket(1), Ok(SN_PROXIMITY_PAD_BUCKETS[0]));
    assert_eq!(select_padding_bucket(508), Ok(512));
    assert_eq!(select_padding_bucket(509), Ok(1_024));
    assert_eq!(
        select_padding_bucket(SN_PROXIMITY_HARD_BYTES - SN_PROXIMITY_LEN_PREFIX_BYTES),
        Ok(262_144)
    );
    assert!(matches!(
        select_padding_bucket(0),
        Err(DepotPolicyError::InvalidPayloadSize(0))
    ));
    assert!(matches!(
        select_padding_bucket(SN_PROXIMITY_HARD_BYTES - SN_PROXIMITY_LEN_PREFIX_BYTES + 1),
        Err(DepotPolicyError::InvalidPayloadSize(_))
    ));
}

#[test]
fn verifies_shulni_depot_manifest_pins_and_rejects_drift() {
    let oq1 = sha256_hex(b"clang-19-oq1");
    let g8 = sha256_hex(b"shulni-stage2");
    let unknown = sha256_hex(b"untrusted-slice");

    let valid_toml = format!(
        "[[slices]]\nname = \"part-0001.bin\"\nsha256_hex = \"{oq1}\"\n\n[[slices]]\nname = \"part-0002.bin\"\nsha256_hex = \"{g8}\"\n"
    );
    assert_eq!(
        verify_shulni_depot_manifest_pins(&valid_toml, std::slice::from_ref(&oq1), &g8, &g8),
        Ok(vec![oq1.clone(), g8.clone()])
    );

    // Mismatched G8 pair fails closed.
    assert!(matches!(
        verify_shulni_depot_manifest_pins(&valid_toml, std::slice::from_ref(&oq1), &g8, &unknown),
        Err(DepotPolicyError::Stage2ReproducibilityMismatch { .. })
    ));

    // Unpinned sentinel rejected.
    let unpinned_toml = format!("sha256_hex = \"{UNPINNED_DIGEST_SENTINEL}\"\n");
    assert!(matches!(
        verify_shulni_depot_manifest_pins(&unpinned_toml, std::slice::from_ref(&oq1), &g8, &g8),
        Err(DepotPolicyError::UnpinnedOrUnknownDigest(_))
    ));

    // Unknown slice digest rejected.
    let unknown_toml = format!("sha256_hex = \"{unknown}\"\n");
    assert!(matches!(
        verify_shulni_depot_manifest_pins(&unknown_toml, std::slice::from_ref(&oq1), &g8, &g8),
        Err(DepotPolicyError::UnpinnedOrUnknownDigest(_))
    ));

    // Empty manifest rejected.
    assert!(matches!(
        verify_shulni_depot_manifest_pins("format_version = 1\n", &[oq1], &g8, &g8),
        Err(DepotPolicyError::UnpinnedOrUnknownDigest(_))
    ));
}

#[test]
fn cli_pkg_commands_resolve_verify_and_reject_tampered_depot() -> Result<(), String> {
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root =
        std::env::temp_dir().join(format!("srx-sn-depot-cli-{}-{nanos}", std::process::id()));
    let depot = root.join("depot");
    let dep_dir = depot.join("dep-math");
    let app_dir = root.join("app");
    fs::create_dir_all(dep_dir.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(app_dir.join("src")).map_err(|e| e.to_string())?;

    let dep_manifest =
        "[package]\nname = \"dep_math\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
    let dep_src = "pub fn twice(x: U64) -> U64 ! {} {\n    x * 2\n}\n";
    fs::write(dep_dir.join("sn.toml"), dep_manifest).map_err(|e| e.to_string())?;
    fs::write(dep_dir.join("src/lib.sn"), dep_src).map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let lock_dep = Command::new(bin)
        .args(["pkg-lock", &dep_dir.join("sn.toml").display().to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        lock_dep.status.success(),
        "dep pkg-lock failed: {}",
        String::from_utf8_lossy(&lock_dep.stderr)
    );

    let dep_sha = srx_sn::depot::compute_materialized_bundle_sha256(
        &dep_dir,
        "dep_math",
        "0.1.0",
        "src/lib.sn",
        true,
    )?;
    let depot_yaml = format!(
        "schema_version: 1\nroot_name: \"dep_math\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep_math\"\n    version: \"0.1.0\"\n    dir_name: \"dep-math\"\n    sha256: \"{dep_sha}\"\n    mcu_ready: true\n"
    );
    fs::write(depot.join("sn.depot.yaml"), &depot_yaml).map_err(|e| e.to_string())?;

    // Consumer points to a nonexistent path so resolution MUST come strictly from --depot.
    let app_manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\ndep_math = { path = \"../does-not-exist\" }\n";
    let app_src = "use dep_math::twice\n\npub fn run(v: U64) -> U64 ! {} {\n    twice(v)\n}\n";
    fs::write(app_dir.join("sn.toml"), app_manifest).map_err(|e| e.to_string())?;
    fs::write(app_dir.join("src/lib.sn"), app_src).map_err(|e| e.to_string())?;

    let app_toml = app_dir.join("sn.toml").display().to_string();
    let depot_arg = depot.display().to_string();

    // 1. pkg-check --depot --profile rp2350
    let chk = Command::new(bin)
        .args([
            "pkg-check",
            &app_toml,
            "--depot",
            &depot_arg,
            "--profile",
            "rp2350",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        chk.status.success(),
        "pkg-check --depot failed: {}",
        String::from_utf8_lossy(&chk.stderr)
    );

    // 2. pkg-lock + pkg-lock --check --depot
    let lck = Command::new(bin)
        .args(["pkg-lock", &app_toml, "--depot", &depot_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        lck.status.success(),
        "pkg-lock --depot failed: {}",
        String::from_utf8_lossy(&lck.stderr)
    );
    let lck_chk = Command::new(bin)
        .args(["pkg-lock", "--check", &app_toml, "--depot", &depot_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        lck_chk.status.success(),
        "pkg-lock --check --depot failed: {}",
        String::from_utf8_lossy(&lck_chk.stderr)
    );

    // 3. pkg-emit-c11 --depot --locked
    let c11_out = root.join("c11");
    let abi_out = root.join("abi");
    let emit_c = Command::new(bin)
        .args([
            "pkg-emit-c11",
            &app_toml,
            "--depot",
            &depot_arg,
            "--locked",
            "--out-dir",
            &c11_out.display().to_string(),
            "--abi-dir",
            &abi_out.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        emit_c.status.success(),
        "pkg-emit-c11 --depot failed: {}",
        String::from_utf8_lossy(&emit_c.stderr)
    );
    assert!(c11_out.join("app.c").is_file() && abi_out.join("app.h").is_file());

    // 4. pkg-emit-wasm --depot --locked
    let wasm_out = root.join("wasm");
    let emit_w = Command::new(bin)
        .args([
            "pkg-emit-wasm",
            &app_toml,
            "--depot",
            &depot_arg,
            "--locked",
            "--out-dir",
            &wasm_out.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        emit_w.status.success(),
        "pkg-emit-wasm --depot failed: {}",
        String::from_utf8_lossy(&emit_w.stderr)
    );
    let wasm_bytes = fs::read(wasm_out.join("app.wasm")).map_err(|e| e.to_string())?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));

    // 5. Missing dep in sn.depot.yaml -> DEPOT_MISSING_DEP
    let other_sha = sha256_hex(b"other-pkg");
    let missing_yaml = format!(
        "schema_version: 1\nroot_name: \"other\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"other\"\n    version: \"0.1.0\"\n    dir_name: \"other\"\n    sha256: \"{other_sha}\"\n    mcu_ready: true\n"
    );
    fs::write(depot.join("sn.depot.yaml"), &missing_yaml).map_err(|e| e.to_string())?;
    let miss = Command::new(bin)
        .args(["pkg-check", &app_toml, "--depot", &depot_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!miss.status.success());
    assert!(
        String::from_utf8_lossy(&miss.stderr).contains("DEPOT_MISSING_DEP"),
        "expected DEPOT_MISSING_DEP, got: {}",
        String::from_utf8_lossy(&miss.stderr)
    );

    // 6. Corrupt sn.depot.yaml -> DEPOT_INVALID
    fs::write(depot.join("sn.depot.yaml"), "schema_version: 99\n").map_err(|e| e.to_string())?;
    let inv = Command::new(bin)
        .args(["pkg-check", &app_toml, "--depot", &depot_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!inv.status.success());
    assert!(
        String::from_utf8_lossy(&inv.stderr).contains("DEPOT_INVALID"),
        "expected DEPOT_INVALID, got: {}",
        String::from_utf8_lossy(&inv.stderr)
    );

    // 7. 1-byte tamper in materialized dep source -> DEPOT_TAMPER
    fs::write(depot.join("sn.depot.yaml"), &depot_yaml).map_err(|e| e.to_string())?;
    fs::write(
        dep_dir.join("src/lib.sn"),
        "pub fn twice(x: U64) -> U64 ! {} {\n    x * 3\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let tamper = Command::new(bin)
        .args(["pkg-check", &app_toml, "--depot", &depot_arg])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!tamper.status.success());
    assert!(
        String::from_utf8_lossy(&tamper.stderr).contains("DEPOT_TAMPER"),
        "expected DEPOT_TAMPER, got: {}",
        String::from_utf8_lossy(&tamper.stderr)
    );

    // 8. mcu_ready: false passes host profile, rejected on rp2350 with DEPOT_NOT_MCU_READY
    fs::write(dep_dir.join("src/lib.sn"), dep_src).map_err(|e| e.to_string())?;
    let non_mcu_sha = srx_sn::depot::compute_materialized_bundle_sha256(
        &dep_dir,
        "dep_math",
        "0.1.0",
        "src/lib.sn",
        false,
    )?;
    let non_mcu_yaml = format!(
        "schema_version: 1\nroot_name: \"dep_math\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep_math\"\n    version: \"0.1.0\"\n    dir_name: \"dep-math\"\n    sha256: \"{non_mcu_sha}\"\n    mcu_ready: false\n"
    );
    fs::write(depot.join("sn.depot.yaml"), &non_mcu_yaml).map_err(|e| e.to_string())?;
    let host_ok = Command::new(bin)
        .args([
            "pkg-check",
            &app_toml,
            "--depot",
            &depot_arg,
            "--profile",
            "host",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        host_ok.status.success(),
        "host profile should allow mcu_ready=false: {}",
        String::from_utf8_lossy(&host_ok.stderr)
    );
    let mcu_no = Command::new(bin)
        .args([
            "pkg-check",
            &app_toml,
            "--depot",
            &depot_arg,
            "--profile",
            "rp2350",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!mcu_no.status.success());
    assert!(
        String::from_utf8_lossy(&mcu_no.stderr).contains("DEPOT_NOT_MCU_READY"),
        "expected DEPOT_NOT_MCU_READY, got: {}",
        String::from_utf8_lossy(&mcu_no.stderr)
    );

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn validates_xwing_rp2350_vault_budget_and_optical_frontier_qr_frames() {
    let ok = validate_xwing_rp2350_vault_budget(4, 2_048);
    assert_eq!(ok, Ok(4 * (1_184 + 2_400 + 64) + 2_048));
    assert!(matches!(
        validate_xwing_rp2350_vault_budget(0, 0),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        validate_xwing_rp2350_vault_budget(7, 0),
        Err(DepotPolicyError::Rp2350BudgetExceeded {
            metric: "pqc_sram_xwing",
            ..
        })
    ));

    // RFC 9285 "AB" -> "BB8", "Hello!!" -> "%69 VD92EX0"
    assert_eq!(
        validate_optical_frontier_qr_frame("SRX-FRONTIER-V1:1/1:BB8"),
        Ok((1, 1, 2))
    );
    assert_eq!(
        validate_optical_frontier_qr_frame("SRX-FRONTIER-V1:2/3:%69 VD92EX0"),
        Ok((2, 3, 7))
    );
    // Reject non-canonical Base45 triplet, bad prefix, bad index, oversize payload.
    assert!(matches!(
        validate_optical_frontier_qr_frame("SRX-FRONTIER-V1:1/1:ZZZ"),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        validate_optical_frontier_qr_frame("BAD-PREFIX:1/1:BB8"),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    assert!(matches!(
        validate_optical_frontier_qr_frame("SRX-FRONTIER-V1:2/1:BB8"),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    let too_long = format!("SRX-FRONTIER-V1:1/1:{}", "0".repeat(4_299));
    assert!(matches!(
        validate_optical_frontier_qr_frame(&too_long),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
    // Reject leading zero, plus sign, and frame exceeding SN_FRONTIER_QR_MAX_FRAME_BYTES.
    use srx_sn::depot::{
        SN_FRONTIER_QR_HEADER_BYTES, SN_FRONTIER_QR_MAX_BASE45_CHARS,
        SN_FRONTIER_QR_MAX_FRAME_BYTES, SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS,
        SN_FRONTIER_QR_PREFIX,
    };
    assert_eq!(
        SN_FRONTIER_QR_MAX_FRAME_BYTES,
        SN_FRONTIER_QR_MAX_BASE45_CHARS
    );
    assert_eq!(SN_FRONTIER_QR_MAX_FRAME_BYTES, 4_296);
    assert_eq!(
        SN_FRONTIER_QR_HEADER_BYTES + SN_FRONTIER_QR_MAX_PAYLOAD_BASE45_CHARS,
        SN_FRONTIER_QR_MAX_FRAME_BYTES
    );
    for bad in ["SRX-FRONTIER-V1:01/2:BB8", "SRX-FRONTIER-V1:+1/2:BB8"] {
        assert!(matches!(
            validate_optical_frontier_qr_frame(bad),
            Err(DepotPolicyError::InvalidGattContract(_))
        ));
    }
    let oversize = format!(
        "{SN_FRONTIER_QR_PREFIX}1/1:{}",
        "0".repeat(SN_FRONTIER_QR_MAX_BASE45_CHARS + 1)
    );
    assert!(oversize.len() > SN_FRONTIER_QR_MAX_FRAME_BYTES);
    assert!(matches!(
        validate_optical_frontier_qr_frame(&oversize),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
}

#[test]
fn validates_dtn_control_preemption_pool_and_delivery_tombstones() {
    let max_payload = SN_PROXIMITY_HARD_BYTES - SN_PROXIMITY_LEN_PREFIX_BYTES;
    assert!(matches!(
        classify_dtn_priority_pool(0),
        Err(DepotPolicyError::InvalidPayloadSize(0))
    ));
    assert_eq!(
        classify_dtn_priority_pool(1),
        Ok(SnDtnPriorityPool::Control)
    );
    assert_eq!(
        classify_dtn_priority_pool(SN_DTN_CONTROL_MAX_BYTES),
        Ok(SnDtnPriorityPool::Control)
    );
    assert_eq!(
        classify_dtn_priority_pool(SN_DTN_CONTROL_MAX_BYTES + 1),
        Ok(SnDtnPriorityPool::Bulk)
    );
    assert_eq!(
        classify_dtn_priority_pool(max_payload),
        Ok(SnDtnPriorityPool::Bulk)
    );
    assert!(matches!(
        classify_dtn_priority_pool(max_payload + 1),
        Err(DepotPolicyError::InvalidPayloadSize(_))
    ));

    let valid = SnDeliveryTombstoneContract {
        bundle_id: [0x11u8; 32],
        tombstone_vk: [0x22u8; 32],
        tombstone_sig_len: 64,
        k_disc_epoch: 1,
    };
    assert_eq!(validate_delivery_tombstone_contract(&valid), Ok(()));
    assert!(
        validate_delivery_tombstone_contract(&SnDeliveryTombstoneContract {
            bundle_id: [0u8; 32],
            ..valid.clone()
        })
        .is_err()
    );
    assert!(
        validate_delivery_tombstone_contract(&SnDeliveryTombstoneContract {
            tombstone_vk: [0u8; 32],
            ..valid.clone()
        })
        .is_err()
    );
    assert!(
        validate_delivery_tombstone_contract(&SnDeliveryTombstoneContract {
            tombstone_sig_len: 63,
            ..valid.clone()
        })
        .is_err()
    );
    assert!(
        validate_delivery_tombstone_contract(&SnDeliveryTombstoneContract {
            k_disc_epoch: 0,
            ..valid
        })
        .is_err()
    );
}

#[test]
fn validates_l2cap_coc_contract_and_change_bundle_id() {
    let default_contract = SnL2capCocContract::default();
    assert_eq!(default_contract.validate(), Ok(()));

    for bad_psm in [0x007Fu16, 0x0100u16] {
        assert!(matches!(
            SnL2capCocContract {
                psm: bad_psm,
                ..SnL2capCocContract::default()
            }
            .validate(),
            Err(DepotPolicyError::InvalidGattContract(_))
        ));
    }
    for bad_mtu in [256u16, 8_192u16] {
        assert!(matches!(
            SnL2capCocContract {
                mtu: bad_mtu,
                ..SnL2capCocContract::default()
            }
            .validate(),
            Err(DepotPolicyError::InvalidGattContract(_))
        ));
    }
    for bad_max in [0usize, SN_L2CAP_COC_MAX_BYTES + 1] {
        assert!(matches!(
            SnL2capCocContract {
                max_payload_bytes: bad_max,
                ..SnL2capCocContract::default()
            }
            .validate(),
            Err(DepotPolicyError::InvalidGattContract(_))
        ));
    }
    assert!(matches!(
        SnL2capCocContract {
            fallback_to_gatt: false,
            ..SnL2capCocContract::default()
        }
        .validate(),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));

    assert_eq!(validate_change_bundle_id("chg-2026_01.a"), Ok(()));
    assert_eq!(validate_change_bundle_id("HEAD"), Ok(()));
    let over_max = "a".repeat(SN_CHANGE_BUNDLE_ID_MAX_LEN + 1);
    for bad_id in ["", "-pwn", "../etc", "a/b", "a..b", over_max.as_str()] {
        assert!(matches!(
            validate_change_bundle_id(bad_id),
            Err(DepotPolicyError::InvalidGattContract(_))
        ));
    }
}

#[test]
fn pads_and_unpads_proximity_envelopes_matching_sn_sys_buckets() {
    for (plain_len, expected_bucket) in [
        (1usize, 512usize),
        (508, 512),
        (509, 1_024),
        (4_092, 4_096),
        (4_093, 16_384),
    ] {
        let plain: Vec<u8> = (0..plain_len).map(|i| (i % 251) as u8).collect();
        let padded = pad_proximity_envelope(&plain);
        let Ok(padded) = padded else {
            panic!("expected pad success for len={plain_len}");
        };
        assert_eq!(padded.len(), expected_bucket);
        assert_eq!(&padded[..4], &(plain_len as u32).to_le_bytes());
        assert_eq!(unpad_proximity_envelope(&padded), Ok(plain));
    }

    assert!(matches!(
        pad_proximity_envelope(b""),
        Err(DepotPolicyError::InvalidPayloadSize(0))
    ));
    let oversize = vec![1u8; SN_PROXIMITY_HARD_BYTES - 3];
    assert!(matches!(
        pad_proximity_envelope(&oversize),
        Err(DepotPolicyError::InvalidPayloadSize(_))
    ));
    assert!(matches!(
        unpad_proximity_envelope(&vec![0u8; 513]),
        Err(DepotPolicyError::InvalidPayloadSize(513))
    ));
    assert!(matches!(
        unpad_proximity_envelope(&vec![0u8; 512]),
        Err(DepotPolicyError::InvalidPayloadSize(0))
    ));

    let mut non_minimal = vec![0u8; 1_024];
    non_minimal[0..4].copy_from_slice(&5u32.to_le_bytes());
    non_minimal[4..9].copy_from_slice(b"hello");
    assert!(matches!(
        unpad_proximity_envelope(&non_minimal),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));

    let mut dirty_pad = match pad_proximity_envelope(b"hello") {
        Ok(buf) => buf,
        Err(err) => panic!("pad failed: {err:?}"),
    };
    dirty_pad[511] = 0xAA;
    assert!(matches!(
        unpad_proximity_envelope(&dirty_pad),
        Err(DepotPolicyError::InvalidGattContract(_))
    ));
}

#[test]
fn dtn_telemetry_and_have_summary_wire_match_sn_sys_golden_vectors() {
    let disabled = SnDtnTelemetryWire::disabled();
    assert_eq!(
        disabled.encode_wire(),
        Ok([0u8; SN_DTN_TELEMETRY_WIRE_BYTES])
    );
    assert_eq!(
        SnDtnTelemetryWire::decode_wire(&[0u8; SN_DTN_TELEMETRY_WIRE_BYTES]),
        Ok(disabled)
    );

    let l2cap = SnDtnTelemetryWire {
        transport: SnDtnTransportMode::L2capCoc,
        queued_bundles: 5,
        control_bundles: 2,
        bulk_bundles: 3,
        tombstones: 1,
    };
    let expected_l2cap: [u8; SN_DTN_TELEMETRY_WIRE_BYTES] =
        [2, 5, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0];
    assert_eq!(l2cap.encode_wire(), Ok(expected_l2cap));
    assert_eq!(SnDtnTelemetryWire::decode_wire(&expected_l2cap), Ok(l2cap));

    let gatt = SnDtnTelemetryWire {
        transport: SnDtnTransportMode::Gatt,
        ..l2cap
    };
    let gatt_wire = match gatt.encode_wire() {
        Ok(w) => w,
        Err(err) => panic!("encode gatt failed: {err:?}"),
    };
    assert_eq!(gatt_wire[0], 1);
    assert_eq!(SnDtnTelemetryWire::decode_wire(&gatt_wire), Ok(gatt));

    // Telemetry fail-closed rejections.
    let mut bad_mode = expected_l2cap;
    bad_mode[0] = 9;
    let mut bad_disabled = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES];
    bad_disabled[1..5].copy_from_slice(&1u32.to_le_bytes());
    let mut bad_overflow = expected_l2cap;
    bad_overflow[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
    bad_overflow[9..13].copy_from_slice(&1u32.to_le_bytes());
    let mut bad_queued = expected_l2cap;
    bad_queued[1..5].copy_from_slice(&4u32.to_le_bytes());
    let trailing = [0u8; SN_DTN_TELEMETRY_WIRE_BYTES + 1];
    for bad in [
        &expected_l2cap[..16],
        &trailing[..],
        &bad_mode[..],
        &bad_disabled[..],
        &bad_overflow[..],
        &bad_queued[..],
    ] {
        assert!(SnDtnTelemetryWire::decode_wire(bad).is_err());
    }

    // HaveSummary golden vectors.
    let empty = SnDtnHaveSummaryWire::default();
    assert_eq!(
        empty.encode_wire(),
        Ok(vec![SN_DTN_HAVE_WIRE_VERSION, 0, 0])
    );
    assert_eq!(
        SnDtnHaveSummaryWire::decode_wire(&[SN_DTN_HAVE_WIRE_VERSION, 0, 0]),
        Ok(empty)
    );

    let two = SnDtnHaveSummaryWire {
        prefixes: vec![
            [0x11u8; SN_DTN_HAVE_PREFIX_BYTES],
            [0x22u8; SN_DTN_HAVE_PREFIX_BYTES],
        ],
    };
    let mut expected_two = vec![SN_DTN_HAVE_WIRE_VERSION, 2, 0];
    expected_two.extend_from_slice(&[0x11u8; SN_DTN_HAVE_PREFIX_BYTES]);
    expected_two.extend_from_slice(&[0x22u8; SN_DTN_HAVE_PREFIX_BYTES]);
    assert_eq!(
        expected_two.len(),
        SN_DTN_HAVE_HEADER_BYTES + 2 * SN_DTN_HAVE_PREFIX_BYTES
    );
    assert_eq!(two.encode_wire(), Ok(expected_two.clone()));
    assert_eq!(SnDtnHaveSummaryWire::decode_wire(&expected_two), Ok(two));

    // HaveSummary fail-closed rejections.
    assert!(SnDtnHaveSummaryWire::decode_wire(&expected_two[..2]).is_err());
    let mut bad_ver = expected_two.clone();
    bad_ver[0] = 2;
    assert!(SnDtnHaveSummaryWire::decode_wire(&bad_ver).is_err());
    let mut extra = expected_two.clone();
    extra.push(0);
    assert!(SnDtnHaveSummaryWire::decode_wire(&extra).is_err());
    let mut dup_wire = expected_two;
    dup_wire[SN_DTN_HAVE_HEADER_BYTES + SN_DTN_HAVE_PREFIX_BYTES..].copy_from_slice(&[0x11u8; 8]);
    assert!(SnDtnHaveSummaryWire::decode_wire(&dup_wire).is_err());
    let over_count = (SN_DTN_HAVE_MAX_PREFIXES as u16) + 1;
    let mut huge = vec![SN_DTN_HAVE_WIRE_VERSION];
    huge.extend_from_slice(&over_count.to_le_bytes());
    assert!(SnDtnHaveSummaryWire::decode_wire(&huge).is_err());
}

#[test]
fn dtn_beacon_and_tombstone_wire_match_sn_sys_golden_vectors() {
    let beacon = SnDtnBeaconWire {
        epoch: 7,
        time_slot: 42,
        tag: [0xABu8; SN_DTN_BEACON_TAG_BYTES],
    };
    let mut expected_beacon = [0u8; SN_DTN_BEACON_WIRE_BYTES];
    expected_beacon[0] = SN_DTN_BEACON_WIRE_VERSION;
    expected_beacon[1..9].copy_from_slice(&7u64.to_le_bytes());
    expected_beacon[9..17].copy_from_slice(&42u64.to_le_bytes());
    expected_beacon[17..33].copy_from_slice(&[0xABu8; SN_DTN_BEACON_TAG_BYTES]);
    assert_eq!(beacon.encode_wire(), Ok(expected_beacon));
    assert_eq!(SnDtnBeaconWire::decode_wire(&expected_beacon), Ok(beacon));

    assert!(SnDtnBeaconWire::decode_wire(&expected_beacon[..32]).is_err());
    let mut beacon_extra = [0u8; SN_DTN_BEACON_WIRE_BYTES + 1];
    beacon_extra[..33].copy_from_slice(&expected_beacon);
    assert!(SnDtnBeaconWire::decode_wire(&beacon_extra).is_err());
    let mut beacon_ver = expected_beacon;
    beacon_ver[0] = 2;
    assert!(SnDtnBeaconWire::decode_wire(&beacon_ver).is_err());
    let mut beacon_epoch = expected_beacon;
    beacon_epoch[1..9].fill(0);
    assert!(SnDtnBeaconWire::decode_wire(&beacon_epoch).is_err());
    let mut beacon_tag = expected_beacon;
    beacon_tag[17..33].fill(0);
    assert!(SnDtnBeaconWire::decode_wire(&beacon_tag).is_err());

    let tomb = SnDtnTombstoneWire {
        bundle_id: [0x11u8; 32],
        delivered_ns: 1_700_000_000,
        tombstone_vk: [0x22u8; 32],
        signature: [0x33u8; 64],
    };
    let mut expected_tomb = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES];
    expected_tomb[0] = SN_DTN_TOMBSTONE_WIRE_VERSION;
    expected_tomb[1..33].copy_from_slice(&[0x11u8; 32]);
    expected_tomb[33..41].copy_from_slice(&1_700_000_000i64.to_le_bytes());
    expected_tomb[41..73].copy_from_slice(&[0x22u8; 32]);
    expected_tomb[73..137].copy_from_slice(&[0x33u8; 64]);
    assert_eq!(tomb.encode_wire(), Ok(expected_tomb));
    assert_eq!(SnDtnTombstoneWire::decode_wire(&expected_tomb), Ok(tomb));

    assert!(SnDtnTombstoneWire::decode_wire(&expected_tomb[..136]).is_err());
    let mut tomb_extra = [0u8; SN_DTN_TOMBSTONE_WIRE_BYTES + 1];
    tomb_extra[..137].copy_from_slice(&expected_tomb);
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_extra).is_err());
    let mut tomb_ver = expected_tomb;
    tomb_ver[0] = 2;
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_ver).is_err());
    let mut tomb_id = expected_tomb;
    tomb_id[1..33].fill(0);
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_id).is_err());
    let mut tomb_ts = expected_tomb;
    tomb_ts[33..41].copy_from_slice(&(-5i64).to_le_bytes());
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_ts).is_err());
    let mut tomb_vk = expected_tomb;
    tomb_vk[41..73].fill(0);
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_vk).is_err());
    let mut tomb_sig = expected_tomb;
    tomb_sig[73..137].fill(0);
    assert!(SnDtnTombstoneWire::decode_wire(&tomb_sig).is_err());
}

#[test]
fn base45_rfc9285_and_optical_frontier_qr_frames_roundtrip_and_fail_closed() {
    for &(plain, expected) in &[
        (b"AB".as_slice(), "BB8"),
        (b"Hello!!".as_slice(), "%69 VD92EX0"),
        (b"base-45".as_slice(), "UJCLQE7W581"),
        (b"ietf!".as_slice(), "QED8WEX0"),
    ] {
        let enc = encode_base45(plain);
        assert_eq!(enc, expected);
        assert_eq!(decode_base45(&enc), Ok(plain.to_vec()));
    }
    for bad in ["", "A", "ZZZ", "::", "ab"] {
        assert!(decode_base45(bad).is_err());
    }

    let payload: Vec<u8> = (0..4_000usize).map(|i| (i % 251) as u8).collect();
    let mut frames = match encode_optical_frontier_qr_frames(&payload) {
        Ok(f) => f,
        Err(err) => panic!("encode optical frames failed: {err:?}"),
    };
    assert_eq!(frames.len(), 2);
    frames.reverse();
    assert_eq!(decode_optical_frontier_qr_frames(&frames), Ok(payload));

    assert!(encode_optical_frontier_qr_frames(b"").is_err());
    assert!(encode_optical_frontier_qr_frames(&vec![1u8; 8 * 2_850 + 1]).is_err());
    assert!(decode_optical_frontier_qr_frames(&[]).is_err());
    assert!(decode_optical_frontier_qr_frames(&[frames[0].clone(), frames[0].clone()]).is_err());
    assert!(decode_optical_frontier_qr_frames(&frames[..1]).is_err());
    let mut bad_total = frames.clone();
    bad_total[0] = bad_total[0].replacen("/2:", "/3:", 1);
    assert!(decode_optical_frontier_qr_frames(&bad_total).is_err());
}

#[test]
fn sync_frontier_waterline_toml_and_g17_5_multiframe_qr_parity() {
    use srx_sn::depot::{
        SN_DEPOT_COMPSIG_BYTES, SN_FRONTIER_QR_MAX_BASE45_CHARS,
        SN_FRONTIER_WATERLINE_MAX_TOML_BYTES, SnSyncFrontierWaterline,
    };

    let head = "a".repeat(40);
    let crdt = "b".repeat(64);
    let unsigned = SnSyncFrontierWaterline {
        version: 1,
        workspace_id: "ws-airgap-01".to_owned(),
        repo_head_oid_hex: head.clone(),
        crdt_frontier_blake3_hex: crdt.clone(),
        created_unix_secs: 1_735_689_600,
        signature_hex: None,
    };
    let expected_toml = format!(
        "version = 1\nworkspace_id = \"ws-airgap-01\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\n"
    );
    assert_eq!(unsigned.to_waterline_toml(), Ok(expected_toml.clone()));
    assert_eq!(
        unsigned.canonical_unsigned_bytes(),
        Ok(format!("v=1\nws=ws-airgap-01\nhead={head}\ncrdt={crdt}\nts=1735689600\n").into_bytes())
    );
    let u_frames = match unsigned.encode_qr_frames() {
        Ok(f) => f,
        Err(err) => panic!("unsigned encode failed: {err:?}"),
    };
    assert_eq!(u_frames.len(), 1);
    assert!(u_frames[0].len() <= SN_FRONTIER_QR_MAX_BASE45_CHARS);
    assert_eq!(
        SnSyncFrontierWaterline::decode_qr_frames(&u_frames),
        Ok(unsigned.clone())
    );

    let g175 = SnSyncFrontierWaterline {
        signature_hex: Some("c".repeat(SN_DEPOT_COMPSIG_BYTES * 2)),
        ..unsigned
    };
    let mut s_frames = match g175.encode_qr_frames() {
        Ok(f) => f,
        Err(err) => panic!("signed encode failed: {err:?}"),
    };
    assert_eq!(s_frames.len(), 3);
    for frame in &s_frames {
        assert!(frame.len() <= SN_FRONTIER_QR_MAX_BASE45_CHARS);
    }
    s_frames.reverse();
    assert_eq!(
        SnSyncFrontierWaterline::decode_qr_frames(&s_frames),
        Ok(g175)
    );

    let dup_toml = format!("{expected_toml}version = 1\n");
    let unknown_toml = format!("{expected_toml}extra_field = \"nope\"\n");
    let bad_ver_toml = expected_toml.replacen("version = 1", "version = 2", 1);
    let leading_zero_ver_toml = expected_toml.replacen("version = 1", "version = 01", 1);
    let bad_sig_toml = format!("{expected_toml}signature_hex = \"{}\"\n", "d".repeat(64));
    let zero_ts_toml = expected_toml.replacen("1735689600", "0", 1);
    let leading_zero_ts_toml = expected_toml.replacen("1735689600", "01735689600", 1);
    let vs16_toml = format!("{expected_toml}# \u{FE0F}vs16\n");
    let filler_toml = format!("{expected_toml}# \u{3164}filler\n");
    let oversize_toml = format!(
        "{expected_toml}# {}\n",
        "x".repeat(SN_FRONTIER_WATERLINE_MAX_TOML_BYTES)
    );
    for bad in [
        dup_toml,
        unknown_toml,
        bad_ver_toml,
        leading_zero_ver_toml,
        bad_sig_toml,
        zero_ts_toml,
        leading_zero_ts_toml,
        vs16_toml,
        filler_toml,
        oversize_toml,
    ] {
        assert!(
            SnSyncFrontierWaterline::from_waterline_toml(&bad).is_err(),
            "expected rejection for malformed waterline TOML"
        );
    }
}

#[test]
fn cli_frontier_encode_and_decode_roundtrip_and_reject_tampered() -> Result<(), String> {
    use srx_sn::depot::{SN_DEPOT_COMPSIG_BYTES, SN_FRONTIER_QR_MAX_BASE45_CHARS};
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "srx-sn-frontier-cli-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let head = "a".repeat(40);
    let crdt = "b".repeat(64);
    let sig = "c".repeat(SN_DEPOT_COMPSIG_BYTES * 2);
    let waterline_toml = format!(
        "version = 1\nworkspace_id = \"ws-airgap-24\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\nsignature_hex = \"{sig}\"\n"
    );
    let in_toml = dir.join("waterline.toml");
    let frames_file = dir.join("frames.txt");
    let frames_rev_file = dir.join("frames-rev.txt");
    let decoded_toml = dir.join("decoded.toml");
    fs::write(&in_toml, &waterline_toml).map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let help = Command::new(bin)
        .arg("--help")
        .output()
        .map_err(|e| e.to_string())?;
    let help_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&help.stdout),
        String::from_utf8_lossy(&help.stderr)
    );
    assert!(
        help_text.contains("frontier-encode") && help_text.contains("frontier-decode"),
        "srx-sn --help missing frontier subcommands: {help_text}"
    );
    let enc = Command::new(bin)
        .args([
            "frontier-encode",
            &in_toml.display().to_string(),
            "--out",
            &frames_file.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        enc.status.success(),
        "frontier-encode failed: {}",
        String::from_utf8_lossy(&enc.stderr)
    );
    let raw_frames = fs::read_to_string(&frames_file).map_err(|e| e.to_string())?;
    let mut lines: Vec<&str> = raw_frames.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), 3);
    for line in &lines {
        assert!(line.len() <= SN_FRONTIER_QR_MAX_BASE45_CHARS);
    }
    lines.reverse();
    let rev_text = format!("{}\n", lines.join("\n"));
    fs::write(&frames_rev_file, rev_text).map_err(|e| e.to_string())?;

    let dec = Command::new(bin)
        .args([
            "frontier-decode",
            &frames_rev_file.display().to_string(),
            "--out",
            &decoded_toml.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        dec.status.success(),
        "frontier-decode failed: {}",
        String::from_utf8_lossy(&dec.stderr)
    );
    let decoded = fs::read_to_string(&decoded_toml).map_err(|e| e.to_string())?;
    assert_eq!(decoded, waterline_toml);

    // frontier-encode --json outputs deterministic summary metadata and frames while keeping SIG:UNVERIFIED fail-closed.
    let enc_json = Command::new(bin)
        .args(["frontier-encode", &in_toml.display().to_string(), "--json"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        enc_json.status.success(),
        "frontier-encode --json failed: {}",
        String::from_utf8_lossy(&enc_json.stderr)
    );
    let enc_json_stdout = String::from_utf8_lossy(&enc_json.stdout);
    assert!(enc_json_stdout.contains("\"workspace_id\":\"ws-airgap-24\""));
    assert!(enc_json_stdout.contains("\"frame_count\":3"));
    assert!(enc_json_stdout.contains("\"signed\":true"));
    assert!(enc_json_stdout.contains(
        "\"summary_line\":\"[QR:3/3 SIG:UNVERIFIED AIRGAP] ws-airgap-24 @ aaaaaaaaaaaa\""
    ));
    assert!(enc_json_stdout.contains("\"frames\":[\"SRX-FRONTIER-V1:1/3:"));
    assert!(enc_json_stdout.contains("\"SRX-FRONTIER-V1:3/3:"));

    let enc_json_file = dir.join("frames.json");
    let enc_json_out = Command::new(bin)
        .args([
            "frontier-encode",
            &in_toml.display().to_string(),
            "--json",
            "--out",
            &enc_json_file.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        enc_json_out.status.success(),
        "frontier-encode --json --out failed: {}",
        String::from_utf8_lossy(&enc_json_out.stderr)
    );
    let enc_json_disk = fs::read_to_string(&enc_json_file).map_err(|e| e.to_string())?;
    assert_eq!(enc_json_disk, enc_json_stdout);

    let enc_dup_json = Command::new(bin)
        .args([
            "frontier-encode",
            &in_toml.display().to_string(),
            "--json",
            "--json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(enc_dup_json.status.code(), Some(3));

    // --json outputs deterministic summary metadata while keeping SIG:UNVERIFIED fail-closed.
    let dec_json = Command::new(bin)
        .args([
            "frontier-decode",
            &frames_rev_file.display().to_string(),
            "--json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        dec_json.status.success(),
        "frontier-decode --json failed: {}",
        String::from_utf8_lossy(&dec_json.stderr)
    );
    let dec_json_stdout = String::from_utf8_lossy(&dec_json.stdout);
    assert!(dec_json_stdout.contains("\"workspace_id\":\"ws-airgap-24\""));
    assert!(dec_json_stdout.contains("\"frame_count\":3"));
    assert!(dec_json_stdout.contains("\"signed\":true"));
    assert!(dec_json_stdout.contains(
        "\"summary_line\":\"[QR:3/3 SIG:UNVERIFIED AIRGAP] ws-airgap-24 @ aaaaaaaaaaaa\""
    ));
    assert!(dec_json_stdout.contains("\"waterline_toml\":"));

    let dup_json = Command::new(bin)
        .args([
            "frontier-decode",
            &frames_rev_file.display().to_string(),
            "--json",
            "--json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!dup_json.status.success());

    // Tampered frame must fail closed.
    let bad_frames = dir.join("bad-frames.txt");
    fs::write(&bad_frames, "SRX-FRONTIER-V1:1/1:ZZZ\n").map_err(|e| e.to_string())?;
    let bad_dec = Command::new(bin)
        .args(["frontier-decode", &bad_frames.display().to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad_dec.status.success());

    // Unknown TOML field must fail closed.
    let bad_toml = dir.join("bad.toml");
    fs::write(&bad_toml, format!("{waterline_toml}extra = \"nope\"\n"))
        .map_err(|e| e.to_string())?;
    let bad_enc = Command::new(bin)
        .args(["frontier-encode", &bad_toml.display().to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad_enc.status.success());

    // Symlink input must fail closed.
    #[cfg(unix)]
    {
        let link = dir.join("link.toml");
        std::os::unix::fs::symlink(&in_toml, &link).map_err(|e| e.to_string())?;
        let sym_enc = Command::new(bin)
            .args(["frontier-encode", &link.display().to_string()])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(!sym_enc.status.success());
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn frontier_waterline_summary_line_matches_cross_trinity_format_and_fails_closed() {
    use srx_sn::depot::{SN_DEPOT_COMPSIG_BYTES, SnSyncFrontierWaterline};
    let head = "a".repeat(40);
    let crdt = "b".repeat(64);
    let base_ok = format!(
        "version = 1\nworkspace_id = \"ws-airgap-27\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\n"
    );
    let unsigned = SnSyncFrontierWaterline::from_waterline_toml(&base_ok)
        .unwrap_or_else(|e| panic!("parse unsigned waterline failed: {e}"));
    assert_eq!(
        unsigned.summary_line(1, false, false),
        Ok("[QR:1/1 SIG:UNVERIFIED] ws-airgap-27 @ aaaaaaaaaaaa".to_owned())
    );
    assert!(unsigned.summary_line(0, false, true).is_err());
    assert!(unsigned.summary_line(9, false, true).is_err());
    assert!(unsigned.summary_line(1, true, true).is_err());

    let sig = "c".repeat(SN_DEPOT_COMPSIG_BYTES * 2);
    let signed = SnSyncFrontierWaterline {
        signature_hex: Some(sig),
        ..unsigned
    };
    assert_eq!(
        signed.summary_line(3, true, true),
        Ok("[QR:3/3 SIG:VERIFIED AIRGAP] ws-airgap-27 @ aaaaaaaaaaaa".to_owned())
    );
}

#[test]
fn dtn_telemetry_wire_summary_badge_matches_cross_trinity_format_and_fails_closed() {
    use srx_sn::depot::{SnDtnTelemetryWire, SnDtnTransportMode};

    assert_eq!(SnDtnTelemetryWire::disabled().summary_badge(), None);
    assert_eq!(
        SnDtnTelemetryWire {
            transport: SnDtnTransportMode::Disabled,
            queued_bundles: 1,
            control_bundles: 0,
            bulk_bundles: 0,
            tombstones: 0,
        }
        .summary_badge(),
        None
    );

    assert_eq!(
        SnDtnTelemetryWire {
            transport: SnDtnTransportMode::Gatt,
            queued_bundles: 4,
            control_bundles: 1,
            bulk_bundles: 2,
            tombstones: 3,
        }
        .summary_badge(),
        Some("[BLE:GATT] q=4 ctrl=1 bulk=2 tomb=3".to_owned())
    );
    assert_eq!(
        SnDtnTelemetryWire {
            transport: SnDtnTransportMode::L2capCoc,
            queued_bundles: 5,
            control_bundles: 2,
            bulk_bundles: 3,
            tombstones: 1,
        }
        .summary_badge(),
        Some("[BLE:L2CAP] q=5 ctrl=2 bulk=3 tomb=1".to_owned())
    );

    // Invalid queued < control + bulk fails closed.
    assert_eq!(
        SnDtnTelemetryWire {
            transport: SnDtnTransportMode::Gatt,
            queued_bundles: 2,
            control_bundles: 2,
            bulk_bundles: 1,
            tombstones: 0,
        }
        .summary_badge(),
        None
    );

    // u32 overflow in control + bulk fails closed.
    assert_eq!(
        SnDtnTelemetryWire {
            transport: SnDtnTransportMode::L2capCoc,
            queued_bundles: u32::MAX,
            control_bundles: u32::MAX,
            bulk_bundles: 1,
            tombstones: 0,
        }
        .summary_badge(),
        None
    );
}

#[test]
fn cli_frontier_rejects_traversal_oversize_and_reserved_out_paths() -> Result<(), String> {
    use srx_sn::depot::SN_DEPOT_COMPSIG_BYTES;
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "srx-sn-frontier-path-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let head = "a".repeat(40);
    let crdt = "b".repeat(64);
    let sig = "c".repeat(SN_DEPOT_COMPSIG_BYTES * 2);
    let waterline_toml = format!(
        "version = 1\nworkspace_id = \"ws-airgap-48\"\nrepo_head_oid_hex = \"{head}\"\ncrdt_frontier_blake3_hex = \"{crdt}\"\ncreated_unix_secs = 1735689600\nsignature_hex = \"{sig}\"\n"
    );
    let in_toml = dir.join("waterline.toml");
    fs::write(&in_toml, &waterline_toml).map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let in_str = in_toml.display().to_string();

    let enc_in_trav = Command::new(bin)
        .args(["frontier-encode", "../escape.toml"])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(enc_in_trav.status.code(), Some(3));

    let enc_out_trav = Command::new(bin)
        .args(["frontier-encode", &in_str, "--out", "../escape.txt"])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(enc_out_trav.status.code(), Some(3));

    for reserved in ["CON", "NUL.txt", "com1", "lpt9.toml"] {
        let out_res = Command::new(bin)
            .args(["frontier-encode", &in_str, "--out", reserved])
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out_res.status.code(),
            Some(3),
            "expected exit code 3 for reserved output {reserved}"
        );
    }

    let dec_in_trav = Command::new(bin)
        .args(["frontier-decode", "../frames.txt"])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(dec_in_trav.status.code(), Some(3));

    let oversize_out = format!("{}.toml", "a".repeat(4096));
    let dec_out_big = Command::new(bin)
        .args(["frontier-decode", &in_str, "--out", &oversize_out])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(dec_out_big.status.code(), Some(3));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cli_pkg_lock_rejects_duplicate_flags_and_unsafe_paths() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: &[&[&str]] = &[
        &["pkg-lock", "--check", "--check", "sn.toml"],
        &["pkg-lock", "--depot", "a", "--depot", "b", "sn.toml"],
        &["pkg-lock", "--depot=", "sn.toml"],
        &["pkg-lock", "--depot", "-evil", "sn.toml"],
        &["pkg-lock", "--depot", "../escape", "sn.toml"],
        &["pkg-lock", "../escape/sn.toml"],
        &["pkg-lock", "a/sn.toml", "b/sn.toml"],
    ];
    for args in cases {
        let out = Command::new(bin)
            .args(*args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_pkg_check_rejects_duplicate_flags_and_unsafe_paths() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: &[&[&str]] = &[
        &["pkg-check", "--json", "--json", "sn.toml"],
        &["pkg-check", "--locked", "--locked", "sn.toml"],
        &["pkg-check", "--strict-caps", "--strict-caps", "sn.toml"],
        &[
            "pkg-check",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "sn.toml",
        ],
        &[
            "pkg-check",
            "--cache-dir",
            "a",
            "--cache-dir",
            "b",
            "sn.toml",
        ],
        &["pkg-check", "--cache-dir", "../escape", "sn.toml"],
        &["pkg-check", "--depot", "a", "--depot", "b", "sn.toml"],
        &["pkg-check", "--depot=", "sn.toml"],
        &["pkg-check", "--depot", "-evil", "sn.toml"],
        &["pkg-check", "--depot", "../escape", "sn.toml"],
        &["pkg-check", "../escape/sn.toml"],
        &["pkg-check", "a/sn.toml", "b/sn.toml"],
    ];
    for args in cases {
        let out = Command::new(bin)
            .args(*args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_pkg_emit_c11_and_wasm_reject_duplicate_flags_and_unsafe_paths() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let huge = "a".repeat(4097);
    let cases: Vec<Vec<&str>> = vec![
        vec!["pkg-emit-c11", "--out-dir"],
        vec!["pkg-emit-c11", "--abi-dir"],
        vec![
            "pkg-emit-c11",
            "--out-dir",
            "a",
            "--out-dir",
            "b",
            "sn.toml",
        ],
        vec![
            "pkg-emit-c11",
            "--abi-dir",
            "a",
            "--abi-dir",
            "b",
            "sn.toml",
        ],
        vec!["pkg-emit-c11", "--locked", "--locked", "sn.toml"],
        vec![
            "pkg-emit-c11",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "sn.toml",
        ],
        vec![
            "pkg-emit-c11",
            "--contracts",
            "erase",
            "--contracts=trap",
            "sn.toml",
        ],
        vec![
            "pkg-emit-c11",
            "--trap-sink",
            "inline",
            "--trap-sink=platform",
            "sn.toml",
        ],
        vec![
            "pkg-emit-c11",
            "--emit-trap-shim",
            "--emit-trap-shim",
            "sn.toml",
        ],
        vec!["pkg-emit-c11", "--debug-info", "--debug-info", "sn.toml"],
        vec!["pkg-emit-c11", "--depot", "a", "--depot=b", "sn.toml"],
        vec!["pkg-emit-c11", "a/sn.toml", "b/sn.toml"],
        vec!["pkg-emit-c11", "--out-dir", "-bad", "sn.toml"],
        vec!["pkg-emit-c11", "--abi-dir", "../escape", "sn.toml"],
        vec!["pkg-emit-c11", "--depot", "-bad", "sn.toml"],
        vec!["pkg-emit-c11", "--out-dir", "bad\u{202E}dir", "sn.toml"],
        vec!["pkg-emit-c11", "--out-dir", huge.as_str(), "sn.toml"],
        vec!["pkg-emit-c11", "../escape/sn.toml"],
        vec!["pkg-emit-wasm", "--out-dir"],
        vec![
            "pkg-emit-wasm",
            "--out-dir",
            "a",
            "--out-dir",
            "b",
            "sn.toml",
        ],
        vec!["pkg-emit-wasm", "--locked", "--locked", "sn.toml"],
        vec![
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "sn.toml",
        ],
        vec![
            "pkg-emit-wasm",
            "--contracts",
            "erase",
            "--contracts=trap",
            "sn.toml",
        ],
        vec![
            "pkg-emit-wasm",
            "--preset",
            "sbc-tight",
            "--preset=desktop-cli",
            "sn.toml",
        ],
        vec!["pkg-emit-wasm", "--debug-info", "--debug-info", "sn.toml"],
        vec!["pkg-emit-wasm", "--eval-v1", "--eval-v1", "sn.toml"],
        vec!["pkg-emit-wasm", "--depot", "a", "--depot=b", "sn.toml"],
        vec!["pkg-emit-wasm", "a/sn.toml", "b/sn.toml"],
        vec!["pkg-emit-wasm", "--out-dir", "-bad", "sn.toml"],
        vec!["pkg-emit-wasm", "--out-dir", "../escape", "sn.toml"],
        vec!["pkg-emit-wasm", "--depot", "../escape", "sn.toml"],
        vec!["pkg-emit-wasm", "--out-dir", "bad\u{202E}dir", "sn.toml"],
        vec!["pkg-emit-wasm", "--out-dir", huge.as_str(), "sn.toml"],
        vec!["pkg-emit-wasm", "../escape/sn.toml"],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_emit_c11_and_wasm_reject_duplicate_flags_and_unsafe_out_paths() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let huge = "a".repeat(4097);
    let cases: Vec<Vec<&str>> = vec![
        vec!["emit-c11", "--out-dir"],
        vec!["emit-c11", "--abi-dir"],
        vec!["emit-c11", "--out-dir", "a", "--out-dir", "b", "main.sn"],
        vec!["emit-c11", "--abi-dir", "a", "--abi-dir", "b", "main.sn"],
        vec![
            "emit-c11",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "main.sn",
        ],
        vec![
            "emit-c11",
            "--contracts",
            "erase",
            "--contracts=trap",
            "main.sn",
        ],
        vec![
            "emit-c11",
            "--trap-sink",
            "inline",
            "--trap-sink=platform",
            "main.sn",
        ],
        vec![
            "emit-c11",
            "--emit-trap-shim",
            "--emit-trap-shim",
            "main.sn",
        ],
        vec!["emit-c11", "--debug-info", "--debug-info", "main.sn"],
        vec!["emit-c11", "--out-dir", "-bad", "main.sn"],
        vec!["emit-c11", "--out-dir", "../escape", "main.sn"],
        vec!["emit-c11", "--abi-dir", "../escape", "main.sn"],
        vec!["emit-c11", "--out-dir", "bad\u{202E}dir", "main.sn"],
        vec!["emit-c11", "--out-dir", huge.as_str(), "main.sn"],
        vec!["emit-c11", "bad\u{202E}.sn"],
        vec!["emit-c11", huge.as_str()],
        vec!["emit-wasm", "--out-dir"],
        vec!["emit-wasm", "--out-dir", "a", "--out-dir", "b", "main.sn"],
        vec![
            "emit-wasm",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "main.sn",
        ],
        vec![
            "emit-wasm",
            "--contracts",
            "erase",
            "--contracts=trap",
            "main.sn",
        ],
        vec![
            "emit-wasm",
            "--preset",
            "sbc-tight",
            "--preset=desktop-cli",
            "main.sn",
        ],
        vec!["emit-wasm", "--debug-info", "--debug-info", "main.sn"],
        vec!["emit-wasm", "--eval-v1", "--eval-v1", "main.sn"],
        vec!["emit-wasm", "--out-dir", "-bad", "main.sn"],
        vec!["emit-wasm", "--out-dir", "../escape", "main.sn"],
        vec!["emit-wasm", "--out-dir", "bad\u{202E}dir", "main.sn"],
        vec!["emit-wasm", "--out-dir", huge.as_str(), "main.sn"],
        vec!["emit-wasm", "bad\u{202E}.sn"],
        vec!["emit-wasm", huge.as_str()],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_check_and_budget_reject_duplicate_flags_and_unsafe_paths() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let huge = "a".repeat(4097);
    let cases: Vec<Vec<&str>> = vec![
        vec!["check", "--json", "--json", "main.sn"],
        vec![
            "check",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "main.sn",
        ],
        vec!["check", "--cache-dir", "a", "--cache-dir", "b", "main.sn"],
        vec!["check", "--cache-dir", "-bad", "main.sn"],
        vec!["check", "--cache-dir", "../escape", "main.sn"],
        vec!["check", "--cache-dir", "bad\u{202E}dir", "main.sn"],
        vec!["check", "--cache-dir", huge.as_str(), "main.sn"],
        vec!["check", "bad\u{202E}.sn"],
        vec!["check", huge.as_str()],
        vec!["budget", "--json", "--json", "main.sn"],
        vec![
            "budget",
            "--profile",
            "host",
            "--profile",
            "rp2350",
            "main.sn",
        ],
        vec![
            "budget",
            "--max-frame-bytes",
            "16",
            "--max-frame-bytes",
            "32",
            "main.sn",
        ],
        vec![
            "budget",
            "--max-sram-bytes",
            "16",
            "--max-sram-bytes",
            "32",
            "main.sn",
        ],
        vec!["budget", "bad\u{202E}.sn"],
        vec!["budget", huge.as_str()],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_mcp_and_worker_reject_parent_dir_and_reserved_dir_stems() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: Vec<Vec<&str>> = vec![
        vec!["mcp", "--cache-dir", "../escape"],
        vec!["mcp", "--cache-dir", "CONIN$"],
        vec!["worker", "--stdio", "--depot", "../escape"],
        vec!["worker", "--stdio", "--depot", "CONOUT$/sub"],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            !out.status.success(),
            "expected non-zero exit for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_output_and_dir_flags_reject_windows_reserved_path_segments() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: Vec<Vec<&str>> = vec![
        vec![
            "frontier-encode",
            "input.toml",
            "--out",
            "CONIN$/frames.txt",
        ],
        vec!["emit-c11", "main.sn", "--out-dir", "CONOUT$/c11"],
        vec!["emit-wasm", "main.sn", "--out-dir", "NUL/wasm"],
        vec!["pkg-check", "sn.toml", "--depot", "CON/depot"],
        vec!["check", "main.sn", "--cache-dir", "CONIN$/cache"],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_input_paths_reject_blank_and_windows_reserved_segments() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: Vec<Vec<&str>> = vec![
        vec!["check", "   "],
        vec!["check", "CONIN$/main.sn"],
        vec!["budget", "NUL.sn"],
        vec!["graph", "CONOUT$/a.sn"],
        vec!["fix-plan", "CON.sn"],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cli_path_and_value_flags_reject_whitespace_only_arguments() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cases: Vec<Vec<&str>> = vec![
        vec!["emit-c11", "main.sn", "--out-dir", "   "],
        vec!["pkg-check", "sn.toml", "--depot", "   "],
        vec!["frontier-encode", "input.toml", "--out", "   "],
        vec!["check", "main.sn", "--cache-dir", "   "],
        vec!["cas-patch", "--handle", "   "],
    ];
    for args in &cases {
        let out = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            out.status.code(),
            Some(3),
            "expected exit code 3 for args {args:?}, got {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}
