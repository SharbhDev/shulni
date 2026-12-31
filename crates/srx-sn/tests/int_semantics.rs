//! Integer semantics conformance (`specs/sn.md`, Integer Semantics, `SN-P04`).
//!
//! * `+`, `-`, `*`, and unary `-` trap on overflow at the declared width of the
//!   operands in `Backend Tier 1` (ISO C11) and `Backend Tier 2` (`wasm32`).
//! * `wrap_add`, `wrap_sub`, and `wrap_mul` compute modular results.
//! * Lossy implicit integer conversions fail with `IR_INT_NARROW`.
//! * Implicit integer-to-float conversions must be exact (`IR_INT_TO_FLOAT`).
//! * `@no_trap` rejects unproved `+`, `-`, and `*` (`SN_NO_TRAP_VIOLATION`).

use srx_sn::c11::{self, C11Options};
use srx_sn::check_source;
use srx_sn::wasm::{self, WasmOptions};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn codes(src: &str) -> Vec<String> {
    match check_source("t.sn", src) {
        Ok(_) => Vec::new(),
        Err(diags) => diags.into_iter().map(|d| d.code).collect(),
    }
}

fn one_fn(sig: &str, body: &str) -> String {
    format!("pub fn f({sig} ! {{}} {{\n    {body}\n}}\n")
}

#[test]
fn lossy_implicit_int_conversions_are_errors() {
    for (sig, body) in [
        ("b: U64) -> U8", "let x: U8 = b\n    x"),
        ("b: I32) -> U32", "b"),
        ("b: U32) -> I32", "b"),
        ("b: I64) -> U64", "b"),
        ("b: U64) -> I64", "b"),
        ("b: I16) -> I8", "b"),
        ("b: U16) -> U8", "b"),
        ("b: I8) -> U64", "b"),
    ] {
        let src = one_fn(sig, body);
        assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
    }
}

#[test]
fn every_implicit_int_pair_follows_the_lossless_rule() {
    const TYS: [(&str, i128, i128); 8] = [
        ("U8", 0, 0xFF),
        ("U16", 0, 0xFFFF),
        ("U32", 0, 0xFFFF_FFFF),
        ("U64", 0, 0xFFFF_FFFF_FFFF_FFFF),
        ("I8", -0x80, 0x7F),
        ("I16", -0x8000, 0x7FFF),
        ("I32", -0x8000_0000, 0x7FFF_FFFF),
        ("I64", -0x8000_0000_0000_0000, 0x7FFF_FFFF_FFFF_FFFF),
    ];
    for (from, flo, fhi) in TYS {
        for (to, tlo, thi) in TYS {
            let src = one_fn(&format!("b: {from}) -> {to}"), "b");
            let lossless = tlo <= flo && fhi <= thi;
            let want: &[&str] = if lossless { &[] } else { &["IR_INT_NARROW"] };
            assert_eq!(codes(&src), want, "{from} -> {to}");
        }
    }
}

#[test]
fn lossless_implicit_int_widening_is_allowed() {
    for (sig, body) in [
        ("b: U8) -> U64", "b"),
        ("b: U8) -> I16", "b"),
        ("b: U16) -> I32", "b"),
        ("b: U32) -> I64", "b"),
        ("b: I8) -> I64", "b"),
        ("b: I32) -> I64", "b"),
        ("b: U32) -> U64", "let x: U64 = b\n    x"),
    ] {
        let src = one_fn(sig, body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

#[test]
fn mixed_signedness_operand_without_common_type_is_an_error() {
    let src = one_fn("a: U64, b: I64) -> I64", "a + b");
    assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
    let ok = one_fn("a: U32, b: I32) -> I64", "a + b");
    assert!(codes(&ok).is_empty(), "{ok}: {:?}", codes(&ok));
}

#[test]
fn unary_minus_on_unsigned_is_an_error() {
    let src = one_fn("a: U32) -> I64", "-a");
    assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
}

#[test]
fn implicit_int_to_float_must_be_exact() {
    for (sig, body) in [
        ("b: U8) -> F32", "b"),
        ("b: I16) -> F32", "b"),
        ("b: U32) -> F64", "b"),
        ("b: I32) -> F64", "b"),
        ("x: F64) -> F64", "x * 2"),
        ("x: F32, b: U16) -> F32", "x + b"),
    ] {
        let src = one_fn(sig, body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
    for (sig, body) in [
        ("b: U32) -> F32", "b"),
        ("b: I32) -> F32", "b"),
        ("b: U64) -> F64", "b"),
        ("b: I64) -> F64", "b"),
        ("x: F64, b: U64) -> F64", "x + b"),
    ] {
        let src = one_fn(sig, body);
        assert_eq!(codes(&src), ["IR_INT_TO_FLOAT"], "{src}");
    }
    let explicit = one_fn("b: U64) -> F64", "as_f64(b)");
    assert!(codes(&explicit).is_empty(), "{:?}", codes(&explicit));
}

#[test]
fn explicit_conversion_builtins_check() {
    for (sig, body) in [
        ("b: U64) -> U8", "as_u8_wrap(b)"),
        ("b: I64) -> U64", "as_u64_wrap(b)"),
        (
            "b: U64) -> U8",
            "match try_u8(b) {\n        Some(v) => v,\n        None => 0,\n    }",
        ),
        ("b: U8, c: U8) -> U8", "wrap_add(b, c)"),
        ("b: I16, c: I16) -> I16", "wrap_mul(b, c)"),
        ("b: U32) -> U32", "wrap_sub(b, 1)"),
    ] {
        let src = one_fn(sig, body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

#[test]
fn no_trap_rejects_unproved_arithmetic() {
    for body in ["a + b", "a - b", "a * b"] {
        let src = format!("@no_trap\npub fn f(a: U64, b: U64) -> U64 ! {{}} {{\n    {body}\n}}\n");
        assert_eq!(codes(&src), ["SN_NO_TRAP_VIOLATION"], "{src}");
    }
    // A guard stops proving its fact after the guarded value changes.
    for (head, body) in [
        (
            "(a: U32) -> U32 ! {}",
            "let x: U32 = a\n    if x >= 256 {\n        return 0\n    }\n    x = a\n    256 - x",
        ),
        (
            "(n: U32) -> U32 ! {}",
            "let i: U32 = 0\n    while i < n {\n        i += 1\n        i += 1\n    }\n    i",
        ),
        ("(a: I32) -> I32 ! {}", "-a"),
        ("(a: U64) -> U64 ! {}", "let x: U64 = a\n    x += 1\n    x"),
    ] {
        let src = format!("@no_trap\npub fn f{head} {{\n    {body}\n}}\n");
        assert_eq!(codes(&src), ["SN_NO_TRAP_VIOLATION"], "{src}");
    }
    for (head, body) in [
        ("(a: U64, b: U64) -> U64 ! {}", "wrap_add(a, b)"),
        ("(a: U64, b: U64) -> U64 ! {}", "wrap_mul(a, b)"),
        (
            "(a: U64, b: U64) -> U64 ! {} requires a <= 18446744073709551615 - b else 0",
            "a + b",
        ),
        (
            "(a: U64, b: U64) -> U64 ! {} requires a >= b else 0",
            "a - b",
        ),
        (
            "(a: U64, b: U64) -> U64 ! {} requires a < 4096 else 0 requires b < 4096 else 0",
            "a * b + a",
        ),
        ("(a: U8, b: U8) -> U16 ! {}", "let x: U16 = a\n    x + b"),
        ("(a: U64) -> U64 ! {}", "(a & 255) + 1"),
        ("(a: U64) -> U64 ! {}", "(a >> 8) * 255"),
        (
            "(a: U32, b: U32) -> U32 ! {}",
            "if a > b {\n        a - b\n    } else {\n        b - a\n    }",
        ),
        (
            "(a: U32) -> U32 ! {}",
            "if a >= 256 {\n        return 0\n    }\n    256 - a",
        ),
        (
            "(n: U32) -> U32 ! {}",
            "let i: U32 = 0\n    while i < n {\n        i += 1\n    }\n    i",
        ),
    ] {
        let src = format!("@no_trap\npub fn f{head} {{\n    {body}\n}}\n");
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

const INT_TYS: [(&str, &str, i128, i128); 8] = [
    ("u8", "U8", 0, u8::MAX as i128),
    ("u16", "U16", 0, u16::MAX as i128),
    ("u32", "U32", 0, u32::MAX as i128),
    ("u64", "U64", 0, u64::MAX as i128),
    ("i8", "I8", i8::MIN as i128, i8::MAX as i128),
    ("i16", "I16", i16::MIN as i128, i16::MAX as i128),
    ("i32", "I32", i32::MIN as i128, i32::MAX as i128),
    ("i64", "I64", i64::MIN as i128, i64::MAX as i128),
];

fn arith_module() -> String {
    let mut src = String::new();
    for (t, ty, lo, _) in INT_TYS {
        for (name, body) in [
            ("add", "a + b"),
            ("sub", "a - b"),
            ("mul", "a * b"),
            ("wadd", "wrap_add(a, b)"),
            ("wsub", "wrap_sub(a, b)"),
            ("wmul", "wrap_mul(a, b)"),
        ] {
            let _ = writeln!(
                src,
                "pub fn {name}_{t}(a: {ty}, b: {ty}) -> {ty} ! {{}} {{\n    {body}\n}}"
            );
        }
        let _ = writeln!(
            src,
            "pub fn cadd_{t}(a: {ty}, b: {ty}) -> {ty} ! {{}} {{\n    let x: {ty} = a\n    x += b\n    x\n}}"
        );
        // Literal operands, and a site that the range prover shows in range.
        let _ = writeln!(
            src,
            "pub fn cinc_{t}(a: {ty}) -> {ty} ! {{}} {{\n    let x: {ty} = a\n    x += 1\n    x\n}}"
        );
        let _ = writeln!(
            src,
            "pub fn mul3_{t}(a: {ty}) -> {ty} ! {{}} {{\n    a * 3\n}}"
        );
        let _ = writeln!(
            src,
            "pub fn masked_{t}(a: {ty}) -> {ty} ! {{}} {{\n    let m: {ty} = a & 15\n    m + 100\n}}"
        );
        if lo < 0 {
            let _ = writeln!(src, "pub fn neg_{t}(a: {ty}) -> {ty} ! {{}} {{\n    -a\n}}");
        }
    }
    src
}

/// `(function, type index, args, expected result or `None` for a trap)`.
fn arith_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let mut cases = Vec::new();
    for (ti, (t, _, lo, hi)) in INT_TYS.iter().enumerate() {
        let (lo, hi) = (*lo, *hi);
        let bits = if lo < 0 { 0 } else { hi.count_ones() };
        let mut c = |f: &str, args: &[i128], want: Option<i128>| {
            cases.push((format!("{f}_{t}"), ti, args.to_vec(), want));
        };
        c("add", &[hi - 1, 1], Some(hi));
        c("add", &[hi, 1], None);
        c("cadd", &[hi, 1], None);
        c("cadd", &[hi - 2, 2], Some(hi));
        c("cinc", &[hi], None);
        c("cinc", &[hi - 1], Some(hi));
        c("mul3", &[hi], None);
        c("mul3", &[5], Some(15));
        c("masked", &[hi], Some(115));
        c("masked", &[lo], Some(100));
        c("sub", &[lo, 1], None);
        c("sub", &[lo + 5, 3], Some(lo + 2));
        c("mul", &[hi, 2], None);
        c("mul", &[2, 3], Some(6));
        c("wadd", &[hi, 1], Some(lo));
        c("wsub", &[lo, 1], Some(hi));
        if lo < 0 {
            c("add", &[lo, -1], None);
            c("sub", &[hi, -1], None);
            c("mul", &[lo, -1], None);
            c("mul", &[-3, 4], Some(-12));
            c("neg", &[lo], None);
            c("neg", &[5], Some(-5));
            c("wmul", &[lo, -1], Some(lo));
        } else {
            let _ = bits;
            c("wmul", &[hi, 2], Some(hi - 1));
        }
    }
    cases
}

fn c_lit(t: &str, v: i128) -> String {
    match t {
        "u64" => format!("{v}ull"),
        "i64" if v == i128::from(i64::MIN) => "(-9223372036854775807LL - 1LL)".to_owned(),
        "i64" => format!("{v}ll"),
        "i32" if v == i128::from(i32::MIN) => "(-2147483647 - 1)".to_owned(),
        _ => format!("{v}"),
    }
}

fn js_lit(t: &str, v: i128) -> String {
    if t.ends_with("64") {
        format!("{v}n")
    } else {
        format!("{v}")
    }
}

fn js_norm(t: &str) -> &'static str {
    match t {
        "u64" => "BigInt.asUintN(64, BigInt(r))",
        "u32" => "BigInt(r >>> 0)",
        _ => "BigInt(r)",
    }
}

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run_c(dir: &Path, abi: &Path, sources: &[&Path]) -> Result<Option<PathBuf>, String> {
    let Some(tc) = srx_sn::cc_driver::CcToolchain::detect().ok().flatten() else {
        return Ok(None);
    };
    let bin = dir.join(format!("arith{}", tc.exe_suffix()));
    let ubsan = tc.driver != srx_sn::cc_driver::CcDriver::MsvcCl && !cfg!(windows);
    let extra: &[&str] = if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        &["/wd4702"]
    } else {
        &[]
    };
    let opts = srx_sn::cc_driver::CompileOpts {
        opt: "-O2",
        san: if ubsan {
            srx_sn::cc_driver::SanMode::Ubsan
        } else {
            srx_sn::cc_driver::SanMode::None
        },
        extra_flags: extra,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.build_command(&[abi], sources, &bin, &opts)?;
    cmd.current_dir(dir);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "C11 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(Some(bin))
}

/// Arm tails are typed in the arm scope (`if`/`match` result types).
const ARM_MODULE: &str = "\
pub fn block_arm(c: Bool, x: U8) -> U8 ! {} {
    let y = if c {
        let t = x
        t
    } else {
        x
    }
    y += 1
    y
}
pub fn arith_arm(c: Bool, x: U8) -> U8 ! {} {
    let y = if c { x + 0 } else { x }
    y += 1
    y
}
pub fn literal_arm(c: Bool, x: U8) -> U8 ! {} {
    let y = if c { 7 } else { x }
    y += 1
    y
}
pub fn match_block(o: Option<U8>) -> U8 ! {} {
    let y = match o {
        Some(v) => if true {
            let t = v
            t
        } else {
            v
        },
        None => 0,
    }
    y += 1
    y
}
pub fn literal_first(o: Option<U8>) -> U8 ! {} {
    let y = match o {
        None => 0,
        Some(v) => v,
    }
    y += 1
    y
}
pub fn nested(c: Bool, x: U8) -> U8 ! {} {
    let y = if c {
        let a = x
        let b = if c {
            let t = a
            t
        } else {
            a
        }
        b
    } else {
        0
    }
    y += 1
    y
}
pub fn mask_arm(c: Bool, x: U8) -> U8 ! {} {
    let y = if c { x & 255 } else { x }
    y += 1
    y
}
pub fn shift_arm(c: Bool, x: U8) -> U8 ! {} {
    let y = if c { x << 4 } else { x }
    if y == 0 { 1 } else { 0 }
}
pub fn e_block(x: U8) -> U8 ! {} {
    block_arm(true, x)
}
pub fn e_arith(x: U8) -> U8 ! {} {
    arith_arm(true, x)
}
pub fn e_literal(x: U8) -> U8 ! {} {
    literal_arm(false, x)
}
pub fn e_literal_taken(x: U8) -> U8 ! {} {
    literal_arm(true, x)
}
pub fn e_match(x: U8) -> U8 ! {} {
    match_block(Some(x))
}
pub fn e_literal_first(x: U8) -> U8 ! {} {
    literal_first(Some(x))
}
pub fn e_nested(x: U8) -> U8 ! {} {
    nested(true, x)
}
pub fn e_mask(x: U8) -> U8 ! {} {
    mask_arm(true, x)
}
pub fn e_shift(x: U8) -> U8 ! {} {
    shift_arm(true, x)
}
pub fn e_signed(x: I8) -> I8 ! {} {
    let c = x > 0
    let y = if c { x } else { x }
    y += 1
    y
}
pub fn e_signed_neg(x: I8) -> I8 ! {} {
    let y = if x > 0 { -1 } else { x }
    y -= 1
    y
}
pub fn e_wider_arm(x: U8) -> U8 ! {} {
    let w: U16 = 7
    let y = if x > 0 { x } else { w }
    y += 1
    if y == 256 { 1 } else { 0 }
}
pub fn shadow(c: Bool, t: U8, w: U64) -> U64 ! {} {
    let y = if c {
        let t: U64 = w
        t
    } else {
        let t: U64 = w
        t
    }
    y += 1
    y
}
pub fn e_shadow(x: U64) -> U64 ! {} {
    shadow(true, 1, x)
}
pub fn signed_block(x: I64) -> Bool ! {} {
    let y = if true {
        let v: I64 = x
        v
    } else {
        let v: I64 = x
        v
    }
    y < 0
}
pub fn e_signed_block(x: I64) -> I64 ! {} {
    if signed_block(x) { 1 } else { 0 }
}
pub struct P {
    b: U8,
}
pub fn e_struct(x: U8) -> U8 ! {} {
    let y = if x > 0 {
        let t = P { b: x }
        t
    } else {
        P { b: 2 }
    }
    y.b
}
pub fn e_option(x: U8) -> U8 ! {} {
    let y = if x > 0 { Some(x) } else { None }
    match y {
        Some(v) => v,
        None => 9,
    }
}
pub fn e_result(x: U8) -> U8 ! {} {
    let y = if x > 0 {
        let t = x
        Ok(t)
    } else {
        Err(3)
    }
    match y {
        Ok(v) => v,
        Err(e) => 7,
    }
}
pub fn e_array(x: U8) -> U8 ! {} {
    let a = if x > 0 {
        let t = [x, x]
        t
    } else {
        [x, 9]
    }
    a[1]
}
pub fn e_bool(x: U8) -> U8 ! {} {
    let b = if x > 0 {
        let t = x > 3
        t
    } else {
        false
    }
    if b { 1 } else { 0 }
}
";

fn arm_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let ty = |name: &str| INT_TYS.iter().position(|t| t.0 == name).unwrap_or(0);
    let (u8t, i8t, u64t, i64t) = (ty("u8"), ty("i8"), ty("u64"), ty("i64"));
    let mut cases = Vec::new();
    let mut c = |f: &str, t: usize, arg: i128, want: Option<i128>| {
        cases.push((f.to_owned(), t, vec![arg], want));
    };
    for f in [
        "e_block",
        "e_arith",
        "e_literal",
        "e_match",
        "e_literal_first",
        "e_nested",
        "e_mask",
    ] {
        c(f, u8t, 255, None);
        c(f, u8t, 40, Some(41));
    }
    c("e_literal_taken", u8t, 255, Some(8));
    c("e_shift", u8t, 16, Some(1));
    c("e_shift", u8t, 1, Some(0));
    c("e_signed", i8t, 127, None);
    c("e_signed", i8t, -5, Some(-4));
    c("e_signed_neg", i8t, -128, None);
    c("e_signed_neg", i8t, 5, Some(-2));
    // Two typed arms compute in the wider type, in either order.
    c("e_wider_arm", u8t, 255, Some(1));
    c("e_shadow", u64t, u64::MAX.into(), None);
    c("e_shadow", u64t, 300, Some(301));
    c("e_signed_block", i64t, -3, Some(1));
    c("e_signed_block", i64t, 3, Some(0));
    // Composite and `Bool` arm values use the same arm scope.
    for (f, zero, five) in [
        ("e_struct", 2, 5),
        ("e_option", 9, 5),
        ("e_result", 7, 5),
        ("e_array", 9, 5),
        ("e_bool", 0, 1),
    ] {
        c(f, u8t, 0, Some(zero));
        c(f, u8t, 5, Some(five));
    }
    cases
}

/// `&`, `|`, `^`, `<<`, `>>`, and `~` results have the checked width.
const BIT_MODULE: &str = "\
pub fn and_inc(x: U8) -> U8 ! {} {
    let y = x & 255
    y += 1
    y
}
pub fn literal_and_inc(x: U8) -> U8 ! {} {
    let y = 255 & x
    y += 1
    y
}
pub fn and_add(x: U8) -> U8 ! {} {
    (x & 255) + 1
}
pub fn or_inc(x: U8) -> U8 ! {} {
    let y = x | 0
    y += 1
    y
}
pub fn shr_inc(x: U8) -> U8 ! {} {
    let y = x >> 0
    y += 1
    y
}
pub fn xor_mul(x: U8) -> U8 ! {} {
    (x ^ 0) * 2
}
pub fn not_val(x: U8) -> U8 ! {} {
    ~x
}
pub fn not_cmp(x: U8) -> U8 ! {} {
    let y = ~x
    if y == 250 { 1 } else { 0 }
}
pub fn not_inc(x: U8) -> U8 ! {} {
    let y = ~x
    y += 1
    y
}
pub fn shl_cmp(x: U8) -> U8 ! {} {
    if (x << 4) == 0 { 1 } else { 0 }
}
pub fn shl_inc(x: U8) -> U8 ! {} {
    let y = x << 1
    y += 1
    y
}
pub fn shl_shr(x: U8) -> U8 ! {} {
    ((x & 255) << 4) >> 4
}
pub fn widen_u64(v: U64) -> U64 ! {} {
    v
}
pub fn shl_arg(x: U8) -> U8 ! {} {
    if widen_u64(x << 4) == 0 { 1 } else { 0 }
}
pub fn shl_count(x: U8) -> U8 ! {} {
    let y = x & 255
    y << 8
}
pub fn not_u16(x: U16) -> U16 ! {} {
    ~x
}
pub fn or_inc_u32(x: U32) -> U32 ! {} {
    let y = x | 0
    y += 1
    y
}
pub fn shl_u32(x: U32) -> U32 ! {} {
    let y = x << 31
    y += 1
    y
}
pub fn not_u64(x: U64) -> U64 ! {} {
    ~x
}
pub fn top_bit(x: U64) -> U64 ! {} {
    x << 63
}
pub fn not_i8(x: I8) -> I8 ! {} {
    let y = ~x
    y += 1
    y
}
pub fn not_i8_cmp(x: I8) -> I8 ! {} {
    if ~x < 0 { 1 } else { 0 }
}
pub fn and_i8(x: I8) -> I8 ! {} {
    let y = x & -1
    y += 1
    y
}
pub fn shl_i8(x: I8) -> I8 ! {} {
    let y = x << 1
    y -= 1
    y
}
pub fn xor_i32(x: I32) -> I32 ! {} {
    let y = x ^ 0
    y += 1
    y
}
pub fn mixed_width(x: U8) -> U16 ! {} {
    let w: U16 = 511
    let y = x | w
    y += 1
    y
}
pub fn not_five(x: U8) -> U8 ! {} {
    let y: U8 = ~5
    y
}
pub fn not_five_tail(x: U8) -> U8 ! {} {
    ~5
}
pub fn and_not_five(x: U8) -> U8 ! {} {
    x & ~5
}
pub fn typed_xor(x: U8) -> U8 ! {} {
    let z: U8 = 3
    let y = x ^ z
    y += 1
    y
}
pub fn not_mask(x: U8) -> U8 ! {} {
    let y = ~x & x
    y += 255
    y += 1
    y
}
pub fn shl_assign(x: U8) -> U8 ! {} {
    let y = x
    y <<= 4
    y += 16
    y
}
pub fn shl_assign_i8(x: I8) -> I8 ! {} {
    let y = x
    y <<= 1
    y -= 1
    y
}
pub fn align_i8(x: I8) -> I8 ! {} {
    let y = x & ~3
    y -= 4
    y
}
pub fn mask_expr_i8(x: I8) -> I8 ! {} {
    let y = x & ((1 << 3) - 1)
    y += 121
    y
}
pub fn literal_bits(x: U8) -> U64 ! {} {
    let y = 1 << 40
    y
}
";

fn bit_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let ty = |name: &str| INT_TYS.iter().position(|t| t.0 == name).unwrap_or(0);
    let (u8t, u16t, u32t, u64t) = (ty("u8"), ty("u16"), ty("u32"), ty("u64"));
    let (i8t, i32t) = (ty("i8"), ty("i32"));
    let mut cases = Vec::new();
    let mut c = |f: &str, t: usize, arg: i128, want: Option<i128>| {
        cases.push((f.to_owned(), t, vec![arg], want));
    };
    for f in ["and_inc", "literal_and_inc", "and_add", "or_inc", "shr_inc"] {
        c(f, u8t, 255, None);
        c(f, u8t, 40, Some(41));
    }
    c("xor_mul", u8t, 200, None);
    c("xor_mul", u8t, 100, Some(200));
    c("not_val", u8t, 5, Some(250));
    c("not_cmp", u8t, 5, Some(1));
    c("not_inc", u8t, 0, None);
    c("not_inc", u8t, 5, Some(251));
    c("shl_cmp", u8t, 16, Some(1));
    c("shl_cmp", u8t, 1, Some(0));
    c("shl_inc", u8t, 200, Some(145));
    c("shl_shr", u8t, 255, Some(15));
    c("shl_arg", u8t, 16, Some(1));
    c("shl_count", u8t, 1, None);
    c("not_u16", u16t, 0, Some(65535));
    c("or_inc_u32", u32t, u32::MAX.into(), None);
    c("or_inc_u32", u32t, 7, Some(8));
    c("shl_u32", u32t, 3, Some(0x8000_0001));
    c("not_u64", u64t, 0, Some(u64::MAX.into()));
    c("top_bit", u64t, 3, Some(1 << 63));
    c("not_i8", i8t, -128, None);
    c("not_i8", i8t, 127, Some(-127));
    c("not_i8_cmp", i8t, 5, Some(1));
    c("and_i8", i8t, 127, None);
    c("and_i8", i8t, -5, Some(-4));
    c("shl_i8", i8t, -64, None);
    c("shl_i8", i8t, 1, Some(1));
    c("shl_i8", i8t, 65, Some(-127));
    c("xor_i32", i32t, i32::MAX.into(), None);
    c("xor_i32", i32t, -2, Some(-1));
    c("not_five", u8t, 0, Some(250));
    c("not_five_tail", u8t, 0, Some(250));
    c("and_not_five", u8t, 255, Some(250));
    c("typed_xor", u8t, 252, None);
    c("typed_xor", u8t, 1, Some(3));
    c("not_mask", u8t, 9, None);
    c("shl_assign", u8t, 15, None);
    c("shl_assign", u8t, 16, Some(16));
    c("shl_assign_i8", i8t, -64, None);
    c("shl_assign_i8", i8t, 65, Some(-127));
    c("align_i8", i8t, -128, None);
    c("align_i8", i8t, 7, Some(0));
    c("mask_expr_i8", i8t, -1, None);
    c("mask_expr_i8", i8t, 8, Some(121));
    // Two typed operands compute in the wider type, so no bit is lost.
    c("mixed_width", u8t, 0, Some(512));
    c("literal_bits", u8t, 0, Some(1 << 40));
    cases
}

#[test]
fn bitwise_and_shift_results_keep_their_width_on_c11_and_wasm() -> Result<(), String> {
    assert_backends("bit", BIT_MODULE, &bit_cases())
}

/// `/`, `%`, `/=`, and `%=` work at the checked width and trap on `MIN / -1`.
const DIV_MODULE: &str = "\
pub fn div_add(x: U8) -> U8 ! {} {
    (x / 1) + 1
}
pub fn div_inc(x: U8) -> U8 ! {} {
    let y = x / 1
    y += 1
    y
}
pub fn rem_add(x: U8) -> U8 ! {} {
    (x % 255) + 200
}
pub fn div_add_u32(x: U32) -> U32 ! {} {
    (x / 1) + 1
}
pub fn sdiv_inc(x: I8) -> I8 ! {} {
    let y = x / 1
    y += 1
    y
}
pub fn quot_i8(a: I8, b: I8) -> I8 ! {} {
    a / b
}
pub fn mod_i8(a: I8, b: I8) -> I8 ! {} {
    a % b
}
pub fn quot_i16(a: I16, b: I16) -> I16 ! {} {
    a / b
}
pub fn mod_i16(a: I16, b: I16) -> I16 ! {} {
    a % b
}
pub fn quot_i32(a: I32, b: I32) -> I32 ! {} {
    a / b
}
pub fn mod_i32(a: I32, b: I32) -> I32 ! {} {
    a % b
}
pub fn quot_i64(a: I64, b: I64) -> I64 ! {} {
    a / b
}
pub fn mod_i64(a: I64, b: I64) -> I64 ! {} {
    a % b
}
pub fn div_lit(a: I8) -> I8 ! {} {
    a / -1
}
pub fn rem_lit(a: I8) -> I8 ! {} {
    a % -1
}
pub fn rem_wide(a: I8, b: I16) -> I16 ! {} {
    a % b
}
pub fn div_mixed(a: U8, b: I8) -> I16 ! {} {
    a / b
}
pub fn div_assign_i8(a: I8, b: I8) -> I8 ! {} {
    let y = a
    y /= b
    y
}
pub fn rem_assign_i8(a: I8, b: I8) -> I8 ! {} {
    let y = a
    y %= b
    y
}
pub fn div_assign_lit(a: I8) -> I8 ! {} {
    let y = a
    y /= -1
    y
}
pub fn rem_assign_lit(a: I8) -> I8 ! {} {
    let y = a
    y %= -1
    y
}
pub fn div_assign_i16(a: I16, b: I16) -> I16 ! {} {
    let y = a
    y /= b
    y
}
pub fn rem_assign_i32(a: I32, b: I32) -> I32 ! {} {
    let y = a
    y %= b
    y
}
pub fn div_assign_i64(a: I64, b: I64) -> I64 ! {} {
    let y = a
    y /= b
    y
}
pub fn rem_assign_i64(a: I64, b: I64) -> I64 ! {} {
    let y = a
    y %= b
    y
}
pub fn div_assign_wide(a: I8, b: I16) -> I8 ! {} {
    let y = a
    y /= b
    y
}
pub fn rem_assign_wide(a: I8, b: I16) -> I8 ! {} {
    let y = a
    y %= b
    y
}
pub fn div_assign_mixed(a: U8, b: I8) -> U8 ! {} {
    let y = a
    y /= b
    y
}
pub fn rem_assign_mixed(a: U8, b: I8) -> U8 ! {} {
    let y = a
    y %= b
    y
}
pub fn div_assign_u8(a: U8, b: U16) -> U8 ! {} {
    let y = a
    y /= b
    y
}
pub struct Cell {
    v: I8,
}
pub fn div_assign_field(a: I8) -> I8 ! {} {
    let c = Cell { v: a }
    c.v /= -1
    c.v
}
pub fn rem_assign_field(a: I8) -> I8 ! {} {
    let c = Cell { v: a }
    c.v %= -1
    c.v
}
pub fn div_assign_elem(a: I8) -> I8 ! {} {
    let s: [I8; 2] = [a, 1]
    s[0] /= -1
    s[0]
}
pub fn rem_assign_elem(a: I8) -> I8 ! {} {
    let s: [I8; 2] = [a, 1]
    s[0] %= -1
    s[0]
}
";

fn div_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let ty = |name: &str| INT_TYS.iter().position(|t| t.0 == name).unwrap_or(0);
    let (u8t, u32t) = (ty("u8"), ty("u32"));
    let (i8t, i16t, i32t, i64t) = (ty("i8"), ty("i16"), ty("i32"), ty("i64"));
    let mut cases = Vec::new();
    let mut c = |f: &str, t: usize, args: &[i128], want: Option<i128>| {
        cases.push((f.to_owned(), t, args.to_vec(), want));
    };
    for f in ["div_add", "div_inc"] {
        c(f, u8t, &[255], None);
        c(f, u8t, &[40], Some(41));
    }
    c("rem_add", u8t, &[100], None);
    c("rem_add", u8t, &[20], Some(220));
    c("div_add_u32", u32t, &[u32::MAX.into()], None);
    c("div_add_u32", u32t, &[7], Some(8));
    c("sdiv_inc", i8t, &[127], None);
    c("sdiv_inc", i8t, &[-7], Some(-6));
    for (suffix, t, min) in [
        ("i8", i8t, i128::from(i8::MIN)),
        ("i16", i16t, i16::MIN.into()),
        ("i32", i32t, i32::MIN.into()),
        ("i64", i64t, i64::MIN.into()),
    ] {
        let (div, rem) = (format!("quot_{suffix}"), format!("mod_{suffix}"));
        c(&div, t, &[min, -1], None);
        c(&div, t, &[min + 1, -1], Some(-(min + 1)));
        c(&div, t, &[-7, 2], Some(-3));
        c(&div, t, &[1, 0], None);
        c(&rem, t, &[min, -1], None);
        c(&rem, t, &[min + 1, -1], Some(0));
        c(&rem, t, &[-7, 2], Some(-1));
        c(&rem, t, &[1, 0], None);
    }
    c("div_lit", i8t, &[-128], None);
    c("div_lit", i8t, &[-127], Some(127));
    c("rem_lit", i8t, &[-128], None);
    c("rem_lit", i8t, &[-127], Some(0));
    // A `%` of `I8` and `I16` computes in `I16`, where `-128 % -1` does not overflow.
    c("rem_wide", i16t, &[-128, -1], Some(0));
    c("div_mixed", i16t, &[200, -1], Some(-200));
    c("div_assign_i8", i8t, &[-128, -1], None);
    c("div_assign_i8", i8t, &[-127, -1], Some(127));
    c("rem_assign_i8", i8t, &[-128, -1], None);
    c("rem_assign_i8", i8t, &[-7, 2], Some(-1));
    c("div_assign_lit", i8t, &[-128], None);
    c("div_assign_lit", i8t, &[5], Some(-5));
    c("rem_assign_lit", i8t, &[-128], None);
    c("rem_assign_lit", i8t, &[5], Some(0));
    c("div_assign_i16", i16t, &[i16::MIN.into(), -1], None);
    c("rem_assign_i32", i32t, &[i32::MIN.into(), -1], None);
    c("div_assign_i64", i64t, &[i64::MIN.into(), -1], None);
    c("rem_assign_i64", i64t, &[i64::MIN.into(), -1], None);
    c("div_assign_wide", i8t, &[-128, -1], None);
    c("div_assign_wide", i8t, &[-128, 2], Some(-64));
    c("rem_assign_wide", i8t, &[-128, -1], Some(0));
    // The quotient of a mixed pair must fit the unsigned target.
    c("div_assign_mixed", u8t, &[200, -1], None);
    c("div_assign_mixed", u8t, &[200, 2], Some(100));
    c("rem_assign_mixed", u8t, &[200, -3], Some(2));
    c("div_assign_u8", u8t, &[200, 300], Some(0));
    for f in ["div_assign_field", "div_assign_elem"] {
        c(f, i8t, &[-128], None);
        c(f, i8t, &[-127], Some(127));
    }
    for f in ["rem_assign_field", "rem_assign_elem"] {
        c(f, i8t, &[-128], None);
        c(f, i8t, &[-127], Some(0));
    }
    cases
}

#[test]
fn division_and_remainder_keep_their_width_on_c11_and_wasm() -> Result<(), String> {
    assert_backends("divrem", DIV_MODULE, &div_cases())
}

#[test]
fn if_and_match_arm_tails_keep_their_width_on_c11_and_wasm() -> Result<(), String> {
    assert_backends("arm", ARM_MODULE, &arm_cases())
}

#[test]
fn overflow_traps_and_wrap_builtins_match_on_c11_and_wasm() -> Result<(), String> {
    let src = arith_module();
    let ir = check_source("arith.sn", &src).map_err(|e| format!("{e:?}"))?;
    let platform = c11::emit_c11_with_options(
        &ir,
        "arith",
        C11Options {
            trap_sink: c11::TrapSink::Platform,
            ..C11Options::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    for kind in [
        srx_sn::fault::SnFaultKind::AddOverflow,
        srx_sn::fault::SnFaultKind::SubUnderflow,
        srx_sn::fault::SnFaultKind::MulOverflow,
    ] {
        assert!(
            platform
                .source_map_yaml
                .contains(&format!("fault_kind: {}\n", kind.as_u8())),
            "source map lacks {} trap sites",
            kind.as_str()
        );
    }
    assert_backends("arith", &src, &arith_cases())
}

/// Builds `src` with both backends and checks each case on each one.
fn assert_backends(
    stem: &str,
    src: &str,
    cases: &[(String, usize, Vec<i128>, Option<i128>)],
) -> Result<(), String> {
    let ir = check_source(&format!("{stem}.sn"), src).map_err(|e| format!("{e:?}"))?;
    let tmp =
        Tmp(std::env::temp_dir().join(format!("shulni-int-sem-{stem}-{}", std::process::id())));
    let out_dir = tmp.0.join("out");
    let abi_dir = tmp.0.join("abi");

    let c_art = c11::emit_c11_with_options(&ir, stem, C11Options::default())
        .map_err(|e| format!("{e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, stem)?;
    let mut drv = format!(
        "#include <stdio.h>\n#include <stdlib.h>\n#include \"{stem}.h\"\nint main(int argc, char **argv) {{\n    if (argc < 2) return 9;\n    switch (atoi(argv[1])) {{\n",
    );
    for (i, (f, ti, args, _)) in cases.iter().enumerate() {
        let t = INT_TYS[*ti].0;
        let a: Vec<String> = args.iter().map(|v| c_lit(t, *v)).collect();
        let fmt = if t.starts_with('u') {
            "printf(\"%llu\\n\", (unsigned long long)"
        } else {
            "printf(\"%lld\\n\", (long long)"
        };
        let _ = writeln!(drv, "    case {i}: {fmt}sn_{f}({})); break;", a.join(", "));
    }
    drv.push_str("    default: return 8;\n    }\n    return 0;\n}\n");
    let drv_path = out_dir.join("driver.c");
    fs::write(&drv_path, drv).map_err(|e| e.to_string())?;
    let c_path = out_dir.join(format!("{stem}.c"));
    if let Some(bin) = run_c(&out_dir, &abi_dir, &[&c_path, &drv_path])? {
        for (i, (f, _, args, want)) in cases.iter().enumerate() {
            let out = Command::new(&bin)
                .arg(i.to_string())
                .output()
                .map_err(|e| e.to_string())?;
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !stderr.contains("runtime error"),
                "{f}{args:?}: UBSan report: {stderr}"
            );
            let got = out
                .status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned());
            assert_eq!(
                got,
                want.map(|v| v.to_string()),
                "C11 {f}{args:?} (None = trap)"
            );
        }
    }

    if !has_node() {
        return Ok(());
    }
    let w_art = wasm::emit_wasm_with_options(&ir, stem, WasmOptions::default())
        .map_err(|e| format!("{e:?}"))?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, stem)?;
    let wasm_path = out_dir.join(format!("{stem}.wasm"));
    let mut js = format!(
        "const fs = require('fs');\nconst e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\nconst out = [];\n",
        wasm_path.to_string_lossy().replace('\\', "/")
    );
    for (f, ti, args, _) in cases {
        let t = INT_TYS[*ti].0;
        let a: Vec<String> = args.iter().map(|v| js_lit(t, *v)).collect();
        let _ = writeln!(
            js,
            "try {{ const r = e.{f}({}); out.push({}.toString()); }} catch (err) {{ if (!(err instanceof WebAssembly.RuntimeError)) throw err; out.push('trap'); }}",
            a.join(", "),
            js_norm(t)
        );
    }
    js.push_str("process.stdout.write(out.join('\\n') + '\\n');\n");
    let w_out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        w_out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&w_out.stderr)
    );
    let text = String::from_utf8_lossy(&w_out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), cases.len());
    for ((f, _, args, want), line) in cases.iter().zip(lines) {
        let got = (line != "trap").then(|| line.to_owned());
        assert_eq!(
            got,
            want.map(|v| v.to_string()),
            "wasm {f}{args:?} (None = trap)"
        );
    }
    Ok(())
}

/// A user function can have the name of a runtime helper.
#[test]
fn runtime_helper_names_are_free_for_user_functions() -> Result<(), String> {
    const HELPERS: &[&str] = &[
        "trap",
        "memcpy",
        "div_u64",
        "rem_u64",
        "u64_to_i64",
        "div_i64",
        "rem_i64",
        "shl_u64",
        "shr_u64",
        "pun_u64",
        "tadd_u",
        "tsub_u",
        "tmul_u",
        "tadd_s",
        "tsub_s",
        "tmul_s",
        "tneg_s",
        "trange_s",
        "wrap_s",
    ];
    // The body of `use_helpers` needs each helper.
    let mut src = String::from(
        "pub fn use_helpers(a: U64, b: U64, c: I64, d: I64, e: U8, f: I8, x: F64) -> I64 ! {} {
    let q = a / b
    let r = a % b
    let i = c / d
    let j = c % d
    let l = a << b
    let m = a >> b
    let s = e + e - e * e
    let t = f + f - f * f
    let n = -f
    let w = f & f
    i
}
",
    );
    for name in HELPERS {
        let _ = writeln!(src, "pub fn {name}(v: U8) -> U8 ! {{}} {{\n    v\n}}");
    }
    let module = check_source("helpers.sn", &src).map_err(|d| format!("{d:?}"))?;
    let dir = Tmp(std::env::temp_dir().join(format!("sn-helper-names-{}", std::process::id())));
    fs::create_dir_all(&dir.0).map_err(|e| e.to_string())?;
    let art = c11::emit_c11_with_options(&module, "helpers", C11Options::default())
        .map_err(|d| format!("{d:?}"))?;
    let c_path = dir.0.join("helpers.c");
    fs::write(&c_path, art.c_source).map_err(|e| e.to_string())?;
    fs::write(dir.0.join("helpers.h"), art.header_source).map_err(|e| e.to_string())?;
    let drv_path = dir.0.join("driver.c");
    fs::write(
        &drv_path,
        "#include \"helpers.h\"\nint main(void) { return sn_shl_u64(7u) == 7u ? 0 : 1; }\n",
    )
    .map_err(|e| e.to_string())?;
    let mut sources = vec![c_path.as_path(), drv_path.as_path()];
    let shim_path = dir.0.join("shim.c");
    if let Some(shim) = art.trap_shim_c {
        fs::write(&shim_path, shim).map_err(|e| e.to_string())?;
        sources.push(&shim_path);
    }
    if let Some(bin) = run_c(&dir.0, &dir.0, &sources)? {
        let status = Command::new(&bin).status().map_err(|e| e.to_string())?;
        assert!(status.success(), "driver failed: {status}");
    }
    Ok(())
}

#[test]
fn temp_local_and_yield_names_are_free_for_user_functions() -> Result<(), String> {
    let src = "\
extern fn io_step() -> U64 ! {Io}
pub fn t0(a: U64) -> U64 ! {} { a + 1 }
pub fn t1(a: U64) -> U64 ! {} { a + 2 }
pub fn v_x(a: U64) -> U64 ! {} { a + 3 }
pub fn v_x_0(a: U64) -> U64 ! {} { a + 4 }
pub fn frame(a: U64) -> U64 ! {} { a + 5 }
pub fn ret(a: U64) -> U64 ! {} { a + 6 }
pub fn done(a: U64) -> U64 ! {} { a + 7 }

pub fn call_all(x: U64) -> U64 ! {} {
    let a = (x + 1) * (x + 2)
    let x: U64 = a + 3
    t0(x) + t1(x) + v_x(x) + v_x_0(x)
}

pub fn call_yield(x: U64) -> U64 ! {Io} {
    let s = io_step()
    frame(x + s) + ret(x) + done(x) + v_x(x) + t0(x)
}
";
    let module = check_source("collide.sn", src).map_err(|d| format!("{d:?}"))?;
    let dir = Tmp(std::env::temp_dir().join(format!("sn-collide-names-{}", std::process::id())));
    fs::create_dir_all(&dir.0).map_err(|e| e.to_string())?;
    let art = c11::emit_c11_with_options(&module, "collide", C11Options::default())
        .map_err(|d| format!("{d:?}"))?;
    assert!(
        art.c_source.contains("srx_sn_t0"),
        "expected srx_sn_t0 temp prefix in emitted C"
    );
    assert!(
        !art.c_source.contains(" sn_t0 ") && !art.c_source.contains(" sn_t0 ="),
        "unexpected legacy sn_t0 temp in emitted C"
    );
    let c_path = dir.0.join("collide.c");
    fs::write(&c_path, art.c_source).map_err(|e| e.to_string())?;
    fs::write(dir.0.join("collide.h"), art.header_source).map_err(|e| e.to_string())?;
    let drv_path = dir.0.join("driver.c");
    // call_all(5): a = 6*7 = 42, x = 45, t0+t1+v_x+v_x_0 = 46+47+48+49 = 190
    // call_yield(5): s = 10, frame(15)+ret(5)+done(5)+v_x(5)+t0(5) = 20+11+12+8+6 = 57
    fs::write(
        &drv_path,
        "#include \"collide.h\"\n\
         uint64_t io_step(void) { return 10ULL; }\n\
         int main(void) {\n\
           if (sn_call_all(5ULL) != 190ULL) return 1;\n\
           if (sn_call_yield(5ULL) != 57ULL) return 2;\n\
           return 0;\n\
         }\n",
    )
    .map_err(|e| e.to_string())?;
    let mut sources = vec![c_path.as_path(), drv_path.as_path()];
    let shim_path = dir.0.join("shim.c");
    if let Some(shim) = art.trap_shim_c {
        fs::write(&shim_path, shim).map_err(|e| e.to_string())?;
        sources.push(&shim_path);
    }
    if let Some(bin) = run_c(&dir.0, &dir.0, &sources)? {
        let status = Command::new(&bin).status().map_err(|e| e.to_string())?;
        assert!(status.success(), "driver failed: {status}");
    }

    // Modules without colliding user functions keep existing sn_v_ parameter names.
    let plain = check_source("plain.sn", "pub fn id(x: U64) -> U64 ! {} { x }\n")
        .map_err(|d| format!("{d:?}"))?;
    let plain_art = c11::emit_c11_with_options(&plain, "plain", C11Options::default())
        .map_err(|d| format!("{d:?}"))?;
    assert!(
        plain_art.header_source.contains("uint64_t sn_v_x"),
        "expected preserved sn_v_x param name: {}",
        plain_art.header_source
    );
    Ok(())
}

/// An operand with no known value, such as `~3` or an `if`, does not hide the
/// type of the other operand from the narrowing check.
#[test]
fn an_operand_of_unknown_value_keeps_the_narrowing_check() {
    for body in [
        "w & ~3",
        "~3 & w",
        "w | ~3",
        "w ^ ~3",
        "w + ~0",
        "w * (if c { 1 } else { 2 })",
        "w | (if c { 1 } else { 2 })",
        "w >> (if c { 1 } else { 2 })",
        "let y = w & ~3\n    y",
    ] {
        let src = one_fn("w: U16, c: Bool) -> U8", body);
        assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
        let wide = one_fn("w: U16, c: Bool) -> U16", body);
        assert!(codes(&wide).is_empty(), "{wide}: {:?}", codes(&wide));
    }
    // `k` holds a `U64`, so the sum computes in `U64` and can pass `U16`.
    for ret in ["U8", "U16"] {
        let src = one_fn(&format!("w: U16) -> {ret}"), "let k = 3\n    w + k");
        assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
    }
    let src = one_fn("w: U16) -> U64", "let k = 3\n    w + k");
    assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    // A non-negative operand of `&` bounds the result.
    let src = one_fn("x: U8) -> U8", "x & ~3");
    assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    // A float result gets the float diagnostic only.
    let src = one_fn(
        "w: U16, f: F64, c: Bool) -> U8",
        "w + (if c { f } else { f })",
    );
    assert_eq!(codes(&src).len(), 1, "{src}: {:?}", codes(&src));
    assert_ne!(codes(&src), ["IR_INT_NARROW"], "{src}");
}

/// An `if` or `match` value keeps the declared type of its arm values when an
/// operator or an unannotated `let` reads it. Both backends compute in that
/// type, so `check` must report the narrowing before either backend runs.
#[test]
fn an_arm_value_keeps_its_declared_type_for_the_narrowing_check() {
    const SIG: &str = "w: U16, b: U8, c: Bool, o: Option<U16>";
    for body in [
        "(if c { w } else { w }) | 1",
        "1 | (if c { w } else { w })",
        "(if c { w } else { 0 }) + 1",
        "(if c { w } else { w }) | (if c { w } else { w })",
        "~(if c { w } else { w })",
        "(if c { if c { w } else { w } } else { 0 }) | 1",
        "(if c {\n        let y = w\n        y\n    } else {\n        0\n    }) | 1",
        "(if c { w } else { ~3 }) | 1",
        "(match o {\n        Some(v) => v,\n        None => 0,\n    }) | 1",
        "let x = if c { w } else { w }\n    x",
        "let x: U8 = (if c { w } else { w }) | 1\n    x",
        "return (if c { w } else { w }) | 1",
    ] {
        let src = one_fn(&format!("{SIG}) -> U8"), body);
        assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
        let wide = one_fn(&format!("{SIG}) -> U16"), &body.replace("x: U8", "x: U16"));
        assert!(codes(&wide).is_empty(), "{wide}: {:?}", codes(&wide));
    }
    for body in [
        "(if c { b } else { 0 }) | 1",
        "(if c { b } else { b }) + 1",
        "(if c { 1 } else { 2 }) | 1",
        "(if c { w } else { w }) & 255",
        "if c { w & 255 } else { 0 }",
        "let x = if c { b } else { b }\n    x",
        "(match o {\n        Some(v) => v & 255,\n        None => 0,\n    }) & 255",
    ] {
        let src = one_fn(&format!("{SIG}) -> U8"), body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

/// A function `platform_trap` has the C symbol `sn_platform_trap`, which is
/// the hook that the host supplies for `--trap-sink=platform`.
#[test]
fn check_reserves_the_platform_trap_hook_name() {
    for src in [
        "pub fn platform_trap(x: U32) -> U32 ! {} {\n    x\n}\n",
        "fn platform_trap() -> U32 ! {} {\n    1\n}\n",
    ] {
        let diags = check_source("t.sn", src).err().unwrap_or_default();
        let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["IR_RESERVED_NAME"], "{src}");
        assert!(
            diags[0].message.contains("sn_platform_trap"),
            "{}",
            diags[0].message
        );
    }
    // Only the exact name gives that C symbol.
    let near = "pub fn platform_traps() -> U32 ! {} {\n    1\n}\n";
    assert!(codes(near).is_empty(), "{:?}", codes(near));
}

/// `>>` on a signed operand copies the sign bit at every width.
const SAR_MODULE: &str = "\
pub fn sar_i8(x: I8, k: I8) -> I8 ! {} {
    x >> k
}
pub fn sar_i32(x: I32, k: I32) -> I32 ! {} {
    x >> k
}
pub fn sar_i64(x: I64, k: I64) -> I64 ! {} {
    x >> k
}
pub fn sar_i64_lit(x: I64) -> I64 ! {} {
    x >> 1
}
pub fn sar_i64_expr(x: I64) -> I64 ! {} {
    (x - 1) >> 1
}
pub fn sar_i64_assign(x: I64, k: I64) -> I64 ! {} {
    let y = x
    y >>= k
    y
}
pub fn sar_i64_assign_lit(x: I64) -> I64 ! {} {
    let y = x
    y >>= 63
    y
}
pub fn shr_u64(x: U64) -> U64 ! {} {
    x >> 63
}
";

fn sar_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let ty = |name: &str| INT_TYS.iter().position(|t| t.0 == name).unwrap_or(0);
    let (u64t, i8t, i32t, i64t) = (ty("u64"), ty("i8"), ty("i32"), ty("i64"));
    let min = i128::from(i64::MIN);
    let mut cases = Vec::new();
    let mut c = |f: &str, t: usize, args: &[i128], want: Option<i128>| {
        cases.push((f.to_owned(), t, args.to_vec(), want));
    };
    c("sar_i8", i8t, &[-128, 7], Some(-1));
    c("sar_i8", i8t, &[-5, 1], Some(-3));
    c("sar_i8", i8t, &[100, 2], Some(25));
    c("sar_i8", i8t, &[-1, 8], None);
    c("sar_i32", i32t, &[-32, 4], Some(-2));
    c("sar_i64", i64t, &[-8, 1], Some(-4));
    c("sar_i64", i64t, &[min, 63], Some(-1));
    c("sar_i64", i64t, &[40, 2], Some(10));
    c("sar_i64", i64t, &[-1, 64], None);
    c("sar_i64", i64t, &[-1, -1], None);
    c("sar_i64_lit", i64t, &[-3], Some(-2));
    c("sar_i64_expr", i64t, &[-6], Some(-4));
    c("sar_i64_assign", i64t, &[-16, 2], Some(-4));
    c("sar_i64_assign", i64t, &[-1, 64], None);
    c("sar_i64_assign_lit", i64t, &[min], Some(-1));
    c("sar_i64_assign_lit", i64t, &[5], Some(0));
    c("shr_u64", u64t, &[i128::from(u64::MAX)], Some(1));
    cases
}

#[test]
fn signed_right_shift_is_arithmetic_on_c11_and_wasm() -> Result<(), String> {
    assert_backends("sar", SAR_MODULE, &sar_cases())
}

/// A literal operand of `&`, `|`, or `^` takes the type of the other operand,
/// so it must fit that type, as in arithmetic (`specs/sn.md`).
#[test]
fn bit_operation_literals_must_fit_the_operand_type() {
    for (sig, body) in [
        ("x: U8) -> U8", "x | 256"),
        ("x: U8) -> U8", "256 | x"),
        ("x: U8) -> U8", "x & 256"),
        ("x: U8) -> U8", "x ^ 256"),
        ("x: U8) -> U8", "x & -1"),
        ("x: I8) -> I8", "x & 255"),
        ("x: I8) -> I8", "x | 200"),
        ("x: U8) -> U8", "x | (1 << 8)"),
        ("x: U8) -> U8", "x & ~256"),
        ("x: U8) -> U8", "(x | 1) | 256"),
        ("x: U8, c: Bool) -> U8", "x | (if c { 256 } else { 1 })"),
        ("x: U8) -> U8", "let y = x\n    y |= 256\n    y"),
        ("x: U8) -> U8", "let y = x\n    y &= 256\n    y"),
        ("x: U8) -> U8", "let y = x\n    y ^= -1\n    y"),
        ("x: U8) -> U8", "let y: U8 = ~256\n    y"),
        ("x: I8) -> I8", "let y: I8 = ~200\n    y"),
    ] {
        let src = one_fn(sig, body);
        assert_eq!(codes(&src), ["IR_INT_RANGE"], "{src}");
    }
    // `~` flips the bits of the operand width, so it fits when its operand fits.
    for (sig, body) in [
        ("x: U8) -> U8", "x | 255"),
        ("x: U8) -> U8", "x & (256 - 1)"),
        ("x: U8) -> U8", "x & ~3"),
        ("x: U8) -> U8", "x ^ ~0"),
        ("x: U8) -> U8", "x & ~(1 << 3)"),
        ("x: U8) -> U8", "let y = x\n    y &= ~5\n    y"),
        ("x: U8) -> U8", "~5"),
        ("x: U8) -> U8", "let y: U8 = ~5\n    y"),
        ("x: I8) -> I8", "x & -1"),
        ("x: I8) -> I8", "x | -128"),
        ("x: I8) -> I8", "x & ~127"),
    ] {
        let src = one_fn(sig, body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

/// An unannotated `let` of literals holds a `U64` or `I64` value in both
/// backends, so a narrower sink must see that value (#396).
#[test]
fn an_unannotated_literal_let_keeps_the_narrowing_check() {
    const SIG: &str = "b: U8, c: Bool, o: Option<U8>) -> U8";
    for body in [
        "let x = 200\n    x + 100",
        "let x = 200 + 100\n    x",
        "let x = -1\n    x",
        "let x = if c { 200 } else { 100 }\n    x + 100",
        "let x = match o {\n        Some(v) => 200,\n        None => 100,\n    }\n    x + 100",
        "let a = [200]\n    a[0] + 100",
        "let a = [200; 2]\n    a[1] + 100",
        "let o = Some(300)\n    match o {\n        Some(v) => v,\n        None => 0,\n    }",
        "let x = 200\n    let y = x\n    y + 100",
        "let x = 0\n    x = 300\n    x",
        "let x = 200\n    x += 100\n    x",
        "let x = 0\n    while c {\n        x = 300\n    }\n    x",
        "let x = 200\n    x + b",
        "let k = 5\n    b + k",
    ] {
        let src = one_fn(SIG, body);
        assert_eq!(codes(&src), ["IR_INT_NARROW"], "{src}");
    }
    // A value that the `let` keeps and that fits needs no conversion.
    for body in [
        "let x = 200\n    x",
        "let x = 200\n    x - 100",
        "let x = 200\n    let y = x\n    y",
        "let x = if c { 200 } else { 100 }\n    x",
        "let x = 1\n    x = 2\n    b",
        "let n = 10\n    let s: U8 = 0\n    for k in 0..n {\n        s = k\n    }\n    s",
        "let a = [0; 4]\n    a[b] = 1\n    b",
    ] {
        let src = one_fn(SIG, body);
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
    // A `let` that changes later still holds each value that fits `U64`.
    let src = one_fn("c: Bool) -> U64", "let x = 0\n    x = 300\n    x");
    assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
}

/// The `Handle` accessors return `U32`, so a narrower sink rejects them (#398).
#[test]
fn a_handle_accessor_keeps_the_narrowing_check() {
    const SRC: &str = "pub struct P {\n    v: U8,\n}\n";
    for method in ["index", "generation"] {
        let body = format!("let h: Handle<P> = handle_new(300, 1)\n    h.{method}()");
        let narrow = format!("{SRC}{}", one_fn(") -> U8", &body));
        assert_eq!(codes(&narrow), ["IR_INT_NARROW"], "{narrow}");
        let wide = format!("{SRC}{}", one_fn(") -> U32", &body));
        assert!(codes(&wide).is_empty(), "{wide}: {:?}", codes(&wide));
    }
}

/// An `if` or `match` with only literal values is a literal-only operand, so
/// the operator computes in the type of the other operand (#397).
#[test]
fn a_literal_only_branch_operand_takes_the_type_of_the_other_operand() -> Result<(), String> {
    let src = "pub fn l_if(c: U8, w: U8) -> U8 ! {} {
    (if c > 0 { 200 } else { 100 }) + w
}
pub fn l_match(c: U8, w: U8) -> U8 ! {} {
    w + (match c {
        0 => 100,
        _ => 200,
    })
}
";
    let u8t = INT_TYS.iter().position(|t| t.0 == "u8").unwrap_or(0);
    let mut cases = Vec::new();
    for f in ["l_if", "l_match"] {
        cases.push((f.to_owned(), u8t, vec![1, 100], None));
        cases.push((f.to_owned(), u8t, vec![0, 100], Some(200)));
        cases.push((f.to_owned(), u8t, vec![1, 55], Some(255)));
    }
    assert_backends("literal_branch", src, &cases)?;
    for body in [
        "w + (if c { 300 } else { 1 })",
        "(if c { 200 } else { 100 }) + 100",
        "let x = (if c { 200 } else { 100 }) + 100\n    x",
    ] {
        let src = one_fn("c: Bool, w: U8) -> U8", body);
        let want = if body.starts_with("let") {
            "IR_INT_NARROW"
        } else {
            "IR_INT_RANGE"
        };
        assert_eq!(codes(&src), [want], "{src}");
    }
    Ok(())
}

/// A `for` variable has the type of its bounds. With two literal bounds it is a
/// literal operand and takes the type of the other operand (#403).
const FOR_MODULE: &str = "\
pub fn lit_add(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..200 {
        r = i + a
    }
    r
}
pub fn lit_wrap(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..200 {
        r = wrap_add(i, a)
    }
    r
}
pub fn lit_nested(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 0..3 {
        for j in i..200 {
            r = j + a
        }
    }
    r
}
pub fn lit_compound(a: U8) -> U8 ! {} {
    for i in 0..3 {
        a += i
    }
    a
}
pub fn typed_twice(a: U8, b: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in a..b {
        r = i + i
    }
    r
}
pub fn lit_end(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in a..200 {
        r = i + i
    }
    r
}
pub fn lit_start(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in 100..a {
        r = i + i
    }
    r
}
pub fn assigned(a: U8) -> U8 ! {} {
    let r: U8 = 0
    for i in a..200 {
        r += 1
        i = i + 100
    }
    r
}
pub fn signed_end(a: I8) -> I8 ! {} {
    let r: I8 = 0
    for i in a..127 {
        r = i + 1
    }
    r
}
";

fn for_cases() -> Vec<(String, usize, Vec<i128>, Option<i128>)> {
    let ty = |name: &str| INT_TYS.iter().position(|t| t.0 == name).unwrap_or(0);
    let (u8t, i8t) = (ty("u8"), ty("i8"));
    let mut cases = Vec::new();
    let mut c = |f: &str, t: usize, args: &[i128], want: Option<i128>| {
        cases.push((f.to_owned(), t, args.to_vec(), want));
    };
    c("lit_add", u8t, &[56], Some(255));
    c("lit_add", u8t, &[57], None);
    c("lit_add", u8t, &[100], None);
    c("lit_wrap", u8t, &[100], Some(43));
    c("lit_nested", u8t, &[56], Some(255));
    c("lit_nested", u8t, &[57], None);
    c("lit_compound", u8t, &[252], Some(255));
    c("lit_compound", u8t, &[253], None);
    c("typed_twice", u8t, &[1, 100], Some(198));
    c("typed_twice", u8t, &[100, 200], None);
    c("lit_end", u8t, &[198], None);
    c("lit_end", u8t, &[200], Some(0));
    c("lit_start", u8t, &[128], Some(254));
    c("lit_start", u8t, &[129], None);
    c("assigned", u8t, &[0], Some(2));
    c("assigned", u8t, &[150], Some(1));
    c("assigned", u8t, &[199], None);
    c("signed_end", i8t, &[120], Some(127));
    cases
}

#[test]
fn a_for_variable_computes_at_the_type_of_its_bounds_on_c11_and_wasm() -> Result<(), String> {
    assert_backends("for", FOR_MODULE, &for_cases())
}

#[test]
fn a_for_variable_that_does_not_fit_its_use_is_rejected() {
    for (body, code) in [
        (
            "for i in 0..1000 {\n        r = i + a\n    }",
            "IR_INT_RANGE",
        ),
        ("for i in a..300 {\n        r = i\n    }", "IR_INT_RANGE"),
        (
            "for i in 0..300 {\n        r = wrap_add(i, a)\n    }",
            "IR_INT_RANGE",
        ),
        (
            "for i in 0..300 {\n        r = a | i\n    }",
            "IR_INT_RANGE",
        ),
        ("for i in 0..1000 {\n        r = ~i\n    }", "IR_INT_RANGE"),
        (
            "for i in 0..9 {\n        r = a | (1 << i)\n    }",
            "IR_INT_RANGE",
        ),
        (
            "for i in 0..300 {\n        r = if a > 0 { i } else { a }\n    }",
            "IR_INT_RANGE",
        ),
        (
            "for i in 0..200 {\n        let x = i\n        r = x + a\n    }",
            "IR_INT_NARROW",
        ),
        (
            "for i in 0..3 {\n        i = 500\n        r = i\n    }",
            "IR_INT_NARROW",
        ),
        (
            "let n = 3\n    for i in 0..n {\n        r = i + a\n    }",
            "IR_INT_NARROW",
        ),
    ] {
        let src = one_fn("a: U8) -> U8", &format!("let r: U8 = 0\n    {body}\n    r"));
        let got = codes(&src);
        assert!(got.iter().any(|c| c == code), "{src}: {got:?}");
    }
    for body in [
        "for i in 0..200 {\n        r = i + a\n    }",
        "for i in 0..8 {\n        r = a | (1 << i)\n    }",
        "for i in 0..300 {\n        r = if i > 200 { a } else { r }\n    }",
        "let n = 3\n    for i in 0..n {\n        r = i\n    }",
    ] {
        let src = one_fn("a: U8) -> U8", &format!("let r: U8 = 0\n    {body}\n    r"));
        assert!(codes(&src).is_empty(), "{src}: {:?}", codes(&src));
    }
}

/// Regression test for #84: signed bitwise and shift operations follow Rule A
/// (`specs/sn.md`, Integer Semantics, Bit operation width) on both C11 and WASM.
#[test]
fn signed_bitwise_and_shift_repro_matches_rule_a_on_c11_and_wasm() -> Result<(), String> {
    let src = "\
pub fn or0_div2(x: I64) -> I64 ! {} {
    (x | 0) / 2
}
pub fn or0_div2_let(x: I64) -> I64 ! {} {
    let y: I64 = x | 0
    y / 2
}
pub fn and_neg(x: I64) -> Bool ! {} {
    (x & x) < 0
}
pub fn not_neg(x: I64) -> Bool ! {} {
    (~x) < 0
}
pub fn sign_bit(x: I64) -> I64 ! {} {
    x >> 63
}
pub fn half_i8(x: I8) -> I64 ! {} {
    x >> 1
}
";
    let stem = "signed_bitops_84";
    let ir = check_source(&format!("{stem}.sn"), src).map_err(|e| format!("{e:?}"))?;
    let tmp =
        Tmp(std::env::temp_dir().join(format!("shulni-int-sem-{stem}-{}", std::process::id())));
    let out_dir = tmp.0.join("out");
    let abi_dir = tmp.0.join("abi");

    let c_art = c11::emit_c11_with_options(&ir, stem, C11Options::default())
        .map_err(|e| format!("{e:?}"))?;
    c11::write_artifacts(&c_art, &out_dir, &abi_dir, stem)?;
    let drv = "\
#include <stdio.h>
#include \"signed_bitops_84.h\"
int main(void) {
    if (sn_or0_div2(-8LL) != -4LL) return 1;
    if (sn_or0_div2_let(-8LL) != -4LL) return 2;
    if (sn_and_neg(-1LL) != 1u) return 3;
    if (sn_and_neg(1LL) != 0u) return 4;
    if (sn_not_neg(0LL) != 1u) return 5;
    if (sn_not_neg(-1LL) != 0u) return 6;
    if (sn_sign_bit(-5LL) != -1LL) return 7;
    if (sn_sign_bit(5LL) != 0LL) return 8;
    if (sn_half_i8(-2) != -1LL) return 9;
    if (sn_half_i8(-3) != -2LL) return 10;
    if (sn_half_i8(5) != 2LL) return 11;
    return 0;
}
";
    let drv_path = out_dir.join("driver.c");
    fs::write(&drv_path, drv).map_err(|e| e.to_string())?;
    let c_path = out_dir.join(format!("{stem}.c"));
    if let Some(bin) = run_c(&out_dir, &abi_dir, &[&c_path, &drv_path])? {
        let out = Command::new(&bin).output().map_err(|e| e.to_string())?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && !stderr.contains("runtime error"),
            "C11 {stem} failed ({:?}): {stderr}",
            out.status.code()
        );
    }

    if !has_node() {
        return Ok(());
    }
    let w_art = wasm::emit_wasm_with_options(&ir, stem, WasmOptions::default())
        .map_err(|e| format!("{e:?}"))?;
    wasm::write_wasm_artifacts(&w_art, &out_dir, stem)?;
    let wasm_path = out_dir.join(format!("{stem}.wasm"));
    let js = format!(
        "const fs = require('fs');\n\
         const e = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync('{}'))).exports;\n\
         const checks = [\n\
           ['or0_div2(-8)', e.or0_div2(-8n), -4n],\n\
           ['or0_div2_let(-8)', e.or0_div2_let(-8n), -4n],\n\
           ['and_neg(-1)', e.and_neg(-1n), 1],\n\
           ['and_neg(1)', e.and_neg(1n), 0],\n\
           ['not_neg(0)', e.not_neg(0n), 1],\n\
           ['not_neg(-1)', e.not_neg(-1n), 0],\n\
           ['sign_bit(-5)', e.sign_bit(-5n), -1n],\n\
           ['sign_bit(5)', e.sign_bit(5n), 0n],\n\
           ['half_i8(-2)', e.half_i8(-2), -1n],\n\
           ['half_i8(-3)', e.half_i8(-3), -2n],\n\
           ['half_i8(5)', e.half_i8(5), 2n],\n\
         ];\n\
         for (const [name, got, want] of checks) {{\n\
           if (got !== want) throw new Error(name + ': got ' + got + ', want ' + want);\n\
         }}\n",
        wasm_path.to_string_lossy().replace('\\', "/")
    );
    let w_out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        w_out.status.success(),
        "WASM {stem} failed: {}",
        String::from_utf8_lossy(&w_out.stderr)
    );
    Ok(())
}
