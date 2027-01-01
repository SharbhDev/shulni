//! Two-halves boundary, adversarial, and end-to-end CLI tests for `sn-shader`.

use std::io::Write;
use std::process::{Command, Stdio};

use sn_shader::compile_source;
use sn_shader::envelope::encode_envelope_json;
use sn_shader::types::{DiagnosticCode, ProfileTier, SCHEMA_VER, ShaderTarget};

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

#[test]
fn clean_layer0_compiles_all_four_targets_schema_v1() {
    for target in [
        ShaderTarget::Wgsl,
        ShaderTarget::Msl,
        ShaderTarget::HlslSm5,
        ShaderTarget::Spirv,
    ] {
        let env = compile_source(
            "clean.wgsl",
            CLEAN_LAYER0,
            ProfileTier::Layer0BgV1,
            target,
            250,
        )
        .unwrap_or_else(|err| panic!("target {} failed: {err}", target.as_str()));

        assert_eq!(env.schema_ver, SCHEMA_VER);
        assert_eq!(env.target, target);
        assert_eq!(env.target_model, target.target_model());
        assert_eq!(env.profile_tier, ProfileTier::Layer0BgV1);
        assert_eq!(env.source_blake3.len(), 64);
        assert_eq!(env.payload_blake3.len(), 64);
        assert_eq!(env.cost_receipt.texture_samples, 0);
        assert_eq!(env.uniforms.len(), 3);
        assert_eq!(env.uniforms[0].name, "time_s");

        let json = encode_envelope_json(&env);
        assert!(json.contains("\"schema_ver\":1"));
        assert!(json.contains(&format!("\"target\":\"{}\"", target.as_str())));

        if target.is_text() {
            let text = env.payload_utf8.as_deref().unwrap_or("");
            assert!(!text.is_empty());
            assert!(env.payload_b64.is_none());
        } else {
            let b64 = env.payload_b64.as_deref().unwrap_or("");
            assert!(!b64.is_empty());
            assert!(env.payload_utf8.is_none());
        }
    }
}

#[test]
fn finite_clamp_epilogue_emitted_for_layer0() {
    let env = compile_source(
        "clamp.wgsl",
        CLEAN_LAYER0,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .unwrap_or_else(|err| panic!("unexpected error: {err}"));

    let wgsl = env.payload_utf8.as_deref().unwrap_or("");
    assert!(env.no_fast_math);
    assert!(encode_envelope_json(&env).contains("\"no_fast_math\":true"));
    assert!(
        wgsl.contains("bitcast<"),
        "expected IEEE-754 bitcast finite guard in:\n{wgsl}"
    );
    assert!(
        wgsl.to_ascii_lowercase().contains("7f800000") || wgsl.contains("2139095040"),
        "expected IEEE-754 exponent mask 0x7F800000 in:\n{wgsl}"
    );
    assert!(
        !wgsl.contains("65504"),
        "finite values > 65504 must clamp to 1.0, not zero:\n{wgsl}"
    );
    assert!(
        wgsl.contains("select("),
        "expected select() NaN/Inf fallback in:\n{wgsl}"
    );
    assert!(
        wgsl.contains("clamp("),
        "expected clamp() output epilogue in:\n{wgsl}"
    );
}

#[test]
fn loop_k16_passes_and_k17_fails() {
    let ok_src = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i = 0; i < 16; i = i + 1) {
        acc = acc + 0.01;
    }
    return vec4<f32>(acc, acc, acc, 1.0);
}
"#;
    let env = compile_source(
        "loop16.wgsl",
        ok_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .unwrap_or_else(|err| panic!("K=16 should pass: {err}"));
    assert_eq!(env.cost_receipt.max_loop_trip, 16);

    let bad_src = ok_src.replace("i < 16", "i < 17");
    let err = compile_source(
        "loop17.wgsl",
        &bad_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("K=17 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
    assert_eq!(err.exit_code, 2);
}

#[test]
fn loop_nesting_depth_two_fails() {
    let src = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i = 0; i < 2; i = i + 1) {
        for (var j = 0; j < 2; j = j + 1) {
            acc = acc + 0.1;
        }
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "nested.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("nested loop must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
}

#[test]
fn loop_multiplied_op_overflow_fails_cost() {
    let src = r#"
@fragment
fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    var x = p.x;
    for (var i = 0; i < 16; i = i + 1) {
        x = sin(x) + cos(x) + exp(x) + log(x) + pow(x, 2.0);
    }
    return vec4<f32>(x, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "loop_cost.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("loop cost overflow must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Cost);
}

#[test]
fn helper_dag_blowup_aborts_early_with_cost_error() {
    let mut src = String::from("fn f0(x: f32) -> f32 { return x + 1.0; }\n");
    for i in 1..=20 {
        let prev = i - 1;
        src.push_str(&format!(
            "fn f{i}(x: f32) -> f32 {{ return f{prev}(x) + f{prev}(x); }}\n"
        ));
    }
    src.push_str(
        "@fragment fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> { let v = f20(p.x); return vec4<f32>(v, 0.0, 0.0, 1.0); }\n",
    );

    let err = compile_source(
        "dag.wgsl",
        &src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("f20 DAG blowup must abort with E_FX_COST"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Cost);
}

#[test]
fn uniform_bytes_256_passes_and_257_fails() {
    let ok_src = r#"
struct U256 {
    data: array<vec4<f32>, 16>,
};
@group(0) @binding(0)
var<uniform> u: U256;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return u.data[0];
}
"#;
    let env = compile_source(
        "u256.wgsl",
        ok_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .unwrap_or_else(|err| panic!("uniform_bytes=256 should pass: {err}"));
    assert_eq!(env.cost_receipt.uniform_bytes, 256);

    let bad_src = r#"
struct U257 {
    data: array<vec4<f32>, 16>,
    extra: f32,
};
@group(0) @binding(0)
var<uniform> u: U257;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return u.data[0] + vec4<f32>(u.extra);
}
"#;
    let err = compile_source(
        "u257.wgsl",
        bad_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("uniform_bytes > 256 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Uniform);
}

#[test]
fn local_bytes_over_1024_fails() {
    let src = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var scratch: array<vec4<f32>, 65>;
    return scratch[0];
}
"#;
    let err = compile_source(
        "local.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("local_bytes > 1024 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Local);
}

#[test]
fn renamed_texture_binding_in_layer0_fails_resource() {
    let src = r#"
@group(0) @binding(0)
var harmless_name: texture_2d<f32>;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "tex.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("texture in layer0_bg_v1 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);
}

#[test]
fn compute_stage_and_storage_buffer_fail_resource() {
    let compute_src = r#"
@compute @workgroup_size(1)
fn cs_main() {}
"#;
    let err = compile_source(
        "cs.wgsl",
        compute_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("@compute must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);

    let storage_src = r#"
@group(0) @binding(0)
var<storage, read> buf: array<vec4<f32>, 4>;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return buf[0];
}
"#;
    let err = compile_source(
        "storage.wgsl",
        storage_src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("storage buffer must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);
}

#[test]
fn invisible_bidi_control_character_fails() {
    let src = "@fragment fn fs_main() -> @location(0) vec4<f32> { // \u{202E}hidden\n return vec4<f32>(0.0, 0.0, 0.0, 1.0); }";
    let err = compile_source(
        "bidi.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("bidi control must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Bidi);
}

#[test]
fn nesting_depth_and_source_size_caps_fail() {
    let deep = format!(
        "@fragment fn fs_main() -> @location(0) vec4<f32> {{ let x = {}0.0{}; return vec4<f32>(x); }}",
        "(".repeat(33),
        ")".repeat(33)
    );
    let err = compile_source(
        "deep.wgsl",
        &deep,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("nesting depth > 32 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Depth);

    let big = format!("// {}\n{CLEAN_LAYER0}", "a".repeat(16_384));
    let err = compile_source(
        "big.wgsl",
        &big,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("source_bytes > 16_384 must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Size);
}

#[test]
fn builtin_post_fx_allows_eight_samples_and_rejects_nine() {
    let header = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    var acc = vec4<f32>(0.0);
"#;
    let mut ok_src = header.to_owned();
    for _ in 0..8 {
        ok_src.push_str("    acc = acc + textureSample(tex, smp, uv);\n");
    }
    ok_src.push_str("    return acc;\n}\n");

    let env = compile_source(
        "post8.wgsl",
        &ok_src,
        ProfileTier::BuiltinPostFxV1,
        ShaderTarget::Wgsl,
        250,
    )
    .unwrap_or_else(|err| panic!("8 texture samples should pass: {err}"));
    assert_eq!(env.cost_receipt.texture_samples, 8);

    let mut bad_src = header.to_owned();
    for _ in 0..9 {
        bad_src.push_str("    acc = acc + textureSample(tex, smp, uv);\n");
    }
    bad_src.push_str("    return acc;\n}\n");
    let err = compile_source(
        "post9.wgsl",
        &bad_src,
        ProfileTier::BuiltinPostFxV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("9 texture samples must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);
}

#[test]
fn timeout_zero_returns_timeout_error_code_124() {
    let err = compile_source(
        "timeout.wgsl",
        CLEAN_LAYER0,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        0,
    )
    .err()
    .unwrap_or_else(|| panic!("timeout_ms=0 must fail with E_FX_TIMEOUT"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Timeout);
    assert_eq!(err.exit_code, 124);
}

#[test]
fn cli_end_to_end_success_error_and_timeout() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");

    // Success case.
    let mut ok_child = Command::new(bin)
        .args([
            "--stdio",
            "--target",
            "wgsl",
            "--profile",
            "layer0_bg_v1",
            "--format",
            "json",
            "--timeout-ms",
            "250",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn sn-shader: {err}"));
    if let Some(mut stdin) = ok_child.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("failed to write stdin: {err}"));
    }
    let ok_out = ok_child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait: {err}"));
    assert_eq!(ok_out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert!(stdout.contains("\"schema_ver\":1"));
    assert!(stdout.contains("\"profile_tier\":\"layer0_bg_v1\""));

    // Verification failure case (exit 2, zero stdout payload).
    let mut bad_child = Command::new(bin)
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
        .unwrap_or_else(|err| panic!("failed to spawn sn-shader: {err}"));
    if let Some(mut stdin) = bad_child.stdin.take() {
        stdin
            .write_all(b"@compute @workgroup_size(1) fn cs_main() {}")
            .unwrap_or_else(|err| panic!("failed to write stdin: {err}"));
    }
    let bad_out = bad_child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait: {err}"));
    assert_eq!(bad_out.status.code(), Some(2));
    assert!(bad_out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(stderr.contains("\"code\":\"E_FX_RESOURCE\""));

    // Timeout case (exit 124, zero stdout payload).
    let mut to_child = Command::new(bin)
        .args([
            "--stdio",
            "--target",
            "wgsl",
            "--profile",
            "layer0_bg_v1",
            "--format",
            "json",
            "--timeout-ms",
            "0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn sn-shader: {err}"));
    if let Some(mut stdin) = to_child.stdin.take() {
        stdin
            .write_all(CLEAN_LAYER0.as_bytes())
            .unwrap_or_else(|err| panic!("failed to write stdin: {err}"));
    }
    let to_out = to_child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait: {err}"));
    assert_eq!(to_out.status.code(), Some(124));
    assert!(to_out.stdout.is_empty());
    let to_stderr = String::from_utf8_lossy(&to_out.stderr);
    assert!(to_stderr.contains("\"code\":\"E_FX_TIMEOUT\""));
}

#[test]
fn pre_guard_loop_mutation_and_continue_fail() {
    let pre_store = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var i: i32 = 0;
    loop {
        i = 0;
        if (i < 4) {} else { break; }
        continuing {
            i = i + 1;
        }
    }
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "pre_store.wgsl",
        pre_store,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("pre-guard store must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);

    let pre_cont = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var i: i32 = 0;
    loop {
        continue;
        if (i < 4) {} else { break; }
        continuing {
            i = i + 1;
        }
    }
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "pre_cont.wgsl",
        pre_cont,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("pre-guard continue must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
}

#[test]
fn pointer_parameter_call_mutation_fails_resource() {
    let src = r#"
fn mutate(p: ptr<function, i32>) {
    *p = 0;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc: f32 = 0.0;
    for (var i: i32 = 0; i < 4; i = i + 1) {
        mutate(&i);
        acc = acc + 0.1;
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "ptr_param.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("pointer parameter must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Resource);
}

#[test]
fn loop_counter_i32_and_u32_wraparound_fail() {
    let i32_wrap = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i: i32 = 2147483640; i < 2147483647; i = i + 8) {
        acc = acc + 0.1;
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "i32_wrap.wgsl",
        i32_wrap,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("i32 wraparound must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);

    let u32_wrap = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i: u32 = 4294967290u; i < 4294967295u; i = i + 8u) {
        acc = acc + 0.1;
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "u32_wrap.wgsl",
        u32_wrap,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("u32 wraparound must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
}

#[test]
fn helper_nested_loop_fails_loop_nesting() {
    let src = r#"
fn inner_loop(x: f32) -> f32 {
    var y = x;
    for (var j = 0; j < 2; j = j + 1) {
        y = y + 0.1;
    }
    return y;
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i = 0; i < 2; i = i + 1) {
        acc = inner_loop(acc);
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "helper_loop.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("cross-function nested loop must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);
}

#[test]
fn zero_alu_call_dag_blowup_aborts_with_cost_error() {
    let mut src = String::from("fn f0() {}\n");
    for i in 1..=20 {
        let prev = i - 1;
        src.push_str(&format!("fn f{i}() {{ f{prev}(); f{prev}(); }}\n"));
    }
    src.push_str(
        "@fragment fn fs_main() -> @location(0) vec4<f32> { f20(); return vec4<f32>(0.0, 0.0, 0.0, 1.0); }\n",
    );
    let err = compile_source(
        "zero_dag.wgsl",
        &src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("zero-ALU call DAG blowup must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Cost);
}

#[test]
fn trip_zero_loop_and_branch_static_dos_fail() {
    let trip0 = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var acc = 0.0;
    for (var i = 0; i < 0; i = i + 1) {
        acc = acc + 1.0;
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let err = compile_source(
        "trip0.wgsl",
        trip0,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("trip==0 loop must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Loop);

    let mut branch_dos = String::from(
        "@fragment fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {\n    var x = p.x;\n    if (p.x > 0.0) {\n",
    );
    for _ in 0..40 {
        branch_dos.push_str("        x = sin(x);\n");
    }
    branch_dos.push_str("    } else {\n");
    for _ in 0..40 {
        branch_dos.push_str("        x = cos(x);\n");
    }
    branch_dos.push_str("    }\n    return vec4<f32>(x, 0.0, 0.0, 1.0);\n}\n");

    let err = compile_source(
        "branch_dos.wgsl",
        &branch_dos,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .err()
    .unwrap_or_else(|| panic!("if/else static branch DoS must fail"));
    assert_eq!(err.diagnostic.code, DiagnosticCode::Cost);
}

#[test]
fn flat_150_function_chain_passes_iterative_tarjan() {
    let mut src = String::from("fn h0() -> f32 { return 0.5; }\n");
    for i in 1..150 {
        let prev = i - 1;
        src.push_str(&format!("fn h{i}() -> f32 {{ return h{prev}(); }}\n"));
    }
    src.push_str(
        "@fragment fn fs_main() -> @location(0) vec4<f32> { let v = h149(); return vec4<f32>(v, v, v, 1.0); }\n",
    );
    let env = compile_source(
        "chain150.wgsl",
        &src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        500,
    )
    .unwrap_or_else(|err| panic!("150-function chain should pass iteratively: {err}"));
    assert!(env.cost_receipt.weighted_ir_ops <= 256);
}

#[test]
fn multiple_uniform_buffers_report_per_binding_zero_offset() {
    let src = r#"
struct A { time_s: f32, pad0: f32, pad1: f32, pad2: f32 };
struct B { gain: f32, pad0: f32, pad1: f32, pad2: f32 };

@group(0) @binding(0) var<uniform> ua: A;
@group(0) @binding(1) var<uniform> ub: B;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(ua.time_s, ub.gain, 0.0, 1.0);
}
"#;
    let env = compile_source(
        "multi_u.wgsl",
        src,
        ProfileTier::Layer0BgV1,
        ShaderTarget::Wgsl,
        250,
    )
    .unwrap_or_else(|err| panic!("multiple uniform buffers should pass: {err}"));
    assert_eq!(env.cost_receipt.uniform_bytes, 32);
    let time_field = env
        .uniforms
        .iter()
        .find(|f| f.name == "time_s")
        .unwrap_or_else(|| panic!("missing time_s"));
    let gain_field = env
        .uniforms
        .iter()
        .find(|f| f.name == "gain")
        .unwrap_or_else(|| panic!("missing gain"));
    assert_eq!(time_field.offset_bytes, 0);
    assert_eq!(gain_field.offset_bytes, 0);
}

#[test]
fn cli_split_utf8_over_limit_exits_size_and_timeout_cap_rejected() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");

    // 16_383 ASCII bytes + 3-byte UTF-8 char truncated at 16_385 bytes must report E_FX_SIZE.
    let mut payload = vec![b' '; 16_383];
    payload.extend_from_slice(&[0xE2, 0x82]);
    let mut child = Command::new(bin)
        .args(["--stdio", "--format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn: {err}"));
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload)
            .unwrap_or_else(|err| panic!("failed to write: {err}"));
    }
    let out = child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait: {err}"));
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("\"code\":\"E_FX_SIZE\""),
        "expected E_FX_SIZE, got: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // --timeout-ms 5001 exceeds MAX_TIMEOUT_MS=5000.
    let cap_out = Command::new(bin)
        .args(["--stdio", "--timeout-ms", "5001"])
        .output()
        .unwrap_or_else(|err| panic!("failed to run: {err}"));
    assert_eq!(cap_out.status.code(), Some(1));
}

#[test]
fn cli_hardening_rejects_non_utf8_duplicates_signed_timeout_and_scrubs_stderr() {
    let bin = env!("CARGO_BIN_EXE_sn-shader");

    let secret_out = Command::new(bin)
        .args(["--stdio", "--target", "\x1b[31mSRX-PQC-SK1:cli_canary"])
        .output()
        .unwrap_or_else(|err| panic!("failed to run: {err}"));
    assert_eq!(secret_out.status.code(), Some(1));
    let secret_err = String::from_utf8_lossy(&secret_out.stderr);
    assert!(
        secret_err.contains("[REDACTED:K-INV-12]"),
        "expected redaction in {secret_err:?}"
    );
    assert!(
        !secret_err.contains("cli_canary"),
        "leaked in {secret_err:?}"
    );
    assert!(
        !secret_err.contains('\x1b'),
        "escape leaked in {secret_err:?}"
    );

    for bad_args in [
        ["--stdio", "--target", "wgsl", "--target", "msl"].as_slice(),
        ["--stdio", "--timeout-ms", "+100"].as_slice(),
        ["--stdio", "--file", r"dir\CON.wgsl"].as_slice(),
    ] {
        let out = Command::new(bin)
            .args(bad_args)
            .output()
            .unwrap_or_else(|err| panic!("failed to run: {err}"));
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected exit 1 for {bad_args:?}"
        );
    }

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;
        let bad_utf8 = Command::new(bin)
            .arg(OsString::from_vec(vec![0xFF, 0xFE]))
            .output()
            .unwrap_or_else(|err| panic!("failed to run: {err}"));
        assert_eq!(bad_utf8.status.code(), Some(1));
    }

    let mut parse_child = Command::new(bin)
        .args(["--stdio", "--format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn: {err}"));
    if let Some(mut stdin) = parse_child.stdin.take() {
        stdin
            .write_all(b"fn SRX-PQC-SK1:wgsl_canary() {}")
            .unwrap_or_else(|err| panic!("failed to write stdin: {err}"));
    }
    let parse_out = parse_child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait: {err}"));
    assert_eq!(parse_out.status.code(), Some(2));
    let parse_err = String::from_utf8_lossy(&parse_out.stderr);
    assert!(
        !parse_err.contains("wgsl_canary"),
        "leaked secret in JSON diagnostic: {parse_err:?}"
    );
}

#[test]
fn canonical_invisible_scalars_fail_with_bidi_code() {
    for ch in ['\u{3164}', '\u{0600}', '\u{180B}', '\u{1BCA0}'] {
        assert!(
            sn_shader::scrub::is_disallowed_invisible(ch),
            "expected disallowed invisible scalar U+{:04X}",
            ch as u32
        );
        let src = format!(
            "@fragment fn fs_main() -> @location(0) vec4<f32> {{ // {ch}\n return vec4<f32>(0.0); }}"
        );
        let err =
            sn_shader::verify::verify_source("invisible.wgsl", &src, ProfileTier::Layer0BgV1, 250)
                .err()
                .unwrap_or_else(|| panic!("expected E_FX_BIDI for U+{:04X}", ch as u32));
        assert_eq!(err.diagnostic.code, DiagnosticCode::Bidi);
    }
}
