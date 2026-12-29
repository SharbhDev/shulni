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
