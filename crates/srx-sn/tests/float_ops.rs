//! Regression tests for float operands on integer-only operators, float conditions,
//! and implicit float-to-integer conversion.

use srx_sn::c11::emit_c11;
use srx_sn::check_source;
use srx_sn::frontend::{Diagnostic, parse_module};
use srx_sn::ir::ModuleIr;
use srx_sn::wasm::emit_wasm;
use std::fs;
use std::path::Path;
use std::process::Command;

const PRELUDE: &str = "\
pub struct P {
    v: U32,
}
pub enum E {
    V(U32),
    W,
}
pub enum C {
    A,
    B,
}
pub interface Step {
    fn step(self: Self, k: U32) -> U64 ! {}
}
impl Step for P {
    fn step(self: P, k: U32) -> U64 ! {} {
        k
    }
}
extern fn take(v: U32) -> U32 ! {}
extern fn tick(v: U64) -> U64 ! {Timer}
pub fn sink(v: U64) -> U64 ! {} {
    v
}
pub fn fails(x: F64) -> Result<U32, F64> ! {} {
    Err(x)
}
";

fn check_errs(name: &str, src: &str) -> Result<Vec<Diagnostic>, String> {
    check_source(name, src)
        .err()
        .ok_or_else(|| format!("{name}: expected check failure, got success"))
}

fn assert_single_code(name: &str, src: &str, code: &str) -> Result<(), String> {
    let errs = check_errs(name, src)?;
    let hits = errs.iter().filter(|d| d.code == code).count();
    if hits == 1 && errs.len() == 1 {
        Ok(())
    } else {
        Err(format!("{name}: expected exactly one {code}, got {errs:?}"))
    }
}

fn prelude_fn(ret: &str, effects: &str, body: &str) -> String {
    format!(
        "{PRELUDE}pub fn f(x: F64, w: F32, n: U64) -> {ret} ! {{{effects}}} {{\n    {body}\n}}\n"
    )
}

/// Runs one emit subcommand of the CLI and returns whether it wrote any artifact.
fn cli_emit_writes_output(name: &str, src: &str, subcommand: &str) -> Result<bool, String> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "float_ops_{}_{subcommand}_{name}",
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

fn assert_rejected_everywhere(name: &str, src: &str, code: &str) -> Result<(), String> {
    assert_single_code(&format!("{name}.sn"), src, code)?;
    for subcommand in ["emit-c11", "emit-wasm"] {
        if cli_emit_writes_output(name, src, subcommand)? {
            return Err(format!("{name}: {subcommand} produced output"));
        }
    }
    Ok(())
}

#[test]
fn float_operand_on_integer_only_operator_rejected_ir_float_op() -> Result<(), String> {
    for (name, body) in [
        ("rem", "let r = x % y\n    0"),
        ("rem_int_rhs", "let r = x % n\n    0"),
        ("bit_and", "let r = x & y\n    0"),
        ("bit_or", "let r = n | y\n    0"),
        ("bit_xor", "let r = x ^ n\n    0"),
        ("shl", "let r = x << n\n    0"),
        ("shr", "let r = n >> y\n    0"),
        ("bit_not", "let r = ~x\n    0"),
        ("not", "let r = !x\n    0"),
        ("and", "let r = x && true\n    0"),
        ("or", "let r = true || y\n    0"),
        ("rem_assign", "let z = x\n    z %= y\n    0"),
        ("and_assign", "let z = x\n    z &= y\n    0"),
        ("shl_assign", "let z = n\n    z <<= y\n    0"),
        ("rem_into_int_let", "let k: U32 = x % y\n    0"),
        ("rem_into_int_assign", "let m = n\n    m += x % y\n    m"),
        ("rem_into_int_return", "x % y"),
    ] {
        let src = format!("pub fn f(x: F64, y: F64, n: U64) -> U64 ! {{}} {{\n    {body}\n}}\n");
        assert_single_code(&format!("{name}.sn"), &src, "IR_FLOAT_OP")?;
    }
    Ok(())
}

#[test]
fn implicit_float_to_int_conversion_rejected_ir_float_to_int() -> Result<(), String> {
    for (name, ret, body) in [
        ("tail_return", "U32", "x"),
        ("f32_tail_return", "I64", "w"),
        ("if_tail_return", "U32", "if n > 0 { x } else { 0 }"),
        (
            "early_return",
            "U64",
            "if n > 0 {\n        return x\n    }\n    0",
        ),
        ("annotated_let", "U64", "let k: U32 = x\n    0"),
        ("assign", "U64", "let m = n\n    m = x\n    m"),
        ("compound_assign", "U64", "let m = n\n    m += x\n    m"),
        ("fn_call_arg", "U64", "sink(x)"),
        ("extern_call_arg", "U64", "let t = take(x)\n    0"),
        ("struct_field", "U64", "let p = P { v: x }\n    0"),
        (
            "for_range_bound",
            "U64",
            "for i in 0..x {\n        sink(i)\n    }\n    0",
        ),
    ] {
        let src = prelude_fn(ret, "", body);
        assert_single_code(&format!("{name}.sn"), &src, "IR_FLOAT_TO_INT")?;
    }
    Ok(())
}

#[test]
fn float_into_nested_integer_sink_rejected_ir_float_to_int_before_emit() -> Result<(), String> {
    for (name, ret, body) in [
        ("some_payload", "Option<U32>", "Some(x)"),
        ("return_some_payload", "Option<U32>", "return Some(x)"),
        (
            "if_some_payload",
            "Option<U32>",
            "if n > 0 { Some(x) } else { None }",
        ),
        ("ok_payload", "Result<U32, U32>", "Ok(x)"),
        ("err_payload", "Result<U32, U32>", "Err(x)"),
        ("variant_payload", "E", "V(x)"),
        (
            "array_lit_element",
            "U64",
            "let a: [U32; 2] = [1, x]\n    0",
        ),
        ("array_lit_inferred_element", "U64", "let a = [n, x]\n    0"),
        (
            "array_repeat_element",
            "U64",
            "let a: [U32; 3] = [x; 3]\n    0",
        ),
        (
            "try_error_payload",
            "Result<U32, U32>",
            "let v = fails(x)?\n    Ok(v)",
        ),
        (
            "method_call_arg",
            "U64",
            "let p = P { v: 1 }\n    p.step(x)",
        ),
        ("builtin_call_arg", "U64", "let h = handle_new(x, 1)\n    0"),
        ("array_index", "U64", "let a = [1, 2, 3]\n    a[x]"),
        (
            "array_index_assign",
            "U64",
            "let a = [1, 2, 3]\n    a[x] = 4\n    0",
        ),
    ] {
        let src = prelude_fn(ret, "", body);
        assert_rejected_everywhere(name, &src, "IR_FLOAT_TO_INT")?;
    }
    let const_src = "const A: F64 = 1\nconst K: U32 = A\npub fn f() -> U32 ! {} {\n    K\n}\n";
    assert_rejected_everywhere("const_initializer", const_src, "IR_FLOAT_TO_INT")
}

#[test]
fn float_into_non_integer_scalar_rejected_ir_float_to_int_before_emit() -> Result<(), String> {
    for (name, ret, body) in [
        ("unit_enum_tail", "C", "x"),
        ("unit_enum_let", "U64", "let c: C = w\n    0"),
        ("handle_tail", "Handle<U32>", "x"),
        ("secret_let", "U64", "let s: Secret<U64> = x\n    0"),
        ("bool_let", "U64", "let b: Bool = x\n    0"),
        (
            "bool_let_then_if",
            "U64",
            "let b: Bool = x\n    if b {\n        return 1\n    }\n    0",
        ),
        ("bool_tail", "Bool", "w"),
    ] {
        let src = prelude_fn(ret, "", body);
        assert_rejected_everywhere(name, &src, "IR_FLOAT_TO_INT")?;
    }
    Ok(())
}

#[test]
fn float_condition_or_scrutinee_rejected_ir_float_cond_before_emit() -> Result<(), String> {
    for (name, effects, body) in [
        ("if_condition", "", "if x {\n        return 1\n    }\n    0"),
        ("if_value_condition", "", "if w { 1 } else { 0 }"),
        (
            "while_condition",
            "",
            "while x {\n        return 1\n    }\n    0",
        ),
        ("match_scrutinee", "", "match x {\n        _ => 0,\n    }"),
        (
            "yield_if_condition",
            "Timer",
            "if x {\n        let b = tick(1)\n    }\n    n",
        ),
        (
            "yield_match_scrutinee",
            "Timer",
            "match x {\n        _ => tick(n),\n    }",
        ),
        (
            "yield_while_condition",
            "Timer",
            "let a = tick(1)\n    while x {\n        let b = tick(2)\n    }\n    a",
        ),
    ] {
        let src = prelude_fn("U64", effects, body);
        assert_rejected_everywhere(name, &src, "IR_FLOAT_COND")?;
    }
    Ok(())
}

#[test]
fn verified_audit_repro_fails_check() -> Result<(), String> {
    let src = "\
pub fn rem(x: F64, y: F64) -> F64 ! {} {
    x % y
}

pub fn trunc(x: F64) -> U32 ! {} {
    x
}
";
    let errs = check_errs("repro.sn", src)?;
    let codes: Vec<&str> = errs.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["IR_FLOAT_OP", "IR_FLOAT_TO_INT"], "{errs:?}");
    Ok(())
}

#[test]
fn float_arithmetic_int_ops_and_int_to_float_emit_expected_c() -> Result<(), String> {
    let src = "\
pub fn fadd(x: F64, y: F64) -> F64 ! {} {
    let a = x + y
    let b = a - y
    let c = b * x
    c / y
}
pub fn widen(n: U32, x: F32) -> F64 ! {} {
    let w: F64 = n
    let lt = x < 1
    if lt {
        return w
    }
    w + x
}
pub fn ints(a: U64, b: U64, s: I64) -> U64 ! {} {
    let r = a % b
    let q = r & b | a ^ 3
    let sh = q << 2 >> 1
    let m = s % 7
    let ok = !(a == b) && (a > 0 || b > 0)
    if ok {
        return ~sh
    }
    wrap_add(as_u64_wrap(m), sh)
}
";
    let module = check_source("ok.sn", src).map_err(|e| format!("{e:?}"))?;
    let c = emit_c11(&module, "ok")
        .map_err(|e| format!("{e:?}"))?
        .c_source;
    for snippet in [
        "(double)((double)(sn_v_x) + (double)(sn_v_y));",
        ") - (double)(sn_v_y));",
        ") * (double)(sn_v_x));",
        ") / (double)(sn_v_y));",
        " = (double)(sn_v_n);",
        "(uint8_t)(((double)(sn_v_x) < (double)((uint64_t)1ull)) ? 1u : 0u);",
        "srx_sn_rem_u64((uint64_t)(sn_v_a), (uint64_t)(sn_v_b));",
        ") & (uint64_t)(sn_v_b));",
        ") << 2u);",
        "srx_sn_rem_i64((int64_t)(sn_v_s), (int64_t)((uint64_t)7ull));",
        " == 0u ? 1u : 0u);",
        "(uint64_t)(~((uint64_t)(",
    ] {
        assert!(c.contains(snippet), "missing C snippet: {snippet}\n{c}");
    }
    assert!(
        !c.contains("(uint64_t)(sn_v_x)") && !c.contains("(uint64_t)(sn_v_y)"),
        "float parameter cast to an integer:\n{c}"
    );
    Ok(())
}

/// Checks `ok_body` under `sig`, then swaps in the unchecked `bad_body`.
fn module_with_swapped_body(sig: &str, ok_body: &str, bad_body: &str) -> Result<ModuleIr, String> {
    let ok_src = format!("{PRELUDE}{sig} {{\n    {ok_body}\n}}\n");
    let bad_src = format!("{PRELUDE}{sig} {{\n    {bad_body}\n}}\n");
    let mut module = check_source("ok.sn", &ok_src).map_err(|e| format!("{e:?}"))?;
    let bad_ast = parse_module("bad.sn", &bad_src).map_err(|e| format!("{e:?}"))?;
    let (Some(func), Some(bad_fn)) = (
        module.functions.iter_mut().find(|f| f.name == "f"),
        bad_ast.functions.iter().find(|f| f.name == "f"),
    ) else {
        return Err("expected function 'f' in each module".to_owned());
    };
    func.body.clone_from(&bad_fn.body);
    Ok(module)
}

/// Emits C11 for the module that `module_with_swapped_body` makes.
fn emit_with_swapped_body(
    sig: &str,
    ok_body: &str,
    bad_body: &str,
) -> Result<Vec<Diagnostic>, String> {
    let module = module_with_swapped_body(sig, ok_body, bad_body)?;
    emit_c11(&module, "bypass")
        .err()
        .ok_or_else(|| format!("{bad_body}: expected C11 emit failure"))
}

#[test]
fn c11_emitter_refuses_float_forms_when_ir_check_is_bypassed() -> Result<(), String> {
    let scalar = "pub fn f(x: F64, y: F64, n: U64) -> U64 ! {}";
    let option = "pub fn f(x: F64, y: F64, n: U64) -> Option<U32> ! {}";
    let unit_enum = "pub fn f(x: F64, y: F64, n: U64) -> C ! {}";
    let yielding = "pub fn f(x: F64, y: F64, n: U64) -> U64 ! {Timer}";
    let tick = "let a = tick(n)\n    a";
    for (sig, ok_body, bad_body, code) in [
        (scalar, "n", "let r = x % y\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = x & n\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = n << y\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = ~x\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = !x\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = x && true\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let r = false || y\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "let z = x\n    z %= y\n    0", "C11_FLOAT_OP"),
        (scalar, "n", "x", "C11_FLOAT_TO_INT"),
        (scalar, "n", "let k: U32 = x\n    0", "C11_FLOAT_TO_INT"),
        (scalar, "n", "let a = [1, 2]\n    a[x]", "C11_FLOAT_TO_INT"),
        (
            scalar,
            "n",
            "let a = [1, 2]\n    a[x] = 3\n    0",
            "C11_FLOAT_TO_INT",
        ),
        (scalar, "n", "let e = V(x)\n    0", "C11_FLOAT_TO_INT"),
        (scalar, "n", "let b: Bool = x\n    0", "C11_FLOAT_TO_INT"),
        (unit_enum, "A", "x", "C11_FLOAT_TO_INT"),
        (unit_enum, "A", "let c: C = y\n    A", "C11_FLOAT_TO_INT"),
        (option, "None", "Some(x)", "C11_FLOAT_TO_INT"),
        (scalar, "n", "if x { 1 } else { 0 }", "C11_FLOAT_COND"),
        (
            scalar,
            "n",
            "while y {\n        return 1\n    }\n    0",
            "C11_FLOAT_COND",
        ),
        (
            scalar,
            "n",
            "match x {\n        _ => 0,\n    }",
            "C11_FLOAT_COND",
        ),
        (
            yielding,
            tick,
            "if x {\n        let b = tick(n)\n    }\n    n",
            "C11_FLOAT_COND",
        ),
        (
            yielding,
            tick,
            "let a = tick(n)\n    while x {\n        let b = tick(n)\n    }\n    a",
            "C11_FLOAT_COND",
        ),
        (
            yielding,
            tick,
            "match x {\n        _ => tick(n),\n    }",
            "C11_FLOAT_COND",
        ),
    ] {
        let errs = emit_with_swapped_body(sig, ok_body, bad_body)?;
        assert!(
            errs.iter().any(|d| d.code == code),
            "{bad_body}: expected {code}, got {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn wasm_emitter_refuses_float_forms_when_ir_check_is_bypassed() -> Result<(), String> {
    let scalar = "pub fn f(x: F64, y: F64, n: U64) -> U64 ! {}";
    let unit_enum = "pub fn f(x: F64, y: F64, n: U64) -> C ! {}";
    for (sig, ok_body, bad_body, code) in [
        (scalar, "n", "x", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let k: U32 = y\n    0", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let b: Bool = x\n    0", "WASM_FLOAT_TO_INT"),
        (unit_enum, "A", "x", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let r = x % y\n    0", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let r = x & n\n    0", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let r = ~x\n    0", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "let a = [1, 2]\n    a[x]", "WASM_FLOAT_TO_INT"),
        (scalar, "n", "if x { 1 } else { 0 }", "WASM_FLOAT_TO_INT"),
        (
            scalar,
            "n",
            "match x {\n        _ => 0,\n    }",
            "WASM_FLOAT_TO_INT",
        ),
        (scalar, "n", "let r = !x\n    0", "WASM_FLOAT_OP"),
    ] {
        let module = module_with_swapped_body(sig, ok_body, bad_body)?;
        let errs = emit_wasm(&module, "bypass")
            .err()
            .ok_or_else(|| format!("{bad_body}: expected wasm emit failure"))?;
        assert!(
            errs.iter().any(|d| d.code == code),
            "{bad_body}: expected {code}, got {errs:?}"
        );
    }
    Ok(())
}
