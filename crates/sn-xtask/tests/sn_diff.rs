use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static BUILD_SRX_SN: Once = Once::new();

fn ensure_srx_sn_built() {
    BUILD_SRX_SN.call_once(|| {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let _ = Command::new("cargo")
            .args(["build", "--manifest-path"])
            .arg(&manifest)
            .args(["-p", "srx-sn"])
            .status();
    });
}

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
            "shulni-sn-diff-test-{tag}-{}-{nanos}",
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

fn run_sn_diff(
    baseline: &PathBuf,
    candidate: &PathBuf,
    target: &str,
    extra: &[&str],
) -> Result<(bool, String), String> {
    ensure_srx_sn_built();
    let bin = env!("CARGO_BIN_EXE_sn-xtask");
    let mut cmd = Command::new(bin);
    cmd.args(["sn-diff", "--baseline"])
        .arg(baseline)
        .arg("--candidate")
        .arg(candidate)
        .args(["--fn", target, "--json"]);
    for a in extra {
        cmd.arg(a);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed spawning sn-xtask sn-diff: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    Ok((out.status.success(), stdout))
}

#[test]
fn sn_diff_equiv_sampled_scalar_array_and_struct() -> Result<(), String> {
    let tmp = TempDir::new("equiv")?;

    // 1. Scalar optimization.
    let base_s = tmp.path.join("base_s.sn");
    let cand_s = tmp.path.join("cand_s.sn");
    fs::write(
        &base_s,
        "pub fn dbl(x: U8) -> U16 ! {} {\n    let y: U16 = x\n    y + y\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_s,
        "pub fn dbl(x: U8) -> U16 ! {} {\n    let y: U16 = x\n    y * 2\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base_s, &cand_s, "@fn:0", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled for scalar: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    // 2. Fixed array `[U64; 4]`.
    let base_a = tmp.path.join("base_a.sn");
    let cand_a = tmp.path.join("cand_a.sn");
    fs::write(
        &base_a,
        "pub fn sum4(a: [U64; 4]) -> U64 ! {} {\n    wrap_add(wrap_add(a[0], a[1]), wrap_add(a[2], a[3]))\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_a,
        "pub fn sum4(a: [U64; 4]) -> U64 ! {} {\n    wrap_add(wrap_add(wrap_add(a[0], a[2]), a[1]), a[3])\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base_a, &cand_a, "@fn:0", &["--samples", "200"])?;
    assert!(ok, "expected equiv_sampled for array: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    // 3. Plain struct value type (field-by-field comparison, no memcmp).
    let base_st = tmp.path.join("base_st.sn");
    let cand_st = tmp.path.join("cand_st.sn");
    let s_base = "\
pub struct Pair {
    hi: U32,
    lo: U8,
}
pub fn swap_lo(p: Pair) -> Pair ! {} {
    Pair { hi: p.hi, lo: p.lo ^ 0 }
}
";
    let s_cand = "\
pub struct Pair {
    hi: U32,
    lo: U8,
}
pub fn swap_lo(p: Pair) -> Pair ! {} {
    p
}
";
    fs::write(&base_st, s_base).map_err(|e| e.to_string())?;
    fs::write(&cand_st, s_cand).map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base_st, &cand_st, "swap_lo", &["--samples", "200"])?;
    assert!(ok, "expected equiv_sampled for struct: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_refuted_on_spec_gaming_and_ensures_trap() -> Result<(), String> {
    let tmp = TempDir::new("refuted")?;

    // 1. Spec gaming (`return 0`).
    let base = tmp.path.join("base.sn");
    let cand = tmp.path.join("cand.sn");
    fs::write(&base, "pub fn inc(x: U8) -> U16 ! {} {\n    x + 1\n}\n")
        .map_err(|e| e.to_string())?;
    fs::write(&cand, "pub fn inc(x: U8) -> U16 ! {} {\n    0\n}\n").map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base, &cand, "@fn:0", &["--samples", "200"])?;
    assert!(!ok, "expected refuted exit code: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(json.contains("inputs=("), "got: {json}");
    assert!(!json.contains('\n'), "expected single-line JSONL: {json}");
    assert!(
        !json.contains(&tmp.path.display().to_string()),
        "host path leaked in JSONL: {json}"
    );

    // 2. Candidate `ensures` trap under `--contracts=trap`.
    let base_t = tmp.path.join("base_t.sn");
    let cand_t = tmp.path.join("cand_t.sn");
    fs::write(
        &base_t,
        "pub fn grow(x: U8) -> U16 ! {} ensures result > x {\n    x + 1\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_t,
        "pub fn grow(x: U8) -> U16 ! {} ensures result > x {\n    x\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base_t, &cand_t, "@fn:0", &["--samples", "200"])?;
    assert!(!ok, "expected refuted on ensures trap: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(json.contains("trap="), "got: {json}");
    Ok(())
}

#[test]
fn sn_diff_requires_filtering_and_inconclusive_on_narrow_domain() -> Result<(), String> {
    let tmp = TempDir::new("requires")?;

    // Boundary vectors (0, 1, 2, 254, 255) fall outside `x > 10 && x < 200` and must skip cleanly.
    let base = tmp.path.join("base_req.sn");
    let cand = tmp.path.join("cand_req.sn");
    fs::write(
        &base,
        "pub fn half_up(x: U8) -> U8 ! {} requires x > 10 && x < 200 {\n    (x + 1) / 2\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand,
        "pub fn half_up(x: U8) -> U8 ! {} requires x > 10 && x < 200 {\n    (x + 1) >> 1\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base, &cand, "@fn:0", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled with filtered requires: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    // Impossible precondition produces 0 valid samples -> `inconclusive`.
    let base_i = tmp.path.join("base_imp.sn");
    let cand_i = tmp.path.join("cand_imp.sn");
    fs::write(
        &base_i,
        "pub fn dead(x: U8) -> U8 ! {} requires x == 42 && x == 43 {\n    x\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_i,
        "pub fn dead(x: U8) -> U8 ! {} requires x == 42 && x == 43 {\n    x\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base_i, &cand_i, "@fn:0", &["--samples", "200"])?;
    assert!(!ok);
    assert!(json.contains("\"verdict\":\"inconclusive\""), "got: {json}");
    Ok(())
}

#[test]
fn sn_diff_unsupported_private_effectful_and_secret() -> Result<(), String> {
    let tmp = TempDir::new("unsupported")?;
    let cases = [
        ("priv.sn", "fn helper(x: U64) -> U64 ! {} {\n    x\n}\n"),
        (
            "eff.sn",
            "extern fn ping() -> U64 ! {Io}\npub fn call_io(x: U64) -> U64 ! {Io} {\n    ping() + x\n}\n",
        ),
        (
            "sec.sn",
            "pub fn touch_secret(k: Secret<Bytes>) -> U64 ! {} {\n    0\n}\n",
        ),
    ];
    for (name, src) in cases {
        let p = tmp.path.join(name);
        fs::write(&p, src).map_err(|e| e.to_string())?;
        let (ok, json) = run_sn_diff(&p, &p, "@fn:0", &["--samples", "100"])?;
        assert!(!ok, "{name}: expected unsupported exit");
        assert!(
            json.contains("\"verdict\":\"unsupported\""),
            "{name}: got {json}"
        );
    }
    Ok(())
}

#[test]
fn sn_diff_timeout_returns_inconclusive() -> Result<(), String> {
    let tmp = TempDir::new("timeout")?;
    let base = tmp.path.join("base_loop.sn");
    let cand = tmp.path.join("cand_loop.sn");
    fs::write(&base, "pub fn spin(x: U8) -> U8 ! {} {\n    x\n}\n").map_err(|e| e.to_string())?;
    fs::write(
        &cand,
        "pub fn spin(x: U8) -> U8 ! {} {\n    while x >= 0 {\n        let y = x\n    }\n    x\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(
        &base,
        &cand,
        "@fn:0",
        &["--samples", "200", "--timeout-ms", "300"],
    )?;
    assert!(!ok, "expected inconclusive on timeout: {json}");
    assert!(json.contains("\"verdict\":\"inconclusive\""), "got: {json}");
    assert!(json.contains("timeout"), "got: {json}");
    Ok(())
}

#[test]
fn sn_diff_stdlib_math_result_and_unit_enum() -> Result<(), String> {
    let tmp = TempDir::new("math-result")?;
    let math_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/src/math.sn");
    let full_src = fs::read_to_string(&math_path).map_err(|e| e.to_string())?;
    // Strip `pub fn wrap_*` (and their preceding `@no_trap`) whose unmangled single-file C11 names collide with `c11.rs` static helpers.
    let lines: Vec<&str> = full_src.lines().collect();
    let mut src = String::new();
    let mut skip_fn = false;
    for (idx, line) in lines.iter().enumerate() {
        if line.trim() == "@no_trap"
            && lines
                .get(idx + 1)
                .is_some_and(|next| next.starts_with("pub fn wrap_"))
        {
            continue;
        }
        if line.starts_with("pub fn wrap_") {
            skip_fn = true;
            continue;
        }
        if skip_fn {
            if line.trim() == "}" {
                skip_fn = false;
            }
            continue;
        }
        src.push_str(line);
        src.push('\n');
    }

    // Equivalent optimization on `trap_add_u64`.
    let base = tmp.path.join("math_base.sn");
    let cand_ok = tmp.path.join("math_ok.sn");
    let cand_bad = tmp.path.join("math_bad.sn");
    fs::write(&base, &src).map_err(|e| e.to_string())?;
    let eq_src = src.replace(
        "requires a <= U64_MAX - b else Err(TrapKind::AddOverflow)",
        "requires b <= U64_MAX - a else Err(TrapKind::AddOverflow)",
    );
    assert_ne!(
        eq_src, src,
        "expected trap_add_u64 requires-else pattern in math.sn"
    );
    fs::write(&cand_ok, &eq_src).map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base, &cand_ok, "trap_add_u64", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled on trap_add_u64: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    // Buggy candidate with a wrong overflow guard (rejects valid inputs > 1000).
    let bad_src = src.replace(
        "requires a <= U64_MAX - b else Err(TrapKind::AddOverflow)",
        "requires a <= 1000 && b <= 1000 else Err(TrapKind::AddOverflow)",
    );
    assert_ne!(
        bad_src, src,
        "expected trap_add_u64 requires-else pattern in math.sn"
    );
    fs::write(&cand_bad, &bad_src).map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&base, &cand_bad, "trap_add_u64", &["--samples", "500"])?;
    assert!(!ok, "expected refuted on buggy trap_add_u64: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("Ok(") || json.contains("Err(") || json.contains("TrapKind"),
        "expected Result/TrapKind in counterexample: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_option_signed_i16_and_module_const_in_requires() -> Result<(), String> {
    let tmp = TempDir::new("opt-const")?;
    let base = tmp.path.join("opt_base.sn");
    let cand_ok = tmp.path.join("opt_ok.sn");
    let cand_bad = tmp.path.join("opt_bad.sn");
    let src_base = "\
pub const LIMIT: I16 = 1000

pub fn clamp_pos(x: I16) -> Option<I32> ! {} requires x <= LIMIT {
    if x <= 0 {
        return None
    }
    Some(x)
}
";
    let src_ok = "\
pub const LIMIT: I16 = 1000

pub fn clamp_pos(x: I16) -> Option<I32> ! {} requires x <= LIMIT {
    if x > 0 {
        return Some(x)
    }
    None
}
";
    let src_bad = "\
pub const LIMIT: I16 = 1000

pub fn clamp_pos(x: I16) -> Option<I32> ! {} requires x <= LIMIT {
    if x < 0 {
        return None
    }
    Some(x)
}
";
    fs::write(&base, src_base).map_err(|e| e.to_string())?;
    fs::write(&cand_ok, src_ok).map_err(|e| e.to_string())?;
    fs::write(&cand_bad, src_bad).map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&base, &cand_ok, "clamp_pos", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled for Option/I16/const: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&base, &cand_bad, "clamp_pos", &["--samples", "500"])?;
    assert!(!ok, "expected refuted for Option mismatch: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("None") && json.contains("Some("),
        "expected Option counterexample: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_tagged_payload_enum() -> Result<(), String> {
    let tmp = TempDir::new("tagged-enum")?;
    let base = tmp.path.join("shape_base.sn");
    let cand_ok = tmp.path.join("shape_ok.sn");
    let cand_bad = tmp.path.join("shape_bad.sn");
    let defs = "\
pub struct Pair {
    w: U32,
    h: U32,
}

pub enum Shape {
    Empty,
    Dot(U32),
    Rect(Pair),
}
";
    let src_base = format!(
        "{defs}\npub fn scale_shape(s: Shape) -> Shape ! {{}} {{\n    match s {{\n        Empty => Empty,\n        Dot(v) => Dot(v + 0),\n        Rect(p) => Rect(Pair {{ w: p.w, h: p.h }}),\n    }}\n}}\n"
    );
    let src_ok = format!("{defs}\npub fn scale_shape(s: Shape) -> Shape ! {{}} {{\n    s\n}}\n");
    let src_bad = format!(
        "{defs}\npub fn scale_shape(s: Shape) -> Shape ! {{}} {{\n    match s {{\n        Empty => Dot(1),\n        Dot(v) => Dot(v),\n        Rect(p) => Rect(p),\n    }}\n}}\n"
    );
    fs::write(&base, src_base).map_err(|e| e.to_string())?;
    fs::write(&cand_ok, src_ok).map_err(|e| e.to_string())?;
    fs::write(&cand_bad, src_bad).map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&base, &cand_ok, "scale_shape", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled for tagged enum: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&base, &cand_bad, "scale_shape", &["--samples", "500"])?;
    assert!(!ok, "expected refuted for tagged enum mismatch: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("Shape::"),
        "expected Shape counterexample: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_handles_no_trap_attribute_functions() -> Result<(), String> {
    let tmp = TempDir::new("no-trap")?;
    let base = tmp.path.join("nt_base.sn");
    let cand_ok = tmp.path.join("nt_ok.sn");
    let cand_bad = tmp.path.join("nt_bad.sn");
    fs::write(
        &base,
        "@no_trap\npub fn add_wrap(x: U32, y: U32) -> U32 ! {} {\n    wrap_add(x, y)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_ok,
        "@no_trap\npub fn add_wrap(x: U32, y: U32) -> U32 ! {} {\n    wrap_add(y, x)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_bad,
        "@no_trap\npub fn add_wrap(x: U32, y: U32) -> U32 ! {} {\n    wrap_sub(x, y)\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&base, &cand_ok, "add_wrap", &["--samples", "500"])?;
    assert!(ok, "expected equiv_sampled for @no_trap fn: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&base, &cand_bad, "add_wrap", &["--samples", "500"])?;
    assert!(!ok, "expected refuted for divergent @no_trap fn: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    Ok(())
}

#[test]
fn sn_diff_requires_else_result_and_option_equiv_and_refuted() -> Result<(), String> {
    let tmp = TempDir::new("req-else-res-opt")?;

    // 1. Result<U64, U32> with `requires b != 0 else Err(1)`.
    let r_base = tmp.path.join("r_base.sn");
    let r_ok = tmp.path.join("r_ok.sn");
    let r_bad_fb = tmp.path.join("r_bad_fb.sn");
    fs::write(
        &r_base,
        "pub fn safe_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires b != 0 else Err(1) {\n    Ok(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &r_ok,
        "pub fn safe_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires b != 0 else Err(1) {\n    let q = a / b\n    Ok(q)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &r_bad_fb,
        "pub fn safe_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires b != 0 else Err(2) {\n    Ok(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&r_base, &r_ok, "safe_div", &["--samples", "200"])?;
    assert!(
        ok,
        "expected equiv_sampled for requires-else Result: {json}"
    );
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&r_base, &r_bad_fb, "safe_div", &["--samples", "64"])?;
    assert!(!ok, "expected refuted for divergent fallback Err: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("Err(1)") && json.contains("Err(2)"),
        "expected Err(1) vs Err(2) counterexample: {json}"
    );

    // 2. Off-by-one guard caught immediately via contract boundary hint seeding.
    let g_base = tmp.path.join("g_base.sn");
    let g_bad = tmp.path.join("g_bad.sn");
    fs::write(
        &g_base,
        "pub fn check_lt(x: U64) -> Result<U64, U32> ! {} requires x < 42 else Err(1) {\n    Ok(x)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &g_bad,
        "pub fn check_lt(x: U64) -> Result<U64, U32> ! {} requires x <= 42 else Err(1) {\n    Ok(x)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (ok, json) = run_sn_diff(&g_base, &g_bad, "check_lt", &["--samples", "32"])?;
    assert!(!ok, "expected refuted at x=42: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("inputs=(42)"),
        "expected exact boundary counterexample inputs=(42): {json}"
    );

    // 3. @no_trap Option<U64> with `requires b != 0 else None`.
    let o_base = tmp.path.join("o_base.sn");
    let o_ok = tmp.path.join("o_ok.sn");
    let o_bad = tmp.path.join("o_bad.sn");
    fs::write(
        &o_base,
        "@no_trap\npub fn opt_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {\n    Some(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &o_ok,
        "@no_trap\npub fn opt_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {\n    let q = a / b\n    Some(q)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &o_bad,
        "@no_trap\npub fn opt_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {\n    if b == 1 {\n        return None\n    }\n    Some(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&o_base, &o_ok, "opt_div", &["--samples", "200"])?;
    assert!(ok, "expected equiv_sampled for @no_trap Option div: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&o_base, &o_bad, "opt_div", &["--samples", "64"])?;
    assert!(!ok, "expected refuted for Option guard mismatch: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("None") && json.contains("Some("),
        "expected None vs Some counterexample: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_combined_plain_requires_and_requires_else() -> Result<(), String> {
    let tmp = TempDir::new("req-combined")?;
    let base = tmp.path.join("c_base.sn");
    let cand_ok = tmp.path.join("c_ok.sn");
    let cand_bad = tmp.path.join("c_bad.sn");
    fs::write(
        &base,
        "pub fn bounded_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires a <= 100 requires b != 0 else Err(7) {\n    Ok(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_ok,
        "pub fn bounded_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires a <= 100 requires b != 0 else Err(7) {\n    let q = a / b\n    Ok(q)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_bad,
        "pub fn bounded_div(a: U64, b: U64) -> Result<U64, U32> ! {} requires a <= 100 requires b != 0 else Err(9) {\n    Ok(a / b)\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&base, &cand_ok, "bounded_div", &["--samples", "200"])?;
    assert!(ok, "expected equiv_sampled for combined requires: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&base, &cand_bad, "bounded_div", &["--samples", "64"])?;
    assert!(!ok, "expected refuted for divergent fallback Err: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("Err(7)") && json.contains("Err(9)"),
        "expected Err(7) vs Err(9) counterexample: {json}"
    );
    Ok(())
}

#[test]
fn sn_diff_requires_else_tagged_enum_and_struct_fallback() -> Result<(), String> {
    let tmp = TempDir::new("req-else-enum")?;
    let base = tmp.path.join("e_base.sn");
    let cand_ok = tmp.path.join("e_ok.sn");
    let cand_bad = tmp.path.join("e_bad.sn");
    let defs = "\
pub enum CheckOut {
    Good(U32),
    Bad(U32),
}
";
    fs::write(
        &base,
        format!(
            "{defs}\npub fn check_small(x: U32) -> CheckOut ! {{}} requires x < 10 else Bad(x) {{\n    Good(x)\n}}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_ok,
        format!(
            "{defs}\npub fn check_small(x: U32) -> CheckOut ! {{}} requires x < 10 else Bad(x) {{\n    let y = x\n    Good(y)\n}}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &cand_bad,
        format!(
            "{defs}\npub fn check_small(x: U32) -> CheckOut ! {{}} requires x < 10 else Bad(0) {{\n    Good(x)\n}}\n"
        ),
    )
    .map_err(|e| e.to_string())?;

    let (ok, json) = run_sn_diff(&base, &cand_ok, "check_small", &["--samples", "200"])?;
    assert!(
        ok,
        "expected equiv_sampled for tagged enum fallback: {json}"
    );
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    let (ok, json) = run_sn_diff(&base, &cand_bad, "check_small", &["--samples", "64"])?;
    assert!(!ok, "expected refuted for divergent enum fallback: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    assert!(
        json.contains("CheckOut::Bad"),
        "expected CheckOut::Bad counterexample: {json}"
    );
    Ok(())
}

/// Runs `sn-diff` on two bodies of `pub fn f(x: U8) -> U16`.
fn diff_u8_bodies(prefix: &str, base: &str, cand: &str) -> Result<(bool, String), String> {
    let tmp = TempDir::new(prefix)?;
    let base_path = tmp.path.join("base.sn");
    let cand_path = tmp.path.join("cand.sn");
    for (path, body) in [(&base_path, base), (&cand_path, cand)] {
        let src = format!("pub fn f(x: U8) -> U16 ! {{}} {{\n    {body}\n}}\n");
        fs::write(path, src).map_err(|e| e.to_string())?;
    }
    run_sn_diff(&base_path, &cand_path, "f", &["--samples", "200"])
}

#[test]
fn sn_diff_treats_two_traps_on_the_same_inputs_as_equal() -> Result<(), String> {
    // Both overflow `U8` for `x > 127`.
    let (ok, json) = diff_u8_bodies("same_trap", "x + x", "x * 2")?;
    assert!(ok, "expected equivalent: {json}");
    assert!(
        json.contains("\"verdict\":\"equiv_sampled\""),
        "got: {json}"
    );

    // The trap kind differs (overflow and divide by zero) on `x == 255`.
    let (ok, json) = diff_u8_bodies(
        "other_kind",
        "x + 1",
        "if x == 255 { x / (x - x) } else { x + 1 }",
    )?;
    assert!(ok, "expected equivalent: {json}");
    Ok(())
}

#[test]
fn sn_diff_refutes_a_trap_on_one_side_only() -> Result<(), String> {
    let wide = "let w: U16 = x\n    w + w";
    for (prefix, base, cand, side) in [
        ("old_traps", "x + x", wide, "trap=old"),
        ("new_traps", wide, "x + x", "trap=new"),
    ] {
        let (ok, json) = diff_u8_bodies(prefix, base, cand)?;
        assert!(!ok, "expected refuted: {json}");
        assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
        assert!(json.contains(side), "got: {json}");
        assert!(json.contains("inputs=("), "got: {json}");
    }

    // Both trap, but not on the same inputs.
    let (ok, json) = diff_u8_bodies("other_inputs", "x + 1", "x + 2")?;
    assert!(!ok, "expected refuted: {json}");
    assert!(json.contains("\"verdict\":\"refuted\""), "got: {json}");
    Ok(())
}
