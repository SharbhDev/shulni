//! Integration tests for detached Ed25519 `SRXSPK01` attestation and the Phase-2 `.sn` frontend.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use sn_shader::compile_source;
use sn_shader::frontend_sn::lower_sn_to_wgsl;
use sn_shader::pack::{
    ATTEST_DOMAIN, PACK_MAGIC, build_shader_pack, decode_hex_32, decode_hex_64, encode_hex_32,
    encode_hex_64, sign_shader_pack, verify_shader_pack, verify_shader_pack_signature,
};
use sn_shader::types::{DiagnosticCode, ProfileTier, ShaderTarget};
use sn_sys::ed25519::ed25519_public_key;

const CLEAN_WGSL: &str = r#"
struct Params {
    time_s: f32,
    pad0: f32,
    resolution: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> params: Params;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(params.resolution, vec2<f32>(1.0));
    let wave = 0.5 + 0.5 * sin(uv.x * 6.28318 + params.time_s);
    return vec4<f32>(wave, uv.y, 0.25, 1.0);
}
"#;

const CLEAN_SN: &str = r#"
use fx::{Vec2, Vec3, Vec4, Mat2, Mat3, Mat4};

struct Uniforms {
    gain: F32,
    tint: Vec3,
}

fn pulse(x: F32, t: F32) -> F32 ! {} {
    let raw = 0.5 + 0.5 * sin(x * 6.28318 + t);
    return clamp(raw, 0.0, 1.0);
}

fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    let mut acc = 0.0;
    for i in 0..4 {
        acc += pulse(uv.x + F32(i) * 0.25, time_s) * 0.25;
    }
    let mixed = mix(Vec3(uv.x, uv.y, acc), u.tint, 0.25);
    let len = length(normalize(Vec2(uv.x + 0.1, uv.y + 0.1)));
    let mut out_rgb = mixed * 0.5;
    if len > 0.5 {
        out_rgb = mixed * u.gain;
    }
    return Vec4(out_rgb.x, out_rgb.y, out_rgb.z, 1.0);
}
"#;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "sn-shader-w3-{label}-{}-{nanos}",
        std::process::id()
    ))
}

fn run_bin(args: &[&str], stdin_bytes: &[u8]) -> Output {
    let bin = env!("CARGO_BIN_EXE_sn-shader");
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn sn-shader: {err}"));
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_bytes)
            .unwrap_or_else(|err| panic!("failed to write stdin: {err}"));
    }
    child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait on sn-shader: {err}"))
}

fn write_mode_file(path: &PathBuf, bytes: &[u8], mode: u32) {
    fs::write(path, bytes).unwrap_or_else(|err| panic!("write failed: {err}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .unwrap_or_else(|err| panic!("chmod failed: {err}"));
    }
    #[cfg(not(unix))]
    let _ = mode;
}

#[test]
fn ed25519_pack_attestation_roundtrip_and_tamper_checks() {
    assert_eq!(ATTEST_DOMAIN, b"srx-shader-pack-v1\0");
    let seed = [0x42u8; 32];
    let other_seed = [0x99u8; 32];
    let pubkey = ed25519_public_key(&seed);
    let other_pubkey = ed25519_public_key(&other_seed);

    let pack = build_shader_pack(CLEAN_WGSL, ProfileTier::Layer0BgV1, 500)
        .unwrap_or_else(|err| panic!("build_shader_pack failed: {err}"));
    let sig = sign_shader_pack(&pack, &seed)
        .unwrap_or_else(|err| panic!("sign_shader_pack failed: {err}"));
    let verified = verify_shader_pack_signature(&pack, &pubkey, &sig)
        .unwrap_or_else(|err| panic!("verify_shader_pack_signature failed: {err}"));
    assert_eq!(verified.schema_ver, 1);

    // 1-bit signature flip fails.
    let mut bad_sig = sig;
    bad_sig[63] ^= 0x01;
    assert!(verify_shader_pack_signature(&pack, &pubkey, &bad_sig).is_err());

    // 1-bit pack tamper fails.
    let mut bad_pack = pack.clone();
    bad_pack[20] ^= 0x01;
    assert!(verify_shader_pack_signature(&bad_pack, &pubkey, &sig).is_err());

    // Wrong pubkey fails.
    assert!(verify_shader_pack_signature(&pack, &other_pubkey, &sig).is_err());

    // All-zero signing seed fails.
    assert!(sign_shader_pack(&pack, &[0u8; 32]).is_err());

    // All-zero pubkey fails.
    assert!(verify_shader_pack_signature(&pack, &[0u8; 32], &sig).is_err());

    // All-zero signature fails explicitly before curve verification.
    let zero_sig_err = verify_shader_pack_signature(&pack, &pubkey, &[0u8; 64])
        .err()
        .unwrap_or_else(|| panic!("expected all-zero signature rejection"));
    assert!(
        zero_sig_err.diagnostic.message.contains("all zeros"),
        "unexpected error: {}",
        zero_sig_err.diagnostic.message
    );

    // Identity and order-2 small-order torsion keys fail.
    let mut identity_pk = [0u8; 32];
    identity_pk[0] = 1;
    let mut identity_sig = [0u8; 64];
    identity_sig[0] = 1;
    assert!(verify_shader_pack_signature(&pack, &identity_pk, &identity_sig).is_err());

    let mut order2_pk = [0xFFu8; 32];
    order2_pk[0] = 0xec;
    order2_pk[31] = 0x7f;
    let mut order2_sig = [0u8; 64];
    order2_sig[..32].copy_from_slice(&order2_pk);
    assert!(verify_shader_pack_signature(&pack, &order2_pk, &order2_sig).is_err());
}

#[test]
fn strict_lowercase_hex_helpers_reject_uppercase_and_bad_lengths() {
    let b32 = [0xABu8; 32];
    let hex32 = encode_hex_32(&b32);
    assert_eq!(hex32.len(), 64);
    assert_eq!(decode_hex_32(&hex32), Ok(b32));
    assert!(decode_hex_32(&hex32.to_ascii_uppercase()).is_err());
    assert!(decode_hex_32(&hex32[..62]).is_err());
    assert!(decode_hex_32(&format!("{}z", &hex32[..63])).is_err());

    let b64 = [0xCDu8; 64];
    let hex64 = encode_hex_64(&b64);
    assert_eq!(hex64.len(), 128);
    assert_eq!(decode_hex_64(&hex64), Ok(b64));
    assert!(decode_hex_64(&hex64.to_ascii_uppercase()).is_err());
    assert!(decode_hex_64(&hex64[..126]).is_err());
}

#[test]
fn cli_pack_sign_and_verify_roundtrip_and_refusals() {
    let dir = unique_temp_dir("cli-attest");
    fs::create_dir_all(&dir).unwrap_or_else(|err| panic!("mkdir failed: {err}"));

    let seed = [0x37u8; 32];
    let pubkey_hex = encode_hex_32(&ed25519_public_key(&seed));
    let key_hex_path = dir.join("seed.hex");
    let key_raw_path = dir.join("seed.raw");
    let pack_path = dir.join("out.spk");
    let default_sig_path = dir.join("out.spk.sig");
    let custom_sig_path = dir.join("custom.sig");

    write_mode_file(&key_hex_path, encode_hex_32(&seed).as_bytes(), 0o600);
    write_mode_file(&key_raw_path, &seed, 0o600);

    // Sign with hex seed into default <out>.sig path.
    let sign_out = run_bin(
        &[
            "--pack",
            "--profile",
            "layer0_bg_v1",
            "--out",
            &pack_path.to_string_lossy(),
            "--sign-key-file",
            &key_hex_path.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(
        sign_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&sign_out.stderr)
    );
    let pack_bytes = fs::read(&pack_path).unwrap_or_else(|err| panic!("read pack failed: {err}"));
    let sig_text = fs::read_to_string(&default_sig_path)
        .unwrap_or_else(|err| panic!("read sig failed: {err}"));
    assert_eq!(sig_text.len(), 128);
    assert!(decode_hex_64(&sig_text).is_ok());

    // Verify with --pubkey and --sig succeeds.
    let verify_ok = run_bin(
        &[
            "--verify-pack",
            "--pubkey",
            &pubkey_hex,
            "--sig",
            &default_sig_path.to_string_lossy(),
        ],
        &pack_bytes,
    );
    assert_eq!(verify_ok.status.code(), Some(0));
    let summary = String::from_utf8_lossy(&verify_ok.stdout);
    assert!(summary.contains("\"schema_ver\":1"));

    // Raw 32-byte seed with --sig-out also succeeds and matches deterministically.
    let sign_raw_out = run_bin(
        &[
            "--pack",
            "--profile",
            "layer0_bg_v1",
            "--sign-key-file",
            &key_raw_path.to_string_lossy(),
            "--sig-out",
            &custom_sig_path.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(sign_raw_out.status.code(), Some(0));
    assert_eq!(&sign_raw_out.stdout[..8], PACK_MAGIC);
    let custom_sig_text = fs::read_to_string(&custom_sig_path)
        .unwrap_or_else(|err| panic!("read custom sig failed: {err}"));
    assert_eq!(custom_sig_text, sig_text);

    // Tampered pack fails verification with exit 2.
    let mut tampered = pack_bytes;
    tampered[20] ^= 0x01;
    let verify_bad = run_bin(
        &[
            "--verify-pack",
            "--pubkey",
            &pubkey_hex,
            "--sig",
            &default_sig_path.to_string_lossy(),
        ],
        &tampered,
    );
    assert_eq!(verify_bad.status.code(), Some(2));

    // Incomplete CLI flags refused.
    assert_eq!(
        run_bin(&["--verify-pack", "--pubkey", &pubkey_hex], &[])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        run_bin(
            &[
                "--verify-pack",
                "--sig",
                &default_sig_path.to_string_lossy()
            ],
            &[]
        )
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        run_bin(
            &["--pack", "--sign-key-file", &key_hex_path.to_string_lossy()],
            CLEAN_WGSL.as_bytes()
        )
        .status
        .code(),
        Some(1)
    );

    #[cfg(unix)]
    {
        // 0644 keyfile refused.
        let bad_mode_key = dir.join("seed-0644.hex");
        write_mode_file(&bad_mode_key, encode_hex_32(&seed).as_bytes(), 0o644);
        let bad_mode_out = run_bin(
            &[
                "--pack",
                "--out",
                &dir.join("never.spk").to_string_lossy(),
                "--sign-key-file",
                &bad_mode_key.to_string_lossy(),
            ],
            CLEAN_WGSL.as_bytes(),
        );
        assert_eq!(bad_mode_out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&bad_mode_out.stderr).contains("0600"));
        assert!(!dir.join("never.spk").exists());

        // Symlink keyfile refused.
        let link_key = dir.join("seed.link");
        std::os::unix::fs::symlink(&key_hex_path, &link_key)
            .unwrap_or_else(|err| panic!("symlink create failed: {err}"));
        let link_out = run_bin(
            &[
                "--pack",
                "--out",
                &dir.join("never2.spk").to_string_lossy(),
                "--sign-key-file",
                &link_key.to_string_lossy(),
            ],
            CLEAN_WGSL.as_bytes(),
        );
        assert_eq!(link_out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&link_out.stderr).contains("symlink"));

        // Hardlinked keyfile refused.
        let hard_key = dir.join("seed.hard");
        fs::hard_link(&key_hex_path, &hard_key)
            .unwrap_or_else(|err| panic!("hardlink create failed: {err}"));
        let hard_out = run_bin(
            &[
                "--pack",
                "--out",
                &dir.join("never3.spk").to_string_lossy(),
                "--sign-key-file",
                &hard_key.to_string_lossy(),
            ],
            CLEAN_WGSL.as_bytes(),
        );
        assert_eq!(hard_out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&hard_out.stderr).contains("hardlink"));
        let _ = fs::remove_file(&hard_key);

        // Exec bit (0700) keyfile refused.
        let exec_key = dir.join("seed-0700.hex");
        write_mode_file(&exec_key, encode_hex_32(&seed).as_bytes(), 0o700);
        let exec_out = run_bin(
            &[
                "--pack",
                "--out",
                &dir.join("never4.spk").to_string_lossy(),
                "--sign-key-file",
                &exec_key.to_string_lossy(),
            ],
            CLEAN_WGSL.as_bytes(),
        );
        assert_eq!(exec_out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&exec_out.stderr).contains("0600"));
    }

    // Aliased --out and --sig-out via ./ prefix refused cleanly.
    let alias_out = run_bin(
        &[
            "--pack",
            "--out",
            &dir.join("alias.spk").to_string_lossy(),
            "--sign-key-file",
            &key_hex_path.to_string_lossy(),
            "--sig-out",
            &dir.join(".").join("alias.spk").to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(alias_out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&alias_out.stderr).contains("must differ"));

    // Orphaned unsigned --out file is removed if writing --sig-out fails.
    let orphan_out_path = dir.join("orphan.spk");
    let bad_sig_dir = dir.join("sig-is-a-dir");
    fs::create_dir_all(&bad_sig_dir).unwrap_or_else(|err| panic!("mkdir failed: {err}"));
    let sig_fail_out = run_bin(
        &[
            "--pack",
            "--out",
            &orphan_out_path.to_string_lossy(),
            "--sign-key-file",
            &key_hex_path.to_string_lossy(),
            "--sig-out",
            &bad_sig_dir.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(sig_fail_out.status.code(), Some(1));
    assert!(!orphan_out_path.exists());

    // Key-overwrite alias guards leave signing key contents untouched.
    let key_before = fs::read(&key_hex_path).unwrap_or_else(|err| panic!("read key failed: {err}"));
    let key_out_alias = run_bin(
        &[
            "--pack",
            "--out",
            &key_hex_path.to_string_lossy(),
            "--sign-key-file",
            &key_hex_path.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(key_out_alias.status.code(), Some(1));
    assert_eq!(
        fs::read(&key_hex_path).unwrap_or_else(|err| panic!("re-read key failed: {err}")),
        key_before
    );
    let key_sig_alias = run_bin(
        &[
            "--pack",
            "--sign-key-file",
            &key_hex_path.to_string_lossy(),
            "--sig-out",
            &key_hex_path.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(key_sig_alias.status.code(), Some(1));
    assert_eq!(
        fs::read(&key_hex_path).unwrap_or_else(|err| panic!("re-read key failed: {err}")),
        key_before
    );
    let implicit_sig_key = dir.join("key.spk.sig");
    write_mode_file(&implicit_sig_key, encode_hex_32(&seed).as_bytes(), 0o600);
    let implicit_before =
        fs::read(&implicit_sig_key).unwrap_or_else(|err| panic!("read implicit key failed: {err}"));
    let implicit_alias = run_bin(
        &[
            "--pack",
            "--out",
            &dir.join("key.spk").to_string_lossy(),
            "--sign-key-file",
            &implicit_sig_key.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(implicit_alias.status.code(), Some(1));
    assert_eq!(
        fs::read(&implicit_sig_key)
            .unwrap_or_else(|err| panic!("re-read implicit key failed: {err}")),
        implicit_before
    );

    // All-zero 0600 seed file is rejected without creating --out.
    let zero_key_path = dir.join("zero.raw");
    let zero_out_path = dir.join("zero-never.spk");
    write_mode_file(&zero_key_path, &[0u8; 32], 0o600);
    let zero_out = run_bin(
        &[
            "--pack",
            "--out",
            &zero_out_path.to_string_lossy(),
            "--sign-key-file",
            &zero_key_path.to_string_lossy(),
        ],
        CLEAN_WGSL.as_bytes(),
    );
    assert_eq!(zero_out.status.code(), Some(1));
    assert!(!zero_out_path.exists());

    // Unsafe attestation paths refused by CLI.
    assert_eq!(
        run_bin(
            &[
                "--pack",
                "--sign-key-file",
                &key_hex_path.to_string_lossy(),
                "--sig-out",
                "dir/CON.sig",
            ],
            CLEAN_WGSL.as_bytes(),
        )
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        run_bin(
            &[
                "--verify-pack",
                "--pubkey",
                &pubkey_hex,
                "--sig",
                "dir/foo:ads"
            ],
            &[],
        )
        .status
        .code(),
        Some(1)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sn_frontend_compiles_all_four_backends_and_builds_deterministic_pack() {
    let wgsl_a = lower_sn_to_wgsl("bg.sn", CLEAN_SN)
        .unwrap_or_else(|err| panic!("lower_sn_to_wgsl failed: {err}"));
    let wgsl_b = lower_sn_to_wgsl("bg.sn", CLEAN_SN)
        .unwrap_or_else(|err| panic!("lower_sn_to_wgsl second run failed: {err}"));
    assert_eq!(wgsl_a, wgsl_b);
    assert!(wgsl_a.contains("@group(0) @binding(0)"));
    assert!(wgsl_a.contains("var<uniform> u: Uniforms;"));

    for target in [
        ShaderTarget::Wgsl,
        ShaderTarget::Msl,
        ShaderTarget::HlslSm5,
        ShaderTarget::Spirv,
    ] {
        let env = compile_source("bg.sn", &wgsl_a, ProfileTier::Layer0BgV1, target, 500)
            .unwrap_or_else(|err| panic!("sn target {} failed: {err}", target.as_str()));
        assert_eq!(env.schema_ver, 1);
        assert_eq!(env.cost_receipt.texture_samples, 0);
        assert_eq!(env.cost_receipt.max_loop_trip, 4);
    }

    let pack_a = build_shader_pack(&wgsl_a, ProfileTier::Layer0BgV1, 500)
        .unwrap_or_else(|err| panic!("sn pack A failed: {err}"));
    let pack_b = run_bin(
        &["--pack", "--lang", "sn", "--profile", "layer0_bg_v1"],
        CLEAN_SN.as_bytes(),
    );
    assert_eq!(
        pack_b.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&pack_b.stderr)
    );
    assert_eq!(pack_a, pack_b.stdout);
    assert!(verify_shader_pack(&pack_b.stdout).is_ok());

    let stdio_sn = run_bin(
        &[
            "--stdio",
            "--lang",
            "sn",
            "--target",
            "msl",
            "--profile",
            "layer0_bg_v1",
            "--format",
            "json",
        ],
        CLEAN_SN.as_bytes(),
    );
    assert_eq!(stdio_sn.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&stdio_sn.stdout).contains("\"target\":\"msl\""));
}

#[test]
fn sn_frontend_rejects_impure_missing_effect_loop_overflow_and_recursion() {
    let impure = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! { io } {
    return Vec4(uv.x, uv.y, time_s, 1.0);
}
"#;
    let err = lower_sn_to_wgsl("impure.sn", impure)
        .err()
        .unwrap_or_else(|| panic!("impure ! {{ io }} must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);

    let missing_effect = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 {
    return Vec4(uv.x, uv.y, time_s, 1.0);
}
"#;
    let err = lower_sn_to_wgsl("noeff.sn", missing_effect)
        .err()
        .unwrap_or_else(|| panic!("missing ! {{}} must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);

    let loop_17 = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    let mut acc = 0.0;
    for i in 0..17 {
        acc += 0.01;
    }
    return Vec4(acc, uv.y, time_s, 1.0);
}
"#;
    let err = lower_sn_to_wgsl("loop17.sn", loop_17)
        .err()
        .unwrap_or_else(|| panic!("for i in 0..17 must fail lower_sn_to_wgsl"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);

    let loop_0 = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    let mut acc = 0.0;
    for i in 0..0 {
        acc += 0.01;
    }
    return Vec4(acc, uv.y, time_s, 1.0);
}
"#;
    let err = lower_sn_to_wgsl("loop0.sn", loop_0)
        .err()
        .unwrap_or_else(|| panic!("for i in 0..0 must fail lower_sn_to_wgsl"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);

    let recursive = r#"
fn boom(x: F32) -> F32 ! {} {
    return boom(x + 1.0);
}

fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    return Vec4(boom(uv.x), uv.y, time_s, 1.0);
}
"#;
    let wgsl_rec = lower_sn_to_wgsl("rec.sn", recursive)
        .unwrap_or_else(|err| panic!("lower recursive should delegate SCC check: {err}"));
    let err = compile_source(
        "rec.sn",
        &wgsl_rec,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        500,
    )
    .err()
    .unwrap_or_else(|| panic!("recursion must fail shared verifier"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Recursion);

    let disallowed_call = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    return textureSample(uv, time_s);
}
"#;
    let err = lower_sn_to_wgsl("tex.sn", disallowed_call)
        .err()
        .unwrap_or_else(|| panic!("disallowed call must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);

    let dynamic_loop = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    let n = 4;
    let mut acc = 0.0;
    for i in 0..n {
        acc += 0.1;
    }
    return Vec4(acc, uv.y, time_s, 1.0);
}
"#;
    let err = lower_sn_to_wgsl("dyn.sn", dynamic_loop)
        .err()
        .unwrap_or_else(|| panic!("dynamic loop bound must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
}

#[test]
fn sn_frontend_rejects_deep_chains_bad_use_and_output_expansion() {
    // Deep postfix chain (> MAX_NESTING_DEPTH = 32) rejected without stack overflow.
    let mut deep_dot = String::from("fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return ");
    deep_dot.push_str("uv");
    for _ in 0..64 {
        deep_dot.push_str(".x");
    }
    deep_dot.push_str("; }");
    let err = lower_sn_to_wgsl("deep_dot.sn", &deep_dot)
        .err()
        .unwrap_or_else(|| panic!("deep .x chain must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Depth);

    // Deep binary-operator chain (> MAX_NESTING_DEPTH = 32) rejected without stack overflow.
    let mut deep_add = String::from("fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return 1");
    for _ in 0..64 {
        deep_add.push_str("+1");
    }
    deep_add.push_str("; }");
    let err = lower_sn_to_wgsl("deep_add.sn", &deep_add)
        .err()
        .unwrap_or_else(|| panic!("deep 1+1+... chain must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Depth);

    // Empty `use fx::{};` rejected.
    let empty_use = "use fx::{};\nfn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }";
    let err = lower_sn_to_wgsl("empty_use.sn", empty_use)
        .err()
        .unwrap_or_else(|| panic!("empty use fx::{{}} must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // `use fx::{Vec2};` after `struct` or `fn` rejected.
    let use_after_struct = r#"
struct Uniforms { gain: F32 }
use fx::{Vec2};
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
"#;
    let err = lower_sn_to_wgsl("late_use_struct.sn", use_after_struct)
        .err()
        .unwrap_or_else(|| panic!("use after struct must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    let use_after_fn = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
use fx::{Vec2};
"#;
    let err = lower_sn_to_wgsl("late_use_fn.sn", use_after_fn)
        .err()
        .unwrap_or_else(|| panic!("use after fn must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // Output expansion beyond 65_536 B rejected inside lower_sn_to_wgsl.
    let mut bomb = String::from("fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { let mut a=0.0;");
    for _ in 0..15 {
        bomb.push_str("if true{");
    }
    for _ in 0..1_100 {
        bomb.push_str("a=1.0;");
    }
    for _ in 0..15 {
        bomb.push('}');
    }
    bomb.push_str("return Vec4(a,uv.y,time_s,1.0);}");
    assert!(bomb.len() <= 16_384, "bomb len {}", bomb.len());
    let err = lower_sn_to_wgsl("bomb.sn", &bomb)
        .err()
        .unwrap_or_else(|| panic!("output expansion bomb must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Size);
}

#[test]
fn sn_frontend_rejects_empty_uniforms_dups_loop_mutation_nested_loops_entry_calls_and_scrubs_secrets()
 {
    let empty_uniforms = r#"
struct Uniforms {}
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
"#;
    assert_eq!(
        lower_sn_to_wgsl("empty_u.sn", empty_uniforms)
            .err()
            .unwrap_or_else(|| panic!("empty uniforms must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Parse
    );

    let dup_field = r#"
struct Uniforms { gain: F32, gain: F32 }
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
"#;
    assert_eq!(
        lower_sn_to_wgsl("dup_f.sn", dup_field)
            .err()
            .unwrap_or_else(|| panic!("duplicate uniform field must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Parse
    );

    let dup_param = r#"
fn helper(x: F32, x: F32) -> F32 ! {} { return x; }
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
"#;
    assert_eq!(
        lower_sn_to_wgsl("dup_p.sn", dup_param)
            .err()
            .unwrap_or_else(|| panic!("duplicate param must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Parse
    );

    let leading_zero = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    var acc: F32 = 0.0;
    for i in 0..04 { acc += 1.0; }
    return Vec4(acc, uv.y, time_s, 1.0);
}
"#;
    assert_eq!(
        lower_sn_to_wgsl("lead0.sn", leading_zero)
            .err()
            .unwrap_or_else(|| panic!("leading zero loop bound must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Loop
    );

    for body in ["i = 0;", "i += 1;"] {
        let mutated = format!(
            "fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {{}} {{ for i in 0..4 {{ {body} }} return Vec4(uv.x, uv.y, time_s, 1.0); }}"
        );
        assert_eq!(
            lower_sn_to_wgsl("mut_loop.sn", &mutated)
                .err()
                .unwrap_or_else(|| panic!("loop var mutation must fail"))
                .diagnostic
                .code,
            DiagnosticCode::Loop
        );
    }

    let nested = r#"
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} {
    var acc: F32 = 0.0;
    for i in 0..2 {
        for j in 0..2 { acc += 1.0; }
    }
    return Vec4(acc, uv.y, time_s, 1.0);
}
"#;
    assert_eq!(
        lower_sn_to_wgsl("nested.sn", nested)
            .err()
            .unwrap_or_else(|| panic!("nested loop must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Loop
    );

    let entry_call = r#"
fn helper(uv: Vec2, time_s: F32) -> Vec4 ! {} { return fragment(uv, time_s); }
fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }
"#;
    assert_eq!(
        lower_sn_to_wgsl("entry_call.sn", entry_call)
            .err()
            .unwrap_or_else(|| panic!("direct entry point call must fail"))
            .diagnostic
            .code,
        DiagnosticCode::Resource
    );

    let secret_cases = [
        "use sk_live_mod_canary99::{Vec2};\nfn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }",
        "use fx::{sk_live_imp_canary99};\nfn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }",
        "struct sk_live_str_canary99 { a: F32 }\nfn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { return Vec4(uv.x, uv.y, time_s, 1.0); }",
        "fn fragment(uv: sk_live_ty_canary99, time_s: F32) -> Vec4 ! {} { return Vec4(0.0, 0.0, time_s, 1.0); }",
        "fn fragment(uv: Vec2, time_s: F32) -> Vec4 ! {} { let x = sk_live_call_canary99(uv.x); return Vec4(x, uv.y, time_s, 1.0); }",
    ];
    for src in secret_cases {
        let err = lower_sn_to_wgsl("secret.sn", src)
            .err()
            .unwrap_or_else(|| panic!("secret ident case must fail"));
        assert!(
            err.diagnostic.message.contains("[REDACTED:K-INV-12]"),
            "missing redaction in {:?}",
            err.diagnostic.message
        );
        assert!(
            !err.diagnostic.message.contains("canary99"),
            "secret leaked in {:?}",
            err.diagnostic.message
        );
    }
}
