//! Lane V1 must use the types of the compiler for `if` and `match` values, for
//! bit operations, and for `/`, `%`, `/=`, and `%=`.

use sn_verify::{ObligationKind, VerifyConfig, VerifyVerdict, emit_source_smt2, verify_source};

/// Each program traps for some argument in a shift, `/`, or `%`, so `proved`
/// is false. A shift of a `U8` by 8 traps.
const TRAPS: &[(&str, &str)] = &[
    (
        "and_shl",
        "pub fn f(x: U8) -> U8 ! {} {\n    let y = x & 255\n    y << 8\n}\n",
    ),
    (
        "or_shl",
        "pub fn f(x: U8) -> U8 ! {} {\n    let y = x | 0\n    y << 8\n}\n",
    ),
    (
        "shr_shl",
        "pub fn f(x: U8) -> U8 ! {} {\n    let y = x >> 0\n    y << 8\n}\n",
    ),
    (
        "xor_shl",
        "pub fn f(x: U8) -> U8 ! {} {\n    (x ^ 0) << 8\n}\n",
    ),
    (
        "not_shl",
        "pub fn f(x: U8) -> U8 ! {} {\n    let y = ~x\n    y << 8\n}\n",
    ),
    (
        "literal_arm",
        "pub fn f(c: Bool, x: U8) -> U8 ! {} {\n    let y = if c { 7 } else { x }\n    y << 8\n}\n",
    ),
    (
        "arith_arm",
        "pub fn f(c: Bool, x: U8) -> U8 ! {} {\n    let y = if c { x + 0 } else { x }\n    y << 8\n}\n",
    ),
    (
        "block_arm",
        "pub fn f(c: Bool, x: U8) -> U8 ! {} {\n    let y = if c {\n        let t = x\n        t\n    } else {\n        x\n    }\n    y << 8\n}\n",
    ),
    (
        "match_block",
        "pub fn f(o: Option<U8>) -> U8 ! {} {\n    let y = match o {\n        Some(v) => if true {\n            let t = v\n            t\n        } else {\n            v\n        },\n        None => 0,\n    }\n    y << 8\n}\n",
    ),
    ("rem_min", "pub fn f(a: I8) -> I8 ! {} {\n    a % -1\n}\n"),
    (
        "rem_assign_min",
        "pub fn f(a: I8) -> I8 ! {} {\n    let y = a\n    y %= -1\n    y\n}\n",
    ),
    (
        "div_assign_min",
        "pub fn f(a: I8) -> I8 ! {} {\n    let y = a\n    y /= -1\n    y\n}\n",
    ),
    (
        "div_assign_sign",
        "pub fn f(u: U32, s: I32) -> U32 ! {} {\n    if u >= 10 && s == -1 {\n        u /= s\n        return u\n    }\n    0\n}\n",
    ),
    (
        "div_add",
        "pub fn f(x: U8) -> U8 ! {} {\n    (x / 1) << 8\n}\n",
    ),
];

/// Each program returns a value that violates its contract for some argument.
const VIOLATIONS: &[(&str, &str)] = &[
    (
        "not_cmp",
        "pub fn f(x: U8) -> U64 ! {} ensures result == 1 {\n    let y = ~x\n    if y == 250 {\n        return 0\n    }\n    1\n}\n",
    ),
    (
        "shl_cmp",
        "pub fn f(x: U8) -> U64 ! {} ensures result == 1 {\n    let y = x << 4\n    if y == 0 {\n        if x == 16 {\n            return 0\n        }\n    }\n    1\n}\n",
    ),
    // `16 << 4` is 0 in `U8`, so the branch is reachable.
    (
        "shl_branch",
        "pub fn f(x: U8) -> U64 ! {} ensures result == 1 {\n    if x >= 16 {\n        if (x << 4) < 16 {\n            return 0\n        }\n    }\n    1\n}\n",
    ),
];

/// `(name, source, width in bits of `y` in the emitted C)`.
const WIDTHS: &[(&str, &str, u32)] = &[
    (
        "not",
        "pub fn f(x: U8) -> U64 ! {} ensures result >= 0 {\n    let y = ~x\n    y\n}\n",
        8,
    ),
    (
        "shl",
        "pub fn f(x: U16) -> U64 ! {} ensures result >= 0 {\n    let y = x << 4\n    y\n}\n",
        16,
    ),
    (
        "or_join",
        "pub fn f(x: U8, w: U32) -> U64 ! {} ensures result >= 0 {\n    let y = x | w\n    y\n}\n",
        32,
    ),
    (
        "literal_arm",
        "pub fn f(c: Bool, x: U8) -> U64 ! {} ensures result >= 0 {\n    let y = if c { 7 } else { x }\n    y\n}\n",
        8,
    ),
    (
        "arith_arm",
        "pub fn f(c: Bool, x: U16) -> U64 ! {} ensures result >= 0 {\n    let y = if c { wrap_add(x, 1) } else { x }\n    y\n}\n",
        16,
    ),
];

/// No execution of these programs traps or violates a contract.
const SAFE: &[(&str, &str)] = &[
    (
        "and_guarded",
        "pub fn f(x: U8) -> U8 ! {} {\n    if x < 200 {\n        let y = x & 255\n        y += 1\n        return y\n    }\n    0\n}\n",
    ),
    (
        "arm_guarded",
        "pub fn f(c: Bool, x: U8) -> U8 ! {} {\n    if x < 200 {\n        let y = if c { 7 } else { x }\n        y += 1\n        return y\n    }\n    0\n}\n",
    ),
    (
        "rem_guarded",
        "pub fn f(a: I8) -> I8 ! {} {\n    if a > 0 {\n        let y = a\n        y %= -1\n        return y\n    }\n    a % 3\n}\n",
    ),
    (
        "div_assign_guarded",
        "pub fn f(a: I8) -> I8 ! {} {\n    if a > 0 {\n        let y = a\n        y /= -1\n        return y\n    }\n    0\n}\n",
    ),
];

fn verdict(name: &str, src: &str) -> Result<VerifyVerdict, String> {
    let report = verify_source("widths.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("{name}: verify failed: {diags:?}"))?;
    Ok(report
        .find_fn("f")
        .ok_or_else(|| format!("{name}: missing function f"))?
        .verdict)
}

/// The names of the `cases` whose verdict is `proved`.
fn proved(cases: &[(&'static str, &str)]) -> Result<Vec<&'static str>, String> {
    let mut names = Vec::new();
    for (name, src) in cases {
        if verdict(name, src)? == VerifyVerdict::Proved {
            names.push(*name);
        }
    }
    Ok(names)
}

#[test]
fn no_proof_for_a_program_that_traps() -> Result<(), String> {
    assert_eq!(proved(TRAPS)?, Vec::<&str>::new());
    Ok(())
}

#[test]
fn no_proof_for_a_contract_that_the_emitted_code_violates() -> Result<(), String> {
    assert_eq!(proved(VIOLATIONS)?, Vec::<&str>::new());
    Ok(())
}

#[test]
fn safe_programs_stay_proved() -> Result<(), String> {
    let all: Vec<&str> = SAFE.iter().map(|(name, _)| *name).collect();
    assert_eq!(proved(SAFE)?, all);
    Ok(())
}

#[test]
fn smt2_declares_values_at_the_emitted_width() -> Result<(), String> {
    let mut wrong = Vec::new();
    for (name, src, width) in WIDTHS {
        let report = emit_source_smt2("widths.sn", src, VerifyConfig::default().profile, false)
            .map_err(|diags| format!("{name}: emit failed: {diags:?}"))?;
        let script = &report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::Ensures)
            .ok_or_else(|| format!("{name}: missing ensures obligation"))?
            .script;
        let declared = format!("(_ BitVec {width})");
        if !script
            .lines()
            .any(|l| l.contains("y__v0 ") && l.contains(&declared))
        {
            wrong.push(*name);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
    Ok(())
}
