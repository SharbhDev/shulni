//! Integration and golden tests for `Verify Lane V2` Phase 1 (`SMT-LIB 2.6` `QF_BV` emitter).

use sn_verify::{ObligationKind, emit_source_smt2, write_smt2_report};
use srx_sn::ir::TargetProfile;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
            "shulni-sn-verify-v2-{tag}-{}-{nanos}",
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

fn assert_valid_smt2(script: &str) {
    let mut depth: i64 = 0;
    for line in script.lines() {
        let code = line.split(';').next().unwrap_or("");
        for ch in code.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    assert!(depth >= 0, "unbalanced ')' in:\n{script}");
                }
                _ => {}
            }
        }
    }
    assert_eq!(depth, 0, "unbalanced '(' in:\n{script}");
    assert!(
        script.contains("(set-logic QF_BV)"),
        "missing logic:\n{script}"
    );
    assert!(
        script.contains("(set-option :produce-models true)"),
        "missing produce-models:\n{script}"
    );
    assert!(
        script.contains("(check-sat)"),
        "missing check-sat:\n{script}"
    );
    assert!(
        script.contains("(get-model)"),
        "missing get-model:\n{script}"
    );
    assert!(
        !script.contains("/Users/") && !script.contains("/home/") && !script.contains("/tmp/"),
        "host path leaked in:\n{script}"
    );
}

#[test]
fn emits_bit_exact_qf_bv_obligations_for_bounds_div_shift_and_ensures() -> Result<(), String> {
    let src = "\
pub fn bounds_u32(a: [U64; 8], i: U32) -> U64 ! {} {
    a[i]
}

pub fn bounds_i32(a: [U64; 8], i: I32) -> U64 ! {} {
    a[i]
}

pub fn div_i64(a: I64, b: I64) -> I64 ! {} {
    a / b
}

pub fn shift_u32(x: U32, s: U32) -> U32 ! {} {
    x << s
}

pub fn post_add(x: U32, y: U32) -> U32 ! {} requires x <= 10 && y <= 10 ensures result <= 20 {
    x + y
}
";
    let report = emit_source_smt2("ops.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    assert_eq!(report.skipped_secret_fns, 0);
    assert_eq!(report.skipped_unsupported_obligations, 0);

    for obl in &report.obligations {
        assert_valid_smt2(&obl.script);
    }

    let bu = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bounds_u32" && o.kind == ObligationKind::Bounds)
        .ok_or("missing bounds_u32")?;
    assert!(bu.script.contains("(_ BitVec 32)"), "got:\n{}", bu.script);
    assert!(bu.script.contains("(bvuge "), "got:\n{}", bu.script);

    let bi = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bounds_i32" && o.kind == ObligationKind::Bounds)
        .ok_or("missing bounds_i32")?;
    assert!(bi.script.contains("(bvslt "), "got:\n{}", bi.script);
    assert!(bi.script.contains("(bvsge "), "got:\n{}", bi.script);

    let di = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "div_i64" && o.kind == ObligationKind::DivZero)
        .ok_or("missing div_i64")?;
    assert!(di.script.contains("(_ BitVec 64)"), "got:\n{}", di.script);
    assert!(
        di.script.contains("9223372036854775808"),
        "expected signed I64 MIN overflow guard in:\n{}",
        di.script
    );

    let sh = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "shift_u32" && o.kind == ObligationKind::ShiftRange)
        .ok_or("missing shift_u32")?;
    assert!(sh.script.contains("(_ bv32 32)"), "got:\n{}", sh.script);

    let ens = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "post_add" && o.kind == ObligationKind::Ensures)
        .ok_or("missing post_add")?;
    assert!(ens.script.contains("(bvadd "), "got:\n{}", ens.script);
    assert!(ens.script.contains("(not "), "got:\n{}", ens.script);
    Ok(())
}

#[test]
fn requires_else_skips_ensures_and_handle_and_struct_fields_flatten() -> Result<(), String> {
    let src = "\
pub struct MiniArena {
    cursor: U32,
    buf: [U8; 16],
}

pub fn guarded(a: &MiniArena, h: Handle<U64>, b: U64) -> Option<U64> ! {} requires b != 0 else None {
    let idx = h.index()
    if idx < a.cursor {
        let _x = a.buf[idx]
    }
    Some(a.cursor / b)
}
";
    let report = emit_source_smt2("seam.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    assert!(
        !report.obligations.is_empty(),
        "expected obligations in guarded"
    );
    for obl in &report.obligations {
        assert_valid_smt2(&obl.script);
        assert!(obl.script.contains("a_cursor"), "got:\n{}", obl.script);
        assert!(obl.script.contains("h___idx"), "got:\n{}", obl.script);
        assert!(obl.script.contains("h___gen"), "got:\n{}", obl.script);
        assert_ne!(obl.kind, ObligationKind::Ensures);
    }
    Ok(())
}

#[test]
fn sn_inv_01_skips_crypto_leaf_and_secret_and_default_filters_v1_proved() -> Result<(), String> {
    let src = "\
@crypto_leaf
pub fn leaf(x: U64, y: U64) -> U64 ! {} {
    x / y
}

pub fn touch_secret(k: Secret<Bytes>, y: U64) -> U64 ! {} {
    10 / y
}

pub fn v1_proved(a: [U64; 4], i: U32) -> U64 ! {} requires i < 4 {
    a[i]
}
";
    let unk_only = emit_source_smt2("sec.sn", src, TargetProfile::default(), true)
        .map_err(|d| format!("check failed: {d:?}"))?;
    assert_eq!(unk_only.skipped_secret_fns, 2);
    assert!(
        unk_only.obligations.is_empty(),
        "expected V1-proved function skipped in default unknown-only mode: {unk_only:#?}"
    );

    let all = emit_source_smt2("sec.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    assert_eq!(all.skipped_secret_fns, 2);
    assert_eq!(all.obligations.len(), 1);
    assert_eq!(all.obligations[0].fn_name, "v1_proved");
    assert_valid_smt2(&all.obligations[0].script);
    Ok(())
}

#[test]
fn cli_emit_smt2_file_and_stdlib_package() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let tmp = TempDir::new("cli")?;
    let sample = tmp.path.join("sample.sn");
    let out_file_dir = tmp.path.join("out_file");
    fs::write(
        &sample,
        "pub fn idx(a: [U64; 4], i: U32) -> U64 ! {} requires i < 4 {\n    a[i]\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let out = Command::new(bin)
        .args(["emit-smt2"])
        .arg(&sample)
        .arg("--out-dir")
        .arg(&out_file_dir)
        .args(["--all", "--json"])
        .output()
        .map_err(|e| format!("failed spawning sn-verify emit-smt2: {e}"))?;
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"kind\":\"OBL_BOUNDS\""), "got: {stdout}");
    assert!(!stdout.contains("/Users/"), "path leaked: {stdout}");

    let written_paths: Vec<_> = fs::read_dir(&out_file_dir)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    assert_eq!(written_paths.len(), 1);
    assert_valid_smt2(&fs::read_to_string(written_paths[0].path()).map_err(|e| e.to_string())?);

    // Default unknown-only export on 100%-proved stdlib/sn-base emits zero files;
    // --all exports valid QF_BV SMT-LIB 2.6 files for every obligation.
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/sn.toml");
    let out_pkg_unk_dir = tmp.path.join("out_pkg_unk");
    let pkg_unk_out = Command::new(bin)
        .args(["emit-smt2"])
        .arg(&manifest)
        .arg("--out-dir")
        .arg(&out_pkg_unk_dir)
        .output()
        .map_err(|e| format!("failed spawning sn-verify emit-smt2 pkg: {e}"))?;
    assert!(
        pkg_unk_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&pkg_unk_out.stderr)
    );
    let pkg_unk_files: Vec<_> = if out_pkg_unk_dir.exists() {
        fs::read_dir(&out_pkg_unk_dir)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    assert!(
        pkg_unk_files.is_empty(),
        "expected zero unknown-only .smt2 files for 100%-proved stdlib/sn-base, got {}",
        pkg_unk_files.len()
    );

    let out_pkg_dir = tmp.path.join("out_pkg_all");
    let pkg_out = Command::new(bin)
        .args(["emit-smt2"])
        .arg(&manifest)
        .arg("--out-dir")
        .arg(&out_pkg_dir)
        .arg("--all")
        .output()
        .map_err(|e| format!("failed spawning sn-verify emit-smt2 pkg --all: {e}"))?;
    assert!(
        pkg_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&pkg_out.stderr)
    );
    let pkg_files: Vec<_> = fs::read_dir(&out_pkg_dir)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    assert!(
        !pkg_files.is_empty(),
        "expected --all .smt2 files for stdlib/sn-base"
    );
    for entry in pkg_files {
        let text = fs::read_to_string(entry.path()).map_err(|e| e.to_string())?;
        assert_valid_smt2(&text);
    }

    // Smoke-test write_smt2_report helper directly too (`--all`, since `V1` refutes `a / b`).
    let rep = emit_source_smt2(
        "h.sn",
        "pub fn d(a: U64, b: U64) -> U64 ! {} { a / b }\n",
        TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("{d:?}"))?;
    let direct_dir = tmp.path.join("direct");
    let paths = write_smt2_report(&rep, &direct_dir)?;
    assert_eq!(paths.len(), 1);
    Ok(())
}

#[test]
fn qf_bv_promotes_narrow_arithmetic_to_64bit_and_avoids_literal_truncation() -> Result<(), String> {
    let src = "\
pub fn u8_u16_add_gt_255(x: U8, y: U16) -> U64 ! {} requires x == 255 && y == 1 {
    if x + y > 255 {
        return 10 / 0
    }
    0
}

pub fn u8_eq_256(x: U8) -> U64 ! {} {
    if x == 256 {
        return 10 / 0
    }
    0
}

pub fn i8_neg_div(x: I8) -> I64 ! {} {
    10 / (-x)
}
";
    let report = emit_source_smt2("narrow64.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let add_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "u8_u16_add_gt_255" && o.kind == ObligationKind::DivZero)
        .ok_or("missing u8_u16_add_gt_255")?;
    assert_valid_smt2(&add_obl.script);
    assert!(
        add_obl.script.contains("(_ zero_extend 8)"),
        "expected zero_extend 8 for U8 + U16 in:\n{}",
        add_obl.script
    );
    assert!(
        add_obl.script.contains("(bvadd "),
        "expected bvadd in:\n{}",
        add_obl.script
    );
    assert!(
        add_obl.script.contains("(_ bv255 16)"),
        "expected 16-bit literal 255 in:\n{}",
        add_obl.script
    );

    let eq_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "u8_eq_256" && o.kind == ObligationKind::DivZero)
        .ok_or("missing u8_eq_256")?;
    assert_valid_smt2(&eq_obl.script);
    assert!(
        eq_obl.script.contains("(_ bv256 64)"),
        "expected non-truncated 64-bit literal 256 in:\n{}",
        eq_obl.script
    );
    assert!(
        eq_obl.script.contains("(_ zero_extend 56)"),
        "expected zero_extend 56 in:\n{}",
        eq_obl.script
    );
    assert!(
        !eq_obl.script.contains("(_ bv0 8)"),
        "literal 256 must not truncate to 8-bit 0:\n{}",
        eq_obl.script
    );

    let neg_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "i8_neg_div" && o.kind == ObligationKind::DivZero)
        .ok_or("missing i8_neg_div")?;
    assert_valid_smt2(&neg_obl.script);
    assert!(
        neg_obl.script.contains("(bvneg x)"),
        "expected 8-bit bvneg of I8 in:\n{}",
        neg_obl.script
    );
    assert!(
        neg_obl.script.contains("(_ bv128 8)") && neg_obl.script.contains("(_ bv255 8)"),
        "expected 8-bit signed MIN overflow guard in:\n{}",
        neg_obl.script
    );
    Ok(())
}

#[test]
fn try_err_exit_emits_ensures_query() -> Result<(), String> {
    let src = "\
pub enum E {
    A
}

pub fn g(n: U64) -> Result<U64, E> ! {} {
    if n > 3 {
        return Err(E::A)
    }
    Ok(n)
}

pub fn with_try(n: U64) -> Result<U64, E> ! {} ensures n < 4 {
    let v = g(n)?
    if n < 4 {
        return Ok(v)
    }
    Ok(0)
}
";
    let report = emit_source_smt2("try_ensures.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    let scripts: Vec<&str> = report
        .obligations
        .iter()
        .filter(|o| o.fn_name == "with_try" && o.kind == ObligationKind::Ensures)
        .map(|o| o.script.as_str())
        .collect();
    assert_eq!(
        scripts.len(),
        3,
        "expected `?`, `return`, and tail exits: {scripts:#?}"
    );
    for s in &scripts {
        assert_valid_smt2(s);
    }
    Ok(())
}

#[test]
fn emit_smt2_all_skips_v1_vacuous_functions() -> Result<(), String> {
    let src = "\
pub fn vac_div(x: U64) -> U64 ! {} requires x > 10 requires x < 5 {
    10 / 0
}
";
    let report =
        sn_verify::emit_source_smt2("vac.sn", src, srx_sn::ir::TargetProfile::default(), false)
            .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    assert_eq!(
        report.obligations.len(),
        0,
        "vacuous function must emit 0 .smt2 queries, got {:?}",
        report.obligations
    );
    assert!(
        report.skipped_unsupported_obligations >= 1,
        "expected skipped_unsupported_obligations >= 1, got {report:#?}"
    );
    Ok(())
}

#[test]
fn emit_smt2_escapes_reserved_keywords_and_disambiguates_collisions() -> Result<(), String> {
    let src = "\
pub struct PairB {
    b: U64,
}

pub fn sym_collide(xor: U64, rem: U64, a_b: U64, a: PairB) -> U64 ! {} requires xor > 0 && rem > 0 && a_b > 0 {
    let d: U64 = a.b
    (xor + rem + a_b) / d
}
";
    let report = emit_source_smt2("sym_collide.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    assert_eq!(report.obligations.len(), 1);
    let script = &report.obligations[0].script;
    assert_valid_smt2(script);
    assert!(script.contains("(declare-const sn_xor "), "got:\n{script}");
    assert!(script.contains("(declare-const sn_rem "), "got:\n{script}");
    assert!(script.contains("(declare-const a_b "), "got:\n{script}");
    assert!(script.contains("(declare-const a_b__u0 "), "got:\n{script}");
    let mut seen = std::collections::BTreeSet::new();
    for line in script.lines() {
        if let Some(rest) = line.strip_prefix("(declare-const ")
            && let Some(sym) = rest.split_whitespace().next()
        {
            assert!(
                seen.insert(sym),
                "duplicate declare-const {sym} in:\n{script}"
            );
        }
    }
    Ok(())
}

#[test]
fn emit_smt2_if_block_let_unary_bin_and_nested_mixed_sort() -> Result<(), String> {
    let src = "\
pub fn bug_if_let_neg_div(flag: Bool) -> I64 ! {} {
    let s = if flag {
        let t = -5
        t
    } else {
        1
    }
    100 / (s + 5)
}

pub fn bug_if_let_u8_div_shift(flag: Bool, a: U8) -> U64 ! {} {
    let s = if flag {
        let t = a / 2
        t
    } else {
        0
    }
    s << 32
}

pub fn safe_if_let_u8_div_shift_v2(flag: Bool, a: U8, k: U64) -> U64 ! {} {
    let s = if flag {
        let t = a / 2
        t
    } else {
        0
    }
    s << (k & 31)
}

pub fn bug_if_nested_let_mixed_div(c: Bool, d: Bool, a: U8) -> U64 ! {} {
    let s = if c {
        let t = if d { a } else { 0 }
        t
    } else {
        1
    }
    100 / s
}
";
    let report = emit_source_smt2("if_let_unary_bin.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    for (name, kind, expected_decl) in [
        (
            "bug_if_let_neg_div",
            ObligationKind::DivZero,
            Some("(declare-const s__v0 (_ BitVec 64))"),
        ),
        (
            "bug_if_let_u8_div_shift",
            ObligationKind::ShiftRange,
            Some("(declare-const s__v1 (_ BitVec 8))"),
        ),
        (
            "safe_if_let_u8_div_shift_v2",
            ObligationKind::ShiftRange,
            None,
        ),
        (
            "bug_if_nested_let_mixed_div",
            ObligationKind::DivZero,
            Some("(declare-const s__v0 (_ BitVec 8))"),
        ),
    ] {
        let obl = report
            .obligations
            .iter()
            .find(|o| o.fn_name == name && o.kind == kind)
            .ok_or_else(|| {
                format!(
                    "missing {kind:?} obligation for {name}, got {:?}",
                    report.obligations
                )
            })?;
        assert_valid_smt2(&obl.script);
        if let Some(decl) = expected_decl {
            assert!(
                obl.script.contains(decl),
                "expected {decl} in {name} script:\n{}",
                obl.script
            );
        }
    }
    Ok(())
}

#[test]
fn emit_smt2_scalar_result_fallback_and_nonpath_handle_methods() -> Result<(), String> {
    let src = "\
fn opaque_u64(x: U64) -> U64 ! {} {
    x
}

fn opaque_u8(x: U8) -> U8 ! {} {
    x
}

pub fn bug_ensures_call_scalar_ret_div_zero(x: U64) -> U64 ! {} ensures ((100 / result) == 0) || true {
    opaque_u64(x)
}

pub fn safe_ensures_call_u8_ret_lt_256(x: U8) -> U8 ! {} ensures result < 256 {
    opaque_u8(x)
}

pub fn safe_arr_handle_index_shift_v2(hs: [Handle<U64>; 2], k: U64) -> U64 ! {} {
    hs[0].index() << (k & 31)
}

pub fn bug_arr_handle_index_div_zero(hs: [Handle<U64>; 2]) -> U64 ! {} {
    100 / hs[0].index()
}
";
    let report = emit_source_smt2(
        "scalar_result_handle.sn",
        src,
        TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;

    for (name, kind, expected_substr) in [
        (
            "bug_ensures_call_scalar_ret_div_zero",
            ObligationKind::DivZero,
            "(_ BitVec 64)",
        ),
        (
            "safe_ensures_call_u8_ret_lt_256",
            ObligationKind::Ensures,
            "(_ BitVec 8)",
        ),
        (
            "safe_arr_handle_index_shift_v2",
            ObligationKind::ShiftRange,
            "(_ bv32 64)",
        ),
        (
            "bug_arr_handle_index_div_zero",
            ObligationKind::DivZero,
            "handle_val",
        ),
    ] {
        let obl = report
            .obligations
            .iter()
            .find(|o| o.fn_name == name && o.kind == kind)
            .ok_or_else(|| {
                format!(
                    "missing {kind:?} obligation for {name}, got {:?}",
                    report.obligations
                )
            })?;
        assert_valid_smt2(&obl.script);
        assert!(
            obl.script.contains(expected_substr),
            "expected {expected_substr} in {name} script:\n{}",
            obl.script
        );
    }
    Ok(())
}

#[test]
fn emit_smt2_pure_if_ite_with_expected_sort() -> Result<(), String> {
    let src = "\
pub fn safe_if_ite_neg_ensures(flag: Bool) -> I64 ! {} ensures result < 0 {
    let s = if flag { -5 } else { -1 }
    s
}

pub fn safe_if_ite_expected_u64_no_trunc(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 {
    let v: U64 = if flag { a } else { b }
    100 / v
}

pub fn bug_if_ite_untyped_u8_trunc_div(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 {
    let v = if flag { a } else { as_u8_wrap(b) }
    100 / v
}
";
    let report = emit_source_smt2("pure_if_ite.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;

    let neg = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "safe_if_ite_neg_ensures" && o.kind == ObligationKind::Ensures)
        .ok_or("missing Ensures for safe_if_ite_neg_ensures")?;
    assert_valid_smt2(&neg.script);
    assert!(
        neg.script.contains("(ite flag "),
        "expected (ite flag ...) in safe_if_ite_neg_ensures:\n{}",
        neg.script
    );

    let exp = report
        .obligations
        .iter()
        .find(|o| {
            o.fn_name == "safe_if_ite_expected_u64_no_trunc" && o.kind == ObligationKind::DivZero
        })
        .ok_or("missing DivZero for safe_if_ite_expected_u64_no_trunc")?;
    assert_valid_smt2(&exp.script);
    assert!(
        exp.script.contains("(ite flag ((_ zero_extend 56) a) b)"),
        "expected zero-extended a and untruncated b in safe_if_ite_expected_u64_no_trunc:\n{}",
        exp.script
    );
    assert!(
        !exp.script.contains("extract 7 0"),
        "must not truncate b when expected sort is U64:\n{}",
        exp.script
    );

    let unt = report
        .obligations
        .iter()
        .find(|o| {
            o.fn_name == "bug_if_ite_untyped_u8_trunc_div" && o.kind == ObligationKind::DivZero
        })
        .ok_or("missing DivZero for bug_if_ite_untyped_u8_trunc_div")?;
    assert_valid_smt2(&unt.script);
    assert!(
        unt.script.contains("(ite flag a ((_ extract 7 0) b))"),
        "expected truncated b under untyped U8 arm unification:\n{}",
        unt.script
    );
    Ok(())
}

#[test]
fn emit_smt2_array_of_if_i8_add_uses_16bit_elem_and_const_array_ty() -> Result<(), String> {
    let src = "\
const C_I8: I8 = 100

pub fn buggy_arr_if_i8_add_div(flag: Bool, x: I8, y: U8) -> I64 ! {} {
    let arr = [if flag { x + y } else { x + y }]
    if arr[0] == 200 {
        return 100 / 0
    }
    1
}

pub fn arr_const_i8_shift(s: U64) -> I64 ! {} requires s == 16 {
    let arr = [C_I8]
    arr[0] >> s
}
";
    let report = emit_source_smt2("arr_i8_const.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let div = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "buggy_arr_if_i8_add_div" && o.kind == ObligationKind::DivZero)
        .ok_or("missing DivZero for buggy_arr_if_i8_add_div")?;
    assert_valid_smt2(&div.script);
    assert!(
        div.script
            .contains("(declare-const sn_arr_elem_0 (_ BitVec 16))"),
        "expected 16-bit arr_elem declaration for [I16; 1]:\n{}",
        div.script
    );
    assert!(
        !div.script
            .contains("(declare-const sn_arr_elem_0 (_ BitVec 8))"),
        "must not narrow if-I8-U8-add array element to 8-bit:\n{}",
        div.script
    );

    let shift = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "arr_const_i8_shift" && o.kind == ObligationKind::ShiftRange)
        .ok_or("missing ShiftRange for arr_const_i8_shift")?;
    assert_valid_smt2(&shift.script);
    assert!(
        shift.script.contains("(_ bv8 64)"),
        "expected 8-bit shift width from const C_I8 array element:\n{}",
        shift.script
    );
    Ok(())
}

#[test]
fn emit_smt2_int_builtins_and_i8_div_overflow() -> Result<(), String> {
    let src = "\
pub fn ppm_ratio(diff: U64, total: U64) -> U64 ! {} requires total > 0 {
    wrap_mul(diff, 1000000) / total
}

pub fn wrap_u8_div(k: U64) -> U64 ! {} {
    100 / as_u8_wrap(k)
}

pub fn i8_div_min(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a / b
}
";
    let report = emit_source_smt2("builtins_i8_div.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let ppm = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "ppm_ratio" && o.kind == ObligationKind::DivZero)
        .ok_or("missing DivZero for ppm_ratio")?;
    assert_valid_smt2(&ppm.script);
    assert!(
        ppm.script.contains("(bvudiv") || ppm.script.contains("(= total (_ bv0 64))"),
        "expected 64-bit unsigned div-zero check in:\n{}",
        ppm.script
    );

    let wrap = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "wrap_u8_div" && o.kind == ObligationKind::DivZero)
        .ok_or("missing DivZero for wrap_u8_div")?;
    assert_valid_smt2(&wrap.script);
    assert!(
        wrap.script.contains("((_ extract 7 0) k)"),
        "expected 8-bit extract for as_u8_wrap(k) in:\n{}",
        wrap.script
    );

    let i8_div = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "i8_div_min" && o.kind == ObligationKind::DivZero)
        .ok_or("missing DivZero for i8_div_min")?;
    assert_valid_smt2(&i8_div.script);
    assert!(
        i8_div.script.contains("(_ bv128 8)") && i8_div.script.contains("(_ bv255 8)"),
        "expected 8-bit MIN / -1 check in:\n{}",
        i8_div.script
    );
    Ok(())
}

/// A signed `>>` is `bvashr` and an unsigned `>>` is `bvlshr`.
#[test]
fn emit_smt2_right_shift_follows_the_operand_signedness() -> Result<(), String> {
    let src = "\
pub fn sar(x: I64) -> I64 ! {} requires x < 0 ensures result < 0 {
    x >> 1
}

pub fn shr(x: U64) -> U64 ! {} requires x > 1 ensures result > 0 {
    x >> 1
}
";
    let report = emit_source_smt2("shift_sign.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    for (name, want, other) in [("sar", "bvashr", "bvlshr"), ("shr", "bvlshr", "bvashr")] {
        let ensures = report
            .obligations
            .iter()
            .find(|o| o.fn_name == name && o.kind == ObligationKind::Ensures)
            .ok_or_else(|| format!("missing Ensures for {name}"))?;
        assert_valid_smt2(&ensures.script);
        assert!(
            ensures.script.contains(want) && !ensures.script.contains(other),
            "{name}: {}",
            ensures.script
        );
    }
    Ok(())
}

#[test]
fn emit_smt2_emits_no_overflow_trap_guards_and_keeps_wrap_modular() -> Result<(), String> {
    let src = "\
pub fn u8_add_ge_ops(x: U8, y: U8) -> U8 ! {} ensures result >= x && result >= y {
    x + y
}

pub fn u8_wrap_add_mod(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    wrap_add(x, 1)
}
";
    let report = emit_source_smt2("trap_guards.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let add_ensures = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "u8_add_ge_ops" && o.kind == ObligationKind::Ensures)
        .ok_or("missing u8_add_ge_ops Ensures")?;
    assert_valid_smt2(&add_ensures.script);
    assert!(
        add_ensures.script.contains("; No-overflow trap guards")
            && add_ensures.script.contains("bvuge (bvadd"),
        "expected no-overflow guard in u8_add_ge_ops:\n{}",
        add_ensures.script
    );

    let wrap_ensures = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "u8_wrap_add_mod" && o.kind == ObligationKind::Ensures)
        .ok_or("missing u8_wrap_add_mod Ensures")?;
    assert_valid_smt2(&wrap_ensures.script);
    assert!(
        !wrap_ensures.script.contains("; No-overflow trap guards"),
        "wrap_add must stay modular without trap guards:\n{}",
        wrap_ensures.script
    );
    Ok(())
}

#[test]
fn emit_smt2_signed_neg_and_branches_propagate_trap_guards() -> Result<(), String> {
    let src = "\
pub fn neg_i64(x: I64) -> I64 ! {} ensures result > -9223372036854775808 {
    -x
}

pub fn if_both_trap(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if c {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn match_both_trap(o: Option<U8>, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = match o {
        Some(_) => x + 1,
        None => x + 1,
    }
    1
}
";
    let report = emit_source_smt2("neg_branch_guards.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let s_neg = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "neg_i64" && o.kind == ObligationKind::Ensures)
        .ok_or("missing neg_i64 Ensures")?;
    assert_valid_smt2(&s_neg.script);
    assert!(
        s_neg.script.contains("; No-overflow trap guards") && s_neg.script.contains("distinct"),
        "signed -x must emit distinct MIN trap guard:\n{}",
        s_neg.script
    );

    for name in ["if_both_trap", "match_both_trap"] {
        let obl = report
            .obligations
            .iter()
            .find(|o| o.fn_name == name && o.kind == ObligationKind::Ensures)
            .ok_or_else(|| format!("missing {name} Ensures"))?;
        assert_valid_smt2(&obl.script);
        assert!(
            obl.script.contains("; No-overflow trap guards"),
            "{name} must carry branch trap guards:\n{}",
            obl.script
        );
    }
    Ok(())
}

#[test]
fn smt2_ensures_trap_guards_conjoined_and_isolated_per_clause() -> Result<(), String> {
    let src = "\
pub fn bad_add(x: U8) -> U8 ! {} ensures (x + 1) <= 255 {
    0
}

pub fn multi(x: U8) -> U8 ! {} ensures (x + 1) >= 1 ensures (x & 255) < 255 {
    x
}
";
    let report = emit_source_smt2("ensures_isolation.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let bad = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bad_add" && o.kind == ObligationKind::Ensures)
        .ok_or("missing bad_add Ensures")?;
    assert_valid_smt2(&bad.script);
    assert!(
        bad.script.contains("(assert (not (and "),
        "ensures overflow guard must be conjoined inside (not (and ...)):\n{}",
        bad.script
    );
    assert!(
        !bad.script.contains("; No-overflow trap guards"),
        "ensures overflow guard must not be assumed as a body trap guard:\n{}",
        bad.script
    );

    let multi: Vec<_> = report
        .obligations
        .iter()
        .filter(|o| o.fn_name == "multi" && o.kind == ObligationKind::Ensures)
        .collect();
    assert_eq!(multi.len(), 2, "expected 2 Ensures obligations for multi");
    assert_valid_smt2(&multi[0].script);
    assert_valid_smt2(&multi[1].script);
    assert!(
        multi[0].script.contains("(assert (not (and "),
        "clause 1 must conjoin its own trap guard:\n{}",
        multi[0].script
    );
    assert!(
        !multi[1].script.contains("; No-overflow trap guards")
            && !multi[1].script.contains("(assert (not (and "),
        "clause 2 must not inherit clause 1 trap guards:\n{}",
        multi[1].script
    );
    Ok(())
}

#[test]
fn smt2_div_rem_and_shift_emit_trap_guards_in_ensures_and_requires() -> Result<(), String> {
    let src = "\
pub fn bad_div_ens(x: U8, y: U8) -> U8 ! {} ensures ((x / y) == 255) || (y != 0) {
    0
}

pub fn bad_shl_ens(x: U8, s: U8) -> U8 ! {} ensures ((x << s) == 0) || (s < 8) {
    0
}
";
    let report = emit_source_smt2("div_shift_guards.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let div_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bad_div_ens" && o.kind == ObligationKind::Ensures)
        .ok_or("missing bad_div_ens Ensures")?;
    assert_valid_smt2(&div_obl.script);
    assert!(
        div_obl.script.contains("(assert (not (and ") && div_obl.script.contains("(distinct "),
        "bad_div_ens must conjoin divisor guard inside (not (and ...)):\n{}",
        div_obl.script
    );
    assert!(
        !div_obl.script.contains("; No-overflow trap guards"),
        "bad_div_ens must not emit ensures trap guard as body guard:\n{}",
        div_obl.script
    );

    let shl_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bad_shl_ens" && o.kind == ObligationKind::Ensures)
        .ok_or("missing bad_shl_ens Ensures")?;
    assert_valid_smt2(&shl_obl.script);
    assert!(
        shl_obl.script.contains("(assert (not (and ") && shl_obl.script.contains("(bvult "),
        "bad_shl_ens must conjoin shift-range guard inside (not (and ...)):\n{}",
        shl_obl.script
    );
    assert!(
        !shl_obl.script.contains("; No-overflow trap guards"),
        "bad_shl_ens must not emit ensures trap guard as body guard:\n{}",
        shl_obl.script
    );
    Ok(())
}

#[test]
fn smt2_index_field_and_handle_emit_bounds_and_subexpr_trap_guards() -> Result<(), String> {
    let src = "\
pub struct BoxU8 {
    x: U8,
}

pub fn bad_idx_ovf_ens(a: [U8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (a[x + 1] == 0) || true {
    0
}

pub fn bad_field_idx_ovf_ens(s: [BoxU8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (s[x + 1].x == 0) || true {
    0
}
";
    let report = emit_source_smt2(
        "index_field_guards.sn",
        src,
        TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["bad_idx_ovf_ens", "bad_field_idx_ovf_ens"] {
        let obl = report
            .obligations
            .iter()
            .find(|o| o.fn_name == name && o.kind == ObligationKind::Ensures)
            .ok_or_else(|| format!("missing {name} Ensures"))?;
        assert_valid_smt2(&obl.script);
        assert!(
            obl.script.contains("(assert (not (and ")
                && obl.script.contains("(bvuge (bvadd ")
                && obl.script.contains("(bvult "),
            "{name} must conjoin both overflow and bounds guards inside (not (and ...)):\n{}",
            obl.script
        );
        assert!(
            !obl.script.contains("; No-overflow trap guards"),
            "{name} must not emit ensures trap guard as body guard:\n{}",
            obl.script
        );
    }
    Ok(())
}

#[test]
fn emit_smt2_shortcircuit_opaque_if_and_no_dup_decls() -> Result<(), String> {
    let src = "\
fn coin(x: U8) -> Bool ! {} {
    x == 0
}

pub fn expr_stmt_and_always_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    (x == 255) && ((x + 1) > 0)
    1
}

pub fn if_opaque_cond_both_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if coin(x) {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn mut_in_trapping_if(cond: Bool, x: U8) -> U8 ! {} requires x < 255 ensures result <= 255 {
    let y: U8 = x
    if cond {
        y = x + 1
    } else {
        y = 0
    }
    y
}
";
    let report = emit_source_smt2(
        "shortcircuit_opaque_if.sn",
        src,
        TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("check failed: {d:?}"))?;

    let and_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "expr_stmt_and_always_trap" && o.kind == ObligationKind::Ensures)
        .ok_or("missing expr_stmt_and_always_trap Ensures")?;
    assert_valid_smt2(&and_obl.script);
    assert!(
        and_obl.script.contains("; No-overflow trap guards")
            && and_obl.script.contains("(=> (= x (_ bv255 8))"),
        "expr_stmt_and_always_trap must emit conditioned trap guard:\n{}",
        and_obl.script
    );

    let if_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "if_opaque_cond_both_trap" && o.kind == ObligationKind::Ensures)
        .ok_or("missing if_opaque_cond_both_trap Ensures")?;
    assert_valid_smt2(&if_obl.script);
    assert!(
        if_obl.script.contains("; No-overflow trap guards")
            && if_obl.script.contains("(assert (or "),
        "if_opaque_cond_both_trap must emit disjoined branch trap guards:\n{}",
        if_obl.script
    );

    let mut_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "mut_in_trapping_if")
        .ok_or("missing mut_in_trapping_if obligation")?;
    assert_valid_smt2(&mut_obl.script);
    let mut seen_decls = std::collections::BTreeSet::new();
    for line in mut_obl.script.lines() {
        if line.starts_with("(declare-const ") {
            assert!(
                seen_decls.insert(line),
                "duplicate declare-const `{line}` in:\n{}",
                mut_obl.script
            );
        }
    }
    Ok(())
}

#[test]
fn emit_smt2_while_break_havoc_and_match_no_dup_decls() -> Result<(), String> {
    let src = "\
pub fn buggy_while_break_div_zero(x: U8) -> U8 ! {} requires x == 0 {
    let y: U8 = x
    while (y + 1) < 5 {
        y = 255
        break
    }
    100 / (255 - y)
}

pub fn mut_in_trapping_match(o: Option<U8>, flag: Bool, x: U8) -> U8 ! {} requires x < 255 ensures result <= 255 {
    let y: U8 = x
    let _z: U8 = match o {
        Some(_) => if flag {
            y = 1
            x + 1
        } else {
            y = 1
            x + 1
        },
        None => if flag {
            y = 2
            x + 1
        } else {
            y = 2
            x + 1
        },
    }
    y
}
";
    let report = emit_source_smt2("while_break_match.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let div_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "buggy_while_break_div_zero" && o.kind == ObligationKind::DivZero)
        .ok_or("missing buggy_while_break_div_zero DivZero")?;
    assert_valid_smt2(&div_obl.script);
    assert!(
        div_obl
            .script
            .contains("(= (bvsub (_ bv255 8) y__v1) (_ bv0 8))")
            || div_obl
                .script
                .contains("(= (bvsub (_ bv255 8) y__v2) (_ bv0 8))"),
        "post-loop DivZero must reference re-havoced y:\n{}",
        div_obl.script
    );

    let match_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "mut_in_trapping_match")
        .ok_or("missing mut_in_trapping_match obligation")?;
    assert_valid_smt2(&match_obl.script);
    let mut seen_decls = std::collections::BTreeSet::new();
    for line in match_obl.script.lines() {
        if line.starts_with("(declare-const ") {
            assert!(
                seen_decls.insert(line),
                "duplicate declare-const `{line}` in:\n{}",
                match_obl.script
            );
        }
    }
    Ok(())
}

#[test]
fn emit_smt2_index_assign_guards_and_if_lit_wrap_width() -> Result<(), String> {
    let src = "\
pub fn idx_assign_guards(a: &mut [U8; 4], i: U32, d: U8) -> U8 ! {} ensures (result & 1) == 1 {
    a[i] /= d
    1
}

pub fn if_lit_wrap_u8(c: Bool, x: U8) -> U64 ! {} requires x == 255 ensures result == 256 {
    wrap_add(x, if c { 1 } else { 1 })
}
";
    let report = emit_source_smt2("idx_assign_if_lit.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let ens_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "idx_assign_guards" && o.kind == ObligationKind::Ensures)
        .ok_or("missing idx_assign_guards Ensures")?;
    assert_valid_smt2(&ens_obl.script);
    assert!(
        ens_obl.script.contains("(bvult i (_ bv4 32))"),
        "IndexAssign must emit bounds trap guard:\n{}",
        ens_obl.script
    );
    assert!(
        ens_obl.script.contains("(distinct d (_ bv0 8))"),
        "IndexAssign /= must emit div-by-zero trap guard:\n{}",
        ens_obl.script
    );

    let wrap_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "if_lit_wrap_u8" && o.kind == ObligationKind::Ensures)
        .ok_or("missing if_lit_wrap_u8 Ensures")?;
    assert_valid_smt2(&wrap_obl.script);
    assert!(
        wrap_obl
            .script
            .contains("(bvadd x ((_ extract 7 0) (ite c (_ bv1 64) (_ bv1 64))))")
            || wrap_obl.script.contains("(bvadd x (_ bv1 8))"),
        "wrap_add with literal-only if must use 8-bit bvadd:\n{}",
        wrap_obl.script
    );
    Ok(())
}

#[test]
fn emit_smt2_conjunctive_plain_requires_with_opaque_call() -> Result<(), String> {
    let src = "\
pub fn conj_req_opaque(x: U64, y: U64, h: Handle<U64>) -> U64 ! {} requires ((x ^ 1) == x) && (h == h) && (y > 0) {
    10 / y
}
";
    let report = emit_source_smt2("conj_req_opaque.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let div_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "conj_req_opaque" && o.kind == ObligationKind::DivZero)
        .ok_or("missing conj_req_opaque DivZero")?;
    assert_valid_smt2(&div_obl.script);
    assert!(
        div_obl.script.contains("(bvxor x (_ bv1 64))"),
        "encodable conjunct ((x ^ 1) == x) must be asserted:\n{}",
        div_obl.script
    );
    assert!(
        div_obl.script.contains("(bvugt y (_ bv0 64))"),
        "encodable conjunct (y > 0) must be asserted:\n{}",
        div_obl.script
    );
    Ok(())
}

#[test]
fn emit_smt2_bitnot_signed_lit_and_narrow_for_range_guards() -> Result<(), String> {
    let src = "\
pub fn bitnot_neg_lit_cmp() -> Bool ! {} ensures result == false {
    (~(-0)) < 0
}

pub fn for_u8_end_255_oob(a: [U64; 50], x: U8) -> U64 ! {} requires x == 0 {
    for i in x..255 {
        let _v: U64 = a[i]
    }
    0
}
";
    let report = emit_source_smt2(
        "bitnot_forrange_guards.sn",
        src,
        TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("check failed: {d:?}"))?;

    let bitnot_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "bitnot_neg_lit_cmp" && o.kind == ObligationKind::Ensures)
        .ok_or("missing bitnot_neg_lit_cmp Ensures")?;
    assert_valid_smt2(&bitnot_obl.script);
    assert!(
        bitnot_obl.script.contains("(bvslt (bvnot "),
        "~(-0) < 0 must emit signed bvslt:\n{}",
        bitnot_obl.script
    );

    let for_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "for_u8_end_255_oob" && o.kind == ObligationKind::Bounds)
        .ok_or("missing for_u8_end_255_oob Bounds")?;
    assert_valid_smt2(&for_obl.script);
    assert!(
        for_obl
            .script
            .contains("(bvult ((_ zero_extend 56) x) (_ bv255 64))")
            && for_obl.script.contains("(bvule (_ bv255 64) (_ bv256 64))"),
        "narrow for-range must emit 64-bit entry check and wrap guard:\n{}",
        for_obl.script
    );
    Ok(())
}

#[test]
fn emit_smt2_trapping_module_const_records_skipped_and_trap_guard() -> Result<(), String> {
    let src = "\
const A_200: U8 = 200
const BOOM_ADD: U8 = A_200 + 100

pub fn const_add_ovf() -> U8 ! {} ensures result == 1 {
    let _x: U8 = BOOM_ADD
    1
}
";
    let report = emit_source_smt2("const_trap_guard.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    assert!(
        report.skipped_unsupported_obligations > 0,
        "trapping module const must increment skipped_unsupported_obligations: {report:#?}"
    );
    let ens_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "const_add_ovf" && o.kind == ObligationKind::Ensures)
        .ok_or("missing const_add_ovf Ensures")?;
    assert_valid_smt2(&ens_obl.script);
    assert!(
        ens_obl.script.contains("(assert false)"),
        "definitely trapping module const must emit (assert false) trap guard:\n{}",
        ens_obl.script
    );
    Ok(())
}

#[test]
fn emit_smt2_wide_operand_narrow_arith_and_const_arr_guards() -> Result<(), String> {
    let src = "\
const BOOM_ARR: [U8; 2] = [1 / 0, 2]

pub fn wide_i8_add(y: I8) -> I8 ! {} requires y == 0 ensures result == 0 {
    ((~0) << 8) + y
}

pub fn wide_i8_div(y: I8) -> I8 ! {} requires y == -1 {
    ((~0) << 8) / y
}

pub fn const_arr_ens() -> U8 ! {} ensures (BOOM_ARR[0] == 0) || true {
    0
}
";
    let report = emit_source_smt2("wide_arith_guards.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;

    let add_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "wide_i8_add" && o.kind == ObligationKind::Ensures)
        .ok_or("missing wide_i8_add Ensures")?;
    assert_valid_smt2(&add_obl.script);
    assert!(
        add_obl.script.contains("bvadd") && add_obl.script.contains("(_ bv127 64)"),
        "wide I8 add must promote to 64-bit bvadd with narrow fit guard:\n{}",
        add_obl.script
    );

    let div_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "wide_i8_div" && o.kind == ObligationKind::DivZero)
        .ok_or("missing wide_i8_div DivZero")?;
    assert_valid_smt2(&div_obl.script);
    assert!(
        div_obl.script.contains("bvsdiv") && div_obl.script.contains("(bvsgt (bvsdiv "),
        "wide I8 div must check 64-bit bvsdiv > 127:\n{}",
        div_obl.script
    );

    let arr_obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "const_arr_ens" && o.kind == ObligationKind::Ensures)
        .ok_or("missing const_arr_ens Ensures")?;
    assert_valid_smt2(&arr_obl.script);
    assert!(
        arr_obl.script.contains("(not (and (and false ")
            || arr_obl.script.contains("(not (and false "),
        "trapping const array access in ensures must emit false trap guard:\n{}",
        arr_obl.script
    );
    Ok(())
}

#[test]
fn v2_smt2_for_var_neg_i64_min_emits_distinct_guard() -> Result<(), String> {
    let src = "\
pub fn for_neg_i64_min() -> I64 ! {} ensures result == 0 {
    for i in (-9223372036854775808)..(-9223372036854775807) {
        if (-i) < 0 {
            return 0
        }
    }
    1
}
";
    let report = emit_source_smt2("for_neg_min.sn", src, TargetProfile::default(), false)
        .map_err(|d| format!("check failed: {d:?}"))?;
    let obl = report
        .obligations
        .iter()
        .find(|o| o.fn_name == "for_neg_i64_min" && o.kind == ObligationKind::Ensures)
        .ok_or("missing for_neg_i64_min Ensures")?;
    assert_valid_smt2(&obl.script);
    assert!(
        obl.script.contains("(distinct") && obl.script.contains("(_ bv9223372036854775808 64)"),
        "for-var unary negation must emit signed MIN trap guard:\n{}",
        obl.script
    );
    Ok(())
}
