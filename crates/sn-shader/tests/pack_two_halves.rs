//! Two-halves deterministic build, tamper rejection, budget, and CLI tests for `SRXSPK01`.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use sn_shader::pack::{
    MAX_PACK_BYTES, PACK_MAGIC, PACK_SCHEMA_VER, build_shader_pack, encode_pack_summary_json,
    verify_shader_pack,
};
use sn_shader::types::{DiagnosticCode, ProfileTier, ShaderTarget};

const CLEAN_LAYER0: &str = r#"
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

const CLEAN_POSTFX: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let a = textureSample(tex, smp, uv);
    let b = textureSample(tex, smp, uv + vec2<f32>(0.01, 0.0));
    return 0.5 * (a + b);
}
"#;

fn resign_pack(pack: &mut [u8]) {
    let body_len = pack.len().saturating_sub(32);
    let hash = *blake3::hash(&pack[..body_len]).as_bytes();
    pack[body_len..].copy_from_slice(&hash);
}

fn compiler_ver_end(pack: &[u8]) -> usize {
    let len = u16::from_le_bytes([pack[12], pack[13]]) as usize;
    14 + len
}

fn cost_receipt_offset(pack: &[u8]) -> usize {
    compiler_ver_end(pack) + 32
}

fn first_target_offset(pack: &[u8]) -> usize {
    let mut pos = cost_receipt_offset(pack) + 4 + 4 + 1 + 4 + 4 + 1;
    let count = u16::from_le_bytes([pack[pos], pack[pos + 1]]) as usize;
    pos += 2;
    for _ in 0..count {
        let name_len = u16::from_le_bytes([pack[pos], pack[pos + 1]]) as usize;
        pos += 2 + name_len;
        let ty_len = u16::from_le_bytes([pack[pos], pack[pos + 1]]) as usize;
        pos += 2 + ty_len + 4;
    }
    pos
}

fn build_layer0_pack() -> Vec<u8> {
    build_shader_pack(CLEAN_LAYER0, ProfileTier::Layer0BgV1, 500)
        .unwrap_or_else(|err| panic!("layer0 pack build failed: {err}"))
}

fn build_postfx_pack() -> Vec<u8> {
    build_shader_pack(CLEAN_POSTFX, ProfileTier::BuiltinPostFxV1, 500)
        .unwrap_or_else(|err| panic!("postfx pack build failed: {err}"))
}

fn unique_temp_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("sn-shader-{label}-{}-{nanos}", std::process::id()))
}

#[test]
fn deterministic_pack_build_for_both_profiles() {
    let l1 = build_layer0_pack();
    let l2 = build_layer0_pack();
    assert_eq!(l1, l2, "layer0_bg_v1 pack must be bit-identical");
    assert_eq!(&l1[..8], PACK_MAGIC);

    let p1 = build_postfx_pack();
    let p2 = build_postfx_pack();
    assert_eq!(p1, p2, "builtin_post_fx_v1 pack must be bit-identical");
    assert_eq!(&p1[..8], PACK_MAGIC);
}

#[test]
fn verify_pack_passes_with_four_canonical_targets() {
    let raw = build_layer0_pack();
    let verified =
        verify_shader_pack(&raw).unwrap_or_else(|err| panic!("verify_shader_pack failed: {err}"));

    assert_eq!(verified.schema_ver, PACK_SCHEMA_VER);
    assert_eq!(verified.compiler_ver, env!("CARGO_PKG_VERSION"));
    assert_eq!(verified.profile_tier, ProfileTier::Layer0BgV1);
    assert!(verified.no_fast_math);
    assert_eq!(verified.cost_receipt.texture_samples, 0);
    assert_eq!(verified.uniforms.len(), 3);

    let expected = [
        (ShaderTarget::Wgsl, "wgsl-1.0"),
        (ShaderTarget::Msl, "msl-2.1"),
        (ShaderTarget::HlslSm5, "hlsl-5.0"),
        (ShaderTarget::Spirv, "spv-1.3"),
    ];
    for (idx, (target, model)) in expected.iter().enumerate() {
        assert_eq!(verified.targets[idx].target, *target);
        assert_eq!(verified.targets[idx].target_model, *model);
        assert!(!verified.targets[idx].payload.is_empty());
    }

    let summary = encode_pack_summary_json(&verified);
    assert!(summary.contains("\"schema_ver\":1"));
    assert!(summary.contains("\"wgsl-1.0\""));
    assert!(summary.contains("\"msl-2.1\""));
    assert!(summary.contains("\"hlsl-5.0\""));
    assert!(summary.contains("\"spv-1.3\""));
}

#[test]
fn one_bit_payload_and_cost_receipt_tampers_fail() {
    let base = build_layer0_pack();

    let mut payload_tampered = base.clone();
    let t_off = first_target_offset(&payload_tampered);
    let model_len =
        u16::from_le_bytes([payload_tampered[t_off + 1], payload_tampered[t_off + 2]]) as usize;
    let payload_byte_off = t_off + 1 + 2 + model_len + 32 + 4;
    payload_tampered[payload_byte_off] ^= 0x01;
    let err = verify_shader_pack(&payload_tampered)
        .err()
        .unwrap_or_else(|| panic!("tampered payload must fail"));
    assert_eq!(err.exit_code, 2);

    let mut payload_resigned = payload_tampered;
    resign_pack(&mut payload_resigned);
    let err2 = verify_shader_pack(&payload_resigned)
        .err()
        .unwrap_or_else(|| panic!("resigned tampered payload must fail payload_blake3"));
    assert_eq!(err2.diagnostic.code, DiagnosticCode::Parse);

    let mut cost_tampered = base;
    let cost_off = cost_receipt_offset(&cost_tampered);
    cost_tampered[cost_off + 4] ^= 0x01;
    let err3 = verify_shader_pack(&cost_tampered)
        .err()
        .unwrap_or_else(|| panic!("tampered cost_receipt must fail"));
    assert_eq!(err3.exit_code, 2);
}

#[test]
fn header_framing_and_size_rejections() {
    let base = build_layer0_pack();

    let mut bad_magic = base.clone();
    bad_magic[0] = b'X';
    resign_pack(&mut bad_magic);
    assert!(verify_shader_pack(&bad_magic).is_err());

    let mut bad_schema = base.clone();
    bad_schema[8..10].copy_from_slice(&2u16.to_le_bytes());
    resign_pack(&mut bad_schema);
    assert!(verify_shader_pack(&bad_schema).is_err());

    let mut bad_profile = base.clone();
    bad_profile[10] = 2;
    resign_pack(&mut bad_profile);
    assert!(verify_shader_pack(&bad_profile).is_err());

    let mut bad_fast_math = base.clone();
    bad_fast_math[11] = 0;
    resign_pack(&mut bad_fast_math);
    assert!(verify_shader_pack(&bad_fast_math).is_err());

    let mut trailing = base.clone();
    trailing.push(0xAA);
    resign_pack(&mut trailing);
    assert!(verify_shader_pack(&trailing).is_err());

    let mut truncated = base.clone();
    truncated.truncate(base.len() - 1);
    assert!(verify_shader_pack(&truncated).is_err());

    let oversized = vec![0u8; MAX_PACK_BYTES + 1];
    let err = verify_shader_pack(&oversized)
        .err()
        .unwrap_or_else(|| panic!("oversized pack must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Size);
}

#[test]
fn target_order_and_string_control_char_rejections() {
    let base = build_layer0_pack();

    let mut wrong_order = base.clone();
    let t_off = first_target_offset(&wrong_order);
    wrong_order[t_off] = 1;
    resign_pack(&mut wrong_order);
    assert!(verify_shader_pack(&wrong_order).is_err());

    let mut bad_payload_len = base.clone();
    let model_len =
        u16::from_le_bytes([bad_payload_len[t_off + 1], bad_payload_len[t_off + 2]]) as usize;
    let len_off = t_off + 1 + 2 + model_len + 32;
    bad_payload_len[len_off..len_off + 4].copy_from_slice(&(65_537u32).to_le_bytes());
    resign_pack(&mut bad_payload_len);
    let err = verify_shader_pack(&bad_payload_len)
        .err()
        .unwrap_or_else(|| panic!("payload_len > 65536 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Size);

    let mut ctrl_char = base;
    ctrl_char[14] = 0x07;
    resign_pack(&mut ctrl_char);
    assert!(verify_shader_pack(&ctrl_char).is_err());
}

#[test]
fn over_budget_cost_receipts_are_rejected() {
    let layer0 = build_layer0_pack();
    let off = cost_receipt_offset(&layer0);

    let mut bad_src = layer0.clone();
    bad_src[off..off + 4].copy_from_slice(&16_385u32.to_le_bytes());
    resign_pack(&mut bad_src);
    assert!(verify_shader_pack(&bad_src).is_err());

    let mut bad_ops = layer0.clone();
    bad_ops[off + 4..off + 8].copy_from_slice(&257u32.to_le_bytes());
    resign_pack(&mut bad_ops);
    assert!(verify_shader_pack(&bad_ops).is_err());

    let mut bad_layer0_taps = layer0.clone();
    bad_layer0_taps[off + 8] = 1;
    resign_pack(&mut bad_layer0_taps);
    assert!(verify_shader_pack(&bad_layer0_taps).is_err());

    let mut bad_uniform = layer0.clone();
    bad_uniform[off + 9..off + 13].copy_from_slice(&257u32.to_le_bytes());
    resign_pack(&mut bad_uniform);
    assert!(verify_shader_pack(&bad_uniform).is_err());

    let mut bad_local = layer0.clone();
    bad_local[off + 13..off + 17].copy_from_slice(&1_025u32.to_le_bytes());
    resign_pack(&mut bad_local);
    assert!(verify_shader_pack(&bad_local).is_err());

    let mut bad_loop = layer0;
    bad_loop[off + 17] = 17;
    resign_pack(&mut bad_loop);
    assert!(verify_shader_pack(&bad_loop).is_err());

    let postfx = build_postfx_pack();
    let p_off = cost_receipt_offset(&postfx);
    let mut bad_postfx_taps = postfx;
    bad_postfx_taps[p_off + 8] = 9;
    resign_pack(&mut bad_postfx_taps);
    assert!(verify_shader_pack(&bad_postfx_taps).is_err());
}

#[test]
fn cli_pack_pipes_to_verify_pack_and_keeps_stdio_compat() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");

    let mut pack_cmd = Command::new(bin)
        .args(["--pack", "--profile", "layer0_bg_v1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn --pack failed: {err}"));
    if let Some(mut stdin) = pack_cmd.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("write stdin failed: {err}"));
    }
    let pack_out = pack_cmd
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait --pack failed: {err}"));
    assert_eq!(pack_out.status.code(), Some(0));
    assert_eq!(&pack_out.stdout[..8], PACK_MAGIC);

    let mut verify_cmd = Command::new(bin)
        .args(["--verify-pack"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn --verify-pack failed: {err}"));
    if let Some(mut stdin) = verify_cmd.stdin.take() {
        stdin
            .write_all(&pack_out.stdout)
            .unwrap_or_else(|err| panic!("write pack stdin failed: {err}"));
    }
    let verify_out = verify_cmd
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait --verify-pack failed: {err}"));
    assert_eq!(verify_out.status.code(), Some(0));
    let summary = String::from_utf8_lossy(&verify_out.stdout);
    assert!(summary.contains("\"schema_ver\":1"));
    assert!(summary.contains("\"wgsl-1.0\""));
    assert!(summary.contains("\"spv-1.3\""));

    let mut bad_pack = pack_out.stdout;
    bad_pack[0] = b'Z';
    let mut bad_verify = Command::new(bin)
        .args(["--verify-pack"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn bad --verify-pack failed: {err}"));
    if let Some(mut stdin) = bad_verify.stdin.take() {
        stdin
            .write_all(&bad_pack)
            .unwrap_or_else(|err| panic!("write bad pack failed: {err}"));
    }
    let bad_out = bad_verify
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait bad --verify-pack failed: {err}"));
    assert_eq!(bad_out.status.code(), Some(2));

    let mut stdio_cmd = Command::new(bin)
        .args([
            "--stdio",
            "--target",
            "wgsl",
            "--profile",
            "layer0_bg_v1",
            "--format",
            "json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn --stdio failed: {err}"));
    if let Some(mut stdin) = stdio_cmd.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("write stdio stdin failed: {err}"));
    }
    let stdio_out = stdio_cmd
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait --stdio failed: {err}"));
    assert_eq!(stdio_out.status.code(), Some(0));
    let env_json = String::from_utf8_lossy(&stdio_out.stdout);
    assert!(env_json.contains("\"target\":\"wgsl\""));
    assert!(env_json.contains("\"schema_ver\":1"));
}

#[test]
fn cli_pack_out_writes_file_and_refuses_symlink() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");
    let out_path = unique_temp_path("out");
    let link_path = unique_temp_path("link");
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&link_path);

    let mut cmd = Command::new(bin)
        .args(["--pack", "--profile", "layer0_bg_v1", "--out"])
        .arg(&out_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn --pack --out failed: {err}"));
    if let Some(mut stdin) = cmd.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("write stdin failed: {err}"));
    }
    let out = cmd
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait --pack --out failed: {err}"));
    assert_eq!(out.status.code(), Some(0));
    let written = fs::read(&out_path).unwrap_or_else(|err| panic!("read out_path failed: {err}"));
    assert!(verify_shader_pack(&written).is_ok());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&out_path)
            .unwrap_or_else(|err| panic!("metadata failed: {err}"))
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        std::os::unix::fs::symlink(&out_path, &link_path)
            .unwrap_or_else(|err| panic!("symlink create failed: {err}"));
        let mut sym_cmd = Command::new(bin)
            .args(["--pack", "--profile", "layer0_bg_v1", "--out"])
            .arg(&link_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|err| panic!("spawn symlink --pack failed: {err}"));
        if let Some(mut stdin) = sym_cmd.stdin.take() {
            stdin
                .write_all(CLEAN_LAYER0.as_bytes())
                .unwrap_or_else(|err| panic!("write symlink stdin failed: {err}"));
        }
        let sym_out = sym_cmd
            .wait_with_output()
            .unwrap_or_else(|err| panic!("wait symlink --pack failed: {err}"));
        assert_eq!(sym_out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&sym_out.stderr);
        assert!(stderr.contains("symlink"));
    }

    let _ = fs::remove_file(&link_path);
    let _ = fs::remove_file(&out_path);
}

#[test]
fn postfx_hlsl_uses_dense_sampler_index_zero_and_disjoint_spaces() {
    let raw = build_postfx_pack();
    let verified =
        verify_shader_pack(&raw).unwrap_or_else(|err| panic!("verify postfx pack failed: {err}"));
    let hlsl = std::str::from_utf8(&verified.targets[2].payload)
        .unwrap_or_else(|err| panic!("hlsl payload not utf8: {err}"));
    assert!(
        hlsl.contains("nagaGroup0SamplerIndexArray[0]"),
        "expected dense sampler index 0 in HLSL:\n{hlsl}"
    );
    assert!(
        !hlsl.contains("nagaGroup0SamplerIndexArray[1]"),
        "must not index sampler buffer by raw binding number:\n{hlsl}"
    );
    assert!(
        hlsl.contains("space253"),
        "expected sampler index buffer in dedicated space253:\n{hlsl}"
    );
    assert!(
        hlsl.contains("space254") && hlsl.contains("space255"),
        "expected sampler heaps in dedicated spaces 254/255:\n{hlsl}"
    );
}

#[test]
fn reject_duplicate_uniform_name_and_offset_at_or_above_uniform_bytes() {
    let base = build_layer0_pack();
    let u_count_off = cost_receipt_offset(&base) + 4 + 4 + 1 + 4 + 4 + 1;
    let first_name_len =
        u16::from_le_bytes([base[u_count_off + 2], base[u_count_off + 3]]) as usize;
    let first_ty_off = u_count_off + 2 + 2 + first_name_len;
    let first_ty_len = u16::from_le_bytes([base[first_ty_off], base[first_ty_off + 1]]) as usize;
    let first_offset_pos = first_ty_off + 2 + first_ty_len;

    let mut bad_offset = base.clone();
    let cost_off = cost_receipt_offset(&bad_offset);
    let uniform_bytes = u32::from_le_bytes([
        bad_offset[cost_off + 9],
        bad_offset[cost_off + 10],
        bad_offset[cost_off + 11],
        bad_offset[cost_off + 12],
    ]);
    bad_offset[first_offset_pos..first_offset_pos + 4]
        .copy_from_slice(&uniform_bytes.to_le_bytes());
    resign_pack(&mut bad_offset);
    assert!(verify_shader_pack(&bad_offset).is_err());

    let dup_name = base;
    let second_entry = first_offset_pos + 4;
    let second_name_len =
        u16::from_le_bytes([dup_name[second_entry], dup_name[second_entry + 1]]) as usize;
    let mut rebuilt = Vec::with_capacity(dup_name.len() + first_name_len);
    rebuilt.extend_from_slice(&dup_name[..second_entry]);
    rebuilt.extend_from_slice(&(first_name_len as u16).to_le_bytes());
    rebuilt.extend_from_slice(&dup_name[u_count_off + 4..u_count_off + 4 + first_name_len]);
    rebuilt.extend_from_slice(&dup_name[second_entry + 2 + second_name_len..]);
    resign_pack(&mut rebuilt);
    let err = verify_shader_pack(&rebuilt)
        .err()
        .unwrap_or_else(|| panic!("duplicate uniform name must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
}

#[cfg(unix)]
#[test]
fn cli_pack_out_refuses_symlink_ancestor() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");
    let real_dir = unique_temp_path("realdir");
    let link_dir = unique_temp_path("linkdir");
    let _ = fs::remove_dir_all(&real_dir);
    let _ = fs::remove_file(&link_dir);
    fs::create_dir_all(&real_dir).unwrap_or_else(|err| panic!("create real_dir failed: {err}"));
    std::os::unix::fs::symlink(&real_dir, &link_dir)
        .unwrap_or_else(|err| panic!("create symlink dir failed: {err}"));

    let out_via_link = link_dir.join("out.spk");
    let mut cmd = Command::new(bin)
        .args(["--pack", "--profile", "layer0_bg_v1", "--out"])
        .arg(&out_via_link)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn --pack failed: {err}"));
    if let Some(mut stdin) = cmd.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("write stdin failed: {err}"));
    }
    let out = cmd
        .wait_with_output()
        .unwrap_or_else(|err| panic!("wait --pack failed: {err}"));
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("symlink ancestor"), "stderr was: {stderr}");

    let _ = fs::remove_file(&link_dir);
    let _ = fs::remove_dir_all(&real_dir);
}

#[test]
fn shared_unicode_filter_rejects_tag_scalars() {
    assert!(sn_shader::types::is_disallowed_unicode('\u{E0001}'));
    assert!(sn_shader::types::is_disallowed_unicode('\u{E0100}'));
    assert!(sn_shader::types::is_disallowed_unicode('\u{3164}'));
    assert!(sn_shader::types::is_disallowed_unicode('\u{FFF9}'));
    assert!(!sn_shader::types::is_disallowed_unicode('a'));
}

fn rewrite_target_payload(pack: &[u8], target_idx: usize, new_payload: &[u8]) -> Vec<u8> {
    let mut pos = first_target_offset(pack);
    for slot in 0..4 {
        let model_len = u16::from_le_bytes([pack[pos + 1], pack[pos + 2]]) as usize;
        let digest_off = pos + 1 + 2 + model_len;
        let len_off = digest_off + 32;
        let data_off = len_off + 4;
        let old_len = u32::from_le_bytes([
            pack[len_off],
            pack[len_off + 1],
            pack[len_off + 2],
            pack[len_off + 3],
        ]) as usize;
        if slot == target_idx {
            let mut out = Vec::with_capacity(pack.len());
            out.extend_from_slice(&pack[..digest_off]);
            let digest = *blake3::hash(new_payload).as_bytes();
            out.extend_from_slice(&digest);
            let new_len = u32::try_from(new_payload.len()).unwrap_or(0);
            out.extend_from_slice(&new_len.to_le_bytes());
            out.extend_from_slice(new_payload);
            out.extend_from_slice(&pack[data_off + old_len..]);
            resign_pack(&mut out);
            return out;
        }
        pos = data_off + old_len;
    }
    panic!("target_idx {target_idx} out of range")
}

#[test]
fn reject_empty_payload_and_invalid_spirv_header() {
    let base = build_layer0_pack();

    // Empty WGSL payload (slot 0) with valid BLAKE3 digests must fail E_FX_PARSE.
    let empty_wgsl = rewrite_target_payload(&base, 0, &[]);
    let err = verify_shader_pack(&empty_wgsl)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for empty WGSL payload"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // Corrupted SPIR-V magic (slot 3) with valid BLAKE3 digests must fail E_FX_PARSE.
    let bad_magic = [
        0xFF, 0x02, 0x23, 0x07, 0x00, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let bad_magic_pack = rewrite_target_payload(&base, 3, &bad_magic);
    let err = verify_shader_pack(&bad_magic_pack)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for bad SPIR-V magic"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // Unaligned 21-byte SPIR-V payload (slot 3) with valid magic and digests must fail E_FX_PARSE.
    let mut unaligned = bad_magic.to_vec();
    unaligned[0] = 0x03;
    unaligned.push(0x00);
    let unaligned_pack = rewrite_target_payload(&base, 3, &unaligned);
    let err = verify_shader_pack(&unaligned_pack)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for unaligned SPIR-V payload"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // Accepted SPIR-V header boundaries (version 1.0 and max ID bound 65_536).
    let valid_spv = [
        0x03, 0x02, 0x23, 0x07, 0x00, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let mut boundary_spv = valid_spv;
    boundary_spv[4..8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    boundary_spv[12..16].copy_from_slice(&65_536u32.to_le_bytes());
    let boundary_pack = rewrite_target_payload(&base, 3, &boundary_spv);
    assert!(verify_shader_pack(&boundary_pack).is_ok());

    // Valid-magic truncated (<20B) SPIR-V payload must fail E_FX_PARSE.
    let truncated_spv_pack = rewrite_target_payload(&base, 3, &valid_spv[..16]);
    let err = verify_shader_pack(&truncated_spv_pack)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for truncated SPIR-V header"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // Unsupported SPIR-V version words (including reserved low byte) must fail E_FX_PARSE.
    for bad_ver in [
        0u32,
        0x0001_0001u32,
        0x0002_0000u32,
        0x0001_0301u32,
        0x0101_0300u32,
        0x0001_0400u32,
    ] {
        let mut spv = valid_spv;
        spv[4..8].copy_from_slice(&bad_ver.to_le_bytes());
        let p = rewrite_target_payload(&base, 3, &spv);
        let err = verify_shader_pack(&p)
            .err()
            .unwrap_or_else(|| panic!("expected E_FX_PARSE for SPIR-V version {bad_ver:#x}"));
        assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
    }

    // Invalid SPIR-V ID bound (0 and >65_536) and non-zero schema word must fail E_FX_PARSE.
    for bad_bound in [0u32, 65_537u32] {
        let mut spv = valid_spv;
        spv[12..16].copy_from_slice(&bad_bound.to_le_bytes());
        let p = rewrite_target_payload(&base, 3, &spv);
        let err = verify_shader_pack(&p)
            .err()
            .unwrap_or_else(|| panic!("expected E_FX_PARSE for SPIR-V bound {bad_bound}"));
        assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
    }
    let mut bad_schema = valid_spv;
    bad_schema[16..20].copy_from_slice(&1u32.to_le_bytes());
    let bad_schema_pack = rewrite_target_payload(&base, 3, &bad_schema);
    let err = verify_shader_pack(&bad_schema_pack)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for non-zero SPIR-V schema word"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);

    // All-zero source_blake3, pack_blake3, and payload_blake3 must fail E_FX_PARSE with explicit message.
    let mut zero_src = base.clone();
    let src_off = compiler_ver_end(&zero_src);
    zero_src[src_off..src_off + 32].fill(0);
    resign_pack(&mut zero_src);
    let err = verify_shader_pack(&zero_src)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for all-zero source_blake3"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
    assert!(
        err.diagnostic.message.contains("all-zero"),
        "expected all-zero message, got: {}",
        err.diagnostic.message
    );

    let mut zero_pack = base.clone();
    let trailer_off = zero_pack.len() - 32;
    zero_pack[trailer_off..].fill(0);
    let err = verify_shader_pack(&zero_pack)
        .err()
        .unwrap_or_else(|| panic!("expected E_FX_PARSE for all-zero pack_blake3"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
    assert!(
        err.diagnostic.message.contains("all-zero"),
        "expected all-zero message, got: {}",
        err.diagnostic.message
    );

    for slot in 0..4 {
        let mut zero_payload_digest = base.clone();
        let mut pos = first_target_offset(&zero_payload_digest);
        for cur in 0..4 {
            let model_len =
                u16::from_le_bytes([zero_payload_digest[pos + 1], zero_payload_digest[pos + 2]])
                    as usize;
            let digest_off = pos + 1 + 2 + model_len;
            let len_off = digest_off + 32;
            let data_len = u32::from_le_bytes([
                zero_payload_digest[len_off],
                zero_payload_digest[len_off + 1],
                zero_payload_digest[len_off + 2],
                zero_payload_digest[len_off + 3],
            ]) as usize;
            if cur == slot {
                zero_payload_digest[digest_off..digest_off + 32].fill(0);
                break;
            }
            pos = len_off + 4 + data_len;
        }
        resign_pack(&mut zero_payload_digest);
        let err = verify_shader_pack(&zero_payload_digest)
            .err()
            .unwrap_or_else(|| {
                panic!("expected E_FX_PARSE for all-zero payload_blake3 on slot {slot}")
            });
        assert_eq!(err.diagnostic.code, DiagnosticCode::Parse);
        assert!(
            err.diagnostic.message.contains("all-zero"),
            "expected all-zero message on slot {slot}, got: {}",
            err.diagnostic.message
        );
    }
}

#[test]
fn cli_pack_rejects_unsafe_out_paths_and_scrubs_stderr() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");
    for bad in [
        r"dir\CON.spk",
        "-flag.spk",
        " a.spk",
        "dir/.",
        r"dir/sub\out.spk",
        "Bearer tok_out_secret\x1b[31m.spk",
    ] {
        let out = Command::new(bin)
            .args(["--pack", "--out", bad])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap_or_else(|err| panic!("spawn --pack --out {bad:?} failed: {err}"));
        assert_eq!(out.status.code(), Some(1), "expected exit 1 for {bad:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.trim().is_empty(), "empty stderr for {bad:?}");
        assert!(
            !stderr.contains("tok_out_secret"),
            "leaked secret in stderr for {bad:?}: {stderr:?}"
        );
        assert!(
            !stderr.contains('\x1b'),
            "raw escape in stderr for {bad:?}: {stderr:?}"
        );
    }
}
