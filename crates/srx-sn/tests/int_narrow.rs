//! Regression tests for implicit integer narrowing: out-of-range literals
//! (`IR_INT_RANGE`, error) and typed narrowing (`IR_INT_NARROW`, error).

use srx_sn::check_source;
use std::fs;
use std::path::Path;
use std::process::Command;

const PRELUDE: &str = "\
pub struct P {
    b: U8,
}
pub fn take(v: U8) -> U8 ! {} {
    v
}
pub fn wide(v: U64) -> Result<U8, U64> ! {} {
    Err(v)
}
";

fn src_fn(ret: &str, body: &str) -> String {
    format!("{PRELUDE}pub fn f(x: U64, i: I64, b: U8) -> {ret} ! {{}} {{\n    {body}\n}}\n")
}

/// Runs one emit subcommand of the CLI and returns whether it wrote any artifact.
fn cli_emit_writes_output(name: &str, src: &str, subcommand: &str) -> Result<bool, String> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "int_narrow_{}_{subcommand}_{name}",
        std::process::id()
    ));
    let out_dir = root.join("out");
    let abi_dir = root.join("abi");
    fs::create_dir_all(&root).map_err(|e| format!("{name}: {e}"))?;
    let sn_path = root.join(format!("{name}.sn"));
    fs::write(&sn_path, src).map_err(|e| format!("{name}: {e}"))?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_srx-sn"));
    cmd.arg(subcommand).arg("--out-dir").arg(&out_dir);
    if subcommand == "emit-c11" {
        cmd.arg("--abi-dir").arg(&abi_dir);
    }
    let output = cmd
        .arg(&sn_path)
        .output()
        .map_err(|e| format!("{name}: {e}"))?;
    let has_artifact = [&out_dir, &abi_dir]
        .into_iter()
        .any(|dir| fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()));
    fs::remove_dir_all(&root).map_err(|e| format!("{name}: {e}"))?;
    Ok(output.status.success() || !output.stdout.is_empty() || has_artifact)
}

#[test]
fn out_of_range_literal_rejected_ir_int_range_before_emit() -> Result<(), String> {
    for (name, ret, body) in [
        ("let_u8", "U8", "let s: U8 = 300\n    s"),
        ("tail_return", "U8", "256"),
        (
            "early_return",
            "U8",
            "if b > 0 {\n        return 300\n    }\n    b",
        ),
        ("call_arg", "U8", "take(300)"),
        ("struct_field", "U8", "let p = P { b: 300 }\n    b"),
        ("some_payload", "Option<U8>", "Some(300)"),
        ("array_element", "U8", "let a: [U8; 2] = [1, 300]\n    b"),
        ("array_repeat", "U8", "let a: [U8; 2] = [300; 2]\n    b"),
        ("assign", "U8", "let s: U8 = 0\n    s = 300\n    s"),
        ("negative_into_unsigned", "U8", "0 - 1"),
        ("below_i8", "I8", "-129"),
        ("folded_sum", "U8", "200 + 100"),
        ("u32_overflow", "U32", "4294967296"),
        (
            "for_variable",
            "U8",
            "let s: U8 = 0\n    for k in 0..300 {\n        s = k\n    }\n    s",
        ),
    ] {
        let src = src_fn(ret, body);
        let errs = check_source(&format!("{name}.sn"), &src)
            .err()
            .ok_or_else(|| format!("{name}: expected check failure, got success"))?;
        if errs.len() != 1 || errs.iter().any(|d| d.code != "IR_INT_RANGE") {
            return Err(format!(
                "{name}: expected exactly one IR_INT_RANGE, got {errs:?}"
            ));
        }
        for subcommand in ["emit-c11", "emit-wasm"] {
            if cli_emit_writes_output(name, &src, subcommand)? {
                return Err(format!("{name}: {subcommand} produced output"));
            }
        }
    }
    Ok(())
}

#[test]
fn typed_narrowing_rejected_ir_int_narrow_before_emit() -> Result<(), String> {
    for (name, ret, body) in [
        ("call_arg", "U8", "take(x)"),
        ("annotated_let", "U8", "let s: U8 = x\n    s"),
        ("tail_return", "U8", "x"),
        ("signed_to_unsigned", "U64", "i"),
        ("signed_to_narrow", "U32", "i"),
        ("struct_field", "U8", "let p = P { b: x }\n    b"),
        ("compound_add", "U8", "let s: U8 = 1\n    s += x\n    s"),
        ("reduced_range_too_wide", "U8", "take(x % 300)"),
        ("arith_after_mask", "U8", "take((x & 255) + 1)"),
        (
            "for_variable",
            "U8",
            "let s: U8 = 0\n    for k in 0..x {\n        s = k\n    }\n    s",
        ),
        (
            "try_error_payload",
            "Result<U8, U8>",
            "let v = wide(x)?\n    Ok(v)",
        ),
    ] {
        let src = src_fn(ret, body);
        let errs = check_source(&format!("{name}.sn"), &src)
            .err()
            .ok_or_else(|| format!("{name}: expected check failure, got success"))?;
        if errs.len() != 1 || errs.iter().any(|d| d.code != "IR_INT_NARROW") {
            return Err(format!(
                "{name}: expected exactly one IR_INT_NARROW, got {errs:?}"
            ));
        }
        if !errs[0].message.contains("Hint:") {
            return Err(format!(
                "{name}: expected IR_INT_NARROW Hint, got {}",
                errs[0].message
            ));
        }
        for subcommand in ["emit-c11", "emit-wasm"] {
            if cli_emit_writes_output(&format!("narrow_{name}"), &src, subcommand)? {
                return Err(format!("{name}: {subcommand} produced output"));
            }
        }
    }
    Ok(())
}

#[test]
fn lossless_integer_values_accepted_without_narrowing_diagnostic() -> Result<(), String> {
    for (name, ret, body) in [
        ("max_u8_literal", "U8", "255"),
        ("min_i8_literal", "I8", "-128"),
        ("widening", "U64", "b"),
        ("mask", "U8", "take(x & 255)"),
        ("shift", "U8", "take(x >> 56)"),
        ("remainder", "U8", "take(x % 200)"),
        ("digit", "U8", "x % 10 + 48"),
        ("wrapping_add_in_type", "U8", "take(b + 1)"),
        ("literal_lhs_add", "U8", "take(1 + b)"),
        (
            "mask_assign",
            "U8",
            "let s: U8 = 1\n    s &= x\n    s %= x\n    s",
        ),
        (
            "for_literal_bounds",
            "U8",
            "let s: U8 = 0\n    for k in 0..256 {\n        s = k\n    }\n    s",
        ),
        ("unannotated_literal_let", "U8", "let n = 7\n    take(n)"),
    ] {
        let src = src_fn(ret, body);
        let ir = check_source(&format!("{name}.sn"), &src)
            .map_err(|errs| format!("{name}: expected check success, got {errs:?}"))?;
        if let Some(w) = ir.warnings.iter().find(|w| w.code.starts_with("IR_INT_")) {
            return Err(format!("{name}: unexpected warning {w:?}"));
        }
    }
    Ok(())
}

fn codes(name: &str, src: &str) -> Vec<String> {
    check_source(&format!("{name}.sn"), src)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn arm_local_types_come_from_the_arm_scope() {
    // A `U64` arm local shadows a narrower outer name.
    let shadow = "pub fn f(c: Bool, t: U8, w: U64) -> U64 ! {} {
    let y = if c {
        let t: U64 = w
        t
    } else {
        let t: U64 = w
        t
    }
    y
}
";
    assert_eq!(codes("shadow", shadow), Vec::<String>::new());
    let signed = "pub fn f(x: I64) -> Bool ! {} {
    let y = if true {
        let v: I64 = x
        v
    } else {
        let v: I64 = x
        v
    }
    y < 0
}
";
    assert_eq!(codes("signed_block", signed), Vec::<String>::new());
}

#[test]
fn a_literal_arm_takes_the_type_of_the_typed_arm() {
    for (name, body) in [
        ("literal_second", "let y = if b > 0 { b } else { 7 }\n    y"),
        ("literal_first", "let y = if b > 0 { 7 } else { b }\n    y"),
        (
            "literal_else_if",
            "let y = if b > 0 { b } else if x > 0 { 1 } else { 2 }\n    y",
        ),
        (
            "literal_match",
            "let y = match try_u8(x) {\n        None => 0,\n        Some(v) => v,\n    }\n    y",
        ),
    ] {
        assert_eq!(
            codes(name, &src_fn("U8", body)),
            Vec::<String>::new(),
            "{body}"
        );
    }
    // The literal arm must be in the range of that type.
    let body = "let y = if b > 0 { 300 } else { b }\n    y";
    assert_eq!(
        codes("literal_range", &src_fn("U8", body)),
        ["IR_INT_RANGE"]
    );
}

#[test]
fn no_trap_range_proof_uses_the_arm_scope_type() {
    let src = "@no_trap
pub fn f(c: Bool, t: U8, w: U64) -> U64 ! {} {
    let y = if c {
        let t: U64 = w
        t
    } else {
        let t: U64 = w
        t
    }
    y + 1
}
";
    assert_eq!(codes("no_trap_shadow", src), ["SN_NO_TRAP_VIOLATION"]);
}

#[test]
fn a_bit_operation_has_the_type_that_holds_both_typed_operands() {
    // `|` of `U8` and `U16` is a `U16`, also through an untyped `let`.
    let or = "pub fn f(x: U8, w: U16) -> U8 ! {} {
    let y = x | w
    y
}
";
    assert_eq!(codes("bit_or_join", or), ["IR_INT_NARROW"]);
    // An unsigned `&` clears bits only, so the left type holds the result.
    let and = "pub fn f(x: U8, w: U16) -> U8 ! {} {
    let y = x & w
    y
}
";
    assert_eq!(codes("bit_and_left", and), Vec::<String>::new());
    let literal_left = "pub fn f(x: U8) -> U8 ! {} {
    let y = 15 & x
    y
}
";
    assert_eq!(
        codes("bit_literal_left", literal_left),
        Vec::<String>::new()
    );
}

#[test]
fn compound_division_takes_the_operand_rule_of_division() {
    // `U64` with a signed operand has no arithmetic type, also in `/=` and `%=`.
    for (name, src, want) in [
        (
            "u64_div_signed",
            "pub fn f(a: U64, b: I8) -> U64 ! {} {\n    let y = a\n    y /= b\n    y\n}\n",
            "IR_INT_NARROW",
        ),
        (
            "u64_rem_signed",
            "pub fn f(a: U64, b: I8) -> U64 ! {} {\n    let y = a\n    y %= b\n    y\n}\n",
            "IR_INT_NARROW",
        ),
        (
            "signed_div_u64",
            "pub fn f(a: I8, b: U64) -> I8 ! {} {\n    let y = a\n    y /= b\n    y\n}\n",
            "IR_INT_NARROW",
        ),
        (
            "u64_element",
            "pub fn f(a: U64, b: I8) -> U64 ! {} {\n    let s: [U64; 2] = [a, 1]\n    s[0] /= b\n    s[0]\n}\n",
            "IR_INT_NARROW",
        ),
        // A literal takes the type of the place, so it must be in range.
        (
            "negative_literal",
            "pub fn f(a: U8) -> U8 ! {} {\n    let y = a\n    y /= -1\n    y\n}\n",
            "IR_INT_RANGE",
        ),
        (
            "wide_literal",
            "pub fn f(a: U8) -> U8 ! {} {\n    let y = a\n    y %= 999999\n    y\n}\n",
            "IR_INT_RANGE",
        ),
    ] {
        assert_eq!(codes(name, src), [want], "{name}");
    }
    // Operands with a common type stay valid.
    let ok = "pub fn f(a: U8, b: I8, c: I16, d: U64) -> I8 ! {} {
    let x = a
    x /= b
    let y = b
    y %= c
    y /= -1
    let z = d
    z /= 2
    y
}
";
    assert_eq!(codes("common_type", ok), Vec::<String>::new());
}

fn read_fn(ret: &str, body: &str) -> String {
    format!(
        "pub struct W {{ v: U64 }}
pub enum E {{ A(U64), B }}
pub fn take(v: U8) -> U8 ! {{}} {{ v }}
pub fn f(x: U64, b: U8) -> {ret} ! {{}} {{
    {body}
}}
"
    )
}

const ARMS: &str = "{\n        Some(v) => v,\n        None => 0,\n    }";

#[test]
fn a_read_from_an_inferred_aggregate_is_checked_for_narrowing() {
    let option = |let_o: &str| format!("{let_o}\n    match o {ARMS}");
    let variant = |let_e: &str| {
        format!("{let_e}\n    match e {{\n        E::A(v) => v,\n        E::B => 0,\n    }}")
    };
    let mut wrong = Vec::new();
    for (name, ret, body) in [
        ("element", "U8", "let t = [x, x]\n    t[0]".to_owned()),
        ("repeat", "U8", "let t = [x; 4]\n    t[0]".to_owned()),
        ("literal_index", "U8", "[x, x][0]".to_owned()),
        ("nested", "U8", "[[x, x], [x, x]][1][1]".to_owned()),
        (
            "let_element",
            "U8",
            "let t = [x]\n    let v: U8 = t[0]\n    v".to_owned(),
        ),
        (
            "untyped_let",
            "U8",
            "let t = [x]\n    let v = t[0]\n    v".to_owned(),
        ),
        ("call_arg", "U8", "let t = [x]\n    take(t[0])".to_owned()),
        ("operand", "U8", "let t = [x]\n    b + t[0]".to_owned()),
        (
            "compound",
            "U8",
            "let t = [x]\n    let s: U8 = 0\n    s += t[0]\n    s".to_owned(),
        ),
        (
            "if_array",
            "U8",
            "let t = if b > 0 { [x] } else { [x] }\n    t[0]".to_owned(),
        ),
        (
            "match_array",
            "U8",
            "let t = match b {\n        0 => [x],\n        _ => [x],\n    }\n    t[0]".to_owned(),
        ),
        (
            "if_struct",
            "U8",
            "let t = if b > 0 { W { v: x } } else { W { v: x } }\n    t.v".to_owned(),
        ),
        (
            "match_struct",
            "U8",
            "let t = match b {\n        0 => W { v: x },\n        _ => W { v: x },\n    }\n    t.v"
                .to_owned(),
        ),
        (
            "struct_element",
            "U8",
            "let t = [W { v: x }]\n    let q = t[0]\n    q.v".to_owned(),
        ),
        ("some", "U8", option("let o = Some(x)")),
        (
            "some_array",
            "U8",
            "let o = Some([x])\n    match o {\n        Some(t) => t[0],\n        None => 0,\n    }"
                .to_owned(),
        ),
        ("some_direct", "U8", format!("match Some(x) {ARMS}")),
        (
            "if_some",
            "U8",
            option("let o = if b > 0 { Some(x) } else { None }"),
        ),
        (
            "if_none",
            "U8",
            option("let o = if b > 0 { None } else { Some(x) }"),
        ),
        (
            "nested_some",
            "U8",
            format!(
                "let p = Some(Some(x))\n    match p {{\n        Some(o) => match o {ARMS},\n        None => 0,\n    }}"
            ),
        ),
        (
            "ok",
            "U8",
            "let r = Ok(x)\n    match r {\n        Ok(v) => v,\n        Err(e) => 0,\n    }"
                .to_owned(),
        ),
        (
            "err",
            "U8",
            "let r = Err(x)\n    match r {\n        Ok(v) => 0,\n        Err(e) => e,\n    }"
                .to_owned(),
        ),
        ("variant", "U8", variant("let e = E::A(x)")),
        ("unit_variant", "U8", variant("let e = E::B")),
        (
            "try_direct",
            "Option<U8>",
            "let v = Some(x)?\n    Some(v)".to_owned(),
        ),
        (
            "try_local",
            "Option<U8>",
            "let o = Some(x)\n    let v = o?\n    Some(v)".to_owned(),
        ),
    ] {
        let got = codes(name, &read_fn(ret, &body));
        if got != ["IR_INT_NARROW"] {
            wrong.push(format!("{name}: {got:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "want IR_INT_NARROW:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn a_read_from_an_inferred_aggregate_that_fits_stays_accepted() {
    let option = |let_o: &str| format!("{let_o}\n    match o {ARMS}");
    // The IR type inference guesses the other side of `Ok(b)` and `Err(b)`.
    // An arm for that side is dead code, so the check must skip it.
    let result = |let_r: &str| {
        format!("{let_r}\n    match r {{\n        Ok(v) => v,\n        Err(e) => e,\n    }}")
    };
    for (name, body) in [
        ("element", "let t = [b, b]\n    t[0]".to_owned()),
        ("repeat", "let t = [b; 4]\n    t[1]".to_owned()),
        ("nested", "[[b], [b]][1][0]".to_owned()),
        (
            "if_array",
            "let t = if x > 0 { [b] } else { [b] }\n    t[0]".to_owned(),
        ),
        ("some", option("let o = Some(b)")),
        (
            "if_none",
            option("let o = if x > 0 { None } else { Some(b) }"),
        ),
        // A literal arm takes the type of the typed arm.
        (
            "literal_arm_last",
            "let t = if x > 0 { [b] } else { [0] }\n    t[0]".to_owned(),
        ),
        (
            "literal_arm_first",
            "let t = if x > 0 { [0] } else { [b] }\n    t[0]".to_owned(),
        ),
        (
            "literal_arm_some",
            option("let o = if x > 0 { Some(b) } else { Some(0) }"),
        ),
        (
            "literal_arm_chain",
            option("let o = if x > 1 { Some(b) } else if x > 0 { Some(0) } else { Some(1) }"),
        ),
        (
            "literal_arm_match",
            "let t = match x {\n        0 => [0],\n        _ => [b],\n    }\n    t[0]".to_owned(),
        ),
        ("ok", result("let r = Ok(b)")),
        ("err", result("let r = Err(b)")),
        (
            "ok_or_err",
            result("let r = if x > 0 { Ok(b) } else { Err(b) }"),
        ),
    ] {
        let src = read_fn("U8", &body);
        assert_eq!(codes(name, &src), Vec::<String>::new(), "{name}");
    }
}
