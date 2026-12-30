//! The type that `Backend Tier 1` gives a nested `match` value, an array literal
//! item, and a bit operation in an arm value. The verifier must use the same type.
//!
//! Each source below has a returning execution in the compiled C that violates
//! its contract. A `proved` verdict is therefore false.

use sn_verify::{ObligationKind, VerifyConfig, VerifyVerdict, emit_source_smt2, verify_source};

/// `(source, width in bits of `y` in the emitted C)`.
const CASES: &[(&str, u32)] = &[
    // A `match` in an arm tail does not see its own binding when it is typed.
    // `f(Some(255), true)` returns 0.
    (
        "pub fn f(o: Option<U8>, c: Bool) -> U64 ! {} ensures result == 1 {\n    let y = if c {\n        match o {\n            Some(v) => if c { v } else { v },\n            None => 255,\n        }\n    } else {\n        255\n    }\n    if wrap_add(y, 1) == 0 {\n        return 0\n    }\n    1\n}\n",
        8,
    ),
    (
        "pub fn f(o: Option<U8>, c: Bool) -> U64 ! {} ensures result == 1 {\n    let y = match o {\n        Some(v) => match o {\n            Some(w) => if c { w } else { w },\n            None => 0,\n        },\n        None => 0,\n    }\n    if wrap_add(y, 1) == 0 {\n        return 0\n    }\n    1\n}\n",
        8,
    ),
    // An array literal takes its item type from the first item in the same way.
    (
        "pub fn f(o: Option<U8>) -> U64 ! {} ensures result == 1 {\n    let a = [match o {\n        Some(v) => wrap_add(v, 0),\n        None => 1,\n    }]\n    let y = a[0]\n    if wrap_add(y, 1) == 0 {\n        return 0\n    }\n    1\n}\n",
        8,
    ),
    // A name that a `let` binds in an arm. `f(true, 255)` returns 0.
    (
        "pub fn f(c: Bool, x: U8) -> U64 ! {} ensures result == 1 {\n    let y = if c {\n        let t: U8 = x\n        t\n    } else {\n        x\n    }\n    if wrap_add(y, 1) == 0 {\n        return 0\n    }\n    1\n}\n",
        8,
    ),
    // A bit operation in a nested value has the type of its left operand.
    // `f(255, true)` returns 0.
    (
        "pub fn f(x: U8, c: Bool) -> U64 ! {} ensures result == 1 {\n    let y = if c { wrap_add(x & x, 0) } else { wrap_add(x & x, 0) }\n    if y == 255 {\n        if wrap_add(y, 1) == 0 {\n            return 0\n        }\n    }\n    1\n}\n",
        8,
    ),
    (
        "pub fn f(x: U8) -> U64 ! {} ensures result == 1 {\n    let a = [x & x]\n    let y = a[0]\n    if y == 255 {\n        if wrap_add(y, 1) == 0 {\n            return 0\n        }\n    }\n    1\n}\n",
        8,
    ),
    // The arm computes 256 in 64 bits and stores 0 in 8 bits.
    (
        "pub fn f(x: U8, c: Bool) -> U64 ! {} ensures result >= 1 {\n    let y = if c { wrap_add(x | 255, 1) } else { wrap_add(x | 255, 1) }\n    y\n}\n",
        8,
    ),
    (
        "pub fn f(x: U8, c: Bool) -> U64 ! {} requires x == 0 ensures result >= 256 {\n    let y = if c { wrap_add(~x, 0) } else { wrap_add(~x, 0) }\n    y\n}\n",
        8,
    ),
];

#[test]
fn lane_v1_does_not_prove_a_contract_that_the_emitted_code_violates() -> Result<(), String> {
    let mut proved = Vec::new();
    for (src, _) in CASES {
        let report = verify_source("nested.sn", src, &VerifyConfig::default())
            .map_err(|diags| format!("verify failed for:\n{src}{diags:?}"))?;
        let f = report.find_fn("f").ok_or("missing function f")?;
        if f.verdict == VerifyVerdict::Proved {
            proved.push(*src);
        }
    }
    assert!(proved.is_empty(), "false proofs:\n{}", proved.join("\n"));
    Ok(())
}

#[test]
fn smt2_declares_the_result_at_the_emitted_width() -> Result<(), String> {
    let mut wrong = Vec::new();
    for (src, width) in CASES {
        let report = emit_source_smt2("nested.sn", src, VerifyConfig::default().profile, false)
            .map_err(|diags| format!("emit failed for:\n{src}{diags:?}"))?;
        let declared = format!("(_ BitVec {width})");
        let script = &report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::Ensures)
            .ok_or_else(|| format!("missing ensures obligation for:\n{src}"))?
            .script;
        let y_is_declared = script
            .lines()
            .any(|l| l.contains("y__v0 ") && l.contains(&declared));
        if !y_is_declared {
            wrong.push(format!("`y` must have {width} bits:\n{src}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
