//! Integration tests for `Verify Lane V1` (`crates/sn-verify`).

use sn_verify::{
    ObligationKind, VerifyConfig, VerifyLane, VerifyVerdict, verify_package, verify_source,
};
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
            "shulni-sn-verify-{tag}-{}-{nanos}",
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

#[test]
fn stdlib_sn_base_proves_math_arena_and_slab_obligations() -> Result<(), String> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/sn.toml");
    let report = verify_package(&manifest, &VerifyConfig::default())
        .map_err(|diags| format!("pkg check failed: {diags:?}"))?;

    assert!(
        !report.has_refuted(),
        "unexpected refuted function in stdlib/sn-base: {:#?}",
        report
            .functions
            .iter()
            .filter(|f| f.verdict == VerifyVerdict::Refuted)
            .collect::<Vec<_>>()
    );

    for name in [
        "trap_mul_u64",
        "trap_div_u64",
        "trap_rem_u64",
        "arena_alloc_zeroed",
        "arena_write_at",
        "arena_read_at",
        "slab_acquire",
        "slot_gen_at",
        "slot_state_at",
        "slot_set_state",
        "slot_release_at",
    ] {
        let fn_rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing function '{name}' in stdlib/sn-base report"))?;
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' to be proved, got {fn_rep:#?}"
        );
        assert!(
            fn_rep.proved > 0,
            "expected at least one proved obligation in '{name}', got {fn_rep:#?}"
        );
    }

    for name in [
        "arena_write_byte",
        "arena_read_byte",
        "check_slot_gen",
        "slab_state_of",
        "slab_begin_drain",
        "slab_complete_drain",
        "slab_release_live",
    ] {
        let fn_rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing function '{name}' in stdlib/sn-base report"))?;
        assert!(
            fn_rep.is_no_trap,
            "expected '{name}' to be annotated @no_trap, got {fn_rep:#?}"
        );
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' to be proved, got {fn_rep:#?}"
        );
    }

    for needle in [
        "inline_buf_set",
        "inline_buf_get",
        "inline_str_set",
        "inline_str_read_raw",
        "inline_str_byte_at",
    ] {
        let matches: Vec<_> = report
            .functions
            .iter()
            .filter(|f| f.name.contains(needle))
            .collect();
        for fn_rep in matches {
            assert_eq!(
                fn_rep.verdict,
                VerifyVerdict::Proved,
                "expected monomorphized '{}' to be proved, got {fn_rep:#?}",
                fn_rep.name
            );
            assert!(
                fn_rep.proved > 0,
                "expected at least one proved obligation in '{}', got {fn_rep:#?}",
                fn_rep.name
            );
        }
    }
    for needle in [
        "inline_buf_push",
        "inline_buf_get",
        "inline_str_push_ascii",
        "inline_str_push_utf8",
        "inline_str_is_valid_utf8",
        "inline_str_byte_at",
    ] {
        let matches: Vec<_> = report
            .functions
            .iter()
            .filter(|f| f.name.contains(needle))
            .collect();
        for fn_rep in matches {
            assert!(
                fn_rep.is_no_trap,
                "expected monomorphized '{}' to be @no_trap, got {fn_rep:#?}",
                fn_rep.name
            );
            assert_eq!(
                fn_rep.verdict,
                VerifyVerdict::Proved,
                "expected monomorphized '{}' to be proved, got {fn_rep:#?}",
                fn_rep.name
            );
        }
    }
    Ok(())
}

#[test]
fn all_four_stdlib_packages_verify_with_zero_false_refutations() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "../../stdlib/sn-base/sn.toml",
        "../../stdlib/sn-sys/sn.toml",
        "../../stdlib/sn-bridge/sn.toml",
        "../../stdlib/prangri-core/sn.toml",
        "../../stdlib/sharbh-core/sn.toml",
    ] {
        let manifest = manifest_dir.join(rel);
        let report = verify_package(&manifest, &VerifyConfig::default())
            .map_err(|diags| format!("pkg check failed for {rel}: {diags:?}"))?;
        let refuted: Vec<_> = report
            .functions
            .iter()
            .filter(|f| f.verdict == VerifyVerdict::Refuted)
            .collect();
        assert!(
            refuted.is_empty(),
            "unexpected refuted functions in {rel}: {refuted:#?}"
        );
        assert!(
            report.no_trap_count() > 0,
            "expected at least one @no_trap function in {rel}"
        );
        assert!(
            !report.has_strict_no_trap_failure(),
            "expected 100% @no_trap proved in {rel}: {:#?}",
            report
                .functions
                .iter()
                .filter(|f| f.is_no_trap && f.verdict != VerifyVerdict::Proved)
                .collect::<Vec<_>>()
        );
        let unproved: Vec<_> = report
            .functions
            .iter()
            .filter(|f| f.verdict != VerifyVerdict::Proved)
            .collect();
        assert!(
            unproved.is_empty(),
            "expected 100% proved functions in {rel}, got {unproved:#?}"
        );
        if rel.contains("sn-base") {
            let arena_read = report
                .find_fn("arena_read_byte")
                .ok_or("missing arena_read_byte in stdlib/sn-base")?;
            assert!(
                arena_read.is_no_trap,
                "expected 'arena_read_byte' to be annotated @no_trap, got {arena_read:#?}"
            );
            assert_eq!(
                arena_read.verdict,
                VerifyVerdict::Proved,
                "expected 'arena_read_byte' to be proved, got {arena_read:#?}"
            );
            let buf_gets: Vec<_> = report
                .functions
                .iter()
                .filter(|f| f.name.contains("inline_buf_get"))
                .collect();
            assert!(
                !buf_gets.is_empty(),
                "expected monomorphized inline_buf_get in stdlib/sn-base"
            );
            for fn_rep in buf_gets {
                assert!(
                    fn_rep.is_no_trap,
                    "expected '{}' to be annotated @no_trap, got {fn_rep:#?}",
                    fn_rep.name
                );
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected '{}' to be proved, got {fn_rep:#?}",
                    fn_rep.name
                );
            }
            for name in [
                "version_floor_from_persisted",
                "version_floor_check",
                "validate_slhdsa_192s_wire",
                "validate_compsig_wire",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/sn-base"))?;
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/sn-base, got {fn_rep:#?}"
                );
                assert!(
                    fn_rep.is_no_trap && fn_rep.refuted == 0 && fn_rep.unknown == 0,
                    "expected {name} @no_trap with zero refuted/unknown in stdlib/sn-base, got {fn_rep:#?}"
                );
            }
        }
        if rel.contains("sn-sys") {
            for name in [
                "reactor_bind_slot",
                "reactor_set_deadline",
                "reactor_clear_slot",
                "out_fds_set",
                "reactor_sweep_stuck_drains",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/sn-sys"))?;
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/sn-sys, got {fn_rep:#?}"
                );
                assert!(
                    fn_rep.proved > 0,
                    "expected proved obligations in {name} (stdlib/sn-sys), got {fn_rep:#?}"
                );
            }
            for name in [
                "reactor_submit_io",
                "reactor_cancel_io",
                "reactor_complete_io",
                "reactor_sweep_stuck_drains",
                "reactor_sweep_stuck_drains_capped",
                "reactor_complete_escalated_fd",
                "reactor_escalated_count",
                "reactor_has_unreported_escalations",
                "vault_keygen_handle",
                "vault_authorize_sign",
                "vault_revoke_slot",
                "vault_open_envelope_header",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/sn-sys"))?;
                assert!(
                    fn_rep.is_no_trap,
                    "expected {name} annotated @no_trap in stdlib/sn-sys, got {fn_rep:#?}"
                );
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/sn-sys, got {fn_rep:#?}"
                );
                assert!(
                    fn_rep.refuted == 0 && fn_rep.unknown == 0,
                    "expected {name} with zero refuted/unknown in stdlib/sn-sys, got {fn_rep:#?}"
                );
            }
        }
        if rel.contains("prangri-core") {
            let unproved: Vec<_> = report
                .functions
                .iter()
                .filter(|f| f.verdict != VerifyVerdict::Proved)
                .collect();
            assert!(
                unproved.is_empty(),
                "expected 100% proved functions in stdlib/prangri-core, got {unproved:#?}"
            );
            for name in [
                "overlay_push",
                "overlay_pop_top",
                "tv_oled_shift_mag",
                "diff_evaluate",
                "signal_add_node",
                "signal_set_parent",
                "signal_update_value",
                "recovery_record_reset",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/prangri-core"))?;
                assert!(
                    fn_rep.is_no_trap,
                    "expected {name} annotated @no_trap in stdlib/prangri-core, got {fn_rep:#?}"
                );
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/prangri-core, got {fn_rep:#?}"
                );
            }
        }
        if rel.contains("sharbh-core") {
            for name in [
                "reactor_bind_slot",
                "reactor_set_deadline",
                "reactor_clear_slot",
                "daemon_set_kind",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/sharbh-core"))?;
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/sharbh-core, got {fn_rep:#?}"
                );
                assert!(
                    fn_rep.proved > 0,
                    "expected proved obligations in {name} (stdlib/sharbh-core), got {fn_rep:#?}"
                );
            }
            for name in [
                "reactor_submit_io",
                "reactor_cancel_io",
                "reactor_complete_io",
                "daemon_open_session",
                "daemon_drain_session",
                "daemon_finish_drain",
                "daemon_close_session",
            ] {
                let fn_rep = report
                    .find_fn(name)
                    .ok_or_else(|| format!("missing {name} in stdlib/sharbh-core"))?;
                assert!(
                    fn_rep.is_no_trap,
                    "expected {name} annotated @no_trap in stdlib/sharbh-core, got {fn_rep:#?}"
                );
                assert_eq!(
                    fn_rep.verdict,
                    VerifyVerdict::Proved,
                    "expected {name} proved in stdlib/sharbh-core, got {fn_rep:#?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn contracts_requires_ensures_div_shift_and_arena_bounds() -> Result<(), String> {
    let src = "\
pub struct MiniArena {
    cursor: U32,
    buf: [U8; 256],
}

pub fn doubled(x: U32) -> U32 ! {} requires x >= 1 && x <= 100 ensures result >= 2 && result <= 200 {
    x + x
}

pub fn safe_div_shift(a: U64, b: U64, s: U64) -> U64 ! {} requires b != 0 && s < 64 {
    (a / b) >> s
}

pub fn arena_peek(a: &MiniArena, idx: U32) -> U8 ! {} requires a.cursor <= 256 && idx < a.cursor {
    a.buf[idx]
}
";
    let report = verify_source("contracts.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    for name in ["doubled", "safe_div_shift", "arena_peek"] {
        let fn_rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing '{name}'"))?;
        assert_eq!(
            fn_rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' proved, got {fn_rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn bounded_falsifier_refutes_bounds_div_and_ensures_with_scrubbed_cex() -> Result<(), String> {
    let src = "\
pub fn bad_index(a: [U64; 4], i: U64) -> U64 ! {} requires i <= 4 {
    a[i]
}

pub fn bad_div(a: U64, b: U64) -> U64 ! {} {
    a / b
}

pub fn bad_ensures(x: U64) -> U64 ! {} requires x <= 10 ensures result > 10 {
    x
}
";
    let report = verify_source("bad.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    let bi = report.find_fn("bad_index").ok_or("missing bad_index")?;
    assert_eq!(bi.verdict, VerifyVerdict::Refuted, "got {bi:#?}");
    assert!(bi.cex.contains("index=4"), "expected index=4 in {}", bi.cex);

    let bd = report.find_fn("bad_div").ok_or("missing bad_div")?;
    assert_eq!(bd.verdict, VerifyVerdict::Refuted, "got {bd:#?}");
    assert!(bd.cex.contains("b=0"), "expected b=0 in {}", bd.cex);

    let be = report.find_fn("bad_ensures").ok_or("missing bad_ensures")?;
    assert_eq!(be.verdict, VerifyVerdict::Refuted, "got {be:#?}");
    assert!(
        !be.cex.is_empty() && !be.cex.contains("/Users/"),
        "unexpected cex: {}",
        be.cex
    );
    Ok(())
}

#[test]
fn bounded_falsifier_value_budget_keeps_large_arrays_unknown() -> Result<(), String> {
    let src = "\
pub fn huge_repeat(x: U64) -> U64 ! {} {
    let a: [U64; 1152921504606846976] = [0; 1152921504606846976]
    10 / x
}

pub fn big_repeat(x: U64) -> U64 ! {} {
    let a: [U64; 1000000] = [0; 1000000]
    10 / x
}

pub fn big_param(m: [[[U8; 64]; 64]; 64], i: U64) -> U8 ! {} requires i <= 64 {
    m[i][0][0]
}

pub fn nested_param(m: [[[[[U8; 64]; 64]; 64]; 64]; 64], d: U64) -> U64 ! {} {
    1 / d
}

pub fn small_param(m: [[U64; 64]; 64], i: U64) -> U64 ! {} requires i <= 64 {
    m[i][0]
}
";
    let report = verify_source("budget.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in ["huge_repeat", "big_repeat", "big_param", "nested_param"] {
        let rep = report.find_fn(name).ok_or(format!("missing {name}"))?;
        assert_eq!(rep.verdict, VerifyVerdict::Unknown, "got {rep:#?}");
    }

    let small = report.find_fn("small_param").ok_or("missing small_param")?;
    assert_eq!(small.verdict, VerifyVerdict::Refuted, "got {small:#?}");
    assert!(
        small.cex.contains("index=64"),
        "expected index=64 in {}",
        small.cex
    );
    Ok(())
}

#[test]
fn sn_inv_01_marks_crypto_leaf_and_secret_unsupported() -> Result<(), String> {
    let src = "\
@crypto_leaf
pub fn leaf_op(x: U64) -> U64 ! {} {
    x
}

pub fn touch_secret(k: Secret<Bytes>) -> U64 ! {} {
    0
}
";
    let report = verify_source("sec.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let leaf = report.find_fn("leaf_op").ok_or("missing leaf_op")?;
    assert_eq!(leaf.verdict, VerifyVerdict::Unsupported);
    let sec = report
        .find_fn("touch_secret")
        .ok_or("missing touch_secret")?;
    assert_eq!(sec.verdict, VerifyVerdict::Unsupported);
    Ok(())
}

#[test]
fn opaque_callee_reports_unknown_not_proved() -> Result<(), String> {
    let src = "\
fn mystery(x: U64) -> U64 {
    x + 1
}

pub fn uses_mystery(x: U64) -> U64 ! {} ensures result > 0 {
    mystery(x)
}
";
    let report = verify_source("unknown.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let fn_rep = report
        .find_fn("uses_mystery")
        .ok_or("missing uses_mystery")?;
    assert_eq!(fn_rep.verdict, VerifyVerdict::Unknown, "got {fn_rep:#?}");
    Ok(())
}

#[test]
fn extern_callee_does_not_borrow_suffix_named_pure_summary() -> Result<(), String> {
    let src = "\
@trusted_extern
extern fn read_idx(x: U32) -> U32 ! {}

fn fake_read_idx(x: U32) -> U32 ! {} ensures result < 4 {
    if x >= 4 {
        return 3
    }
    x
}

pub fn victim(a: [U64; 4], i: U32) -> U64 ! {} {
    let k = read_idx(i)
    a[k]
}

pub fn victim_ensures(i: U32) -> U32 ! {} ensures result < 100 {
    let k = read_idx(i)
    if k < 4 {
        return 1
    }
    1000
}
";
    let report = verify_source("suffix_summary.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    for name in ["victim", "victim_ensures"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "extern result must stay opaque; got {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn extern_callee_does_not_borrow_suffix_named_fn_return_type() -> Result<(), String> {
    let src = "\
@trusted_extern
extern fn read_idx(x: U32) -> U64 ! {}

@trusted_extern
extern fn tick() -> U8 ! {Io}

fn io_read_idx(x: U32) -> U8 ! {Io} {
    tick()
}

pub fn victim(a: [U64; 256], i: U32) -> U64 ! {} {
    let k = read_idx(i)
    a[k]
}
";
    let report = verify_source("suffix_ret_ty.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let rep = report.find_fn("victim").ok_or("missing victim")?;
    assert_eq!(
        rep.verdict,
        VerifyVerdict::Unknown,
        "U64 extern result must not take the U8 bound of io_read_idx; got {rep:#?}"
    );
    Ok(())
}

#[test]
fn package_module_qualified_callee_summary_still_applies() -> Result<(), String> {
    let tmp = TempDir::new("qualified")?;
    fs::create_dir_all(tmp.path.join("src")).map_err(|e| e.to_string())?;
    fs::write(
        tmp.path.join("sn.toml"),
        "[package]\nname = \"qual\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        tmp.path.join("src/idx.sn"),
        "pub fn clamp_idx(i: U32) -> U32 ! {} ensures result < 4 {\n    if i >= 4 {\n        return 3\n    }\n    i\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        tmp.path.join("src/lib.sn"),
        "use idx::clamp_idx\n\npub fn read_imported(a: [U64; 4], i: U32) -> U64 ! {} {\n    let k = clamp_idx(i)\n    a[k]\n}\n\npub fn read_qualified(a: [U64; 4], i: U32) -> U64 ! {} {\n    let k = idx::clamp_idx(i)\n    a[k]\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let report = verify_package(&tmp.path.join("sn.toml"), &VerifyConfig::default())
        .map_err(|diags| format!("pkg-check failed: {diags:?}"))?;
    for name in ["read_imported", "read_qualified"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(rep.verdict, VerifyVerdict::Proved, "got {rep:#?}");
    }
    Ok(())
}

#[test]
fn provenance_cache_hits_and_invalidates_on_body_change() -> Result<(), String> {
    let tmp = TempDir::new("cache")?;
    let cfg = VerifyConfig {
        cache_dir: Some(tmp.path.clone()),
        ..VerifyConfig::default()
    };
    let src_v1 =
        "pub fn safe_id(x: U32) -> U32 ! {} requires x <= 10 ensures result <= 10 {\n    x\n}\n";
    let src_v2 = "pub fn safe_id(x: U32) -> U32 ! {} requires x <= 10 ensures result <= 10 {\n    x + 1\n}\n";

    let r1 = verify_source("c.sn", src_v1, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(!r1.functions[0].cache_hit);
    assert_eq!(r1.functions[0].verdict, VerifyVerdict::Proved);

    let r2 = verify_source("c.sn", src_v1, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(r2.functions[0].cache_hit);
    assert_eq!(r2.functions[0].verdict, VerifyVerdict::Proved);

    let r3 = verify_source("c.sn", src_v2, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(!r3.functions[0].cache_hit);
    assert_eq!(r3.functions[0].verdict, VerifyVerdict::Refuted);
    Ok(())
}

#[test]
fn cli_binary_check_and_pkg_check_jsonl_roundtrip() -> Result<(), String> {
    let bin = env!("CARGO_BIN_EXE_sn-verify");
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/sn-base/sn.toml");
    let out = Command::new(bin)
        .args(["pkg-check"])
        .arg(&manifest)
        .arg("--json")
        .output()
        .map_err(|e| format!("failed running sn-verify: {e}"))?;
    assert!(
        out.status.success(),
        "expected exit 0 for stdlib/sn-base: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"verdict\":\"proved\""), "got: {stdout}");
    assert!(stdout.contains("\"fn\""), "got: {stdout}");
    assert!(
        !stdout.contains("/Users/"),
        "host path leaked in JSONL: {stdout}"
    );

    let tmp = TempDir::new("cli")?;
    let bad = tmp.path.join("bad.sn");
    fs::write(
        &bad,
        "pub fn boom(a: U64, b: U64) -> U64 ! {} {\n    a / b\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let out_bad = Command::new(bin)
        .args(["check"])
        .arg(&bad)
        .arg("--json")
        .output()
        .map_err(|e| format!("failed running sn-verify check: {e}"))?;
    assert_eq!(out_bad.status.code(), Some(1));
    let bad_stdout = String::from_utf8_lossy(&out_bad.stdout);
    assert!(
        bad_stdout.contains("\"verdict\":\"refuted\""),
        "got: {bad_stdout}"
    );
    Ok(())
}

#[test]
fn seam_requires_else_early_return_proves_body_skips_ensures_and_refutes_bad_fallback()
-> Result<(), String> {
    let src = "\
pub fn safe_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {
    Some(a / b)
}

pub fn guard_skips_ensures(x: U32) -> U32 ! {} requires x > 0 else 0 ensures result >= 1 {
    x
}

pub fn bad_fallback_bounds(a: [U64; 4], i: U64) -> U64 ! {} requires i < 4 else a[i] {
    a[i]
}
";
    let report = verify_source("seam_guards.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    let sd = report.find_fn("safe_div").ok_or("missing safe_div")?;
    assert_eq!(sd.verdict, VerifyVerdict::Proved, "got {sd:#?}");
    assert!(sd.proved > 0, "expected proved division in {sd:#?}");

    let gse = report
        .find_fn("guard_skips_ensures")
        .ok_or("missing guard_skips_ensures")?;
    assert_eq!(gse.verdict, VerifyVerdict::Proved, "got {gse:#?}");

    let bfb = report
        .find_fn("bad_fallback_bounds")
        .ok_or("missing bad_fallback_bounds")?;
    assert_eq!(bfb.verdict, VerifyVerdict::Refuted, "got {bfb:#?}");
    assert!(
        bfb.cex.contains("index=4"),
        "expected index=4 in {}",
        bfb.cex
    );
    Ok(())
}

#[test]
fn interprocedural_ensures_and_ok_return_summaries() -> Result<(), String> {
    let src = "\
fn clamp_idx(i: U32) -> U32 ! {} ensures result < 4 {
    if i >= 4 {
        return 3
    }
    i
}

pub fn read_clamped(a: [U64; 4], i: U32) -> U64 ! {} {
    let k = clamp_idx(i)
    a[k]
}

fn guarded_helper(x: U32) -> U32 ! {} requires x < 4 ensures result < 4 {
    x
}

pub fn call_guarded_unproved(a: [U64; 4], i: U32) -> U64 ! {} {
    let k = guarded_helper(i)
    a[k]
}
";
    let report = verify_source("interproc.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in ["clamp_idx", "read_clamped"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(rep.verdict, VerifyVerdict::Proved, "got {rep:#?}");
        assert!(rep.proved > 0, "expected proved obligations in {rep:#?}");
    }

    let cgu = report
        .find_fn("call_guarded_unproved")
        .ok_or("missing call_guarded_unproved")?;
    assert_eq!(
        cgu.verdict,
        VerifyVerdict::Unknown,
        "must not trust callee ensures without proving plain requires; got {cgu:#?}"
    );
    Ok(())
}

#[test]
fn no_trap_attribute_metadata_jsonl_cache_and_strict_mode() -> Result<(), String> {
    let proved_src = "\
@no_trap
@trusted_extern
extern fn ext_u64(x: U64) -> U64 ! {}

@no_trap
pub fn nt_safe_div(a: U64, b: U64) -> Option<U64> ! {} requires b != 0 else None {
    Some(a / b)
}

@no_trap
pub fn nt_calls_ext(x: U64) -> U64 ! {} {
    ext_u64(x)
}

pub fn plain_fn(x: U32) -> U32 ! {} {
    x
}
";
    let report = verify_source("nt_proved.sn", proved_src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    assert_eq!(report.no_trap_count(), 2);
    assert!(!report.has_strict_no_trap_failure());

    let nsd = report.find_fn("nt_safe_div").ok_or("missing nt_safe_div")?;
    assert!(nsd.is_no_trap);
    assert_eq!(nsd.verdict, VerifyVerdict::Proved, "got {nsd:#?}");
    assert!(nsd.to_jsonl().contains("\"no_trap\":true"));

    let nce = report
        .find_fn("nt_calls_ext")
        .ok_or("missing nt_calls_ext")?;
    assert!(nce.is_no_trap);
    assert_eq!(nce.verdict, VerifyVerdict::Proved, "got {nce:#?}");
    assert!(nce.to_jsonl().contains("\"no_trap\":true"));

    let pf = report.find_fn("plain_fn").ok_or("missing plain_fn")?;
    assert!(!pf.is_no_trap);
    assert!(pf.to_jsonl().contains("\"no_trap\":false"));

    // `@no_trap` function with an unproved `ensures` over a `@trusted_extern` call.
    let unknown_src = "\
@no_trap
@trusted_extern
extern fn ext_opaque(x: U64) -> U64 ! {}

@no_trap
pub fn nt_unknown_ensures(x: U64) -> U64 ! {} ensures result < 10 {
    ext_opaque(x)
}
";
    let tmp = TempDir::new("strict-nt")?;
    let unknown_path = tmp.path.join("nt_unknown.sn");
    fs::write(&unknown_path, unknown_src).map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_sn-verify");

    let out_normal = Command::new(bin)
        .args(["check"])
        .arg(&unknown_path)
        .arg("--json")
        .output()
        .map_err(|e| format!("failed running sn-verify normal: {e}"))?;
    assert_eq!(
        out_normal.status.code(),
        Some(0),
        "normal mode should exit 0 for unknown @no_trap: {}",
        String::from_utf8_lossy(&out_normal.stderr)
    );
    let normal_stdout = String::from_utf8_lossy(&out_normal.stdout);
    assert!(
        normal_stdout.contains("\"no_trap\":true"),
        "got: {normal_stdout}"
    );
    assert!(
        normal_stdout.contains("\"verdict\":\"unknown\""),
        "got: {normal_stdout}"
    );

    let out_strict = Command::new(bin)
        .args(["check"])
        .arg(&unknown_path)
        .arg("--json")
        .arg("--strict-no-trap")
        .output()
        .map_err(|e| format!("failed running sn-verify strict: {e}"))?;
    assert_eq!(
        out_strict.status.code(),
        Some(1),
        "strict mode should exit 1 for unknown @no_trap: {}",
        String::from_utf8_lossy(&out_strict.stdout)
    );

    // Cache invalidation when `@no_trap` toggles on an otherwise identical function.
    let cache_dir = tmp.path.join("cache");
    let cfg = VerifyConfig {
        cache_dir: Some(cache_dir),
        ..VerifyConfig::default()
    };
    let without_attr = "pub fn toggle_nt(x: U32) -> U32 ! {} {\n    x\n}\n";
    let with_attr = "@no_trap\npub fn toggle_nt(x: U32) -> U32 ! {} {\n    x\n}\n";

    let c1 = verify_source("toggle.sn", without_attr, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(!c1.functions[0].cache_hit);
    assert!(!c1.functions[0].is_no_trap);

    let c2 = verify_source("toggle.sn", with_attr, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(!c2.functions[0].cache_hit);
    assert!(c2.functions[0].is_no_trap);

    let c3 = verify_source("toggle.sn", with_attr, &cfg).map_err(|d| format!("{d:?}"))?;
    assert!(c3.functions[0].cache_hit);
    assert!(c3.functions[0].is_no_trap);
    Ok(())
}

#[test]
fn monotone_while_loop_and_offset_bounds_soundness() -> Result<(), String> {
    let src = "\
pub struct Buf16 {
    len: U32,
    data: [U8; 16],
}

pub fn signed_while_fill(a: &mut [U32; 16]) -> Unit ! {} {
    let i: I32 = 0
    while i < 16 {
        a[i] = 0
        i += 1
    }
}

pub fn nonzero_while_div(x: U32) -> U32 ! {} {
    let i: U32 = 1
    let acc: U32 = 0
    while i < 16 {
        acc = acc + (x / i)
        i += 1
    }
    acc
}

pub fn scan_offset_guarded(s: &Buf16) -> U8 ! {} requires s.len <= 16 {
    let i: U32 = 0
    let last: U8 = 0
    while i < s.len {
        last = s.data[i]
        if i + 3 < s.len {
            last = s.data[i + 3]
        }
        i += 1
    }
    last
}

pub fn scan_offset_wrap_risk(s: &Buf16) -> U8 ! {} {
    let i: U32 = 0
    let last: U8 = 0
    while i < s.len {
        if i + 3 < s.len {
            last = s.data[i + 3]
        }
        i += 1
    }
    last
}

pub fn wrap_risk_while_ne(a: &mut [U32; 16]) -> Unit ! {} {
    let i: I32 = 0
    while i != 5 {
        a[i] = 0
        i += 1
    }
}
";
    let report = verify_source("while_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "signed_while_fill",
        "nonzero_while_div",
        "scan_offset_guarded",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' proved, got {rep:#?}"
        );
        assert!(rep.proved > 0, "expected proved obligations in {name}");
    }

    for name in ["scan_offset_wrap_risk", "wrap_risk_while_ne"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "unsound proof on '{name}': {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn interprocedural_ok_param_diff_and_mutation_invalidation_soundness() -> Result<(), String> {
    let src = "\
pub struct MiniArena {
    cursor: U32,
    buf: [U8; 256],
}

pub struct MiniSlice {
    offset: U32,
    len: U32,
}

fn is_err_u32(r: Result<U32, U32>) -> Bool {
    match r {
        Ok(_v) => false,
        Err(_e) => true,
    }
}

fn validate_slice(a: &MiniArena, s: MiniSlice) -> Result<U32, U32> {
    if s.offset > 4294967295 - s.len {
        return Err(1)
    }
    let end = s.offset + s.len
    if end > a.cursor {
        return Err(2)
    }
    Ok(end)
}

pub fn read_checked(a: &MiniArena, s: MiniSlice, idx: U32) -> Result<U8, U32> ! {} requires a.cursor <= 256 {
    let end = validate_slice(a, s)?
    if idx >= s.len {
        return Err(3)
    }
    let pos = s.offset + idx
    if pos >= end {
        return Err(4)
    }
    Ok(a.buf[pos])
}

fn check_handle(lease: Handle<U64>) -> Result<U32, U32> {
    if !lease.is_valid() {
        return Err(1)
    }
    let idx = lease.index()
    if idx >= 16 {
        return Err(2)
    }
    Ok(idx)
}

pub fn mutated_handle_invalidates_fact(arr: [U64; 16], lease: Handle<U64>, other: Handle<U64>) -> Result<U64, U32> ! {} {
    let res = check_handle(lease)
    lease = other
    if is_err_u32(res) {
        return Err(1)
    }
    Ok(arr[lease.index()])
}

fn callee_mutates_handle(lease: Handle<U64>, other: Handle<U64>) -> Result<U32, U32> {
    let idx = lease.index()
    if idx >= 16 {
        return Err(1)
    }
    lease = other
    Ok(0)
}

pub fn caller_ignores_mutated_callee_param(arr: [U64; 16], lease: Handle<U64>, other: Handle<U64>) -> Result<U64, U32> ! {} {
    let _ok = callee_mutates_handle(lease, other)?
    Ok(arr[lease.index()])
}
";
    let report = verify_source("interproc_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    let rc = report
        .find_fn("read_checked")
        .ok_or("missing read_checked")?;
    assert_eq!(
        rc.verdict,
        VerifyVerdict::Proved,
        "expected read_checked proved, got {rc:#?}"
    );
    assert!(rc.proved > 0);

    for name in [
        "mutated_handle_invalidates_fact",
        "caller_ignores_mutated_callee_param",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "unsound proof on '{name}': {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn integer_narrowing_and_wraparound_never_prove_false_contracts() -> Result<(), String> {
    let src = "\
pub fn narrow_disjoint(x: U64) -> U64 ! {} requires x >= 256 && x <= 300 ensures result >= 256 {
    let s: U8 = as_u8_wrap(x)
    let r: U64 = s
    r
}

pub fn narrow_partial(x: U64) -> U64 ! {} requires x >= 200 && x <= 300 ensures result >= 200 {
    let s: U8 = as_u8_wrap(x)
    let r: U64 = s
    r
}

pub fn narrow_return(x: U64) -> U8 ! {} requires x >= 256 && x <= 300 ensures result >= 250 {
    as_u8_wrap(x)
}

pub fn narrow_assign(x: U64) -> U64 ! {} requires x >= 256 && x <= 300 ensures result >= 256 {
    let s: U8 = 0
    s = as_u8_wrap(x)
    let r: U64 = s
    r
}

pub fn compound_wraps(x: U8) -> U64 ! {} requires x == 255 ensures result >= 1 {
    let s: U8 = x
    s = wrap_add(s, 1)
    let r: U64 = s
    r
}

pub fn add_wraps(x: U64) -> U64 ! {} requires x >= 18446744073709551615 ensures result >= 1 {
    let r: U64 = wrap_add(x, 1)
    r
}

pub fn narrow_exact_wrap(x: U64) -> U8 ! {} requires x >= 256 && x <= 300 ensures result <= 44 {
    let s: U8 = as_u8_wrap(x)
    s
}

pub fn narrow_in_range(x: U64) -> U64 ! {} requires x >= 10 && x <= 200 ensures result >= 10 && result <= 200 {
    let s: U8 = as_u8_wrap(x)
    let r: U64 = s
    r
}
";
    let report = verify_source("narrowing.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "narrow_disjoint",
        "narrow_partial",
        "narrow_return",
        "narrow_assign",
        "compound_wraps",
        "add_wraps",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "unsound proof on '{name}': {rep:#?}"
        );
    }

    for name in ["narrow_exact_wrap", "narrow_in_range"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' proved, got {rep:#?}"
        );
        assert!(rep.proved > 0, "expected proved obligations in {rep:#?}");
    }
    Ok(())
}

#[test]
fn v1_refutes_narrow_u32_shift_above_31() -> Result<(), String> {
    let src = "\
pub fn bad_u32_shift(x: U32, s: U32) -> U32 ! {} requires s < 40 {
    x << s
}
";
    let report = verify_source("narrow_shift.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let rep = report
        .find_fn("bad_u32_shift")
        .ok_or("missing bad_u32_shift")?;
    assert_eq!(rep.verdict, VerifyVerdict::Refuted, "got {rep:#?}");
    assert!(
        rep.cex.contains("OBL_SHIFT"),
        "expected OBL_SHIFT cex, got {}",
        rep.cex
    );
    Ok(())
}

#[test]
fn v1_havocs_mut_borrow_arg_on_call() -> Result<(), String> {
    let src = "\
pub struct Cell {
    v: U32,
}

fn zero_out(p: &mut Cell) -> U32 ! {} {
    p.v = 0
    0
}

pub fn div_after_mut_call(s: &mut Cell) -> U32 ! {} requires s.v > 0 {
    let _z = zero_out(&mut s)
    10 / s.v
}
";
    let report = verify_source("mut_borrow.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let rep = report
        .find_fn("div_after_mut_call")
        .ok_or("missing div_after_mut_call")?;
    assert_ne!(
        rep.verdict,
        VerifyVerdict::Proved,
        "unsound proof across &mut borrow call: {rep:#?}"
    );
    Ok(())
}

#[test]
fn v1_does_not_prove_i8_min_div_neg_one() -> Result<(), String> {
    let src = "\
pub fn div_i8_unchecked_min(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a / b
}
";
    let report = verify_source("i8_div.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let rep = report
        .find_fn("div_i8_unchecked_min")
        .ok_or("missing div_i8_unchecked_min")?;
    assert_ne!(
        rep.verdict,
        VerifyVerdict::Proved,
        "must not prove I8 MIN / -1 safe: {rep:#?}"
    );
    Ok(())
}

#[test]
fn v1_havocs_loop_mutated_var_after_loop() -> Result<(), String> {
    let src = "\
pub fn div_after_loop_mutation() -> U32 ! {} {
    let x: U32 = 1
    loop {
        x = 0
        break
    }
    10 / x
}
";
    let report = verify_source("loop_havoc.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    let rep = report
        .find_fn("div_after_loop_mutation")
        .ok_or("missing div_after_loop_mutation")?;
    assert_ne!(
        rep.verdict,
        VerifyVerdict::Proved,
        "must not prove division after loop mutates divisor to 0: {rep:#?}"
    );
    Ok(())
}

#[test]
fn v1_wraparound_soundness_for_inline_ops_and_sub_guards() -> Result<(), String> {
    let src = "\
pub fn bad_u64_add_wrap_div(x: U64) -> U64 ! {} requires x >= 1 {
    10 / wrap_add(x, 1)
}

pub fn bad_u64_shl_wrap_div(x: U64) -> U64 ! {} requires x >= 1 {
    10 / (x << 1)
}

pub fn bad_u64_underflow_eq(x: U64) -> U64 ! {} requires x == 0 {
    if wrap_sub(x, 1) == 18446744073709551615 {
        return 1 / 0
    }
    0
}

pub fn bad_unguarded_const_sub_sum(a: [U64; 11], x: U32, y: U32) -> U64 ! {} {
    if x <= wrap_sub(10, y) {
        return a[x + y]
    }
    0
}

pub fn bad_unguarded_const_sub_ge(a: [U64; 6], x: U32) -> U64 ! {} {
    if wrap_sub(10, x) >= 5 {
        return a[x]
    }
    0
}

pub fn good_guarded_const_sub_sum(a: [U64; 11], x: U32, y: U32) -> U64 ! {} requires y <= 10 {
    if x <= 10 - y {
        return a[x + y]
    }
    0
}

pub fn good_guarded_const_sub_ge(a: [U64; 6], x: U32) -> U64 ! {} requires x <= 10 {
    if 10 - x >= 5 {
        return a[x]
    }
    0
}
";
    let report = verify_source("wrap_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "bad_u64_add_wrap_div",
        "bad_u64_underflow_eq",
        "bad_unguarded_const_sub_sum",
        "bad_unguarded_const_sub_ge",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    let shl = report
        .find_fn("bad_u64_shl_wrap_div")
        .ok_or("missing bad_u64_shl_wrap_div")?;
    assert_ne!(
        shl.verdict,
        VerifyVerdict::Proved,
        "must not prove 10 / (x << 1) safe for x >= 1: {shl:#?}"
    );

    for name in ["good_guarded_const_sub_sum", "good_guarded_const_sub_ge"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' proved, got {rep:#?}"
        );
        assert!(rep.proved > 0, "expected proved obligations in {name}");
    }
    Ok(())
}

#[test]
fn v1_does_not_assume_while_exit_cond_when_body_breaks() -> Result<(), String> {
    let src = "\
pub fn while_break_trap() -> U32 ! {} {
    let i: U32 = 0
    while i < 10 {
        break
    }
    if i < 10 {
        return 10 / 0
    }
    0
}

pub fn while_nested_inner_break_preserves_outer_exit() -> U32 ! {} {
    let i: U32 = 0
    while i < 4 {
        loop {
            break
        }
        i += 1
    }
    10 / i
}
";
    let report = verify_source("while_break.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    let trap = report
        .find_fn("while_break_trap")
        .ok_or("missing while_break_trap")?;
    assert_eq!(
        trap.verdict,
        VerifyVerdict::Refuted,
        "must not assume !cond after while loop with break: {trap:#?}"
    );

    let nested = report
        .find_fn("while_nested_inner_break_preserves_outer_exit")
        .ok_or("missing while_nested_inner_break_preserves_outer_exit")?;
    assert_eq!(
        nested.verdict,
        VerifyVerdict::Proved,
        "inner loop break must not invalidate outer while exit condition: {nested:#?}"
    );
    Ok(())
}

#[test]
fn v1_signed_for_range_mut_bound_match_and_let_shadow_soundness() -> Result<(), String> {
    let src = "\
extern fn ext_i64() -> I64 ! {}

pub fn signed_for_trap() -> I64 ! {} {
    for i in -5..5 {
        return 10 / 0
    }
    0
}

pub fn for_mut_end_trap() -> U64 ! {} {
    let n: U64 = 10
    for i in 0..n {
        let q: U64 = 10 / (n - i)
        n = 1
    }
    0
}

pub fn match_shadow(r: Result<U32, U32>) -> U32 ! {} {
    let x: U32 = 1
    match r {
        Ok(x) => 10 / x,
        Err(_) => 0,
    }
}

pub fn let_shadow_signed() -> I64 ! {} {
    let x: U32 = 1
    let x = ext_i64()
    if x < 0 {
        return 10 / 0
    }
    0
}

pub fn outer_i32_after_for(a: I32) -> I32 ! {} {
    let i: I32 = a
    for i in 0..5 {
        let _u: U64 = i
    }
    i << 32
}
";
    let report = verify_source("for_match_shadow.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in ["signed_for_trap", "for_mut_end_trap"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    let ms = report
        .find_fn("match_shadow")
        .ok_or("missing match_shadow")?;
    assert_eq!(
        ms.verdict,
        VerifyVerdict::Unknown,
        "expected 'match_shadow' unknown, got {ms:#?}"
    );

    for name in ["let_shadow_signed", "outer_i32_after_for"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "must not prove '{name}', got {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_block_let_scope_field_wrap_and_monotone_while_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxU8 {
    x: U8,
}

extern fn reset_u32(v: &mut U32) -> U32 ! {}

pub fn if_shadow_escape(flag: Bool, a: U32) -> U32 ! {} {
    let x: U32 = a
    if flag {
        let x: U32 = 1
    } else {
        return 0
    }
    10 / x
}

pub fn if_both_shadow_escape(flag: Bool, a: U32) -> U32 ! {} {
    let x: U32 = a
    if flag {
        let x: U32 = 1
    } else {
        let x: U32 = 2
    }
    10 / x
}

pub fn if_shadow_width_escape(flag: Bool, a: I32) -> I32 ! {} {
    let x: I32 = a
    if flag {
        let x: U64 = 1
        return 0
    }
    x << 32
}

pub fn field_u8_assign_wrap_div(b: &mut BoxU8) -> U32 ! {} {
    b.x = 255
    b.x = wrap_add(b.x, 1)
    10 / b.x
}

pub fn field_u8_compound_wrap_div(b: &mut BoxU8) -> U32 ! {} {
    b.x = 255
    b.x = wrap_add(b.x, 1)
    10 / b.x
}

pub fn field_u8_local_wrap_div() -> U32 ! {} {
    let b: BoxU8 = BoxU8 { x: 255 }
    b.x = wrap_add(b.x, 1)
    10 / b.x
}

pub fn while_mut_borrow_breaks_monotone() -> U32 ! {} {
    let i: U32 = 1
    while i < 10 {
        let _z = reset_u32(&mut i)
        let _q: U32 = 10 / i
        i += 1
    }
    0
}

pub fn while_double_step_u8_wraps() -> U64 ! {} {
    let i: U8 = 16
    while i < 200 {
        i = wrap_add(i, 60)
        i = wrap_add(i, 60)
        let _q: U64 = 10 / i
    }
    0
}

pub fn while_nested_for_step_u8_wraps() -> U64 ! {} {
    let i: U8 = 56
    while i < 200 {
        for k in 0..100 {
            i = wrap_add(i, 1)
        }
        let _q: U64 = 10 / i
    }
    0
}
";
    let report = verify_source("scope_mono.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "if_shadow_escape",
        "if_both_shadow_escape",
        "field_u8_local_wrap_div",
        "while_double_step_u8_wraps",
        "while_nested_for_step_u8_wraps",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    for name in [
        "if_shadow_width_escape",
        "field_u8_assign_wrap_div",
        "field_u8_compound_wrap_div",
        "while_mut_borrow_breaks_monotone",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "must not prove '{name}', got {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_callee_summary_and_mixed_signed_cmp_soundness() -> Result<(), String> {
    let src = "\
fn guarded_nz(x: U32) -> U32 ! {} requires x > 0 else 0 ensures result >= 1 {
    x
}

fn dec_nonzero(a: U32) -> U32 ! {} requires a >= 1 ensures result < a {
    a - 1
}

fn make_zero() -> Result<U32, U32> ! {} {
    Ok(0)
}

fn mixed_res(flag: Bool) -> Result<U32, U32> ! {} {
    if flag {
        return Ok(1)
    }
    make_zero()
}

pub fn requires_else_ensures_fallback_trap(x: U32) -> U32 ! {} {
    let r: U32 = guarded_nz(x)
    10 / r
}

pub fn self_shadow_ensures_trap() -> U32 ! {} {
    let x: U32 = 1
    let x: U32 = dec_nonzero(x)
    10 / x
}

pub fn forwarded_result_summary_trap(flag: Bool) -> Result<U32, U32> ! {} {
    let v: U32 = mixed_res(flag)?
    Ok(10 / v)
}

pub fn u64_eq_neg_one_trap(x: U64) -> U64 ! {} {
    if x == -1 {
        return 10 / 0
    }
    0
}

pub fn u64_lt_zero_signed_trap(x: U64, y: I64) -> U64 ! {} requires y == 0 {
    if x < y {
        return 10 / 0
    }
    0
}
";
    let report = verify_source("summary_cmp.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in ["u64_eq_neg_one_trap", "u64_lt_zero_signed_trap"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    for name in [
        "requires_else_ensures_fallback_trap",
        "self_shadow_ensures_trap",
        "forwarded_result_summary_trap",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Unknown,
            "expected '{name}' unknown (never proved), got {rep:#?}"
        );
    }
    let mut_param_src = "\
fn sneaky_mut(x: U32) -> U32 ! {} ensures result == x {
    x = 0
    x
}
";
    let err = match verify_source("sneaky.sn", mut_param_src, &VerifyConfig::default()) {
        Ok(rep) => {
            return Err(format!(
                "srx-sn must reject mutated param referenced in ensures, got {rep:?}"
            ));
        }
        Err(e) => e,
    };
    assert!(
        err.iter().any(|d| d.code == "CONTRACT_MUTATED_PARAM"),
        "expected CONTRACT_MUTATED_PARAM, got {err:?}"
    );
    Ok(())
}

#[test]
fn v1_bitnot_and_side_effecting_cond_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

pub fn if_cond_mutates_tested_var(b: &mut BoxVal) -> U32 ! {} requires b.val == 1 {
    if b.val != 0 && reset_box(&mut b) == 0 {
        return 100 / b.val
    }
    0
}

pub fn while_cond_mutates_tested_var(b: &mut BoxVal) -> U32 ! {} requires b.val == 1 {
    while b.val != 0 && reset_box(&mut b) == 0 {
        return 100 / b.val
    }
    0
}

pub fn bitnot_u64_not_negative(x: U64) -> U64 ! {} {
    if (~x) < 0 {
        return 10 / 0
    }
    0
}

pub fn bitnot_u8_gt_255_trap(x: U8) -> U64 ! {} {
    if ~x > 255 {
        return 10 / 0
    }
    0
}

pub fn bitnot_u8_eq_255_trap(x: U8) -> U64 ! {} {
    if ~x == 255 {
        return 10 / 0
    }
    0
}
";
    let report = verify_source("bitnot_cond.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "if_cond_mutates_tested_var",
        "while_cond_mutates_tested_var",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "must not prove '{name}', got {rep:#?}"
        );
    }

    let u64_nn = report
        .find_fn("bitnot_u64_not_negative")
        .ok_or("missing bitnot_u64_not_negative")?;
    assert_eq!(
        u64_nn.verdict,
        VerifyVerdict::Proved,
        "expected bitnot_u64_not_negative proved (unsigned 64-bit ~x cannot be < 0), got {u64_nn:#?}"
    );

    // `~x` is a `U8`, so it cannot exceed 255.
    for (name, verdict) in [
        ("bitnot_u8_gt_255_trap", VerifyVerdict::Proved),
        ("bitnot_u8_eq_255_trap", VerifyVerdict::Refuted),
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(rep.verdict, verdict, "'{name}': {rep:#?}");
    }
    Ok(())
}

#[test]
fn v1_untyped_let_binop_64bit_promotion_and_signed_bitops_soundness() -> Result<(), String> {
    let src = "\
pub fn u8_let_add_trap(a: U8, b: U16) -> U64 ! {} requires a == 200 && b == 200 {
    let m = a + b
    if m > 255 {
        return 10 / 0
    }
    0
}

pub fn i8_let_bitand_trap(a: I8, b: I8) -> U64 ! {} requires a == -1 && b == -1 {
    let m = a & b
    if m < 0 {
        return 10 / 0
    }
    0
}

pub fn i8_let_bitand_dead(a: I8, b: I8) -> U64 ! {} requires a == -1 && b == -1 {
    let m = a & b
    if m > 127 {
        return 10 / 0
    }
    0
}

pub fn i8_let_shl_trap(a: I8, s: I8) -> U64 ! {} requires a == 1 && s == 7 {
    let m = a << s
    if m < 0 {
        return 10 / 0
    }
    0
}

pub fn u64_bitand_not_negative(a: U64, b: U64) -> U64 ! {} {
    if (a & b) < 0 {
        return 10 / 0
    }
    0
}

pub fn i64_bitand_negative(a: I64, b: I64) -> U64 ! {} {
    if (a & b) < 0 {
        return 10 / 0
    }
    0
}
";
    let report = verify_source("binop_ty.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in ["u8_let_add_trap", "i8_let_bitand_trap", "i8_let_shl_trap"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    // The result of `a & b` has the type of the operands.
    for (name, verdict) in [
        ("i8_let_bitand_dead", VerifyVerdict::Proved),
        ("u64_bitand_not_negative", VerifyVerdict::Proved),
        ("i64_bitand_negative", VerifyVerdict::Refuted),
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(rep.verdict, verdict, "'{name}': {rep:#?}");
    }
    Ok(())
}

#[test]
fn v1_shift_width_for_array_index_struct_and_div_const_soundness() -> Result<(), String> {
    let src = "\
pub fn arr_u8_elem_shift_trap(a: [U8; 4], i: U32) -> U64 ! {} requires i < 4 {
    a[i] << 8
}

pub fn arr_u8_elem_shift_safe(a: [U8; 4], i: U32) -> U64 ! {} requires i < 4 {
    a[i] << 7
}

pub fn div_const_shift_trap(a: U8) -> U64 ! {} {
    let m = a / 2
    m << 32
}

pub fn bitnot_u8_shift_trap(x: U8) -> U64 ! {} {
    (~x) << 32
}

pub fn bitnot_u8_shift_safe(x: U8) -> U64 ! {} {
    (~x) << 7
}
";
    let report = verify_source("shift_width.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "arr_u8_elem_shift_trap",
        "div_const_shift_trap",
        "bitnot_u8_shift_trap",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    for name in ["arr_u8_elem_shift_safe", "bitnot_u8_shift_safe"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Proved,
            "expected '{name}' proved, got {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_signedness_interval_mul_mixed_div_and_2d_array_bounds() -> Result<(), String> {
    let src = "\
pub fn signed_array_elem_add_div(a: [I64; 4]) -> I64 ! {} {
    100 / (((a[0] + 1) / 2) + 1)
}

pub fn u64_max_mul_wrap_div() -> U64 ! {} {
    let m: U64 = wrap_mul(18446744073709551615, 18446744073709551615)
    100 / wrap_sub(m, 1)
}

pub fn mixed_u64_i64_div_zero(u: U64, s: I64) -> I64 ! {} {
    if u >= 10 && s == 2 {
        return 100 / (as_i64_wrap(u) / s)
    }
    0
}

pub fn mixed_u64_div_neg_one_min(u: U64, s: I64) -> I64 ! {} {
    if s == -1 {
        return as_i64_wrap(u) / s
    }
    0
}

pub fn mixed_i64_min_div_u64_max(s: I64, u: U64) -> I64 ! {} {
    if u > 0 {
        return s / as_i64_wrap(u)
    }
    0
}

pub fn matrix_2d_guarded(m: [[U64; 4]; 8], i: U32, j: U32) -> U64 ! {} requires i < 8 && j < 4 {
    m[i][j]
}

pub fn matrix_2d_unguarded_inner(m: [[U64; 4]; 8], i: U32, j: U32) -> U64 ! {} requires i < 8 {
    m[i][j]
}
";
    let report = verify_source("v1_12_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "signed_array_elem_add_div",
        "mixed_u64_i64_div_zero",
        "mixed_u64_div_neg_one_min",
        "mixed_i64_min_div_u64_max",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved '{name}': {rep:#?}"
        );
    }

    for name in ["u64_max_mul_wrap_div", "matrix_2d_unguarded_inner"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    let mat_ok = report
        .find_fn("matrix_2d_guarded")
        .ok_or("missing matrix_2d_guarded")?;
    assert_eq!(
        mat_ok.verdict,
        VerifyVerdict::Proved,
        "expected matrix_2d_guarded proved, got {mat_ok:#?}"
    );
    assert_eq!(
        mat_ok.proved, 2,
        "expected 2 proved bounds obligations for matrix_2d_guarded, got {mat_ok:#?}"
    );
    Ok(())
}

#[test]
fn v1_self_assign_index_assign_ops_mixed_div_assign_and_result_return() -> Result<(), String> {
    let src = "\
pub fn assign_inc_self_trap(x: U32) -> U32 ! {} requires x < 10 {
    x = x + 1
    10 / 0
}

pub fn let_shadow_inc_self_trap(x: U32) -> U32 ! {} requires x < 10 {
    let x: U32 = x + 1
    10 / 0
}

pub fn index_assign_div_zero_trap(a: &mut [U64; 4], d: U64) -> Unit ! {} {
    a[0] /= d
}

pub fn index_assign_rem_zero_trap(a: &mut [U64; 4], d: U64) -> Unit ! {} {
    a[0] %= d
}

pub fn index_assign_shl_u8_trap(a: &mut [U8; 4], s: U32) -> Unit ! {} requires s < 16 {
    a[0] <<= s
}

pub fn local_index_assign_div_zero_trap(d: U64) -> U64 ! {} {
    let a: [U64; 4] = [100; 4]
    a[0] /= d
    a[0]
}

pub fn index_assign_i64_div_neg_one_trap(a: &mut [I64; 4]) -> Unit ! {} {
    a[0] /= -1
}

pub fn mixed_div_assign_zero_trap(s: I64, u: U32) -> I64 ! {} {
    if s < 0 && u == 2 {
        s /= u
        return 100 / s
    }
    0
}

pub fn index_assign_ops_safe(a: &mut [U64; 4], b: &mut [U8; 4], d: U64, s: U32) -> Unit ! {} requires d != 0 && s < 8 {
    a[0] /= d
    b[0] <<= s
}

pub fn return_local_result_safe() -> U32 ! {} ensures result >= 5 {
    let result: U32 = 10
    return result
}

pub fn return_local_result_bad() -> U32 ! {} ensures result >= 5 {
    let result: U32 = 0
    return result
}
";
    let report = verify_source("v1_13_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "assign_inc_self_trap",
        "let_shadow_inc_self_trap",
        "local_index_assign_div_zero_trap",
        "return_local_result_bad",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }

    for name in [
        "index_assign_div_zero_trap",
        "index_assign_rem_zero_trap",
        "index_assign_shl_u8_trap",
        "index_assign_i64_div_neg_one_trap",
        "mixed_div_assign_zero_trap",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved '{name}': {rep:#?}"
        );
    }

    let idx_safe = report
        .find_fn("index_assign_ops_safe")
        .ok_or("missing index_assign_ops_safe")?;
    assert_eq!(
        idx_safe.verdict,
        VerifyVerdict::Proved,
        "expected index_assign_ops_safe proved, got {idx_safe:#?}"
    );
    assert_eq!(
        idx_safe.proved, 4,
        "expected 4 proved obligations for index_assign_ops_safe, got {idx_safe:#?}"
    );

    let res_safe = report
        .find_fn("return_local_result_safe")
        .ok_or("missing return_local_result_safe")?;
    assert_eq!(
        res_safe.verdict,
        VerifyVerdict::Proved,
        "expected return_local_result_safe proved, got {res_safe:#?}"
    );
    Ok(())
}

#[test]
fn v1_short_circuit_lhs_mut_for_end_mut_and_match_call_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn set_box_10(b: &mut BoxVal) -> U32 ! {} {
    b.val = 10
    10
}

extern fn ext_res_u8(x: U8) -> Result<U8, U32> ! {}

pub fn and_lhs_mut_div_trap(b: &mut BoxVal) -> Bool ! {} requires b.val == 1 {
    (b.val != 0 && reset_box(&mut b) == 0) && (100 / b.val > 0)
}

pub fn or_lhs_mut_div_trap(b: &mut BoxVal) -> Bool ! {} requires b.val == 1 {
    (b.val == 0 || reset_box(&mut b) != 0) || (100 / b.val > 0)
}

pub fn for_end_mutates_start_trap(b: &mut BoxVal) -> U32 ! {} requires b.val == 1 {
    for i in b.val..set_box_10(&mut b) {
        if b.val >= 10 {
            return 10 / 0
        }
    }
    0
}

pub fn match_call_u8_shift_trap(x: U8) -> U64 ! {} {
    match ext_res_u8(x) {
        Ok(v) => v << 8,
        Err(_) => 0,
    }
}

pub fn match_call_u8_shift_safe(x: U8) -> U64 ! {} {
    match ext_res_u8(x) {
        Ok(v) => v << 7,
        Err(_) => 0,
    }
}
";
    let report = verify_source("v1_14_soundness.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;

    for name in [
        "and_lhs_mut_div_trap",
        "or_lhs_mut_div_trap",
        "for_end_mutates_start_trap",
        "match_call_u8_shift_trap",
    ] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved '{name}': {rep:#?}"
        );
    }

    let safe = report
        .find_fn("match_call_u8_shift_safe")
        .ok_or("missing match_call_u8_shift_safe")?;
    assert_eq!(
        safe.verdict,
        VerifyVerdict::Proved,
        "expected match_call_u8_shift_safe proved, got {safe:#?}"
    );
    Ok(())
}

#[test]
fn v1_havocs_forwarded_mut_param_on_call() -> Result<(), String> {
    let src = "\
pub struct Ctr {
    v: U64,
}

pub fn set_field(c: &mut Ctr) -> Unit ! {} {
    c.v = 100
}

pub fn index_after_forward(c: &mut Ctr) -> U64 ! {} requires c.v < 4 {
    let a: [U64; 4] = [1; 4]
    set_field(c)
    a[c.v]
}

pub fn index_in_loop_with_forward(c: &mut Ctr, n: U64) -> U64 ! {} requires c.v < 4 {
    let a: [U64; 4] = [1; 4]
    let acc: U64 = 0
    for i in 0..n {
        acc = acc + a[c.v]
        set_field(c)
    }
    acc
}
";
    let report = verify_source("mut_forward.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    for name in ["index_after_forward", "index_in_loop_with_forward"] {
        let rep = report.find_fn(name).ok_or(format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "unsound proof across a call that gets a &mut parameter: {rep:#?}"
        );
    }
    Ok(())
}

#[test]
fn rfc_p3_transitive_opaque_secret_vacuous_requires_shrink_and_cache() -> Result<(), String> {
    assert_eq!(sn_verify::cache::VERIFIER_VERSION, "sn-verify-v1.57");
    assert_eq!(sn_verify::cache::VERIFIER_VERSION_V2, "sn-verify-v2.54");

    let src = "\
@trusted_extern
extern fn trust_op(x: U64) -> U64 ! {}

@crypto_leaf
pub fn leaf_op(x: U64) -> U64 ! {} {
    x
}

pub fn calls_leaf(x: U64) -> U64 ! {} {
    leaf_op(x)
}

pub fn vacuous_fn(x: U64) -> U64 ! {} requires x > 10 requires x < 5 ensures result == 0 {
    x + 1
}

pub fn shrink_div(a: U64, b: U64) -> U64 ! {} {
    if a > 100 && b > 50 {
        return a / 0
    }
    a + b
}

pub fn calls_trusted(x: U64) -> U64 ! {} {
    trust_op(x)
}
";
    let tmp_dir = std::env::temp_dir().join(format!(
        "sn-verify-rfc-p3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let cfg = VerifyConfig {
        cache_dir: Some(tmp_dir.clone()),
        ..VerifyConfig::default()
    };
    let rep1 = verify_source("rfc_p3.sn", src, &cfg).map_err(|e| format!("{e:?}"))?;

    // Transitive @crypto_leaf caller is marked Unsupported (SN-INV-01).
    let caller = rep1.find_fn("calls_leaf").ok_or("missing calls_leaf")?;
    assert_eq!(caller.verdict, VerifyVerdict::Unsupported);

    // Vacuous requires returns Unknown with vacuous=true and SN_VERIFY_VACUOUS_REQUIRES.
    let vac = rep1.find_fn("vacuous_fn").ok_or("missing vacuous_fn")?;
    assert_eq!(vac.verdict, VerifyVerdict::Unknown);
    assert!(vac.vacuous);
    assert_eq!(vac.proved, 0);
    assert_eq!(vac.refuted, 0);
    assert_eq!(vac.unknown, 1);
    assert!(
        vac.obligations
            .iter()
            .any(|o| o.kind == sn_verify::ObligationKind::VacuousRequires)
    );
    assert!(vac.to_jsonl().contains("\"vacuous\":true"));

    // Trust counters populated from ModuleIr.
    assert_eq!(rep1.trusted_extern_fns, 1);
    assert_eq!(rep1.crypto_leaf_fns, 1);
    assert_eq!(rep1.assumed_requires_fns, 1);

    // Deterministic counterexample shrinking finds minimal (a=101, b=51).
    let sh1 = rep1.find_fn("shrink_div").ok_or("missing shrink_div")?;
    assert_eq!(sh1.verdict, VerifyVerdict::Refuted);
    assert!(
        sh1.cex.contains("a=101, b=51"),
        "expected shrunk counterexample a=101, b=51, got '{}'",
        sh1.cex
    );

    // Second run hits cache and preserves vacuous=true.
    let rep2 = verify_source("rfc_p3.sn", src, &cfg).map_err(|e| format!("{e:?}"))?;
    let vac2 = rep2
        .find_fn("vacuous_fn")
        .ok_or("missing cached vacuous_fn")?;
    assert!(vac2.cache_hit);
    assert!(vac2.vacuous);
    assert_eq!(vac2.verdict, VerifyVerdict::Unknown);

    let sh2 = rep2
        .find_fn("shrink_div")
        .ok_or("missing cached shrink_div")?;
    assert_eq!(sh1.cex, sh2.cex);

    // Legacy cache record omitting `vacuous=` defaults to false.
    let legacy_key = "0000000000000000000000000000000000000000000000000000000000000001";
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    std::fs::write(
        tmp_dir.join(format!("{legacy_key}.v1")),
        "no_trap=false\nverdict=unknown\nproved=0\nrefuted=0\nunknown=1\ncex=\n",
    )
    .map_err(|e| e.to_string())?;
    let loaded = sn_verify::cache::load(&tmp_dir, legacy_key).ok_or("legacy load failed")?;
    assert!(!loaded.vacuous);

    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[test]
fn v1_checks_ensures_at_try_err_exit() -> Result<(), String> {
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

pub fn bad_call_try(n: U64) -> Result<U64, E> ! {} ensures n < 4 {
    let v = g(n)?
    if n < 4 {
        return Ok(v)
    }
    while true {
    }
    Ok(0)
}

pub fn bad_var_try(r: Result<U64, E>, n: U64) -> Result<U64, E> ! {} ensures n < 4 {
    let v = r?
    if n < 4 {
        return Ok(v)
    }
    while true {
    }
    Ok(0)
}

pub fn good_try(n: U64) -> Result<U64, E> ! {} requires n < 4 ensures n < 4 {
    let v = g(n)?
    Ok(v)
}
";
    let report = verify_source("try_ensures.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    for name in ["bad_call_try", "bad_var_try"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            rep.verdict,
            VerifyVerdict::Proved,
            "the `?` exit of '{name}' must be checked against `ensures`: {rep:#?}"
        );
    }
    let good = report.find_fn("good_try").ok_or("missing good_try")?;
    assert_eq!(good.verdict, VerifyVerdict::Proved, "got {good:#?}");
    assert_eq!(good.proved, 2, "expected the `?` and `Ok` exits: {good:#?}");
    Ok(())
}

#[test]
fn rfc_p3_opaque_secret_covers_struct_and_let_and_pqc_effect() -> Result<(), String> {
    let src = "\
pub fn takes_opt_sec(w: Option<Secret<Bytes>>) -> U64 ! {} {
    1
}

pub fn calls_opt_sec(w: Option<Secret<Bytes>>) -> U64 ! {} {
    let _x: U64 = takes_opt_sec(w)
    1
}

extern fn kem_op(x: U64) -> U64 ! {PqcKem}

pub fn uses_pqc(x: U64) -> U64 ! {PqcKem} {
    kem_op(x)
}

pub fn calls_pqc(x: U64) -> U64 ! {PqcKem} {
    uses_pqc(x)
}

extern fn ent_op() -> U64 ! {Entropy}

pub fn uses_ent() -> U64 ! {Entropy} {
    ent_op()
}
";
    let rep = verify_source("secret_trans.sn", src, &VerifyConfig::default())
        .map_err(|e| format!("{e:?}"))?;
    for name in [
        "takes_opt_sec",
        "calls_opt_sec",
        "uses_pqc",
        "calls_pqc",
        "uses_ent",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unsupported,
            "expected {name} Unsupported, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_param_shadow_summary_if_signed_for_and_return_site_ensures_soundness() -> Result<(), String> {
    let src = "\
fn shadow_param_nz(x: U32) -> U32 ! {} ensures result == x {
    let x: U32 = 0
    return 0
}

pub fn call_shadow_param_ensures(a: U32) -> U32 ! {} requires a > 0 {
    let r: U32 = shadow_param_nz(a)
    10 / r
}

fn shadow_param_ok_lt(x: U32) -> Result<U32, U32> ! {} {
    let x: U32 = 100
    let y: U32 = 50
    if y < x {
        return Ok(y)
    }
    Err(1)
}

pub fn call_shadow_param_ok_diff(a: [U64; 4]) -> Result<U64, U32> ! {} {
    let i: U32 = shadow_param_ok_lt(4)?
    Ok(a[i])
}

pub fn if_else_signed_for_oob(flag: Bool, a: [U64; 5]) -> U64 ! {} {
    for i in (if flag { 0 } else { -5 })..5 {
        return a[i]
    }
    0
}

pub fn match_arm_signed_for_oob(r: Result<U64, U64>, a: [U64; 5]) -> U64 ! {} {
    for i in (match r {
        Ok(v) => as_i64_wrap(v),
        Err(_) => -5,
    })..5 {
        return a[i]
    }
    0
}

pub fn mut_param_ensures_valid(x: U64) -> U64 ! {} ensures result == x {
    let x: U64 = 1
    return 1
}

pub fn mut_param_ensures_bug(x: U64) -> U64 ! {} requires x == 1 ensures result == x {
    let x: U64 = 0
    return 1
}

pub fn ret_u8_wrap_valid(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    wrap_add(x, 1)
}

pub fn ret_u8_wrap_bug(x: U8) -> U8 ! {} requires x == 255 ensures result > 0 {
    wrap_add(x, 1)
}
";
    let rep = verify_source("v1_15_soundness.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "call_shadow_param_ensures",
        "call_shadow_param_ok_diff",
        "match_arm_signed_for_oob",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    for name in [
        "if_else_signed_for_oob",
        "mut_param_ensures_bug",
        "ret_u8_wrap_bug",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in ["mut_param_ensures_valid", "ret_u8_wrap_valid"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved without false refutation, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn sn_inv_01_secret_walk_covers_nested_exprs_conditions_and_struct_lits() -> Result<(), String> {
    let src = "\
pub struct Wrap {
    x: U64,
}

pub fn secret_in_bin_if(flag: Bool) -> U64 ! {} {
    1 + if flag {
        let k: Option<Secret<Bytes>> = None
        1
    } else {
        2
    }
}

pub fn secret_in_cond(flag: Bool) -> U64 ! {} {
    if (if flag {
        let k: Option<Secret<Bytes>> = None
        true
    } else {
        false
    }) {
        return 1
    }
    0
}

pub fn secret_in_struct_lit(flag: Bool) -> U64 ! {} {
    let _w = Wrap {
        x: if flag {
            let k: Option<Secret<Bytes>> = None
            1
        } else {
            0
        },
    }
    0
}

fn secret_fallback() -> U64 ! {} {
    let k: Option<Secret<Bytes>> = None
    0
}

pub fn secret_in_requires_else(x: U64) -> U64 ! {} requires x > 0 else secret_fallback() {
    x
}
";
    let rep = verify_source("secret_walk.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;
    for name in [
        "secret_in_bin_if",
        "secret_in_cond",
        "secret_in_struct_lit",
        "secret_in_requires_else",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unsupported,
            "expected {name} Unsupported under SN-INV-01, got {f:#?}"
        );
    }

    let smt = sn_verify::emit_source_smt2(
        "secret_walk.sn",
        src,
        srx_sn::ir::TargetProfile::default(),
        false,
    )
    .map_err(|d| format!("emit_source_smt2 failed: {d:?}"))?;
    assert_eq!(
        smt.obligations.len(),
        0,
        "expected 0 .smt2 queries for secret functions, got {:?}",
        smt.obligations
    );
    assert_eq!(
        smt.skipped_secret_fns, 5,
        "expected all 5 functions (4 pub + secret_fallback) skipped as secret"
    );
    Ok(())
}

#[test]
fn v1_signed_shift_matches_u64_c11_and_wasm_semantics() -> Result<(), String> {
    let src = "\
pub fn signed_shl_u64_eq_div(x: I64, d: U64) -> U64 ! {} requires x >= -4 && x <= -1 {
    if (x << 1) == 18446744073709551608 {
        return 1 / d
    }
    0
}

pub fn signed_shr_arithmetic_branch_div(x: I64, d: U64) -> U64 ! {} requires x < 0 {
    if (x >> 1) < 0 {
        return 1 / d
    }
    0
}

pub fn signed_shr_keeps_sign(x: I64) -> I64 ! {} requires x < 0 ensures result < 0 {
    x >> 1
}

pub fn signed_shl_return_i64_neg(x: I64) -> I64 ! {} requires x == 1 ensures result < 0 {
    x << 63
}

pub fn signed_shr_assign_arithmetic() -> I64 ! {} ensures result == -2 {
    let y: I64 = -4
    y >>= 1
    y
}

pub fn bitwise_u64_nonneg(x: U64, y: U64) -> Bool ! {} ensures (~x) >= 0 && (x | y) >= 0 && (x ^ y) >= 0 {
    true
}

pub fn bitwise_i64_signed(x: I64, y: I64) -> Bool ! {} ensures (~x) >= 0 && (x | y) >= 0 && (x ^ y) >= 0 {
    true
}
";
    let rep = verify_source("shift_u64_parity.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;
    for name in [
        "signed_shl_u64_eq_div",
        "signed_shr_arithmetic_branch_div",
        "bitwise_i64_signed",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }
    for name in [
        "signed_shr_keeps_sign",
        "signed_shl_return_i64_neg",
        "signed_shr_assign_arithmetic",
        "bitwise_u64_nonneg",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_cond_mut_contradiction_and_fallthrough_ensures_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn maybe_nz(flag: Bool) -> U64 ! {} {
    if flag {
        return 1
    }
}

pub fn if_cond_mut_contradiction(b: &mut BoxVal, d: U64) -> U64 ! {} requires b.val == 1 {
    if b.val == 1 && reset_box(b) == 0 && b.val == 0 {
        return 1 / d
    }
    0
}

pub fn while_cond_mut_contradiction(b: &mut BoxVal, d: U64) -> U64 ! {} requires b.val == 1 {
    while b.val == 1 && reset_box(b) == 0 && b.val == 0 {
        return 1 / d
    }
    0
}

pub fn and_lhs_mut_contradiction(b: &mut BoxVal, d: U64) -> Bool ! {} requires b.val == 1 {
    (b.val == 1 && reset_box(b) == 0 && b.val == 0) && (1 / d > 0)
}

pub fn expr_if_cond_mut_contradiction(b: &mut BoxVal, d: U64) -> U64 ! {} requires b.val == 1 {
    let r: U64 = if b.val == 1 && reset_box(b) == 0 && b.val == 0 {
        1 / d
    } else {
        0
    }
    r
}

pub fn unit_fallthrough_ensures_bad_param(x: U64) -> Unit ! {} ensures x == 0 {
    let _y: U64 = x
}

pub fn unit_fallthrough_ensures_bad_mut(x: U64) -> Unit ! {} requires x == 0 ensures x == 0 {
    let x: U64 = 1
}

pub fn unit_fallthrough_ensures_good(x: U64) -> Unit ! {} requires x == 0 ensures x == 0 {
    let _y: U64 = x
}

pub fn non_unit_fallthrough_zero_ensures_bad(flag: Bool) -> U64 ! {} ensures result > 0 {
    if flag {
        return 1
    }
}

pub fn non_unit_fallthrough_zero_summary_div(flag: Bool) -> U64 ! {} {
    let d: U64 = maybe_nz(flag)
    100 / d
}
";
    let rep = verify_source("cond_mut_fallthrough.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "if_cond_mut_contradiction",
        "while_cond_mut_contradiction",
        "and_lhs_mut_contradiction",
        "expr_if_cond_mut_contradiction",
        "unit_fallthrough_ensures_bad_mut",
        "non_unit_fallthrough_zero_summary_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    for name in [
        "unit_fallthrough_ensures_bad_param",
        "non_unit_fallthrough_zero_ensures_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    let ok_fn = rep
        .find_fn("unit_fallthrough_ensures_good")
        .ok_or("missing unit_fallthrough_ensures_good")?;
    assert_eq!(
        ok_fn.verdict,
        VerifyVerdict::Proved,
        "expected unit_fallthrough_ensures_good Proved, got {ok_fn:#?}"
    );
    Ok(())
}

#[test]
fn v1_typed_const_bitnot_signed_width_and_shadowing_soundness() -> Result<(), String> {
    let src = "\
const CONST_M8: U8 = ~0
const CONST_S5: I64 = 5
const CONST_U8_ONE: U8 = 1
const CONST_K1: U64 = 1
const FLAG: Bool = true

pub fn const_bitnot_u8_div(d: U64) -> U64 ! {} {
    if CONST_M8 == 255 {
        return 1 / d
    }
    0
}

pub fn const_signed_i64_mixed_cmp_div(u: U64, d: U64) -> U64 ! {} requires u == 18446744073709551615 {
    if u < CONST_S5 {
        return 1 / d
    }
    0
}

pub fn const_narrow_u8_shift() -> U64 ! {} {
    CONST_U8_ONE << 8
}

pub fn shadow_const_param_div(CONST_K1: U64) -> U64 ! {} {
    100 / CONST_K1
}

pub fn shadow_const_let_div(d: U64) -> U64 ! {} {
    let CONST_K1: U64 = d
    100 / CONST_K1
}

pub fn const_bitnot_u8_ok() -> U8 ! {} ensures result == 255 {
    CONST_M8
}

pub fn const_bool_ok() -> Bool ! {} ensures result == true {
    FLAG
}
";
    let rep = verify_source("typed_consts.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "const_bitnot_u8_div",
        "const_signed_i64_mixed_cmp_div",
        "const_narrow_u8_shift",
        "shadow_const_param_div",
        "shadow_const_let_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted under typed const semantics, got {f:#?}"
        );
    }

    for name in ["const_bitnot_u8_ok", "const_bool_ok"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_one_arm_if_tail_fallthrough_and_ne_contradiction_soundness() -> Result<(), String> {
    let src = "\
const M8: U8 = ~0

pub fn one_arm_if_bad_ensures(flag: Bool) -> U64 ! {} requires flag == true ensures result == 5 {
    if flag {
        5
    }
}

pub fn one_arm_if_ok_fallthrough(flag: Bool) -> U64 ! {} requires flag == true ensures result == 0 {
    if flag {
        5
    }
}

pub fn one_arm_if_unknown_fallthrough(flag: Bool, x: U64) -> U64 ! {} requires flag == true ensures result == x * 0 {
    if flag {
        5
    }
}

fn one_arm_if_helper(flag: Bool) -> U64 ! {} requires flag == true {
    if flag {
        5
    }
}

pub fn one_arm_if_summary_div(flag: Bool) -> U64 ! {} requires flag == true {
    100 / one_arm_if_helper(flag)
}

pub fn after_expr_let_fallthrough_bad(x: U64) -> U64 ! {} ensures result == 5 {
    5
    let _y: U64 = x
}

pub fn after_expr_let_fallthrough_ok(x: U64) -> U64 ! {} ensures result == 0 {
    5
    let _y: U64 = x
}

pub fn after_expr_let_fallthrough_unknown(x: U64) -> U64 ! {} ensures result == x - x {
    5
    let _y: U64 = x
}

pub fn const_ne_proved() -> U64 ! {} ensures M8 == 255 {
    0
}

pub fn reflexive_eq_proved(x: U64) -> U64 ! {} ensures x == x {
    x
}

pub fn reflexive_ne_vacuous(x: U64) -> U64 ! {} requires x != x {
    10 / 0
}
";
    let rep = verify_source("if_fallthrough_ne.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["one_arm_if_bad_ensures", "after_expr_let_fallthrough_bad"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in [
        "one_arm_if_ok_fallthrough",
        "after_expr_let_fallthrough_ok",
        "const_ne_proved",
        "reflexive_eq_proved",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }

    for name in [
        "one_arm_if_unknown_fallthrough",
        "after_expr_let_fallthrough_unknown",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Refuted,
            "falsifier must not falsely refute {name}, got {f:#?}"
        );
    }

    let sum_div = rep
        .find_fn("one_arm_if_summary_div")
        .ok_or("missing one_arm_if_summary_div")?;
    assert_ne!(
        sum_div.verdict,
        VerifyVerdict::Proved,
        "one_arm_if_summary_div must not be proved, got {sum_div:#?}"
    );

    let vac = rep
        .find_fn("reflexive_ne_vacuous")
        .ok_or("missing reflexive_ne_vacuous")?;
    assert!(
        vac.vacuous,
        "expected reflexive_ne_vacuous vacuous=true, got {vac:#?}"
    );
    Ok(())
}

#[test]
fn v1_call_arg_mut_summary_mixed_offset_index_assign_order_and_untyped_arr_soundness()
-> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn set_box_10(b: &mut BoxVal) -> U32 ! {} {
    b.val = 10
    10
}

fn guard_pos_err(a: U32, _dummy: U32) -> Result<U32, U32> ! {} requires a >= 1 else Err(1) ensures a >= 1 {
    Ok(a)
}

fn ok_lt_second(limit: U32, _dummy: U32) -> Result<U32, U32> ! {} {
    let x: U32 = 1
    if x < limit {
        return Ok(x)
    }
    Err(1)
}

pub fn call_arg_mut_ensures_div(b: &mut BoxVal) -> Result<U32, U32> ! {} requires b.val == 1 {
    let _r: U32 = guard_pos_err(b.val, reset_box(b))?
    Ok(100 / b.val)
}

pub fn call_arg_mut_ok_diff_div(b: &mut BoxVal) -> Result<U32, U32> ! {} requires b.val == 5 {
    let _r: U32 = ok_lt_second(b.val, reset_box(b))?
    Ok(100 / b.val)
}

pub fn mixed_u64_add_neg1_lt_div(x: U64, y: I64, d: U64) -> U64 ! {} requires x == 18446744073709551615 && y == 0 {
    if wrap_add(as_i64_wrap(x), -1) < y {
        return 1 / d
    }
    0
}

pub fn index_assign_bounds_before_mut_val_safe(a: &mut [U32; 4], b: &mut BoxVal) -> Unit ! {} requires b.val < 4 {
    a[b.val] = set_box_10(b)
}

pub fn index_assign_oob_before_div_zero(a: &mut [U64; 4]) -> Unit ! {} {
    a[10] = 1 / 0
}

pub fn untyped_arr_lit_oob(i: U32) -> U64 ! {} requires i <= 4 {
    let a = [1, 2, 3, 4]
    a[i]
}

pub fn untyped_arr_lit_ok(i: U32) -> U64 ! {} requires i < 4 {
    let a = [1, 2, 3, 4]
    a[i]
}

pub fn untyped_arr_repeat_u8_shift_bad(x: U8) -> U64 ! {} {
    let a = [x; 4]
    a[0] << 8
}

pub fn untyped_arr_repeat_u8_shift_ok(x: U8) -> U64 ! {} {
    let a = [x; 4]
    a[0] << 7
}
";
    let rep = verify_source("arg_mut_offset_idx.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["call_arg_mut_ensures_div", "call_arg_mut_ok_diff_div"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be proved across mutating call argument, got {f:#?}"
        );
    }

    for name in [
        "mixed_u64_add_neg1_lt_div",
        "untyped_arr_lit_oob",
        "untyped_arr_repeat_u8_shift_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    let oob_first = rep
        .find_fn("index_assign_oob_before_div_zero")
        .ok_or("missing index_assign_oob_before_div_zero")?;
    assert_eq!(
        oob_first.verdict,
        VerifyVerdict::Refuted,
        "expected index_assign_oob_before_div_zero Refuted, got {oob_first:#?}"
    );
    assert!(
        oob_first.cex.contains("OBL_BOUNDS"),
        "expected OBL_BOUNDS before OBL_DIV in index_assign, got {oob_first:#?}"
    );

    for name in [
        "index_assign_bounds_before_mut_val_safe",
        "untyped_arr_lit_ok",
        "untyped_arr_repeat_u8_shift_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_for_mut_var_self_shadow_handle_match_and_exact_refute_coord_soundness() -> Result<(), String>
{
    let src = "\
fn maybe_err_handle_100(flag: Bool) -> Result<Handle<U64>, Handle<U64>> ! {} {
    if flag {
        return Ok(Handle::new(0, 0))
    }
    Err(Handle::new(100, 0))
}

pub fn for_shadow_end_div(n: U64, d: U64) -> U64 ! {} requires n == 4 {
    for n in 0..n {
        return 1 / d
    }
    0
}

pub fn for_mut_var_signed_oob(a: [U64; 4], lo: I64) -> U64 ! {} requires lo == 0 {
    for i in lo..4 {
        let _v: U64 = a[i]
        i = -5
    }
    0
}

pub fn for_mut_var_u64_wrap_div() -> U64 ! {} {
    for i in 1..4 {
        let _q: U64 = 10 / i
        i = 18446744073709551615
    }
    0
}

pub fn for_unmutated_safe() -> U64 ! {} {
    let acc: U64 = 0
    for i in 1..4 {
        acc = acc + (10 / i)
    }
    acc
}

pub fn match_err_shadow_handle_oob(flag: Bool, a: [U64; 4]) -> U64 ! {} {
    let h: Handle<U64> = Handle::new(0, 0)
    let r: Result<Handle<U64>, Handle<U64>> = maybe_err_handle_100(flag)
    let out: Handle<U64> = match r {
        Ok(h) => h,
        Err(h) => h,
    }
    let idx: U32 = out.index()
    a[idx]
}

pub fn handle_self_shadow_oob(a: [U64; 4]) -> U64 ! {} {
    let idx: U32 = 100
    let idx: Handle<U64> = Handle::new(idx, 0)
    a[idx.index()]
}

pub fn handle_self_shadow_safe(a: [U64; 4]) -> U64 ! {} {
    let idx: U32 = 2
    let idx: Handle<U64> = Handle::new(idx, 0)
    let i: U32 = idx.index()
    a[i]
}

pub fn two_div_exact_line_attribution(x: U64) -> U64 ! {} {
    let a: U64 = (x ^ 1) | 1
    let q1: U64 = 100 / a
    let q2: U64 = 100 / 0
    q1 + q2
}
";
    let rep = verify_source("for_mut_handle.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "for_shadow_end_div",
        "for_mut_var_signed_oob",
        "for_mut_var_u64_wrap_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in ["for_unmutated_safe", "handle_self_shadow_safe"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }

    for name in ["match_err_shadow_handle_oob", "handle_self_shadow_oob"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be proved, got {f:#?}"
        );
    }

    let two = rep
        .find_fn("two_div_exact_line_attribution")
        .ok_or("missing two_div_exact_line_attribution")?;
    assert_eq!(two.verdict, VerifyVerdict::Refuted, "got {two:#?}");
    let div_obls: Vec<_> = two
        .obligations
        .iter()
        .filter(|o| o.kind == sn_verify::ObligationKind::DivZero)
        .collect();
    assert_eq!(div_obls.len(), 2, "got {div_obls:#?}");
    assert_eq!(
        div_obls[0].status,
        sn_verify::ObligationStatus::Unknown,
        "first div must stay Unknown, got {div_obls:#?}"
    );
    assert_eq!(
        div_obls[1].status,
        sn_verify::ObligationStatus::Refuted,
        "second div must be Refuted, got {div_obls:#?}"
    );
    Ok(())
}

#[test]
fn v1_const_capture_return_coercion_sum_const_and_option_try_soundness() -> Result<(), String> {
    let src = "\
const CONST_K1: U64 = 1
const CONST_K2: U64 = 2

fn need_lt_k1(x: U64) -> U64 ! {} requires x < CONST_K1 ensures result == 1 {
    if x < 1 {
        return 1
    }
    0
}

fn ret_eq_k1() -> U64 ! {} ensures result == CONST_K1 {
    1
}

fn id_lt4_i64(x: I64) -> I64 ! {} requires x < 4 ensures result < 4 {
    x
}

fn id_u8_lt4(x: U8) -> U8 ! {} requires x < 4 ensures result < 4 {
    x
}

fn wrap_neg_ok(limit: I64) -> Result<U64, U32> ! {} requires limit >= 0 && limit <= 4 {
    let x: I64 = -1
    if x < limit {
        return Ok(as_u64_wrap(x))
    }
    Err(1)
}

fn opt_u8(x: U8) -> Option<U8> ! {} {
    Some(x)
}

pub fn shadow_const_callee_req_bad() -> U64 ! {} {
    let CONST_K1: U64 = 100
    let v: U64 = need_lt_k1(50)
    10 / v
}

pub fn unshadowed_callee_req_ok() -> U64 ! {} {
    let v: U64 = need_lt_k1(0)
    10 / v
}

pub fn shadow_const_callee_ens_bad() -> U64 ! {} {
    let CONST_K1: U64 = 5
    let v: U64 = ret_eq_k1()
    10 / (v - 1)
}

pub fn unshadowed_callee_ens_ok() -> U64 ! {} {
    let v: U64 = ret_eq_k1()
    10 / v
}

pub fn narrow_let_ensures_bad(a: [U64; 4], x: I64) -> U64 ! {} requires x < 4 {
    let idx: U8 = as_u8_wrap(id_lt4_i64(x))
    a[idx]
}

pub fn exact_let_ensures_ok(a: [U64; 4], x: I64) -> U64 ! {} requires x >= 0 && x < 4 {
    let idx: I64 = id_lt4_i64(x)
    if idx >= 0 {
        return a[idx]
    }
    0
}

pub fn widen_let_ensures_ok(a: [U64; 4], x: U8) -> U64 ! {} requires x < 4 {
    let idx: U64 = id_u8_lt4(x)
    a[idx]
}

pub fn wrap_ok_param_diff_bad(a: [U64; 4], limit: I64) -> Result<U64, U32> ! {} requires limit >= 0 && limit <= 4 {
    let idx: U64 = wrap_neg_ok(limit)?
    Ok(a[idx])
}

pub fn const_sum_sub_safe(a: [U64; 9], y: U64) -> U64 ! {} requires y <= 10 {
    if CONST_K2 <= 10 - y {
        return a[y]
    }
    0
}

pub fn option_try_u8_shift_bad(x: U8) -> Option<U64> ! {} {
    let v = opt_u8(x)?
    Some(v << 8)
}

pub fn option_try_u8_shift_ok(x: U8) -> Option<U64> ! {} {
    let v = opt_u8(x)?
    Some(v << 7)
}
";
    let rep = verify_source("const_coercion_v124.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "shadow_const_callee_req_bad",
        "shadow_const_callee_ens_bad",
        "narrow_let_ensures_bad",
        "wrap_ok_param_diff_bad",
        "option_try_u8_shift_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be Proved, got {f:#?}"
        );
    }

    for name in [
        "unshadowed_callee_req_ok",
        "unshadowed_callee_ens_ok",
        "exact_let_ensures_ok",
        "widen_let_ensures_ok",
        "const_sum_sub_safe",
        "option_try_u8_shift_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_arg_coercion_bare_return_and_contract_mut_by_val_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn need_u8_nz(x: U8) -> U64 ! {} requires x > 0 ensures result == 1 {
    if x > 0 {
        return 1
    }
    0
}

fn echo_u8(x: U8) -> U64 ! {} ensures result == x {
    x
}

fn need_i64_pos(x: I64) -> U64 ! {} requires x > 0 ensures result == 1 {
    if x > 0 {
        return 1
    }
    0
}

fn ok_lt_u8_100(limit: U8) -> Result<U8, U32> ! {} {
    let x: U8 = 100
    if x < limit {
        return Ok(x)
    }
    Err(1)
}

fn bare_ret_nz(flag: Bool) -> U64 ! {} {
    if flag {
        return
    }
    1
}

fn guard_mut_by_val_err(b: BoxVal) -> Result<U32, U32> ! {} requires b.val == 0 else Err(reset_box(&mut b)) ensures b.val == 0 {
    Ok(0)
}

pub fn narrow_arg_callee_req_bad() -> U64 ! {} {
    let big: U64 = 256
    let v: U64 = need_u8_nz(as_u8_wrap(big))
    10 / v
}

pub fn narrow_arg_callee_ens_bad() -> U64 ! {} {
    let big: U64 = 256
    let v: U64 = echo_u8(as_u8_wrap(big))
    10 / v
}

pub fn sign_flip_arg_callee_req_bad() -> U64 ! {} {
    let big: U64 = 18446744073709551615
    let v: U64 = need_i64_pos(as_i64_wrap(big))
    10 / v
}

pub fn narrow_arg_ok_diff_bad(a: [U64; 4]) -> Result<U64, U32> ! {} {
    let lim: I64 = -1
    let idx: U8 = ok_lt_u8_100(as_u8_wrap(lim))?
    Ok(a[idx])
}

pub fn bare_ret_summary_bad(flag: Bool) -> U64 ! {} {
    let d: U64 = bare_ret_nz(flag)
    100 / d
}

pub fn bare_ret_ensures_bad(flag: Bool) -> U64 ! {} requires flag == true ensures result > 0 {
    if flag {
        return
    }
    1
}

pub fn guard_mut_by_val_ensures_bad(b: BoxVal) -> Result<U32, U32> ! {} requires b.val == 1 {
    let _r: U32 = guard_mut_by_val_err(b)?
    Ok(10 / 0)
}

pub fn in_range_lit_req_ok() -> U64 ! {} {
    let v: U64 = need_u8_nz(5)
    10 / v
}

pub fn in_range_lit_ens_ok() -> U64 ! {} {
    let v: U64 = echo_u8(5)
    10 / v
}

pub fn exact_u8_arg_ens_ok(x: U8) -> U64 ! {} requires x > 0 {
    let v: U64 = echo_u8(x)
    10 / v
}

pub fn bare_ret_ensures_zero_ok(flag: Bool) -> U64 ! {} ensures result == 0 {
    if flag {
        return
    }
    0
}
";
    let rep = verify_source("arg_coerce_ret_v125.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "narrow_arg_callee_req_bad",
        "narrow_arg_callee_ens_bad",
        "sign_flip_arg_callee_req_bad",
        "narrow_arg_ok_diff_bad",
        "bare_ret_summary_bad",
        "bare_ret_ensures_bad",
        "guard_mut_by_val_ensures_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be Proved, got {f:#?}"
        );
    }

    let bare_ens = rep
        .find_fn("bare_ret_ensures_bad")
        .ok_or("missing bare_ret_ensures_bad")?;
    assert_eq!(
        bare_ens.verdict,
        VerifyVerdict::Refuted,
        "expected bare_ret_ensures_bad Refuted, got {bare_ens:#?}"
    );

    for name in [
        "in_range_lit_req_ok",
        "in_range_lit_ens_ok",
        "exact_u8_arg_ens_ok",
        "bare_ret_ensures_zero_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_contract_order_const_shadow_result_const_while_cond_break_and_if_trunc_soundness()
-> Result<(), String> {
    let src = "\
const C: U8 = 5

pub fn req_else_before_plain_bad(x: U64, y: U64) -> U64 ! {} requires x > 0 else (10 / y) requires y > 0 {
    x
}

pub fn req_else_err_before_plain_not_proved(x: U64, y: U64) -> Result<U64, U64> ! {} requires x > 0 else Err(10 / y) requires y > 0 {
    Ok(x)
}

pub fn plain_before_req_else_ok(x: U64, y: U64) -> Result<U64, U64> ! {} requires y > 0 requires x > 0 else Err(10 / y) {
    Ok(x)
}

pub fn shadow_const_untyped_if_bad(x: I64, flag: Bool) -> I64 ! {} requires x < 0 {
    let C = if flag {
        let _u: U64 = 0
        x
    } else {
        let _u: U64 = 0
        x
    }
    let y = C
    100 / (y + 1)
}

pub fn shadow_const_signedness_bad(x: I64, flag: Bool) -> I64 ! {} requires x < 0 {
    let C = if flag {
        let _u: U64 = 0
        x
    } else {
        let _u: U64 = 0
        x
    }
    100 / (C + 1)
}

pub fn while_cond_break_or_bad(x: U64, flag: Bool) -> U64 ! {} {
    let v: U64 = x
    for _k in 0..1 {
        while (if flag { break } else { false }) || (v == 0) {
            v = 1
        }
        return 10 / v
    }
    0
}

pub fn if_mixed_u8_u64_trunc_bad(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a > 0 requires b == 256 {
    let v = if flag { a } else { as_u8_wrap(b) }
    100 / v
}

pub fn if_mixed_u8_u64_no_phantom_256(flag: Bool, a: U8, b: U64) -> U64 ! {} requires a == 1 requires b == 256 {
    let v = if flag { a } else { as_u8_wrap(b) }
    let v64: U64 = v
    100 / wrap_sub(v64, 256)
}
";
    let rep = verify_source(
        "contract_order_shadow_v126.sn",
        src,
        &VerifyConfig::default(),
    )
    .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "req_else_before_plain_bad",
        "shadow_const_untyped_if_bad",
        "shadow_const_signedness_bad",
        "while_cond_break_or_bad",
        "if_mixed_u8_u64_trunc_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    let err_order = rep
        .find_fn("req_else_err_before_plain_not_proved")
        .ok_or("missing req_else_err_before_plain_not_proved")?;
    assert_ne!(
        err_order.verdict,
        VerifyVerdict::Proved,
        "expected req_else_err_before_plain_not_proved not Proved, got {err_order:#?}"
    );

    let ok_order = rep
        .find_fn("plain_before_req_else_ok")
        .ok_or("missing plain_before_req_else_ok")?;
    assert_eq!(
        ok_order.verdict,
        VerifyVerdict::Proved,
        "expected plain_before_req_else_ok Proved, got {ok_order:#?}"
    );

    let no_phantom = rep
        .find_fn("if_mixed_u8_u64_no_phantom_256")
        .ok_or("missing if_mixed_u8_u64_no_phantom_256")?;
    assert_ne!(
        no_phantom.verdict,
        VerifyVerdict::Refuted,
        "expected if_mixed_u8_u64_no_phantom_256 not Refuted after U8 coercion, got {no_phantom:#?}"
    );

    let res_src = "\
fn fail_gt3(n: U64) -> Result<U64, U32> ! {} {
    if n < 4 {
        return Ok(n)
    }
    Err(1)
}

pub fn opaque_try_ensures(n: U64) -> Result<U64, U32> ! {} ensures result == 1 {
    let v = fail_gt3(n)?
    Ok(v)
}
";
    let mut res_mod = srx_sn::check_source_with_profile(
        "const_result_v126.sn",
        res_src,
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("const_result check failed: {d:?}"))?;
    res_mod.consts.push(srx_sn::ir::ConstIr {
        is_pub: false,
        name: "result".to_owned(),
        ty: srx_sn::ir::IrTy::U64,
        value: srx_sn::frontend::Expr::Int(1, srx_sn::frontend::Span::single(1, 1)),
    });
    let res_rep = sn_verify::verify_module_ir(&res_mod, &VerifyConfig::default());

    let opq = res_rep
        .find_fn("opaque_try_ensures")
        .ok_or("missing opaque_try_ensures")?;
    assert_eq!(
        opq.verdict,
        VerifyVerdict::Unknown,
        "expected opaque_try_ensures Unknown (const result must not hijack), got {opq:#?}"
    );
    Ok(())
}

#[test]
fn tools_sn_verify_package_passes_tier1_c11_wasm_strict_no_trap_and_rust_parity()
-> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let pkg_dir = repo_root.join("tools/sn-verify");
    let src_dir = pkg_dir.join("src");
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();

    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    let srx_sn = repo_root.join("target/debug").join(&exe_name);
    if !srx_sn.is_file() {
        let st = Command::new("cargo")
            .current_dir(repo_root)
            .args(["build", "-q", "-p", "srx-sn", "--bin", "srx-sn"])
            .status()
            .map_err(|e| format!("spawn cargo build -p srx-sn: {e}"))?;
        assert!(st.success(), "cargo build -p srx-sn failed");
    }

    // 1. Canonical formatting across all 6 .sn modules.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let st = Command::new(&srx_sn)
            .args(["fmt", "--check"])
            .arg(&path)
            .status()
            .map_err(|e| format!("spawn srx-sn fmt: {e}"))?;
        assert!(st.success(), "unformatted file: {}", path.display());
        sn_count += 1;
    }
    assert_eq!(
        sn_count, 6,
        "expected 5 modules + lib.sn in tools/sn-verify"
    );

    // 2. Host profile pkg-check + locked SHA-256 + budget.
    let check_st = Command::new(&srx_sn)
        .args(["pkg-check", "--profile", "host", "--locked", &manifest_str])
        .status()
        .map_err(|e| format!("spawn srx-sn pkg-check: {e}"))?;
    assert!(check_st.success(), "pkg-check --locked failed");

    let budget_out = Command::new(&srx_sn)
        .args([
            "budget",
            "--profile",
            "host",
            "--max-sram-bytes",
            "262144",
            &manifest_str,
        ])
        .output()
        .map_err(|e| format!("spawn srx-sn budget: {e}"))?;
    assert!(
        budget_out.status.success(),
        "srx-sn budget failed: {}",
        String::from_utf8_lossy(&budget_out.stderr)
    );
    let budget_json = String::from_utf8_lossy(&budget_out.stdout);
    let extract_usize = |key: &str| -> Result<usize, String> {
        let needle = format!("\"{key}\":");
        let start = budget_json
            .find(&needle)
            .ok_or_else(|| format!("budget JSON missing '{key}': {budget_json}"))?
            + needle.len();
        let rest = budget_json[start..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end]
            .parse::<usize>()
            .map_err(|e| format!("parse '{key}': {e}"))
    };
    let total_struct_bytes = extract_usize("total_struct_bytes")?;
    let max_frame_bytes = extract_usize("max_fn_frame_bytes")?;
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "tools/sn-verify exceeds 256 KiB budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let no_trap_fns = extract_usize("no_trap_fns")?;
    assert!(
        no_trap_fns >= 25,
        "expected >= 25 @no_trap fns in tools/sn-verify, got {no_trap_fns}"
    );

    let dir = TempDir::new("tools-sn-verify")?;

    // 3. Backend Tier 1: tracked abi/sn_verify.h parity + strict ISO C11 (+ UBSan) driver.
    let c11_dir = dir.path.join("c11");
    let abi_dir = c11_dir.join("abi");
    let emit_st = Command::new(&srx_sn)
        .args([
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
        ])
        .arg(&c11_dir)
        .arg("--abi-dir")
        .arg(&abi_dir)
        .arg(&manifest_str)
        .status()
        .map_err(|e| format!("spawn pkg-emit-c11: {e}"))?;
    assert!(emit_st.success(), "pkg-emit-c11 failed");
    let emitted_h = fs::read_to_string(abi_dir.join("sn_verify.h"))
        .map_err(|e| format!("read emitted sn_verify.h: {e}"))?;
    let tracked_h = fs::read_to_string(pkg_dir.join("abi/sn_verify.h"))
        .map_err(|e| format!("read tracked abi/sn_verify.h: {e}"))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked tools/sn-verify/abi/sn_verify.h drifted from emit_c11"
    );

    if let Some(tc) =
        srx_sn::cc_driver::CcToolchain::detect().map_err(|e| format!("detect cc: {e}"))?
    {
        let r_a = sn_verify::domain::Interval::new(2, 10);
        let r_b = sn_verify::domain::Interval::new(-3, 5);
        let r_add = r_a.iv_add(r_b);
        let r_sub = r_a.iv_sub(r_b);
        let r_mul = r_a.iv_mul(r_b);
        let r_int = r_a.intersect(r_b);
        let r_join = r_a.join(r_b);
        let driver = c11_dir.join("driver.c");
        let driver_src = format!(
            "#include \"sn_verify.h\"\n\
int main(void) {{\n\
    if (sn_verify_tools_sn_verify_self_check() != 0u) return 1;\n\
    srx_domain__Interval_t a = sn_domain__iv_new(2, 10);\n\
    srx_domain__Interval_t b = sn_domain__iv_new(-3, 5);\n\
    srx_domain__Interval_t add = sn_domain__iv_add(a, b);\n\
    if (add.lo != {} || add.hi != {}) return 2;\n\
    srx_domain__Interval_t sub = sn_domain__iv_sub(a, b);\n\
    if (sub.lo != {} || sub.hi != {}) return 3;\n\
    srx_domain__Interval_t mul = sn_domain__iv_mul(a, b);\n\
    if (mul.lo != {} || mul.hi != {}) return 4;\n\
    srx_domain__Interval_t inter = sn_domain__iv_intersect(a, b);\n\
    if (inter.lo != {} || inter.hi != {}) return 5;\n\
    srx_domain__Interval_t joined = sn_domain__iv_join(a, b);\n\
    if (joined.lo != {} || joined.hi != {}) return 6;\n\
    if (sn_analyzer__obligation_status_code(sn_analyzer__check_div_obligation(sn_domain__iv_new(1, 4))) != 0u) return 7;\n\
    if (sn_analyzer__obligation_status_code(sn_analyzer__check_shift_obligation(sn_domain__iv_new(0, 31), 32)) != 0u) return 8;\n\
    if (sn_analyzer__obligation_status_code(sn_analyzer__check_index_obligation(sn_domain__iv_new(0, 7), 8)) != 0u) return 9;\n\
    srx_falsify__FalsifyProbe_t fp = sn_falsify__falsify_div_zero(sn_domain__iv_new(-2, 2));\n\
    if (!fp.triggered || fp.val_a != 0) return 10;\n\
    if (sn_analyzer__obligation_status_code(sn_smt2__map_solver_status(SRX_SMT2__SMTSOLVERSTATUS_SMT2__UNSAT)) != 0u) return 11;\n\
    srx_report__VerifySummary_t s0 = sn_report__summary_new();\n\
    srx_report__VerifySummary_t s1 = sn_report__summary_record_fn(s0, SRX_ANALYZER__VERIFYVERDICT_ANALYZER__PROVED, 1, 0, 0, 2, 0, 0);\n\
    if (sn_report__exit_code_u32(sn_report__summary_exit_code(s1, 1)) != 0u) return 12;\n\
    return 0;\n\
}}\n",
            r_add.lo,
            r_add.hi,
            r_sub.lo,
            r_sub.hi,
            r_mul.lo,
            r_mul.hi,
            r_int.lo,
            r_int.hi,
            r_join.lo,
            r_join.hi
        );
        fs::write(&driver, driver_src).map_err(|e| e.to_string())?;
        let bin = c11_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let san = if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
            srx_sn::cc_driver::SanMode::None
        } else {
            srx_sn::cc_driver::SanMode::Ubsan
        };
        let opts = srx_sn::cc_driver::CompileOpts {
            san,
            ..srx_sn::cc_driver::CompileOpts::default()
        };
        let c11_src = c11_dir.join("sn_verify.c");
        let mut cmd = tc.build_command(
            &[abi_dir.as_path()],
            &[c11_src.as_path(), driver.as_path()],
            &bin,
            &opts,
        )?;
        let build = cmd
            .output()
            .map_err(|e| format!("compile C11 driver: {e}"))?;
        assert!(
            build.status.success(),
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .output()
            .map_err(|e| format!("run C11 parity driver: {e}"))?;
        assert!(
            run.status.success(),
            "C11 parity driver failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 emission check.
    let wasm_dir = dir.path.join("wasm");
    let wasm_st = Command::new(&srx_sn)
        .args([
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
        ])
        .arg(&wasm_dir)
        .arg(&manifest_str)
        .status()
        .map_err(|e| format!("spawn pkg-emit-wasm: {e}"))?;
    assert!(wasm_st.success(), "pkg-emit-wasm failed");
    let wasm_bytes =
        fs::read(wasm_dir.join("sn_verify.wasm")).map_err(|e| format!("read wasm: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() > 64,
        "wasm too small: {}",
        wasm_bytes.len()
    );

    // 5. Verify Lane V1 strict @no_trap proof over tools/sn-verify itself.
    let report = verify_package(&manifest_path, &VerifyConfig::default())
        .map_err(|diags| format!("verify_package failed: {diags:?}"))?;
    let summary = sn_verify::VerifySummary::from_report(&report);
    assert_eq!(
        summary.refuted_fns, 0,
        "unexpected refuted fns: {summary:?}"
    );
    assert_eq!(
        summary.vacuous_fns, 0,
        "unexpected vacuous fns: {summary:?}"
    );
    assert!(
        summary.no_trap_fns >= 25,
        "expected >= 25 @no_trap fns, got {}",
        summary.no_trap_fns
    );
    assert_eq!(
        summary.no_trap_proved_fns, summary.no_trap_fns,
        "expected 100% @no_trap proved: {summary:?}"
    );
    Ok(())
}

#[test]
fn compiler_srx_sn_package_passes_tier1_c11_wasm_strict_no_trap_and_rust_parity()
-> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let pkg_dir = repo_root.join("compiler/srx-sn");
    let src_dir = pkg_dir.join("src");
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();

    let exe_name = format!("srx-sn{}", std::env::consts::EXE_SUFFIX);
    let srx_sn = repo_root.join("target/debug").join(&exe_name);
    if !srx_sn.is_file() {
        let st = Command::new("cargo")
            .current_dir(repo_root)
            .args(["build", "-q", "-p", "srx-sn", "--bin", "srx-sn"])
            .status()
            .map_err(|e| format!("spawn cargo build -p srx-sn: {e}"))?;
        assert!(st.success(), "cargo build -p srx-sn failed");
    }

    // 1. Canonical formatting across all 4 .sn modules.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let st = Command::new(&srx_sn)
            .args(["fmt", "--check"])
            .arg(&path)
            .status()
            .map_err(|e| format!("spawn srx-sn fmt: {e}"))?;
        assert!(st.success(), "unformatted file: {}", path.display());
        sn_count += 1;
    }
    assert_eq!(sn_count, 4, "expected 4 .sn files in compiler/srx-sn/src");

    // 2. Host profile pkg-check + locked SHA-256 + budget.
    let check_st = Command::new(&srx_sn)
        .args(["pkg-check", "--profile", "host", "--locked", &manifest_str])
        .status()
        .map_err(|e| format!("spawn srx-sn pkg-check: {e}"))?;
    assert!(check_st.success(), "pkg-check --locked failed");

    let budget_out = Command::new(&srx_sn)
        .args([
            "budget",
            "--profile",
            "host",
            "--max-sram-bytes",
            "262144",
            &manifest_str,
        ])
        .output()
        .map_err(|e| format!("spawn srx-sn budget: {e}"))?;
    assert!(
        budget_out.status.success(),
        "srx-sn budget failed: {}",
        String::from_utf8_lossy(&budget_out.stderr)
    );
    let budget_json = String::from_utf8_lossy(&budget_out.stdout);
    let extract_usize = |key: &str| -> Result<usize, String> {
        let needle = format!("\"{key}\":");
        let start = budget_json
            .find(&needle)
            .ok_or_else(|| format!("budget JSON missing '{key}': {budget_json}"))?
            + needle.len();
        let rest = budget_json[start..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end]
            .parse::<usize>()
            .map_err(|e| format!("parse '{key}': {e}"))
    };
    let no_trap_fns = extract_usize("no_trap_fns")?;
    assert!(
        no_trap_fns >= 20,
        "expected >= 20 @no_trap fns in compiler/srx-sn, got {no_trap_fns}"
    );

    let dir = TempDir::new("compiler-srx-sn")?;

    // 3. Backend Tier 1: tracked abi/srx_sn_compiler.h parity + strict ISO C11 (+ UBSan) driver.
    let c11_dir = dir.path.join("c11");
    let abi_dir = c11_dir.join("abi");
    let emit_st = Command::new(&srx_sn)
        .args([
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
        ])
        .arg(&c11_dir)
        .arg("--abi-dir")
        .arg(&abi_dir)
        .arg(&manifest_str)
        .status()
        .map_err(|e| format!("spawn pkg-emit-c11: {e}"))?;
    assert!(emit_st.success(), "pkg-emit-c11 failed");

    let emitted_h = fs::read_to_string(abi_dir.join("srx_sn_compiler.h"))
        .map_err(|e| format!("read emitted srx_sn_compiler.h: {e}"))?;
    let tracked_h = fs::read_to_string(pkg_dir.join("abi/srx_sn_compiler.h"))
        .map_err(|e| format!("read tracked abi/srx_sn_compiler.h: {e}"))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked compiler/srx-sn/abi/srx_sn_compiler.h drifted from emit_c11"
    );

    if let Some(tc) =
        srx_sn::cc_driver::CcToolchain::detect().map_err(|e| format!("detect cc: {e}"))?
    {
        let driver = c11_dir.join("driver.c");
        let driver_src = format!(
            "#include \"srx_sn_compiler.h\"\n\
int main(void) {{\n\
    if (sn_srx_sn_compiler_self_check() != 0u) return 1;\n\
    if (sn_srx_sn_compiler_abi_version() != SRX_ABI_VERSION) return 2;\n\
    if (!sn_guide__guide_stdlib_within_budget({}u) || sn_guide__guide_stdlib_within_budget({}u)) return 3;\n\
    if (!sn_guide__guide_crypto_within_budget({}u) || sn_guide__guide_crypto_within_budget({}u)) return 4;\n\
    if (!sn_guide__guide_card_within_budget({}u) || sn_guide__guide_card_within_budget({}u)) return 5;\n\
    if (!sn_guide__guide_topic_from_id({}u).is_some || sn_guide__guide_topic_from_id({}u).is_some) return 6;\n\
    if (sn_guide__effect_set_is_valid(256u) || !sn_guide__effect_set_is_valid({}u)) return 7;\n\
    if (sn_guide__forbidden_keyword_id(SRX_GUIDE__FORBIDDENKEYWORD_GUIDE__KWSETJMP) != {}u) return 8;\n\
    if (!sn_stage0_entry__stage0_includes_subsystem(SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBEMITC23)) return 9;\n\
    if (sn_stage0_entry__stage0_includes_subsystem(SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBWASM)) return 10;\n\
    if (sn_stage0_entry__stage0_backend_exit_code(sn_stage0_entry__stage0_resolve_backend(1, 1)) != 4u) return 11;\n\
    if (!sn_studio_wasm__studio_is_disallowed_scalar(0x202Eu) || !sn_studio_wasm__studio_is_disallowed_scalar(0xFEFFu) || !sn_studio_wasm__studio_is_disallowed_scalar(0xE0001u)) return 12;\n\
    if (sn_studio_wasm__studio_is_disallowed_scalar((uint32_t)'\\t') || sn_studio_wasm__studio_is_disallowed_scalar((uint32_t)'a')) return 13;\n\
    if (!sn_studio_wasm__studio_wasm_within_budget(204800u) || sn_studio_wasm__studio_wasm_within_budget(204801u)) return 14;\n\
    if (!sn_studio_wasm__studio_boot_exports_complete(8u) || sn_studio_wasm__studio_boot_exports_complete(7u)) return 15;\n\
    return 0;\n\
}}\n",
            srx_sn::guide::MAX_STDLIB_INDEX_TOKENS,
            srx_sn::guide::MAX_STDLIB_INDEX_TOKENS + 1,
            srx_sn::guide::MAX_CRYPTO_INDEX_TOKENS,
            srx_sn::guide::MAX_CRYPTO_INDEX_TOKENS + 1,
            srx_sn::guide::MAX_GUIDE_CARD_TOKENS,
            srx_sn::guide::MAX_GUIDE_CARD_TOKENS + 1,
            srx_sn::guide::GUIDE_TOPICS.len() - 1,
            srx_sn::guide::GUIDE_TOPICS.len(),
            (1u32 << srx_sn::guide::REQUIRED_EFFECTS.len()) - 1,
            srx_sn::guide::FORBIDDEN_KEYWORDS.len() - 1,
        );
        fs::write(&driver, driver_src).map_err(|e| e.to_string())?;
        let bin = c11_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let san = if tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
            srx_sn::cc_driver::SanMode::None
        } else {
            srx_sn::cc_driver::SanMode::Ubsan
        };
        let opts = srx_sn::cc_driver::CompileOpts {
            san,
            ..srx_sn::cc_driver::CompileOpts::default()
        };
        let c11_src = c11_dir.join("srx_sn_compiler.c");
        let mut cmd = tc.build_command(
            &[abi_dir.as_path()],
            &[c11_src.as_path(), driver.as_path()],
            &bin,
            &opts,
        )?;
        let build = cmd
            .output()
            .map_err(|e| format!("compile C11 driver: {e}"))?;
        assert!(
            build.status.success(),
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .output()
            .map_err(|e| format!("run C11 parity driver: {e}"))?;
        assert!(
            run.status.success(),
            "C11 parity driver failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 emission, size budget, and optional node V8 execution.
    let wasm_dir = dir.path.join("wasm");
    let wasm_st = Command::new(&srx_sn)
        .args([
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
        ])
        .arg(&wasm_dir)
        .arg(&manifest_str)
        .status()
        .map_err(|e| format!("spawn pkg-emit-wasm: {e}"))?;
    assert!(wasm_st.success(), "pkg-emit-wasm failed");
    let wasm_path = wasm_dir.join("srx_sn_compiler.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read wasm: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() > 64 && wasm_bytes.len() <= 204_800,
        "wasm size out of budget: {}",
        wasm_bytes.len()
    );
    if Command::new("node").arg("--version").output().is_ok() {
        let escaped = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{escaped}\");\
if(!WebAssembly.validate(b))process.exit(2);\
WebAssembly.instantiate(b,{{}}).then(({{instance}})=>{{\
const ex=instance.exports;\
if(ex.srx_sn_compiler_self_check()!==0)process.exit(3);\
if(ex.srx_sn_compiler_abi_version()!==1)process.exit(4);\
}}).catch(()=>process.exit(5));"
        );
        let node_out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            node_out.status.success(),
            "node WASM check failed ({:?}): {}",
            node_out.status.code(),
            String::from_utf8_lossy(&node_out.stderr)
        );
    }

    // 5. Verify Lane V1 strict @no_trap proof over compiler/srx-sn itself.
    let report = verify_package(&manifest_path, &VerifyConfig::default())
        .map_err(|diags| format!("verify_package failed: {diags:?}"))?;
    let summary = sn_verify::VerifySummary::from_report(&report);
    assert_eq!(
        summary.refuted_fns, 0,
        "unexpected refuted fns: {summary:?}"
    );
    assert_eq!(
        summary.unknown_fns, 0,
        "unexpected unknown fns: {summary:?}"
    );
    assert_eq!(
        summary.vacuous_fns, 0,
        "unexpected vacuous fns: {summary:?}"
    );
    assert!(
        summary.no_trap_fns >= 20,
        "expected >= 20 @no_trap fns, got {}",
        summary.no_trap_fns
    );
    assert_eq!(
        summary.no_trap_proved_fns, summary.no_trap_fns,
        "expected 100% @no_trap proved: {summary:?}"
    );
    Ok(())
}

#[test]
fn v1_result_pred_contract_untyped_rebind_and_c11_arm_ty_soundness() -> Result<(), String> {
    let src = "\
const CONST_K1: U64 = 1

fn check_h_lt4(h: Handle<U64>) -> Result<U32, U32> ! {} {
    let idx: U32 = h.index()
    if idx < 4 {
        return Ok(1)
    }
    Err(1)
}

fn sneaky_is_ok(r: Result<U32, U32>) -> Bool ! {} requires false else true {
    match r {
        Ok(_) => true,
        Err(_) => false,
    }
}

fn pure_is_ok(r: Result<U32, U32>) -> Bool ! {} {
    match r {
        Ok(_) => true,
        Err(_) => false,
    }
}

pub fn result_pred_requires_else_oob(h: Handle<U64>, a: [U64; 4]) -> U64 ! {} {
    let r: Result<U32, U32> = check_h_lt4(h)
    if sneaky_is_ok(r) {
        let idx: U32 = h.index()
        return a[idx]
    }
    0
}

pub fn result_pred_pure_ok(h: Handle<U64>, a: [U64; 4]) -> U64 ! {} {
    let r: Result<U32, U32> = check_h_lt4(h)
    if pure_is_ok(r) {
        let idx: U32 = h.index()
        return a[idx]
    }
    0
}

pub fn if_block_shadow_untyped_const_div(flag: Bool, x: I64) -> I64 ! {} requires x == 0 {
    let CONST_K1 = if flag {
        let _u: U64 = 0
        x
    } else {
        let _u: U64 = 0
        x
    }
    if flag {
        let CONST_K1: U64 = 1
    }
    100 / CONST_K1
}

pub fn while_mut_untyped_const_div(flag: Bool, x: I64) -> I64 ! {} requires x == 0 {
    let CONST_K1 = if flag {
        let _u: U64 = 0
        x
    } else {
        let _u: U64 = 0
        x
    }
    while flag {
        CONST_K1 = 0
        break
    }
    100 / CONST_K1
}

pub fn if_bitnot_i8_signed_neg_div(flag: Bool, x: I8) -> U64 ! {} {
    let v = if flag { ~x } else { ~x }
    if v < 0 {
        return 10 / 0
    }
    0
}

pub fn if_one_exit_i8_bitand_shift(flag: Bool, x: I8, y: I8) -> I64 ! {} {
    (if flag { x & y } else { return 0 }) << 8
}

pub fn if_narrow_div_u32_gt_max_div(flag: Bool, a: U8, b: U64) -> U64 ! {} requires b == 4294967296 {
    let a64: U64 = a
    let v = if flag { a64 / 2 } else { b }
    if v > 4294967295 {
        return 10 / 0
    }
    0
}

pub fn if_one_exit_i8_bitand_shift_safe(flag: Bool, x: I8, y: I8) -> I64 ! {} {
    (if flag { x & y } else { return 0 }) << 7
}
";
    let rep = verify_source("arm_ty_pred_shadow_v127.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    let pred_bad = rep
        .find_fn("result_pred_requires_else_oob")
        .ok_or("missing result_pred_requires_else_oob")?;
    assert_eq!(
        pred_bad.verdict,
        VerifyVerdict::Unknown,
        "expected result_pred_requires_else_oob Unknown, got {pred_bad:#?}"
    );

    for name in [
        "if_block_shadow_untyped_const_div",
        "while_mut_untyped_const_div",
        "if_bitnot_i8_signed_neg_div",
        "if_one_exit_i8_bitand_shift",
        "if_narrow_div_u32_gt_max_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in ["result_pred_pure_ok", "if_one_exit_i8_bitand_shift_safe"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_mutating_subexpr_handle_arg_and_match_ident_break_soundness() -> Result<(), String> {
    let src = "\
fn foo_nz(a: U64, b: U64) -> U64 ! {} requires a > 0 ensures result > 0 {
    a
}

pub fn bin_lhs_mut_by_rhs_div(flag: Bool) -> U64 ! {} {
    let x: U64 = 0
    let y: U64 = (x + 0) + 0 * (if flag {
        x = 5
        0
    } else {
        x = 5
        0
    })
    10 / y
}

pub fn smt_index_mut_same_var_div(a: [U64; 4], flag: Bool) -> U64 ! {} {
    let y: U64 = 1
    let d: U64 = (y + 0) + 1 - (0 * a[if flag {
        y = 2
        0
    } else {
        y = 2
        0
    }] + y)
    10 / d
}

pub fn index_mut_inside_idx_oob(a: [U64; 4], flag: Bool) -> U64 ! {} {
    let i: U64 = 10
    a[(i + 0) + 0 * (if flag {
        i = 0
        0
    } else {
        i = 0
        0
    })]
}

pub fn handle_new_arg_mut_oob(a: [U64; 4], flag: Bool) -> U64 ! {} {
    let i: U32 = 10
    let h: Handle<U64> = Handle::new(i + 0, if flag {
        i = 0
        1
    } else {
        i = 0
        1
    })
    let idx: U32 = h.index()
    a[idx]
}

pub fn while_for_header_break_div(flag: Bool, x: U64) -> U64 ! {} {
    while flag {
        for _j in (if x == 0 {
            break
        } else {
            0
        })..1 {
        }
    }
    if flag {
        return 10 / 0
    }
    0
}

pub fn smt_return_mut_ensures(a: [U64; 4], flag: Bool) -> U64 ! {} ensures result == 1 {
    let y: U64 = 1
    return (y + 0) + 1 - (0 * a[if flag {
        y = 2
        0
    } else {
        y = 2
        0
    }] + y)
}

pub fn callee_arg_mut_req_div(flag: Bool) -> U64 ! {} {
    let x: U64 = 0
    let r: U64 = foo_nz(x + 0, if flag {
        x = 5
        0
    } else {
        x = 5
        0
    })
    10 / r
}

pub fn shift_rhs_mut(flag: Bool, x: U64) -> U64 ! {} {
    let k: U64 = 100
    x << ((k + 0) + 0 * (if flag {
        k = 0
        0
    } else {
        k = 0
        0
    }))
}

pub fn safe_handle_new_bounds(a: [U64; 4], i: U32) -> U64 ! {} requires i < 4 {
    let h: Handle<U64> = Handle::new(i, 1)
    let idx: U32 = h.index()
    a[idx]
}

pub fn safe_while_match_no_break(flag: Bool, x: U64) -> U64 ! {} {
    while flag == true {
        match x {
            0 => 1,
            _ => 0,
        }
    }
    if flag == true {
        return 10 / 0
    }
    0
}
";
    let rep = verify_source("mut_expr_break_v128.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "bin_lhs_mut_by_rhs_div",
        "smt_index_mut_same_var_div",
        "index_mut_inside_idx_oob",
        "while_for_header_break_div",
        "smt_return_mut_ensures",
        "shift_rhs_mut",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    let h_bad = rep
        .find_fn("handle_new_arg_mut_oob")
        .ok_or("missing handle_new_arg_mut_oob")?;
    assert_eq!(
        h_bad.verdict,
        VerifyVerdict::Unknown,
        "expected handle_new_arg_mut_oob Unknown, got {h_bad:#?}"
    );

    let c_bad = rep
        .find_fn("callee_arg_mut_req_div")
        .ok_or("missing callee_arg_mut_req_div")?;
    assert_ne!(
        c_bad.verdict,
        VerifyVerdict::Proved,
        "expected callee_arg_mut_req_div not Proved, got {c_bad:#?}"
    );

    for name in ["safe_handle_new_bounds", "safe_while_match_no_break"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn tools_sn_cli_package_passes_strict_no_trap_verification() -> Result<(), String> {
    let manifest_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sn-cli/sn.toml");
    let report = verify_package(&manifest_path, &VerifyConfig::default())
        .map_err(|diags| format!("verify_package failed: {diags:?}"))?;
    let summary = sn_verify::VerifySummary::from_report(&report);
    assert_eq!(
        summary.refuted_fns, 0,
        "unexpected refuted fns in tools/sn-cli: {summary:?}"
    );
    assert_eq!(
        summary.unknown_fns, 0,
        "unexpected unknown fns in tools/sn-cli: {summary:?}"
    );
    assert_eq!(
        summary.vacuous_fns, 0,
        "unexpected vacuous fns in tools/sn-cli: {summary:?}"
    );
    assert!(
        summary.no_trap_fns >= 6,
        "expected >= 6 @no_trap fns in tools/sn-cli, got {}",
        summary.no_trap_fns
    );
    assert_eq!(
        summary.no_trap_proved_fns, summary.no_trap_fns,
        "expected 100% @no_trap proved in tools/sn-cli: {summary:?}"
    );
    Ok(())
}

#[test]
fn v1_req_mut_before_plain_dup_pred_and_shadow_handle_try_soundness() -> Result<(), String> {
    let src = "\
pub enum Msg {
    Byte(U8),
    Empty,
}

fn check_h_lt4(h: Handle<U64>) -> Result<U32, U32> ! {} {
    let idx: U32 = h.index()
    if idx < 4 {
        return Ok(1)
    }
    Err(1)
}

fn sneaky_dup_is_ok(r: Result<U32, U32>) -> Bool ! {} {
    match r {
        Err(_) => true,
        Ok(_) => true,
        Err(_) => false,
    }
}

fn check_param_return_big_handle(p: Handle<U64>) -> Result<Handle<U64>, U32> ! {} {
    let idx: U32 = p.index()
    if idx < 4 {
        return Ok(Handle::new(10, 1))
    }
    Err(1)
}

pub fn dup_arm_result_pred_oob(h: Handle<U64>, a: [U64; 4]) -> U64 ! {} {
    let r: Result<U32, U32> = check_h_lt4(h)
    if sneaky_dup_is_ok(r) {
        let idx: U32 = h.index()
        return a[idx]
    }
    0
}

pub fn let_try_shadow_handle_param_oob(h: Handle<U64>, a: [U64; 4]) -> Result<U64, U32> ! {} {
    let h: Handle<U64> = check_param_return_big_handle(h)?
    let idx: U32 = h.index()
    Ok(a[idx])
}

pub fn let_try_non_shadow_handle_ok(h: Handle<U64>, a: [U64; 4]) -> Result<U64, U32> ! {} {
    let _h2: Handle<U64> = check_param_return_big_handle(h)?
    let idx: U32 = h.index()
    Ok(a[idx])
}

pub fn qualified_enum_match_shift_bad(m: Msg) -> U64 ! {} {
    match m {
        Msg::Byte(b) => b << 8,
        Msg::Empty => 0,
    }
}

pub fn qualified_enum_match_shift_ok(m: Msg) -> U64 ! {} {
    match m {
        Msg::Byte(b) => b << 7,
        Msg::Empty => 0,
    }
}
";
    let rep = verify_source("req_pred_shadow_v129.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["dup_arm_result_pred_oob", "let_try_shadow_handle_param_oob"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected {name} Unknown, got {f:#?}"
        );
    }

    let q_bad = rep
        .find_fn("qualified_enum_match_shift_bad")
        .ok_or("missing qualified_enum_match_shift_bad")?;
    assert_ne!(
        q_bad.verdict,
        VerifyVerdict::Proved,
        "expected qualified_enum_match_shift_bad not Proved, got {q_bad:#?}"
    );

    for name in [
        "let_try_non_shadow_handle_ok",
        "qualified_enum_match_shift_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }

    // Defense-in-depth for prior_mut_roots: synthetic mutating requires before plain requires.
    let mut req_mod = srx_sn::check_source_with_profile(
        "req_mut_before_plain_v1.sn",
        "pub struct BoxVal { val: U32 }\nfn reset_box(b: &mut BoxVal) -> U32 ! {} { b.val = 0\n 0 }\npub fn req_mut_before_plain_req_div(b: &mut BoxVal) -> U32 ! {} requires b.val > 0 { 100 / b.val }\n",
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("req_mut check failed: {d:?}"))?;
    let sp = srx_sn::frontend::Span::single(1, 1);
    let mut_req = srx_sn::ir::ContractIr {
        kind: srx_sn::ir::ContractKind::Requires,
        expr: srx_sn::frontend::Expr::Bin {
            op: srx_sn::frontend::BinOp::Eq,
            lhs: Box::new(srx_sn::frontend::Expr::Call {
                callee: "reset_box".to_string(),
                type_args: Vec::new(),
                args: vec![srx_sn::frontend::Expr::Borrow {
                    is_mut: true,
                    target: Box::new(srx_sn::frontend::Expr::Ident("b".to_string(), sp)),
                    span: sp,
                }],
                span: sp,
            }),
            rhs: Box::new(srx_sn::frontend::Expr::Int(0, sp)),
            span: sp,
        },
        fallback: Some(srx_sn::frontend::Expr::Int(0, sp)),
        span: sp,
    };
    if let Some(fn_ir) = req_mod
        .functions
        .iter_mut()
        .find(|f| f.name == "req_mut_before_plain_req_div")
    {
        fn_ir.contracts.insert(0, mut_req);
    }
    let req_rep = sn_verify::verify_module_ir(&req_mod, &VerifyConfig::default());
    let req_bad = req_rep
        .find_fn("req_mut_before_plain_req_div")
        .ok_or("missing req_mut_before_plain_req_div")?;
    assert_ne!(
        req_bad.verdict,
        VerifyVerdict::Proved,
        "expected req_mut_before_plain_req_div not Proved, got {req_bad:#?}"
    );

    // SN-INV-01 defense-in-depth: enum variant constructor of a secret-carrying enum is Unsupported.
    let mut mod_ir = srx_sn::check_source_with_profile(
        "sec_enum_ctor.sn",
        "pub enum SecWrap { Key(U64), None }\npub fn build_sec_wrap() -> U64 ! {} { let _w = Key(1)\n 0 }\n",
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("sec enum check failed: {d:?}"))?;
    if let Some(en) = mod_ir.enums.iter_mut().find(|e| e.name == "SecWrap")
        && let Some(v) = en.variants.iter_mut().find(|v| v.name == "Key")
    {
        v.payload = Some(srx_sn::ir::IrTy::SecretHandle);
    }
    let sec_rep = sn_verify::verify_module_ir(&mod_ir, &VerifyConfig::default());
    let sec_fn = sec_rep
        .find_fn("build_sec_wrap")
        .ok_or("missing build_sec_wrap")?;
    assert_eq!(
        sec_fn.verdict,
        VerifyVerdict::Unsupported,
        "expected build_sec_wrap Unsupported under SN-INV-01, got {sec_fn:#?}"
    );
    Ok(())
}

#[test]
fn v1_callee_shadow_const_let_narrow_arg_and_top_let_fallthrough_soundness() -> Result<(), String> {
    let src = "\
const CONST_K1: U64 = 1

fn shadow_const_in_callee_ensures(x: U64) -> U64 ! {} ensures result == CONST_K1 {
    let CONST_K1: U64 = x
    CONST_K1
}

fn ret_zero_if_u8_zero(x: U8) -> U8 ! {} requires x > 0 else 0 ensures result == 1 {
    1
}

pub fn caller_shadow_const_ensures_div(x: U64) -> U64 ! {} {
    let v: U64 = shadow_const_in_callee_ensures(x)
    100 / v
}

pub fn shadow_let_arg_ty_confusion_div(x: U64) -> U64 ! {} requires x > 0 {
    let x: U8 = ret_zero_if_u8_zero(as_u8_wrap(x))
    100 / x
}

pub fn top_let_shadow_const_fallthrough_ensures() -> Unit ! {} ensures CONST_K1 == 1 {
    let CONST_K1: U64 = 0
    let _y: U64 = CONST_K1
}

pub fn top_let_shadow_param_fallthrough_ensures(x: U64) -> Unit ! {} requires (x & 1) == 1 ensures (x & 1) == 1 {
    let x: U64 = 0
    let _y: U64 = x
}

pub fn if_inner_let_shadow_const_fallthrough_ok(flag: Bool) -> Unit ! {} ensures CONST_K1 == 1 {
    if flag {
        let CONST_K1: U64 = 0
        let _y: U64 = CONST_K1
    }
}

pub fn safe_u8_arg_shadow_call(x: U8) -> U64 ! {} requires x > 0 {
    let x: U8 = ret_zero_if_u8_zero(x)
    100 / x
}
";
    let rep = verify_source("shadow_ensures_v130.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "caller_shadow_const_ensures_div",
        "shadow_let_arg_ty_confusion_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected {name} Unknown, got {f:#?}"
        );
    }

    for name in [
        "top_let_shadow_const_fallthrough_ensures",
        "top_let_shadow_param_fallthrough_ensures",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in [
        "if_inner_let_shadow_const_fallthrough_ok",
        "safe_u8_arg_shadow_call",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }

    // SN-INV-01 defense-in-depth: clearing body_callees must still detect transitive @crypto_leaf.
    let mut mod_ir = srx_sn::check_source_with_profile(
        "ast_callees_secret.sn",
        "@crypto_leaf\nfn leaf_op(x: U64) -> U64 ! {} { x }\npub fn caller_of_leaf(x: U64) -> U64 ! {} { leaf_op(x) }\n",
        srx_sn::ir::TargetProfile::default(),
    )
    .map_err(|d| format!("ast_callees check failed: {d:?}"))?;
    if let Some(f) = mod_ir
        .functions
        .iter_mut()
        .find(|f| f.name == "caller_of_leaf")
    {
        f.body_callees.clear();
    }
    let sec_rep = sn_verify::verify_module_ir(&mod_ir, &VerifyConfig::default());
    let sec_fn = sec_rep
        .find_fn("caller_of_leaf")
        .ok_or("missing caller_of_leaf")?;
    assert_eq!(
        sec_fn.verdict,
        VerifyVerdict::Unsupported,
        "expected caller_of_leaf Unsupported under SN-INV-01 with empty body_callees, got {sec_fn:#?}"
    );
    Ok(())
}

#[test]
fn v1_if_match_mut_forward_alias_and_const_eval_soundness() -> Result<(), String> {
    let src = "\
const FWD_Z: U64 = BIN_Z
const BIN_Z: U64 = 1 - 1
const U8_MAX: U8 = 255
const U8_WRAP: U8 = wrap_add(U8_MAX, 1)
const FWD_TWO: U64 = BIN_ONE + 1
const BIN_ONE: U64 = 3 - 2
const IF_NZ: U64 = if 2 > 1 { 4 } else { 0 }
const CALL_Z: U64 = zero_val()

pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn zero_val() -> U64 ! {} {
    0
}

pub fn if_call_mut_forward_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(if flag { b } else { b })
    100 / b.val
}

pub fn match_call_mut_forward_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(match flag {
        true => b,
        false => b,
    })
    100 / b.val
}

pub fn let_if_mut_alias_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        r.val = 0
        return 100 / b.val
    }
    1
}

pub fn let_if_mut_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 {
    let r = if flag { b } else { b }
    let _z = reset_box(r)
    100 / b.val
}

pub fn let_if_local_mut_alias_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &mut local } else { &mut local }
    r.val = 0
    100 / local.val
}

pub fn bin_fwd_const_vacuous_requires_div() -> U64 ! {} requires FWD_Z > 0 {
    100 / FWD_Z
}

pub fn u8_wrap_const_div(x: U64) -> U64 ! {} {
    x / U8_WRAP
}

pub fn call_const_not_tightened_div() -> U64 ! {} requires CALL_Z > 0 {
    100 / CALL_Z
}

pub fn safe_bin_fwd_const_div(x: U64) -> U64 ! {} {
    x / FWD_TWO
}

pub fn safe_if_const_div(x: U64) -> U64 ! {} {
    x / IF_NZ
}

pub fn safe_if_mut_unrelated_box(flag: Bool, a: &mut BoxVal, b: &mut BoxVal) -> U32 ! {} requires b.val > 0 {
    let _z = reset_box(if flag { a } else { a })
    100 / b.val
}
";
    let rep = verify_source("v1_mut_const.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "if_call_mut_forward_div",
        "match_call_mut_forward_div",
        "let_if_mut_alias_write_div",
        "let_if_mut_alias_call_div",
        "let_if_local_mut_alias_div",
        "call_const_not_tightened_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected {name} Unknown, got {f:#?}"
        );
    }

    let vac = rep
        .find_fn("bin_fwd_const_vacuous_requires_div")
        .ok_or("missing bin_fwd_const_vacuous_requires_div")?;
    assert!(
        vac.vacuous && vac.verdict == VerifyVerdict::Unknown,
        "expected bin_fwd_const_vacuous_requires_div vacuous Unknown, got {vac:#?}"
    );

    let wrap = rep
        .find_fn("u8_wrap_const_div")
        .ok_or("missing u8_wrap_const_div")?;
    assert_eq!(
        wrap.verdict,
        VerifyVerdict::Refuted,
        "expected u8_wrap_const_div Refuted, got {wrap:#?}"
    );

    for name in [
        "safe_bin_fwd_const_div",
        "safe_if_const_div",
        "safe_if_mut_unrelated_box",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_non_exhaustive_match_handle_and_ensures_trap_soundness() -> Result<(), String> {
    let src = "\
fn check_param_return_big_handle(p: Handle<U64>) -> Result<Handle<U64>, U32> ! {} {
    let idx: U32 = p.index()
    if idx < 4 {
        return Ok(Handle::new(10, 1))
    }
    Err(1)
}

pub fn non_exhaustive_int_match_handle_div(x: U64) -> U64 ! {} {
    let h: Handle<U64> = match x {
        1 => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn non_exhaustive_bool_match_handle_div(flag: Bool) -> U64 ! {} {
    let h: Handle<U64> = match flag {
        true => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn ensures_div_zero(x: U64) -> U64 ! {} ensures ((100 / x) == 0) || true {
    1
}

pub fn ensures_bounds_oob(a: [U64; 4], i: U64) -> U64 ! {} ensures (a[i] == 0) || true {
    1
}

pub fn ensures_shift_oob(s: U32) -> U64 ! {} ensures ((1 << s) == 0) || true {
    1
}

pub fn ensures_result_div_zero(x: U64) -> U64 ! {} ensures ((100 / result) == 0) || true {
    x
}

pub fn ensures_result_bounds_oob(a: [U64; 4], i: U64) -> [U64; 4] ! {} ensures (result[i] == 0) || true {
    a
}

pub fn safe_exhaustive_match_handle_div(p: Handle<U64>) -> U64 ! {} {
    let r: Result<Handle<U64>, U32> = check_param_return_big_handle(p)
    let h: Handle<U64> = match r {
        Ok(x) => x,
        Err(_) => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn safe_exhaustive_bool_match_handle_div(flag: Bool) -> U64 ! {} {
    let h: Handle<U64> = match flag {
        true => Handle::new(1, 0),
        false => Handle::new(2, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

pub fn safe_ensures_div_guarded(x: U64) -> U64 ! {} requires x >= 1 ensures ((100 / x) == 0) || true {
    1
}

pub fn safe_ensures_bounds_guarded(a: [U64; 4], i: U64) -> U64 ! {} requires i < 4 ensures (a[i] == 0) || true {
    1
}

pub fn safe_ensures_shift_guarded(s: U32) -> U64 ! {} requires s < 64 ensures ((1 << s) == 0) || true {
    1
}

pub fn safe_ensures_result_div_guarded(x: U64) -> U64 ! {} requires x >= 1 ensures ((100 / result) == 0) || true {
    x
}
";
    let rep = verify_source("v1_contracts_match.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "non_exhaustive_int_match_handle_div",
        "non_exhaustive_bool_match_handle_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    for name in [
        "ensures_div_zero",
        "ensures_bounds_oob",
        "ensures_shift_oob",
        "ensures_result_div_zero",
        "ensures_result_bounds_oob",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted in V1, got {f:#?}"
        );
    }

    for name in [
        "safe_exhaustive_match_handle_div",
        "safe_exhaustive_bool_match_handle_div",
        "safe_ensures_div_guarded",
        "safe_ensures_bounds_guarded",
        "safe_ensures_shift_guarded",
        "safe_ensures_result_div_guarded",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V1, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_symmetric_mut_and_imm_borrow_alias_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn peek_box(b: &BoxVal) -> U32 ! {} {
    b.val
}

pub fn let_if_mut_alias_reverse_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        b.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_mut_alias_reverse_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        let _z = reset_box(b)
        return 100 / r.val
    }
    1
}

pub fn let_if_sibling_mut_alias_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r1 = if flag { b } else { b }
    let r2 = if flag { b } else { b }
    if r1.val > 0 {
        r2.val = 0
        return 100 / r1.val
    }
    1
}

pub fn let_if_imm_borrow_alias_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_imm_borrow_alias_call_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if r.val > 0 {
        let _z = reset_box(&mut local)
        return 100 / r.val
    }
    1
}

pub fn let_if_local_mut_alias_reverse_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &mut local } else { &mut local }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn let_if_mut_and_imm_alias_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r_mut = if flag { &mut local } else { &mut local }
    let r_imm = if flag { &local } else { &local }
    if r_imm.val > 0 {
        r_mut.val = 0
        return 100 / r_imm.val
    }
    1
}

pub fn safe_imm_borrow_read_only_call(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = if flag { &local } else { &local }
    if local.val > 0 {
        let _x = peek_box(r)
        return 100 / local.val
    }
    1
}

pub fn safe_unrelated_box_write_keeps_alias(a: &mut BoxVal, b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if r.val > 0 {
        a.val = 0
        return 100 / r.val
    }
    1
}
";
    let rep = verify_source("v1_alias_closure.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "let_if_mut_alias_reverse_write_div",
        "let_if_mut_alias_reverse_call_div",
        "let_if_sibling_mut_alias_div",
        "let_if_imm_borrow_alias_write_div",
        "let_if_imm_borrow_alias_call_div",
        "let_if_local_mut_alias_reverse_write_div",
        "let_if_mut_and_imm_alias_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    for name in [
        "safe_imm_borrow_read_only_call",
        "safe_unrelated_box_write_keeps_alias",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved in V1, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_shadowed_outer_alias_and_match_ref_and_struct_ensures_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

fn peek_box(b: &BoxVal) -> U32 ! {} {
    b.val
}

pub fn bug_shadowed_outer_alias_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        if flag {
            let b: U32 = 1
            r.val = 0
        } else {
            return 1
        }
        return 100 / b.val
    }
    1
}

pub fn bug_shadowed_outer_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    if b.val > 0 {
        if flag {
            let b: U32 = 1
            let _z = reset_box(r)
        } else {
            return 1
        }
        return 100 / b.val
    }
    1
}

pub fn bug_shadowed_outer_alias_ensures(b: &mut BoxVal, flag: Bool) -> U32 ! {} requires b.val > 0 ensures b.val > 0 {
    let r = if flag { b } else { b }
    if flag {
        let b: U32 = 1
        r.val = 0
    } else {
        return 1
    }
    1
}

pub fn bug_let_match_mut_alias_reverse_write_div(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = match flag {
        true => b,
        false => b,
    }
    if r.val > 0 {
        b.val = 0
        return 100 / r.val
    }
    1
}

pub fn bug_let_match_imm_borrow_alias_write_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = match flag {
        true => &local,
        false => &local,
    }
    if r.val > 0 {
        local.val = 0
        return 100 / r.val
    }
    1
}

pub fn bug_ensures_struct_ret_div_zero(b: BoxVal) -> BoxVal ! {} ensures ((100 / result.val) > 0) || true {
    b
}

pub fn safe_match_imm_borrow_read_only_div(flag: Bool) -> U32 ! {} {
    let local: BoxVal = BoxVal { val: 5 }
    let r = match flag {
        true => &local,
        false => &local,
    }
    if local.val > 0 {
        let _x = peek_box(r)
        return 100 / local.val
    }
    1
}
";
    let rep = verify_source("v1_shadow_alias_match.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "bug_shadowed_outer_alias_write_div",
        "bug_shadowed_outer_alias_call_div",
        "bug_shadowed_outer_alias_ensures",
        "bug_let_match_mut_alias_reverse_write_div",
        "bug_let_match_imm_borrow_alias_write_div",
        "bug_ensures_struct_ret_div_zero",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    let safe = rep
        .find_fn("safe_match_imm_borrow_read_only_div")
        .ok_or("missing safe_match_imm_borrow_read_only_div")?;
    assert_eq!(
        safe.verdict,
        VerifyVerdict::Proved,
        "expected safe_match_imm_borrow_read_only_div Proved in V1, got {safe:#?}"
    );
    Ok(())
}

#[test]
fn v1_falsify_ref_alias_no_false_refute_and_arr_struct_field_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxVal {
    val: U32,
}

pub struct BoxU8 {
    x: U8,
}

pub struct SBox {
    x: I64,
}

pub fn safe_mut_arr_alias_write_makes_nonzero(a: &mut [U32; 4], flag: Bool) -> U32 ! {} {
    let r = if flag { a } else { a }
    a[0] = 1
    100 / r[0]
}

pub fn safe_mut_arr_write_through_alias_makes_nonzero(a: &mut [U32; 4], flag: Bool) -> U32 ! {} {
    let r = if flag { a } else { a }
    r[0] = 1
    100 / a[0]
}

pub fn safe_box_alias_write_makes_nonzero(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    b.val = 1
    100 / r.val
}

pub fn safe_box_write_through_alias_makes_nonzero(b: &mut BoxVal, flag: Bool) -> U32 ! {} {
    let r = if flag { b } else { b }
    r.val = 1
    100 / b.val
}

pub fn safe_untyped_let_if_signed_cmp_u64(flag: Bool, u: U64) -> U64 ! {} {
    let x = if flag {
        let t: I64 = -1
        t
    } else {
        -1
    }
    if u == 18446744073709551615 {
        if x == u {
            return 1
        }
        return 100 / 0
    }
    1
}

pub fn safe_arr_struct_field_signed_cmp(a: [SBox; 2], u: U64) -> U64 ! {} {
    if a[0].x == -1 && u == 18446744073709551615 {
        if a[0].x == u {
            return 1
        }
        return 100 / 0
    }
    1
}

pub fn bug_arr_struct_u8_field_shift(a: [BoxU8; 2]) -> U64 ! {} {
    a[0].x << 8
}

pub fn bug_arr_struct_u8_let_field_shift(a: [BoxU8; 2]) -> U64 ! {} {
    let v = a[0].x
    v << 8
}

pub fn bug_arr_struct_field_div_zero(a: [BoxVal; 2]) -> U32 ! {} {
    100 / a[0].val
}
";
    let rep = verify_source("v1_falsify_field.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "safe_mut_arr_alias_write_makes_nonzero",
        "safe_mut_arr_write_through_alias_makes_nonzero",
        "safe_box_alias_write_makes_nonzero",
        "safe_box_write_through_alias_makes_nonzero",
        "safe_untyped_let_if_signed_cmp_u64",
        "safe_arr_struct_field_signed_cmp",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Refuted,
            "FALSE REFUTATION: V1 refuted safe {name}: {f:#?}"
        );
    }

    for name in [
        "bug_arr_struct_u8_field_shift",
        "bug_arr_struct_u8_let_field_shift",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V1 to refute {name}, got {f:#?}"
        );
    }

    let div_fn = rep
        .find_fn("bug_arr_struct_field_div_zero")
        .ok_or_else(|| "missing bug_arr_struct_field_div_zero".to_owned())?;
    assert_ne!(
        div_fn.verdict,
        VerifyVerdict::Proved,
        "V1 must not prove bug_arr_struct_field_div_zero: {div_fn:#?}"
    );
    Ok(())
}

#[test]
fn v1_contract_reborrow_alias_and_if_block_let_and_nonscalar_assign_soundness() -> Result<(), String>
{
    let src = "\
pub struct BoxVal {
    val: U32,
}

pub struct BoxU8 {
    x: U8,
}

fn reset_box(b: &mut BoxVal) -> U32 ! {} {
    b.val = 0
    0
}

pub fn bug_fallback_reborrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires b.val > 0
    requires flag else (if true {
        let r = if flag { b } else { b }
        let _z = reset_box(r)
        100 / b.val
    } else { 1 })
{
    1
}

pub fn bug_fallback_match_reborrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires b.val > 0
    requires flag else (if true {
        let r = match flag {
            true => b,
            false => b,
        }
        let _z = reset_box(r)
        100 / b.val
    } else { 1 })
{
    1
}

pub fn bug_fallback_imm_borrow_alias_call_div(b: &mut BoxVal, flag: Bool) -> U32 ! {}
    requires flag else (if true {
        let r = if flag { &b } else { &b }
        if r.val > 0 {
            let _z = reset_box(b)
            100 / r.val
        } else { 1 }
    } else { 1 })
{
    1
}

pub fn bug_if_block_let_u8_shift(flag: Bool, x: U8) -> U64 ! {} {
    let v = if flag {
        let t: U8 = x
        t
    } else {
        let t: U8 = x
        t
    }
    v << 8
}

pub fn safe_if_block_let_u8_shift(flag: Bool, x: U8) -> U64 ! {} {
    let v = if flag {
        let t: U8 = x
        t
    } else {
        let t: U8 = x
        t
    }
    v << 3
}

pub fn safe_struct_reassign_u8_field_guarded_div(a: BoxU8, b: BoxU8) -> U64 ! {} {
    let s: BoxU8 = a
    s = b
    if s.x > 0 {
        return 100 / s.x
    }
    1
}

pub fn safe_ensures_struct_ret_u8_nonneg(b: BoxU8) -> BoxU8 ! {}
    ensures result.x >= 0
{
    b
}

pub fn safe_match_binding_u8_shift(opt: Option<U8>) -> U64 ! {} {
    let v = match opt {
        Some(x) => x,
        None => 0,
    }
    v << 3
}
";
    let rep = verify_source("v1_contract_alias.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "bug_fallback_reborrow_alias_call_div",
        "bug_fallback_match_reborrow_alias_call_div",
        "bug_fallback_imm_borrow_alias_call_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "SOUNDNESS BUG: V1 proved {name}: {f:#?}"
        );
    }

    let bug_shift = rep
        .find_fn("bug_if_block_let_u8_shift")
        .ok_or_else(|| "missing bug_if_block_let_u8_shift".to_owned())?;
    assert_eq!(
        bug_shift.verdict,
        VerifyVerdict::Refuted,
        "expected V1 to refute bug_if_block_let_u8_shift, got {bug_shift:#?}"
    );

    for name in [
        "safe_if_block_let_u8_shift",
        "safe_struct_reassign_u8_field_guarded_div",
        "safe_ensures_struct_ret_u8_nonneg",
        "safe_match_binding_u8_shift",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V1 to prove {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_falsify_match_methodcall_and_qualified_match_exhaustiveness() -> Result<(), String> {
    let src = "\
pub enum Tag {
    Low(U32),
    High(U32),
}

pub fn bug_match_opt_u8_shift(opt: Option<U8>) -> U64 ! {} {
    (match opt {
        Some(v) => v,
        None => 0,
    }) << 8
}

pub fn bug_handle_index_shift(h: Handle<U64>) -> U64 ! {} {
    h.index() << 32
}

pub fn safe_match_opt_u8_shift(opt: Option<U8>, k: U64) -> U64 ! {} {
    (match opt {
        Some(v) => v,
        None => 0,
    }) << (k & 7)
}

pub fn safe_qualified_enum_exhaustive_handle_div(t: Tag) -> U64 ! {} {
    let h: Handle<U64> = match t {
        Tag::Low(_) => Handle::new(2, 0),
        Tag::High(_) => Handle::new(4, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}

fn check_handle_nonzero(p: Handle<U64>) -> Result<Handle<U64>, U32> ! {} {
    if p.index() < 4 {
        return Ok(Handle::new(10, 1))
    }
    Err(1)
}

pub fn safe_result_ok_handle_div(p: Handle<U64>) -> U64 ! {} {
    let r: Result<Handle<U64>, U32> = check_handle_nonzero(p)
    let h: Handle<U64> = match r {
        Ok(x) => x,
        Err(_) => Handle::new(1, 0),
    }
    let idx: U32 = h.index()
    100 / idx
}
";
    let rep = verify_source("v1_match_qual.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for (name, expected_detail) in [
        ("bug_match_opt_u8_shift", "width=8"),
        ("bug_handle_index_shift", "width=32"),
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V1 not to prove {name}, got {f:#?}"
        );
        assert!(
            f.obligations
                .iter()
                .any(|o| o.detail.contains(expected_detail)),
            "expected {expected_detail} in {name} obligations, got {f:#?}"
        );
    }

    for name in [
        "safe_match_opt_u8_shift",
        "safe_qualified_enum_exhaustive_handle_div",
        "safe_result_ok_handle_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V1 to prove {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_falsify_struct_and_array_literal_narrowing_coercion() -> Result<(), String> {
    let src = "\
pub struct BoxU8 {
    x: U8,
}

pub fn safe_struct_lit_u8_trunc_cmp(k: U64) -> U64 ! {} requires k == 256 {
    let b = BoxU8 { x: as_u8_wrap(k) }
    if b.x == 0 {
        return 1
    }
    100 / 0
}

pub fn safe_arr_lit_u8_trunc_cmp(k: U64) -> U64 ! {} requires k == 256 {
    let a: [U8; 2] = [as_u8_wrap(k), 1]
    if a[0] == 0 {
        return 1
    }
    100 / 0
}

pub fn safe_arr_repeat_u8_trunc_cmp(k: U64) -> U64 ! {} requires k == 256 {
    let a: [U8; 2] = [as_u8_wrap(k); 2]
    if a[0] == 0 {
        return 1
    }
    100 / 0
}

pub fn safe_untyped_arr_lit_u8_trunc_cmp(x: U8, k: U64) -> U64 ! {} requires k == 256 {
    let a = [x, as_u8_wrap(k)]
    if a[1] == 0 {
        return 1
    }
    100 / 0
}

pub fn bug_struct_lit_u8_trunc_div(k: U64) -> U64 ! {} requires k == 256 {
    let b = BoxU8 { x: as_u8_wrap(k) }
    100 / b.x
}

pub fn bug_arr_lit_u8_trunc_div(k: U64) -> U64 ! {} requires k == 256 {
    let a: [U8; 2] = [as_u8_wrap(k), 1]
    100 / a[0]
}

pub fn bug_arr_repeat_u8_trunc_div(k: U64) -> U64 ! {} requires k == 256 {
    let a: [U8; 2] = [as_u8_wrap(k); 2]
    100 / a[0]
}
";
    let rep = verify_source("v1_lit_coerce.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "safe_struct_lit_u8_trunc_cmp",
        "safe_arr_lit_u8_trunc_cmp",
        "safe_arr_repeat_u8_trunc_cmp",
        "safe_untyped_arr_lit_u8_trunc_cmp",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Refuted,
            "FALSE REFUTATION: V1 refuted safe {name}: {f:#?}"
        );
    }

    for name in [
        "bug_struct_lit_u8_trunc_div",
        "bug_arr_lit_u8_trunc_div",
        "bug_arr_repeat_u8_trunc_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V1 to refute {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_const_if_bitnot_i8_and_narrow_div_arm_ty_soundness() -> Result<(), String> {
    let src = "\
const C_I8: I8 = 1
const C_U64: U64 = 4
const C_BIG: U64 = 4294967296
const C_FLAG_ZERO: U64 = if (if true { ~C_I8 } else { ~C_I8 }) < 0 { 0 } else { 1 }
const C_VAL_ZERO: U64 = if (if false { C_U64 / 2 } else { C_BIG }) > 4294967295 { 0 } else { 1 }
const C_SAFE_NZ: U64 = if (if true { 1 } else { 1 / 0 }) == 1 { 2 } else { 0 }

pub fn bug_const_if_bitnot_i8_div(x: U64) -> U64 ! {} {
    x / C_FLAG_ZERO
}

pub fn bug_const_if_narrow_div_u32_gt_max_div(x: U64) -> U64 ! {} {
    x / C_VAL_ZERO
}

pub fn safe_const_if_untaken_div_zero(x: U64) -> U64 ! {} {
    x / C_SAFE_NZ
}
";
    let rep = verify_source("v1_const_if_arm_ty.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "bug_const_if_bitnot_i8_div",
        "bug_const_if_narrow_div_u32_gt_max_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "SOUNDNESS BUG: expected V1 to refute {name}, got {f:#?}"
        );
    }

    let safe = rep
        .find_fn("safe_const_if_untaken_div_zero")
        .ok_or("missing safe_const_if_untaken_div_zero")?;
    assert_eq!(
        safe.verdict,
        VerifyVerdict::Proved,
        "expected V1 to prove safe_const_if_untaken_div_zero, got {safe:#?}"
    );
    Ok(())
}

#[test]
fn v1_mut_ref_scalar_assign_and_compound_wrap_soundness() -> Result<(), String> {
    let src = "\
pub fn buggy_mut_ref_u8_assign_wrap_div(x: &mut U8, k: U64) -> U64 ! {} requires k == 256 {
    x = as_u8_wrap(k)
    100 / x
}

pub fn buggy_mut_ref_u8_compound_wrap_div(x: &mut U8) -> U64 ! {} requires x == 255 {
    let cur: U8 = x + 0
    x = wrap_add(cur, 1)
    100 / x
}

pub fn buggy_mut_ref_i8_assign_wrap_div(x: &mut I8, k: I64) -> I64 ! {} requires k == 256 {
    x = as_i8_wrap(k)
    100 / x
}

pub fn safe_mut_ref_u8_wrap_guard(x: &mut U8, k: U64) -> U64 ! {} requires k == 256 {
    x = as_u8_wrap(k)
    if x == 256 {
        return 100 / 0
    }
    1
}

pub fn safe_mut_ref_u8_compound_wrap_guard(x: &mut U8) -> U64 ! {} requires x == 255 {
    let cur: U8 = x + 0
    x = wrap_add(cur, 1)
    if x == 256 {
        return 100 / 0
    }
    1
}
";
    let rep = verify_source("v1_mut_ref_wrap.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "buggy_mut_ref_u8_assign_wrap_div",
        "buggy_mut_ref_u8_compound_wrap_div",
        "buggy_mut_ref_i8_assign_wrap_div",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "SOUNDNESS BUG: expected V1 to refute {name}, got {f:#?}"
        );
    }

    for name in [
        "safe_mut_ref_u8_wrap_guard",
        "safe_mut_ref_u8_compound_wrap_guard",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V1 to prove {name}, got {f:#?}"
        );
        assert_eq!(f.refuted, 0, "unexpected refutation on {name}: {f:#?}");
    }
    Ok(())
}

#[test]
fn v1_int_builtins_narrow_arith_width_and_i8_div_overflow_soundness() -> Result<(), String> {
    let src = "\
pub fn ppm_ratio_ok(diff: U64, total: U64) -> U64 ! {} requires total > 0 {
    wrap_mul(diff, 1000000) / total
}

pub fn wrap_add_zero_div(x: U8) -> U64 ! {} requires x == 255 {
    100 / wrap_add(x, 1)
}

pub fn wrap_sub_zero_div(x: U64) -> U64 ! {} requires x == 0 {
    100 / wrap_add(wrap_sub(x, 1), 1)
}

pub fn wrap_mul_zero_div(x: U8) -> U64 ! {} requires x == 128 {
    100 / wrap_mul(x, 2)
}

pub fn as_u8_wrap_zero_div(k: U64) -> U64 ! {} requires k == 256 {
    100 / as_u8_wrap(k)
}

pub fn as_u8_wrap_exact_ok(x: U64) -> U8 ! {} requires x >= 260 && x <= 280 ensures result >= 4 && result <= 24 {
    as_u8_wrap(x)
}

pub fn try_u8_shift_bad(x: U64) -> Option<U64> ! {} {
    let v = try_u8(x)?
    Some(v << 8)
}

pub fn try_u8_shift_ok(x: U64) -> Option<U64> ! {} {
    let v = try_u8(x)?
    Some(v << 7)
}

pub fn narrow_u8_add_shift_bad(a: U8, b: U8) -> U8 ! {} requires a < 10 && b < 10 {
    (a + b) << 8
}

pub fn narrow_u8_div_shift_bad(a: U8) -> U8 ! {} {
    (a / 2) << 8
}

pub fn narrow_i8_neg_shift_bad(x: I8) -> I8 ! {} requires x > -10 && x < 10 {
    (-x) << 8
}

pub fn i8_div_min_bad(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a / b
}

pub fn i8_rem_min_bad(a: I8, b: I8) -> I8 ! {} requires b != 0 {
    a % b
}

pub fn i8_rem_min_ok(a: I8, b: I8) -> I8 ! {} requires b != 0 && a > -128 {
    a % b
}

pub fn i8_div_guarded_ok(a: I8, b: I8) -> I8 ! {} requires b != 0 && a > -128 {
    a / b
}

pub fn trap_before_div_not_refuted(x: U8) -> U64 ! {} requires x == 255 {
    let y: U8 = x + 1
    100 / y
}
";
    let rep = verify_source("v1_int_builtins.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "ppm_ratio_ok",
        "as_u8_wrap_exact_ok",
        "try_u8_shift_ok",
        "i8_rem_min_ok",
        "i8_div_guarded_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected V1 to prove {name}, got {f:#?}"
        );
    }

    for name in [
        "wrap_add_zero_div",
        "wrap_sub_zero_div",
        "wrap_mul_zero_div",
        "as_u8_wrap_zero_div",
        "narrow_u8_add_shift_bad",
        "narrow_u8_div_shift_bad",
        "narrow_i8_neg_shift_bad",
        "i8_div_min_bad",
        "i8_rem_min_bad",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected V1 to refute {name}, got {f:#?}"
        );
    }

    let try_bad = rep
        .find_fn("try_u8_shift_bad")
        .ok_or("missing try_u8_shift_bad")?;
    assert_eq!(
        try_bad.verdict,
        VerifyVerdict::Unknown,
        "expected try_u8_shift_bad Unknown (width=8 shift by 8), got {try_bad:#?}"
    );
    assert!(
        try_bad.obligations.iter().any(
            |o| o.kind == sn_verify::ObligationKind::ShiftRange && o.detail.contains("width=8")
        ),
        "expected ShiftRange detail with width=8 for try_u8_shift_bad, got {try_bad:#?}"
    );

    let trap_div = rep
        .find_fn("trap_before_div_not_refuted")
        .ok_or("missing trap_before_div_not_refuted")?;
    assert_ne!(
        trap_div.verdict,
        VerifyVerdict::Refuted,
        "falsifier must abort on trapping x + 1 instead of producing false OBL_DIV refutation: {trap_div:#?}"
    );

    // User function shadowing `wrap_add` must not be interpreted as the integer builtin.
    let shadow_src = "\
fn wrap_add(a: U8, b: U8) -> U8 ! {} {
    0
}

pub fn call_shadowed_wrap_add(x: U8) -> U64 ! {} requires x == 1 {
    100 / wrap_add(x, 1)
}
";
    let shadow_rep = verify_source("v1_shadow_builtin.sn", shadow_src, &VerifyConfig::default())
        .map_err(|d| format!("shadow check failed: {d:?}"))?;
    let sf = shadow_rep
        .find_fn("call_shadowed_wrap_add")
        .ok_or("missing call_shadowed_wrap_add")?;
    assert_ne!(
        sf.verdict,
        VerifyVerdict::Proved,
        "shadowed wrap_add must not be treated as builtin: {sf:#?}"
    );
    Ok(())
}

/// `>>` on a signed operand is arithmetic, as in both backends (`specs/sn.md`).
#[test]
fn v1_signed_right_shift_is_arithmetic() -> Result<(), String> {
    let src = "\
pub fn sar_neg(x: I64) -> I64 ! {} requires x == -8 ensures result == -4 {
    x >> 1
}

pub fn sar_neg_assign(x: I64) -> I64 ! {} requires x == -8 ensures result == -4 {
    let y = x
    y >>= 1
    y
}

pub fn sar_keeps_sign(x: I64) -> I64 ! {} requires x < 0 ensures result < 0 {
    x >> 1
}

pub fn sar_not_logical(x: I64) -> I64 ! {} requires x == -8 ensures result >= 0 {
    x >> 1
}
";
    let rep = verify_source("v1_sar.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;
    for name in ["sar_neg", "sar_neg_assign", "sar_keeps_sign"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(f.verdict, VerifyVerdict::Refuted, "{name}: {f:#?}");
    }
    let bad = rep
        .find_fn("sar_not_logical")
        .ok_or("missing sar_not_logical")?;
    assert_eq!(bad.verdict, VerifyVerdict::Refuted, "{bad:#?}");
    Ok(())
}

#[test]
fn v1_trap_on_overflow_blocks_wrapped_proofs_and_proves_returning_paths() -> Result<(), String> {
    let src = "\
pub fn u8_add_trap_wrap(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    x + 1
}

pub fn u8_add_assign_trap_wrap(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    let y: U8 = x
    y += 1
    y
}

pub fn u8_sub_trap_wrap(x: U8) -> U8 ! {} requires x == 0 ensures result == 255 {
    x - 1
}

pub fn u64_sub_trap_wrap(x: U64) -> U64 ! {} requires x == 0 ensures result == 18446744073709551615 {
    x - 1
}

pub fn i8_neg_trap_wrap(x: I8) -> I8 ! {} requires x == -128 ensures result == -128 {
    -x
}

pub fn u8_masked_add_trap_wrap(x: U8) -> U8 ! {} requires (x & 255) == 255 ensures result == 0 {
    x + 1
}

pub fn u8_trap_bounds(a: [U64; 2], x: U8) -> U64 ! {} requires x == 255 {
    a[x + 1]
}

pub fn u8_wrap_add_ok(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {
    wrap_add(x, 1)
}

pub fn as_u8_wrap_ok(x: U64) -> U8 ! {} requires x == 256 ensures result == 0 {
    as_u8_wrap(x)
}

pub fn u8_add_gt(x: U8) -> U8 ! {} ensures result > x {
    x + 1
}

pub fn u8_add_let_gt(x: U8) -> U8 ! {} ensures result > x {
    let y: U8 = x + 1
    y
}

pub fn i8_add_gt(x: I8) -> I8 ! {} ensures result > x {
    x + 1
}

pub fn u64_add_gt(x: U64) -> U64 ! {} ensures result > x {
    x + 1
}

pub fn i64_add_gt(x: I64) -> I64 ! {} ensures result > x {
    x + 1
}

pub fn u8_sub_lt(x: U8) -> U8 ! {} ensures result < x {
    x - 1
}

pub fn dead_branch_trap_ok(x: U8) -> U8 ! {} requires x < 10 ensures result == 0 {
    if x == 255 {
        return x + 1
    }
    0
}

pub fn short_circuit_and_ok(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if false && (x + 1) == 0 {
        return 0
    }
    1
}
";
    let rep = verify_source("v1_trap_ovf.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "u8_add_trap_wrap",
        "u8_add_assign_trap_wrap",
        "u8_sub_trap_wrap",
        "u64_sub_trap_wrap",
        "i8_neg_trap_wrap",
        "u8_trap_bounds",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected Unknown (no wrapped proof, no counterexample) for {name}, got {f:#?}"
        );
    }

    let masked = rep
        .find_fn("u8_masked_add_trap_wrap")
        .ok_or("missing u8_masked_add_trap_wrap")?;
    assert_ne!(
        masked.verdict,
        VerifyVerdict::Proved,
        "must not prove u8_masked_add_trap_wrap: {masked:#?}"
    );
    assert_ne!(
        masked.verdict,
        VerifyVerdict::Refuted,
        "must not refute u8_masked_add_trap_wrap: {masked:#?}"
    );

    for name in [
        "u8_wrap_add_ok",
        "as_u8_wrap_ok",
        "u8_add_gt",
        "u8_add_let_gt",
        "i8_add_gt",
        "u64_add_gt",
        "i64_add_gt",
        "u8_sub_lt",
        "dead_branch_trap_ok",
        "short_circuit_and_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

/// `--strict-no-trap` requires proof of no overflow for a function with an
/// `ensures` claim. The default mode proves partial correctness only.
#[test]
fn strict_no_trap_requires_overflow_proof_for_ensures_claims() -> Result<(), String> {
    let strict = VerifyConfig {
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    for (src, name) in [
        // Always traps, so the claim is vacuous.
        (
            "pub fn f(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {\n    x + 1\n}\n",
            "f",
        ),
        // May trap.
        (
            "pub fn f(x: U8) -> U8 ! {} ensures result >= 1 {\n    x + 1\n}\n",
            "f",
        ),
        // Traps in a callee.
        (
            "pub fn inc(x: U8) -> U8 ! {} {\n    x + 1\n}\n\npub fn f(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {\n    inc(x)\n}\n",
            "f",
        ),
        // Breaks the `requires` clause of the callee.
        (
            "pub fn inc(x: U8) -> U8 ! {} requires x < 10 {\n    x + 1\n}\n\npub fn f(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {\n    inc(x)\n}\n",
            "f",
        ),
        // Compound assignment.
        (
            "pub fn f(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {\n    let y = x\n    y += 1\n    y\n}\n",
            "f",
        ),
        // Unary minus of the signed minimum.
        (
            "pub fn f(x: I8) -> I8 ! {} requires x < 0 ensures result > 0 {\n    -x\n}\n",
            "f",
        ),
    ] {
        let report = verify_source("strict.sn", src, &strict).map_err(|d| format!("{d:?}"))?;
        let rep = report.find_fn(name).ok_or("missing report")?;
        assert_ne!(rep.verdict, VerifyVerdict::Proved, "{src}");
        assert!(report.has_strict_no_trap_failure(), "{src}");
        assert!(
            rep.obligations
                .iter()
                .any(|o| o.kind == ObligationKind::Overflow),
            "{src}: {:?}",
            rep.obligations
        );
    }

    for src in [
        "pub fn f(x: U8) -> U8 ! {} requires x < 100 ensures result >= 1 {\n    x + 1\n}\n",
        "pub fn f(x: U8) -> U8 ! {} ensures result <= 255 {\n    if x < 255 { x + 1 } else { x }\n}\n",
        "pub fn f(x: U8, y: U8) -> U8 ! {} ensures result <= 255 {\n    if y <= x { x - y } else { 0 }\n}\n",
        "pub fn inc(x: U8) -> U8 ! {} requires x < 10 {\n    x + 1\n}\n\npub fn f(x: U8) -> U8 ! {} requires x < 10 ensures result <= 255 {\n    inc(x)\n}\n",
        // No claim, so nothing to prove.
        "pub fn f(x: U8) -> U8 ! {} {\n    x + 1\n}\n",
    ] {
        let report = verify_source("strict.sn", src, &strict).map_err(|d| format!("{d:?}"))?;
        assert!(
            !report.has_strict_no_trap_failure(),
            "{src}: {:?}",
            report.functions
        );
        let rep = report.find_fn("f").ok_or("missing report")?;
        assert_eq!(rep.verdict, VerifyVerdict::Proved, "{src}");
    }

    // A call chain is safe or unsafe as its last link is.
    for (leaf, safe) in [("wrap_add(x, 1)", true), ("x + 1", false)] {
        let mut src = format!("pub fn g0(x: U8) -> U8 ! {{}} {{\n    {leaf}\n}}\n");
        for i in 1..20 {
            let prev = i - 1;
            src.push_str(&format!(
                "pub fn g{i}(x: U8) -> U8 ! {{}} {{\n    g{prev}(x)\n}}\n"
            ));
        }
        src.push_str("pub fn f(x: U8) -> U8 ! {} ensures result <= 255 {\n    g19(x)\n}\n");
        let report = verify_source("chain.sn", &src, &strict).map_err(|d| format!("{d:?}"))?;
        assert_eq!(report.has_strict_no_trap_failure(), !safe, "{leaf}");
    }

    // The requirement does not depend on the lane or on a solver.
    let v2 = VerifyConfig {
        lane: VerifyLane::V2,
        cvc5_path: Some("does-not-exist-cvc5".into()),
        ..strict.clone()
    };
    let src = "pub fn f(x: U8) -> U8 ! {} requires x == 255 ensures result == 0 {\n    x + 1\n}\n";
    let report = verify_source("v2.sn", src, &v2).map_err(|d| format!("{d:?}"))?;
    assert!(
        report.has_strict_no_trap_failure(),
        "{:?}",
        report.functions
    );

    // SARIF names the rule and reports the gap as a warning.
    let src = "pub fn f(x: U8) -> U8 ! {} ensures result >= 1 {\n    x + 1\n}\n";
    let sarif = verify_source("sarif.sn", src, &strict)
        .map_err(|d| format!("{d:?}"))?
        .to_sarif("sarif.sn");
    assert!(sarif.contains("NoOverflow"), "{sarif}");
    assert!(sarif.contains("\"level\":\"warning\""), "{sarif}");

    // In the default mode a trap on some inputs does not
    // block the proof.
    let src = "pub fn f(x: U8) -> U8 ! {} ensures result >= 1 {\n    x + 1\n}\n";
    let report =
        verify_source("partial.sn", src, &VerifyConfig::default()).map_err(|d| format!("{d:?}"))?;
    assert_eq!(
        report.find_fn("f").ok_or("missing report")?.verdict,
        VerifyVerdict::Proved
    );
    Ok(())
}

#[test]
fn v1_signed_neg_branch_and_requires_trap_soundness() -> Result<(), String> {
    let src = "\
pub fn neg_i64_gt_min(x: I64) -> I64 ! {} ensures result > -9223372036854775808 {
    -x
}

pub fn if_stmt_both_trap(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if c {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn if_expr_multi_stmt_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = if true {
        let t: U8 = x + 1
        t
    } else {
        0
    }
    1
}

pub fn if_single_branch_trap_ok(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if c {
        let _a: U8 = x + 1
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

pub fn match_partial_trap_ok(o: Option<U8>, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _y: U8 = match o {
        Some(_) => x + 1,
        None => 0,
    }
    1
}

pub fn trapping_plain_requires(x: U8) -> U8 ! {} requires x == 255 requires (x + 1) > 0 ensures result == 1 {
    1
}
";
    let rep = verify_source("v1_neg_branch_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "if_stmt_both_trap",
        "if_expr_multi_stmt_trap",
        "match_both_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected Unknown for {name}, got {f:#?}"
        );
    }

    let vac = rep
        .find_fn("trapping_plain_requires")
        .ok_or("missing trapping_plain_requires")?;
    assert_eq!(vac.verdict, VerifyVerdict::Unknown, "{vac:#?}");
    assert!(
        vac.vacuous,
        "expected vacuous=true for trapping_plain_requires: {vac:#?}"
    );

    for name in [
        "neg_i64_gt_min",
        "if_single_branch_trap_ok",
        "match_partial_trap_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected Proved for {name}, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_trapping_ensures_requires_and_clause_isolation() -> Result<(), String> {
    let src = "\
pub fn bad_add_le(x: U8) -> U8 ! {} ensures (x + 1) <= 255 {
    0
}

pub fn bad_add_ge(x: U8) -> U8 ! {} ensures (x + 1) >= 1 {
    0
}

pub fn bad_neg_i8(x: I8) -> I8 ! {} ensures -x >= -127 {
    0
}

pub fn multi_partial(x: U8) -> U8 ! {} ensures (x + 1) <= 255 ensures result == 0 {
    0
}

pub fn multi_leak(x: U8) -> U8 ! {} ensures (x + 1) >= 1 ensures (x & 255) < 255 {
    x
}

fn callee_trap_req(a: U8) -> U8 ! {} requires (a + 1) <= 255 ensures result == 0 {
    0
}

pub fn caller_unproved_trap_req(x: U8) -> U8 ! {} ensures result == 0 {
    callee_trap_req(x)
}

pub fn ok_guarded_add(x: U8) -> U8 ! {} requires x < 255 ensures (x + 1) <= 255 {
    0
}

pub fn ok_disj_add(x: U8) -> U8 ! {} ensures (x == 255) || ((x + 1) <= 255) {
    0
}

pub fn ok_rel_sub(x: U8, y: U8) -> U8 ! {} requires y <= x ensures result <= 255 {
    x - y
}

pub fn ok_rel_sub_ens(x: U8, y: U8) -> U8 ! {} requires y <= x ensures (x - y) <= 255 {
    0
}

pub fn inc_default_ok(x: U8) -> U8 ! {} ensures result > x {
    x + 1
}
";
    let rep = verify_source("v1_ensures_trap.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "bad_add_le",
        "bad_add_ge",
        "bad_neg_i8",
        "multi_partial",
        "multi_leak",
        "caller_unproved_trap_req",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Unknown,
            "expected Unknown for {name}, got {f:#?}"
        );
    }

    let mp = rep
        .find_fn("multi_partial")
        .ok_or("missing multi_partial")?;
    assert_eq!(mp.proved, 1, "clause 2 should remain proved: {mp:#?}");
    assert_eq!(mp.unknown, 1, "clause 1 should be unknown: {mp:#?}");

    for name in [
        "ok_guarded_add",
        "ok_disj_add",
        "ok_rel_sub",
        "ok_rel_sub_ens",
        "inc_default_ok",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected Proved for {name}, got {f:#?}"
        );
    }

    let strict = VerifyConfig {
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let srep = verify_source("v1_ensures_trap_strict.sn", src, &strict)
        .map_err(|d| format!("strict check failed: {d:?}"))?;
    assert_eq!(
        srep.find_fn("ok_rel_sub")
            .ok_or("missing ok_rel_sub")?
            .verdict,
        VerifyVerdict::Proved
    );
    let inc = srep
        .find_fn("inc_default_ok")
        .ok_or("missing inc_default_ok")?;
    assert_eq!(inc.verdict, VerifyVerdict::Unknown, "{inc:#?}");
    assert!(
        inc.obligations
            .iter()
            .any(|o| o.kind == ObligationKind::Overflow),
        "{inc:#?}"
    );
    Ok(())
}

#[test]
fn strict_no_trap_preserves_crypto_leaf_opacity_and_taints_non_overflow_traps() -> Result<(), String>
{
    let strict = VerifyConfig {
        strict_no_trap: true,
        ..VerifyConfig::default()
    };

    let leaf_src = "\
@crypto_leaf
fn secret_step(x: U8) -> U8 ! {} {
    x + 1
}

pub fn wrap_secret(x: U8) -> U8 ! {} ensures result >= 0 {
    let y: U8 = secret_step(x)
    y + 1
}
";
    let leaf_rep =
        verify_source("leaf.sn", leaf_src, &strict).map_err(|d| format!("check failed: {d:?}"))?;
    let wrap = leaf_rep
        .find_fn("wrap_secret")
        .ok_or("missing wrap_secret")?;
    assert_eq!(wrap.verdict, VerifyVerdict::Unsupported, "{wrap:#?}");
    assert_eq!(wrap.unknown, 0, "{wrap:#?}");
    assert!(wrap.obligations.is_empty(), "{wrap:#?}");
    assert!(!leaf_rep.has_strict_no_trap_failure(), "{leaf_rep:#?}");
    let sarif = leaf_rep.to_sarif("leaf.sn");
    assert!(
        sarif.contains("\"results\":[]") && !sarif.contains("\"ruleId\":\"OBL_OVERFLOW\""),
        "{sarif}"
    );

    let mut nt_module =
        srx_sn::check_source("leaf.sn", leaf_src).map_err(|d| format!("check failed: {d:?}"))?;
    let wrap_ir = nt_module
        .functions
        .iter_mut()
        .find(|f| f.name == "wrap_secret")
        .ok_or("missing wrap_secret ir")?;
    wrap_ir.attrs.is_no_trap = true;
    let nt_rep = sn_verify::verify_module_ir(&nt_module, &strict);
    let f = nt_rep.find_fn("wrap_secret").ok_or("missing wrap_secret")?;
    assert_eq!(f.verdict, VerifyVerdict::Unsupported, "{f:#?}");
    assert_eq!(f.unknown, 0, "{f:#?}");
    assert!(f.obligations.is_empty(), "{f:#?}");
    assert!(nt_rep.has_strict_no_trap_failure(), "{nt_rep:#?}");

    let trap_callee_src = "\
fn div_risk(tag: U64, x: I64) -> I64 ! {} {
    if tag == 123456 {
        x / -1
    } else {
        0
    }
}

fn shift_risk(tag: U64, s: U64) -> U64 ! {} {
    if tag == 123456 {
        1 << s
    } else {
        0
    }
}

fn unproved_ens_only(x: U8) -> U8 ! {} ensures result < 10 {
    x
}

pub fn call_div_risk(tag: U64, x: I64) -> I64 ! {} ensures result == 0 {
    let _v = div_risk(tag, x)
    0
}

pub fn call_shift_risk(tag: U64, s: U64) -> U64 ! {} ensures result == 0 {
    let _v = shift_risk(tag, s)
    0
}

pub fn call_ens_only(x: U8) -> U8 ! {} ensures result == 0 {
    let _v = unproved_ens_only(x)
    0
}
";
    let trap_rep = verify_source("callee_traps.sn", trap_callee_src, &strict)
        .map_err(|d| format!("check failed: {d:?}"))?;
    for name in ["call_div_risk", "call_shift_risk"] {
        let f = trap_rep
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(
            f.obligations
                .iter()
                .any(|o| o.kind == ObligationKind::Overflow && o.detail.contains("runtime trap")),
            "{name}: {f:#?}"
        );
    }
    let clean = trap_rep
        .find_fn("call_ens_only")
        .ok_or("missing call_ens_only")?;
    assert_eq!(clean.verdict, VerifyVerdict::Proved, "{clean:#?}");
    Ok(())
}

#[test]
fn v1_div_rem_shift_and_conjunct_trapping_requires_vacuous() -> Result<(), String> {
    let src = "\
pub fn vac_div_zero(x: U8) -> U8 ! {} requires (x / 0) == 0 ensures result == 0 {
    0
}

pub fn vac_rem_zero(x: U8) -> U8 ! {} requires (x % 0) == 0 ensures result == 0 {
    0
}

pub fn vac_rem_i8_min(x: I8) -> I8 ! {} requires x == -128 requires (x % -1) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_oob(x: U8, s: U8) -> U8 ! {} requires s == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_and_add_ovf(x: U8) -> U8 ! {} requires x == 255 && (x + 1) > 0 ensures result == 0 {
    0
}

pub fn vac_and_div_zero(x: U8) -> U8 ! {} requires x == 0 && (1 / x) == 0 ensures result == 0 {
    0
}

pub fn vac_and_shl_oob(x: U8, s: U8) -> U8 ! {} requires s == 8 && (x << s) == 0 ensures result == 0 {
    0
}

pub fn ok_disj_div(x: U8) -> U8 ! {} requires (x == 0) || ((1 / x) == 0) ensures result == 0 {
    0
}

pub fn ok_and_div_safe(x: U8) -> U8 ! {} requires (x != 0) && ((10 / x) == 2) ensures result == 0 {
    0
}

pub fn ok_and_add_safe(x: U8) -> U8 ! {} requires x == 0 && (x + 1) > 0 ensures result == 0 {
    0
}
";
    let rep = verify_source("v1_div_shift_req.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "vac_div_zero",
        "vac_rem_zero",
        "vac_rem_i8_min",
        "vac_shl_oob",
        "vac_and_add_ovf",
        "vac_and_div_zero",
        "vac_and_shl_oob",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in ["ok_disj_div", "ok_and_div_safe", "ok_and_add_safe"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Proved, "{name}: {f:#?}");
        assert!(!f.vacuous, "expected vacuous=false for {name}: {f:#?}");
    }
    Ok(())
}

#[test]
fn v1_index_field_and_method_trapping_requires_and_ensures_soundness() -> Result<(), String> {
    let src = "\
pub struct BoxU8 {
    x: U8,
}

pub fn vac_idx_oob(a: [U8; 4], i: U8) -> U8 ! {} requires i == 4 requires a[i] == 0 ensures result == 0 {
    0
}

pub fn vac_idx_oob_and(a: [U8; 4], i: U8) -> U8 ! {} requires i == 4 && a[i] == 0 ensures result == 0 {
    0
}

pub fn vac_idx_ovf(a: [U8; 4], x: U8) -> U8 ! {} requires x == 255 requires a[x + 1] == 0 ensures result == 0 {
    0
}

pub fn vac_field_idx_oob(s: [BoxU8; 4], i: U8) -> U8 ! {} requires i == 4 requires s[i].x == 0 ensures result == 0 {
    0
}

pub fn body_handle_idx_ovf_if(hs: [Handle<U64>; 4], x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if hs[x + 1].index() == 0 {
        return 1
    }
    1
}

pub fn bad_field_idx_ovf_ens(s: [BoxU8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (s[x + 1].x == 0) || true {
    0
}

pub fn bad_arr_idx_ovf_ens(a: [U8; 4], x: U8) -> U8 ! {} requires (x == 0) || (x == 255) ensures (a[x + 1] == 0) || true {
    0
}

pub fn ok_disj_req_idx(a: [U8; 4], i: U8) -> U8 ! {} requires (i == 4) || (a[i] == 0) ensures result == 0 {
    0
}

pub fn ok_and_req_idx(a: [U8; 4], i: U8) -> U8 ! {} requires i < 4 && a[i] == 0 ensures result == 0 {
    0
}

pub fn ok_guarded_idx_ens(a: [U8; 4], i: U8) -> U8 ! {} requires i < 4 ensures (a[i] == 0) || true {
    0
}
";
    let rep = verify_source("v1_index_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "vac_idx_oob",
        "vac_idx_oob_and",
        "vac_idx_ovf",
        "vac_field_idx_oob",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in [
        "bad_arr_idx_ovf_ens",
        "bad_field_idx_ovf_ens",
        "body_handle_idx_ovf_if",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
    }

    for name in ["ok_disj_req_idx", "ok_and_req_idx", "ok_guarded_idx_ens"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Proved, "{name}: {f:#?}");
        assert!(!f.vacuous, "expected vacuous=false for {name}: {f:#?}");
    }
    Ok(())
}

#[test]
fn v1_shortcircuit_and_opaque_if_definite_trap_soundness() -> Result<(), String> {
    let src = "\
fn coin(x: U8) -> Bool ! {} {
    x == 0
}

pub fn let_and_always_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _b: Bool = (x == 255) && ((x + 1) > 0)
    1
}

pub fn let_or_always_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let _b: Bool = (x != 255) || ((x + 1) > 0)
    1
}

pub fn expr_stmt_and_always_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    (x == 255) && ((x + 1) > 0)
    1
}

pub fn expr_stmt_or_always_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    (x != 255) || ((x + 1) > 0)
    1
}

pub fn vac_and_rhs_oob(a: [U8; 2], x: U8) -> U8 ! {} requires x == 2 requires (x == 2) && (a[x + 1] > 0) ensures result == 0 {
    0
}

pub fn vac_or_rhs_trap(x: U8) -> U8 ! {} requires x == 255 requires (x != 255) || ((x + 1) > 0) ensures result == 0 {
    0
}

pub fn if_opaque_cond_both_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    if coin(x) {
        let _a: U8 = x + 1
    } else {
        let _b: U8 = x + 1
    }
    1
}

pub fn ok_and_guarded(x: U8) -> U8 ! {} ensures result == 1 {
    let _b: Bool = (x < 255) && ((x + 1) > 0)
    1
}

pub fn ok_or_guarded(x: U8) -> U8 ! {} ensures result == 1 {
    let _b: Bool = (x == 255) || ((x + 1) > 0)
    1
}
";
    let rep = verify_source("v1_shortcircuit_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "let_and_always_trap",
        "let_or_always_trap",
        "expr_stmt_and_always_trap",
        "expr_stmt_or_always_trap",
        "if_opaque_cond_both_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
    }

    for name in ["vac_and_rhs_oob", "vac_or_rhs_trap"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in ["ok_and_guarded", "ok_or_guarded"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Proved, "{name}: {f:#?}");
    }
    Ok(())
}

#[test]
fn v1_compound_shift_assign_definite_trap_soundness() -> Result<(), String> {
    let src = "\
pub fn bad_shl_assign(x: U8, s: U8) -> U8 ! {} requires s == 8 ensures result == 1 {
    let y: U8 = x
    y <<= s
    1
}

pub fn bad_shr_assign(x: U8, s: U8) -> U8 ! {} requires s == 8 ensures result == 1 {
    let y: U8 = x
    y >>= s
    1
}

pub fn ok_shl_assign_guarded(x: U8, s: U8) -> U8 ! {} requires s < 8 ensures result == 1 {
    let y: U8 = x
    y <<= s
    1
}
";
    let rep = verify_source("v1_shift_assign_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["bad_shl_assign", "bad_shr_assign"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Refuted, "{name}: {f:#?}");
        let ens = f
            .obligations
            .iter()
            .find(|o| o.kind == sn_verify::ObligationKind::Ensures)
            .ok_or_else(|| format!("missing Ensures obligation for {name}"))?;
        assert_eq!(
            ens.status,
            sn_verify::ObligationStatus::Unknown,
            "expected Ensures Unknown after trapping shift assign in {name}: {f:#?}"
        );
    }
    let ok = rep
        .find_fn("ok_shl_assign_guarded")
        .ok_or("missing ok_shl_assign_guarded")?;
    assert_eq!(ok.verdict, VerifyVerdict::Proved, "{ok:#?}");
    Ok(())
}

#[test]
fn a_for_variable_has_the_type_of_its_bounds() -> Result<(), String> {
    // Each function traps at runtime only when `i` computes at 8 bits.
    let src = r"
pub fn typed_not(n: U8) -> U8 ! {} {
    let q: U8 = 0
    for i in 0..n {
        let x = ~i
        q = 10 / (x ^ 255)
    }
    q
}

pub fn literal_wrap(a: U8) -> U8 ! {} requires a > 0 && a <= 100 {
    let r: U8 = 0
    for i in 0..200 {
        r = 200 / wrap_add(i, a)
    }
    r
}

pub fn literal_shadowed(a: U8) -> U64 ! {} requires a > 0 && a <= 100 {
    let r: U64 = 0
    for i in 0..200 {
        let i: U64 = 1
        r = 200 / wrap_add(i, 1)
    }
    r
}
";
    let report = verify_source("for_variable_type.sn", src, &VerifyConfig::default())
        .map_err(|diags| format!("check failed: {diags:?}"))?;
    for name in ["typed_not", "literal_wrap"] {
        let rep = report
            .find_fn(name)
            .ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            rep.verdict,
            VerifyVerdict::Refuted,
            "expected '{name}' refuted, got {rep:#?}"
        );
    }
    let shadowed = report
        .find_fn("literal_shadowed")
        .ok_or("missing literal_shadowed")?;
    assert_eq!(
        shadowed.verdict,
        VerifyVerdict::Proved,
        "expected 'literal_shadowed' proved, got {shadowed:#?}"
    );
    Ok(())
}

#[test]
fn v1_expr_may_trap_fail_closed_and_mut_ref_add_assign_falsify() -> Result<(), String> {
    let src = "\
pub struct BoxU8 {
    x: U8,
}

fn check_req(a: U8) -> U8 ! {} requires (a == 0) || true ensures result == 1 {
    1
}

fn boom(x: U8) -> U8 ! {} {
    x + 1
}

pub fn caller_if_arg_trap(c: Bool, x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req(if c { x + 1 } else { 0 })
    r
}

pub fn caller_boom_arg_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req(boom(x))
    r
}

pub fn caller_struct_lit_arg_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req(BoxU8 { x: x + 1 }.x)
    r
}

pub fn caller_arr_lit_arg_trap(x: U8) -> U8 ! {} requires x == 255 ensures result == 1 {
    let r: U8 = check_req([x + 1, 0][0])
    r
}

pub fn ok_caller_safe_wrap_arg(x: U8) -> U8 ! {} ensures result == 1 {
    let r: U8 = check_req(wrap_add(x, 1))
    r
}

pub fn buggy_mut_ref_u8_add_assign_div(x: &mut U8) -> U64 ! {} requires x < 10 {
    x += 1
    100 / (x - 1)
}

pub fn ok_mut_ref_u8_add_assign_safe(x: &mut U8) -> U64 ! {} requires x >= 1 && x < 10 {
    x += 1
    100 / (x - 1)
}
";
    let rep = verify_source("v1_fail_closed_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "caller_if_arg_trap",
        "caller_boom_arg_trap",
        "caller_struct_lit_arg_trap",
        "caller_arr_lit_arg_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
    }

    let buggy_mut = rep
        .find_fn("buggy_mut_ref_u8_add_assign_div")
        .ok_or("missing buggy_mut_ref_u8_add_assign_div")?;
    assert_eq!(buggy_mut.verdict, VerifyVerdict::Refuted, "{buggy_mut:#?}");
    assert!(
        buggy_mut.cex.contains("x=0"),
        "expected x=0 counterexample, got {buggy_mut:#?}"
    );

    for name in ["ok_caller_safe_wrap_arg", "ok_mut_ref_u8_add_assign_safe"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Proved, "{name}: {f:#?}");
    }
    Ok(())
}

#[test]
fn v1_lit_if_match_width_and_index_assign_traps() -> Result<(), String> {
    let src = "\
pub fn buggy_if_lit_wrap(c: Bool, x: U8) -> U64 ! {} requires x == 255 ensures result == 256 {
    wrap_add(x, if c { 1 } else { 1 })
}

pub fn buggy_if_lit_u8_trap(c: Bool, x: U8) -> U64 ! {} requires x == 255 ensures result >= 256 {
    x + (if c { 1 } else { 2 })
}

pub fn buggy_match_lit_wrap(o: Option<U8>, x: U8) -> U64 ! {} requires x == 255 ensures result == 256 {
    wrap_add(x, match o {
        Some(_) => 1,
        None => 1,
    })
}

pub fn buggy_index_assign_oob_trap(a: &mut [U8; 4]) -> U8 ! {} ensures result == 1 {
    a[4] = 1
    1
}

pub fn buggy_index_assign_div_zero_trap(a: &mut [U8; 4]) -> U8 ! {} ensures result == 1 {
    a[0] /= 0
    1
}

pub fn buggy_index_assign_shift_oob_trap(a: &mut [U8; 4]) -> U8 ! {} ensures result == 1 {
    a[0] <<= 8
    1
}

pub fn buggy_index_expr_oob_trap(a: [U8; 4]) -> U8 ! {} ensures result == 1 {
    let _v: U8 = a[4]
    1
}
";
    let rep = verify_source("v1_lit_if_idxassign.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    let wrap_if = rep
        .find_fn("buggy_if_lit_wrap")
        .ok_or("missing buggy_if_lit_wrap")?;
    assert_eq!(wrap_if.verdict, VerifyVerdict::Refuted, "{wrap_if:#?}");

    for name in ["buggy_if_lit_u8_trap", "buggy_match_lit_wrap"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "{name} must not be Proved, got {f:#?}"
        );
    }

    for name in [
        "buggy_index_assign_oob_trap",
        "buggy_index_assign_div_zero_trap",
        "buggy_index_assign_shift_oob_trap",
        "buggy_index_expr_oob_trap",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        let ens = f
            .obligations
            .iter()
            .find(|o| o.kind == sn_verify::ObligationKind::Ensures)
            .ok_or_else(|| format!("{name} missing Ensures obligation: {f:#?}"))?;
        assert_eq!(
            ens.status,
            sn_verify::ObligationStatus::Unknown,
            "{name} Ensures must be Unknown, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_try_expr_definite_trap_propagation() -> Result<(), String> {
    let src = "\
pub fn buggy_try_ok_add_trap(x: U8) -> Result<U8, U32> ! {} requires x == 255 ensures x == 255 {
    let _v: U8 = Ok(x + 1)?
    Ok(1)
}

pub fn buggy_try_return_add_trap(x: U8) -> Result<U8, U32> ! {} requires x == 255 ensures x == 255 {
    return Ok(Ok(x + 1)?)
}
";
    let rep = verify_source("v1_try_trap.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in ["buggy_try_ok_add_trap", "buggy_try_return_add_trap"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        let ens = f
            .obligations
            .iter()
            .find(|o| o.kind == sn_verify::ObligationKind::Ensures)
            .ok_or_else(|| format!("{name} missing Ensures obligation: {f:#?}"))?;
        assert_eq!(
            ens.status,
            sn_verify::ObligationStatus::Unknown,
            "{name} Ensures must be Unknown, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_bitnot_signed_lit_narrow_for_range_and_divrem_assign_parity() -> Result<(), String> {
    let src = "\
const C_BITNOT_NEG: Bool = (~(-0)) < 0

pub fn buggy_bitnot_neg_lit_cmp() -> Bool ! {} ensures result == false {
    (~(-0)) < 0
}

pub fn ok_bitnot_neg_lit_cmp() -> Bool ! {} ensures result == true {
    if (~(-0)) < 0 {
        return true
    }
    false
}

pub fn buggy_const_bitnot_neg_lit() -> Bool ! {} ensures result == false {
    C_BITNOT_NEG
}

pub fn buggy_bitnot_signed_for_lit() -> U64 ! {} ensures result == 0 {
    for i in (-1)..2 {
        if (~i) < 0 {
            return 1
        }
    }
    0
}

pub fn buggy_for_u8_end_255_oob(a: [U64; 50], x: U8) -> U64 ! {} requires x == 0 {
    for i in x..255 {
        let _v: U64 = a[i]
    }
    0
}

pub fn ok_for_u8_end_255(a: [U64; 255], x: U8) -> U64 ! {} {
    for i in x..255 {
        return a[i]
    }
    0
}

pub fn buggy_u8_div_assign_neg_i8(x: U8, y: I8) -> U8 ! {} requires x == 10 requires y == -2 {
    let a: U8 = x
    a /= y
    a
}

pub fn ok_u8_rem_assign_i8(x: U8) -> U8 ! {} ensures result <= 1 {
    let a: U8 = x
    let b: I8 = 2
    a %= b
    a
}
";
    let rep = verify_source(
        "v1_bitnot_forrange_divrem.sn",
        src,
        &VerifyConfig::default(),
    )
    .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "buggy_bitnot_neg_lit_cmp",
        "buggy_const_bitnot_neg_lit",
        "buggy_bitnot_signed_for_lit",
        "buggy_for_u8_end_255_oob",
        "buggy_u8_div_assign_neg_i8",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    for name in [
        "ok_bitnot_neg_lit_cmp",
        "ok_for_u8_end_255",
        "ok_u8_rem_assign_i8",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_module_const_initializer_trap_soundness() -> Result<(), String> {
    let src = "\
const BOOM_DIV: U64 = 1 / 0
const ONE_U64: U64 = 1
const BOOM_SHL: U64 = ONE_U64 << 64
const A_200: U8 = 200
const BOOM_ADD: U8 = A_200 + 100
const BOOM_IDX: U64 = [0; 2][5]
const SAFE_ARR: [U8; 2] = [1, 2]

pub fn buggy_const_div_zero_body() -> U64 ! {} {
    BOOM_DIV
}

pub fn buggy_const_idx_oob_body() -> U64 ! {} {
    BOOM_IDX
}

pub fn buggy_const_shl_oob_ensures() -> U64 ! {} ensures (BOOM_SHL == 0) || true {
    0
}

pub fn buggy_const_add_ovf_ensures() -> U8 ! {} ensures result == 1 {
    let _x: U8 = BOOM_ADD
    1
}

pub fn buggy_const_div_zero_in_requires() -> U64 ! {} requires (BOOM_DIV == 0) || true {
    10 / 0
}

pub fn ok_shadowed_boom_const() -> U64 ! {} ensures result == 1 {
    let BOOM_DIV: U64 = 1
    BOOM_DIV
}

pub fn ok_safe_arr_const() -> U8 ! {} ensures result == 1 {
    let _a: [U8; 2] = SAFE_ARR
    1
}
";
    let rep = verify_source("v1_const_traps.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "buggy_const_div_zero_body",
        "buggy_const_idx_oob_body",
        "buggy_const_shl_oob_ensures",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Refuted,
            "expected {name} Refuted, got {f:#?}"
        );
    }

    let add_f = rep
        .find_fn("buggy_const_add_ovf_ensures")
        .ok_or("missing buggy_const_add_ovf_ensures")?;
    assert_eq!(add_f.verdict, VerifyVerdict::Unknown, "{add_f:#?}");
    let ens = add_f
        .obligations
        .iter()
        .find(|o| o.kind == sn_verify::ObligationKind::Ensures)
        .ok_or_else(|| format!("missing Ensures on buggy_const_add_ovf_ensures: {add_f:#?}"))?;
    assert_eq!(
        ens.status,
        sn_verify::ObligationStatus::Unknown,
        "{add_f:#?}"
    );

    let vac_f = rep
        .find_fn("buggy_const_div_zero_in_requires")
        .ok_or("missing buggy_const_div_zero_in_requires")?;
    assert_eq!(vac_f.verdict, VerifyVerdict::Unknown, "{vac_f:#?}");
    assert!(vac_f.vacuous, "expected vacuous, got {vac_f:#?}");
    assert!(
        vac_f
            .obligations
            .iter()
            .any(|o| o.kind == sn_verify::ObligationKind::VacuousRequires),
        "expected VacuousRequires, got {vac_f:#?}"
    );

    for name in ["ok_shadowed_boom_const", "ok_safe_arr_const"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_wide_operand_arith_div_and_const_arr_soundness() -> Result<(), String> {
    let src = "\
const BOOM_ARR: [U8; 2] = [1 / 0, 2]
const BOOM_MIXED: I64 = ((~0) << 63) + (-1)
const OK_BITNOT_I8: I8 = (~0) + (-1)

pub fn buggy_bitnot_shl_i64_add(y: I64) -> I64 ! {} requires y == -1 ensures result == 9223372036854775807 {
    ((~0) << 63) + y
}

pub fn buggy_bitnot_shl_i8_add(y: I8) -> I8 ! {} requires y == 0 ensures result == 0 {
    ((~0) << 8) + y
}

pub fn buggy_bitnot_shl_i8_div_ovf(y: I8) -> I8 ! {} requires y == -1 {
    ((~0) << 8) / y
}

pub fn buggy_bitnot_shl_u8_div_narrow(y: U8) -> Bool ! {} requires y == 2 ensures result {
    if (((~0) << 8) / y) > 255 {
        return true
    }
    false
}

pub fn buggy_const_arr_ensures() -> U8 ! {} ensures (BOOM_ARR[0] == 0) || true {
    0
}

pub fn buggy_const_mixed_add_body() -> I64 ! {} {
    BOOM_MIXED
}

pub fn ok_bitnot_shl_u8_div_exact(y: U8) -> U8 ! {} requires y == 2 ensures result == 128 {
    ((~0) << 8) / y
}

pub fn ok_const_bitnot_i8() -> I8 ! {} ensures result == -2 {
    OK_BITNOT_I8
}
";
    let cfg = VerifyConfig {
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let rep = verify_source("wide_arith_div.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;

    for name in [
        "buggy_bitnot_shl_i64_add",
        "buggy_bitnot_shl_i8_add",
        "buggy_bitnot_shl_i8_div_ovf",
        "buggy_const_arr_ensures",
        "buggy_const_mixed_add_body",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} NOT Proved, got {f:#?}"
        );
    }

    let u8_div = rep
        .find_fn("buggy_bitnot_shl_u8_div_narrow")
        .ok_or("missing buggy_bitnot_shl_u8_div_narrow")?;
    assert_eq!(
        u8_div.verdict,
        VerifyVerdict::Refuted,
        "expected buggy_bitnot_shl_u8_div_narrow Refuted, got {u8_div:#?}"
    );

    for name in ["ok_bitnot_shl_u8_div_exact", "ok_const_bitnot_i8"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected {name} Proved, got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_neg_bitnot_wraps_to_one_and_does_not_prune_div_zero() -> Result<(), String> {
    let src = "\
pub fn buggy_neg_bitnot_div_zero() -> I64 ! {} {
    if (-(~0)) < 0 {
        return 0
    }
    10 / 0
}
";
    for strict_no_trap in [false, true] {
        let cfg = VerifyConfig {
            strict_no_trap,
            ..VerifyConfig::default()
        };
        let rep = verify_source("neg_bitnot_div.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
        let f = rep
            .find_fn("buggy_neg_bitnot_div_zero")
            .ok_or("missing buggy_neg_bitnot_div_zero")?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected NOT Proved (strict_no_trap={strict_no_trap}), got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_neg_bitnot_ensures_false_not_proved_and_true_proved() -> Result<(), String> {
    let src = "\
pub fn buggy_neg_bitnot_lt_zero() -> Bool ! {} ensures result {
    if (-(~0)) < 0 {
        return true
    }
    false
}

pub fn safe_neg_bitnot_eq_one() -> I64 ! {} ensures result == 1 {
    -(~0)
}
";
    let cfg = VerifyConfig {
        strict_no_trap: true,
        ..VerifyConfig::default()
    };
    let rep = verify_source("neg_bitnot_ens.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
    let bad = rep
        .find_fn("buggy_neg_bitnot_lt_zero")
        .ok_or("missing buggy_neg_bitnot_lt_zero")?;
    assert_ne!(
        bad.verdict,
        VerifyVerdict::Proved,
        "expected buggy_neg_bitnot_lt_zero NOT Proved, got {bad:#?}"
    );
    let ok = rep
        .find_fn("safe_neg_bitnot_eq_one")
        .ok_or("missing safe_neg_bitnot_eq_one")?;
    assert_eq!(
        ok.verdict,
        VerifyVerdict::Proved,
        "expected safe_neg_bitnot_eq_one Proved, got {ok:#?}"
    );
    Ok(())
}

#[test]
fn v1_for_var_neg_i64_min_traps_and_not_proved() -> Result<(), String> {
    let src = "\
pub fn buggy_for_neg_i64_min() -> I64 ! {} ensures result == 0 {
    for i in (-9223372036854775808)..(-9223372036854775807) {
        if (-i) < 0 {
            return 0
        }
    }
    1
}
";
    for strict_no_trap in [false, true] {
        let cfg = VerifyConfig {
            strict_no_trap,
            ..VerifyConfig::default()
        };
        let rep = verify_source("for_neg_min.sn", src, &cfg).map_err(|d| format!("{d:?}"))?;
        let f = rep
            .find_fn("buggy_for_neg_i64_min")
            .ok_or("missing buggy_for_neg_i64_min")?;
        assert_ne!(
            f.verdict,
            VerifyVerdict::Proved,
            "expected NOT Proved (strict_no_trap={strict_no_trap}), got {f:#?}"
        );
    }
    Ok(())
}

#[test]
fn v1_unsigned_bitand_mask_requires_vacuous_and_soundness() -> Result<(), String> {
    let src = "\
pub fn vac_shl_masked(x: U8, s: U8) -> U8 ! {} requires (s & 255) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_direct(x: U8, s: U8) -> U8 ! {} requires s == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_masked_comm(x: U8, s: U8) -> U8 ! {} requires (255 & s) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_masked_nested(x: U8, s: U8) -> U8 ! {} requires ((s & 255) & 255) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_masked_narrow(x: U8, s: U8) -> U8 ! {} requires (s & 15) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_shl_masked_impossible(x: U8, s: U8) -> U8 ! {} requires (s & 7) == 8 requires (x << s) == 0 ensures result == 0 {
    0
}

pub fn vac_idx_masked(a: [U8; 4], i: U8) -> U8 ! {} requires (i & 255) == 4 requires a[i] == 0 ensures result == 0 {
    0
}

pub fn signed_i16_mask_witness(x: I16) -> I16 ! {} requires (x & 255) == 8 requires x < 0 ensures result == 0 {
    0
}

pub fn ok_u8_masked_shift(x: U8, s: U8) -> U8 ! {} requires (s & 255) == 7 requires (x << s) == 0 ensures result == 0 {
    0
}
";
    let rep = verify_source("v1_u8_mask_vacuous.sn", src, &VerifyConfig::default())
        .map_err(|d| format!("check failed: {d:?}"))?;

    for name in [
        "vac_shl_masked",
        "vac_shl_direct",
        "vac_shl_masked_comm",
        "vac_shl_masked_nested",
        "vac_shl_masked_narrow",
        "vac_shl_masked_impossible",
        "vac_idx_masked",
    ] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Unknown, "{name}: {f:#?}");
        assert!(f.vacuous, "expected vacuous=true for {name}: {f:#?}");
    }

    for name in ["signed_i16_mask_witness", "ok_u8_masked_shift"] {
        let f = rep.find_fn(name).ok_or_else(|| format!("missing {name}"))?;
        assert_eq!(f.verdict, VerifyVerdict::Proved, "{name}: {f:#?}");
        assert!(!f.vacuous, "expected vacuous=false for {name}: {f:#?}");
    }
    Ok(())
}
