//! Integration tests for `RFC-H4` `Backend Tier 2` `WASI 0.3` Effect-to-WIT table,
//! `sharbh:core@2.0.0` marker, and `SN-INV-01` `Secret<T>` export rejection.

use srx_sn::catalog::DIAG_SN_SECRET_WIT_EXPORT;
use srx_sn::check_source;
use srx_sn::frontend::Effect;
use srx_sn::ir::EffectSet;
use srx_sn::wasm::{SHARBH_CORE_WIT_CONTRACT, effect_to_wit_bindings, emit_wasm};

#[test]
fn effect_to_wit_table_covers_pure_and_declared_effects() {
    assert_eq!(SHARBH_CORE_WIT_CONTRACT, "sharbh:core@2.0.0");
    assert!(effect_to_wit_bindings(EffectSet::default()).is_empty());

    let io_timer = EffectSet::from_slice(&[Effect::Io, Effect::Timer, Effect::Alloc]);
    let bindings = effect_to_wit_bindings(io_timer);
    assert_eq!(bindings.len(), 3);
    assert!(
        bindings
            .iter()
            .any(|b| b.effect == Effect::Alloc && b.wit_interface.is_none())
    );
    assert!(
        bindings
            .iter()
            .any(|b| b.wit_interface == Some("wasi:io/streams@0.3.0"))
    );
    assert!(
        bindings
            .iter()
            .any(|b| b.wit_interface == Some("wasi:clocks/monotonic-clock@0.3.0"))
    );

    let pqc = EffectSet::from_slice(&[Effect::PqcSign]);
    let pqc_bindings = effect_to_wit_bindings(pqc);
    assert_eq!(
        pqc_bindings[0].wit_interface,
        Some("srx:pqc-sign/ops@0.3.0")
    );
}

#[test]
fn pure_module_emits_zero_imports_and_secret_export_fails_sn_inv_01() -> Result<(), String> {
    let pure_src = "pub fn add(a: U64, b: U64) -> U64 ! {} { a + b }\n";
    let pure_ir = check_source("pure.sn", pure_src).map_err(|e| format!("{e:?}"))?;
    let pure_art = emit_wasm(&pure_ir, "pure").map_err(|e| format!("{e:?}"))?;
    assert!(
        pure_art
            .wit_source
            .contains("// sharbh-core: sharbh:core@2.0.0")
    );
    assert!(!pure_art.wit_source.contains("import "));

    let untrusted_param_src = "pub fn leak(s: Secret<Bytes>) -> U64 ! {} { 0 }\n";
    let param_ir =
        check_source("leak_param.sn", untrusted_param_src).map_err(|e| format!("{e:?}"))?;
    let param_err = emit_wasm(&param_ir, "leak_param").err().unwrap_or_default();
    assert!(
        param_err
            .iter()
            .any(|d| d.code == DIAG_SN_SECRET_WIT_EXPORT),
        "expected {DIAG_SN_SECRET_WIT_EXPORT}, got {param_err:?}"
    );

    let mut ret_ir = pure_ir;
    ret_ir.functions[0].ret_is_secret = true;
    let ret_err = emit_wasm(&ret_ir, "leak_ret").err().unwrap_or_default();
    assert!(
        ret_err.iter().any(|d| d.code == DIAG_SN_SECRET_WIT_EXPORT),
        "expected {DIAG_SN_SECRET_WIT_EXPORT} on secret return, got {ret_err:?}"
    );
    Ok(())
}

#[test]
fn multi_effect_extern_emits_all_declared_wit_imports() -> Result<(), String> {
    let src = concat!(
        "extern fn io_tick(fd: U32) -> U64 ! {Io, Timer}\n",
        "pub fn step(fd: U32) -> U64 ! {Io, Timer} { io_tick(fd) }\n",
    );
    let ir = check_source("multi_effect.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = emit_wasm(&ir, "multi_effect").map_err(|e| format!("{e:?}"))?;
    assert!(
        art.wit_source.contains("import wasi:io/streams@0.3.0;"),
        "expected wasi:io/streams@0.3.0 import, got:\n{}",
        art.wit_source
    );
    assert!(
        art.wit_source
            .contains("import wasi:clocks/monotonic-clock@0.3.0;"),
        "expected wasi:clocks/monotonic-clock@0.3.0 import, got:\n{}",
        art.wit_source
    );

    let pure_src = "pub fn pure_add(a: U64, b: U64) -> U64 ! {} { a + b }\n";
    let pure_ir = check_source("pure_multi.sn", pure_src).map_err(|e| format!("{e:?}"))?;
    let pure_art = emit_wasm(&pure_ir, "pure_multi").map_err(|e| format!("{e:?}"))?;
    assert!(!pure_art.wit_source.contains("import "));
    Ok(())
}
