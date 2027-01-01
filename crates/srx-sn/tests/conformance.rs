//! Wave 0 conformance tests for `srx-sn` (`specs/sn.md` §8).

use srx_sn::c11::{self, emit_c11, write_artifacts};
use srx_sn::cas::{
    CasError, MAX_CACHE_BYTES, PatchOp, SIDECAR_SCHEMA_VERSION, apply_batch_patch, build_sidecar,
    enforce_cache_cap, format_diagnostic_jsonl, lease_path_for, load_lease_sidecar,
    parse_sidecar_yaml, render_sidecar_yaml, write_sidecar,
};
use srx_sn::cc_driver::SanMode;
use srx_sn::check_source;
use srx_sn::frontend::{Diagnostic, FixKind, Span, format_module, parse_module};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "sanitizer/profile.rs"]
mod sanitizer;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("srx-sn-{label}-{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn manifest_dep_path(p: &Path) -> String {
    let s = p.display().to_string().replace('\\', "/");
    s.strip_prefix("//?/").unwrap_or(&s).replace('"', "\\\"")
}

#[test]
fn canonical_formatter_sorts_effects_and_round_trips() -> Result<(), String> {
    let src = "pub fn ping(x: U32) -> U32 ! {Timer, Io} {\nlet y = x\ny\n}\n";
    let ast = parse_module("test.sn", src).map_err(|e| format!("{e:?}"))?;
    let once = format_module(&ast);
    assert!(once.contains("! {Io, Timer}"), "effects not sorted: {once}");
    let ast2 = parse_module("test.sn", &once).map_err(|e| format!("{e:?}"))?;
    let twice = format_module(&ast2);
    assert_eq!(once, twice);
    Ok(())
}

#[test]
fn forbidden_keywords_rejected() {
    for kw in [
        "async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp",
    ] {
        let src = format!("pub fn bad() -> Unit ! {{}} {{ {kw} }}");
        let res = parse_module("bad.sn", &src);
        assert!(res.is_err(), "expected keyword '{kw}' to be rejected");
    }
}

#[test]
fn effectful_recursion_rejected_sn_ir_02() {
    let mutual = "\
extern fn tick() -> Unit ! {Timer}
pub fn a() -> Unit ! {Timer} {
    b()
}
pub fn b() -> Unit ! {Timer} {
    tick()
    a()
}
";
    let res = check_source("mutual.sn", mutual);
    let Err(errs) = res else {
        panic!("expected mutual effectful recursion error");
    };
    assert!(errs.iter().any(|d| d.code == "SN_IR_02"));
}

#[test]
fn lock_held_across_yielding_call_rejected_sn_ir_03() {
    let src = "\
extern fn acquire_lock() -> LockGuard ! {}
extern fn io_flush() -> Unit ! {Io}
pub fn bad() -> Unit ! {Io} {
    let g = acquire_lock()
    io_flush()
}
";
    let Err(errs) = check_source("lock.sn", src) else {
        panic!("expected SN_IR_03 error");
    };
    assert!(errs.iter().any(|d| d.code == "SN_IR_03"));
}

#[test]
fn secret_opacity_enforced_sn_inv_01() {
    let bad = "\
pub fn leak(k: Secret<Bytes>) -> Bool ! {} {
    k.clone()
    k == k
}
";
    let Err(errs) = check_source("sec.sn", bad) else {
        panic!("expected SN_INV_01 errors");
    };
    assert!(errs.iter().filter(|d| d.code == "SN_INV_01").count() >= 2);

    let ok = "\
pub fn verify_tag(a: Secret<Bytes>, b: Secret<Bytes>) -> Bool ! {} {
    ct_eq(a, b)
}
";
    assert!(check_source("sec_ok.sn", ok).is_ok());
}

#[test]
fn crypto_leaf_rejected_by_stage1_c11() -> Result<(), String> {
    let src = "@crypto_leaf\npub fn kem() -> U64 ! {} { 0 }\n";
    let module = check_source("crypto.sn", src).map_err(|e| format!("{e:?}"))?;
    let Err(errs) = emit_c11(&module, "crypto") else {
        panic!("expected C11_NO_CRYPTO error");
    };
    assert!(errs.iter().any(|d| d.code == "C11_NO_CRYPTO"));
    Ok(())
}

#[test]
fn emitted_c11_compiles_with_strict_iso_c11() -> Result<(), String> {
    let src = "\
pub struct Header {
    magic: U32,
    count: U32,
    payload: U64,
}
extern fn wait_tick() -> Unit ! {Timer}
pub fn step(x: U32) -> U32 ! {Timer} {
    wait_tick()
    x
}
";
    let module = check_source("sample.sn", src).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "sample").map_err(|e| format!("{e:?}"))?;
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(!artifacts.c_source.contains("&&label"));
    assert!(
        artifacts
            .header_source
            .contains("#define SRX_ABI_VERSION 1u")
    );
    assert!(artifacts.header_source.contains("SRX_STATIC_ASSERT"));

    let dir = temp_dir("c11");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "sample")?;

    let c_path = out_dir.join("sample.c");
    let tc = C11Toolchain::detect();
    let obj_path = out_dir.join(format!("sample.{}", tc.obj_ext()));
    let res = tc.compile_obj(&abi_dir, &c_path, &obj_path, false, SanMode::None, false);
    let _ = fs::remove_dir_all(&dir);
    res?;
    Ok(())
}

#[test]
fn cas_sidecar_stale_rollback_eviction_and_hash_free_jsonl() -> Result<(), String> {
    let dir = temp_dir("cas");
    let src_path = dir.join("m.sn");
    let src = "pub fn one(x: U32) -> U32 ! {} { x }\n";
    fs::write(&src_path, src).map_err(|e| e.to_string())?;
    let module =
        check_source(&src_path.display().to_string(), src).map_err(|e| format!("{e:?}"))?;
    let sidecar = build_sidecar(&module, src, 3);
    let cache_dir = dir.join("cache");
    let saved = write_sidecar(&cache_dir, &sidecar, MAX_CACHE_BYTES)?;
    assert!(saved.is_file());

    let mut sidecars = BTreeMap::new();
    sidecars.insert(src_path.clone(), sidecar.clone());

    // Stale lease fails closed.
    let stale_op = PatchOp {
        target_file: src_path.clone(),
        handle: "@fn:0".to_owned(),
        expect_body_hash: "deadbeef".to_owned(),
        expect_sig_hash: sidecar.functions[0].sig_hash.clone(),
        expect_file_hash: sidecar.file_hash.clone(),
        start_byte: None,
        end_byte: None,
        new_content: "changed".to_owned(),
    };
    assert!(matches!(
        apply_batch_patch(&cache_dir, &sidecars, &[stale_op]),
        Err(CasError::StaleHandle(_))
    ));

    // K > 4 batch rejected.
    let five: Vec<PatchOp> = (0..5)
        .map(|_| PatchOp {
            target_file: src_path.clone(),
            handle: "@fn:0".to_owned(),
            expect_body_hash: sidecar.functions[0].body_hash.clone(),
            expect_sig_hash: sidecar.functions[0].sig_hash.clone(),
            expect_file_hash: sidecar.file_hash.clone(),
            start_byte: None,
            end_byte: None,
            new_content: "changed".to_owned(),
        })
        .collect();
    assert!(matches!(
        apply_batch_patch(&cache_dir, &sidecars, &five),
        Err(CasError::SplitRequired(_))
    ));

    // Eviction enforces cap.
    let evicted = enforce_cache_cap(&cache_dir, 1)?;
    assert_eq!(evicted, 1);

    // JSONL omits raw 64-hex hashes and marks pqc_unsafe non-auto-fixable.
    let d = Diagnostic {
        code: "SN_INV_01".to_owned(),
        file: "m.sn".to_owned(),
        span: Span::single(1, 1),
        fn_name: "one".to_owned(),
        message: "Secret opacity violation.".to_owned(),
        fix_kind: FixKind::PqcUnsafe,
        delta: String::new(),
    };
    let line = format_diagnostic_jsonl(&d, 3, "@fn:0", 12);
    assert!(line.contains("\"auto_fixable\":false"));
    assert!(line.contains("\"requires_human_approval\":true"));
    assert!(!line.contains(&sidecar.file_hash));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cas_sidecar_v2_roundtrip_and_v1_fail_closed() -> Result<(), String> {
    let dir = temp_dir("cas-v2");
    let src_path = dir.join("m.sn");
    let src = "pub fn one(x: U32) -> U32 ! {} { x }\n";
    fs::write(&src_path, src).map_err(|e| e.to_string())?;
    let module =
        check_source(&src_path.display().to_string(), src).map_err(|e| format!("{e:?}"))?;
    let sidecar = build_sidecar(&module, src, 7);
    assert_eq!(sidecar.schema_version, SIDECAR_SCHEMA_VERSION);
    assert_eq!(sidecar.hash_alg, "sha256");

    let yaml = render_sidecar_yaml(&sidecar);
    let parsed = parse_sidecar_yaml(&yaml)?;
    assert_eq!(parsed, sidecar);
    assert_eq!(parsed.extern_attrs_hash, sidecar.extern_attrs_hash);
    assert_eq!(
        parsed.functions[0].contract_hash,
        sidecar.functions[0].contract_hash
    );

    let cache_dir = dir.join("cache");
    let saved = write_sidecar(&cache_dir, &sidecar, MAX_CACHE_BYTES)?;
    assert!(saved.starts_with(cache_dir.join("leases")));

    // Overwrite persisted lease with schema_version: 1 and 2 and verify fail-closed exit.
    let lp = lease_path_for(&cache_dir, 7, &src_path);
    for stale_ver in [1u32, 2u32] {
        let stale_yaml = yaml.replace(
            &format!("schema_version: {SIDECAR_SCHEMA_VERSION}"),
            &format!("schema_version: {stale_ver}"),
        );
        fs::write(&lp, stale_yaml).map_err(|e| e.to_string())?;
        assert!(matches!(
            load_lease_sidecar(&cache_dir, 7, &src_path),
            Err(CasError::StaleHandle(_))
        ));
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cas_same_file_multi_function_splice_and_overlap_reject() -> Result<(), String> {
    let dir = temp_dir("cas-splice");
    let src_path = dir.join("pair.sn");
    let src = "// header comment\npub fn alpha(x: U32) -> U32 ! {} { x + 1 }\n\npub fn beta(y: U32) -> U32 ! {} { y + 2 }\n";
    fs::write(&src_path, src).map_err(|e| e.to_string())?;
    let module =
        check_source(&src_path.display().to_string(), src).map_err(|e| format!("{e:?}"))?;
    let sidecar = build_sidecar(&module, src, 1);
    let cache_dir = dir.join("cache");
    let _ = write_sidecar(&cache_dir, &sidecar, MAX_CACHE_BYTES)?;

    let mut sidecars = BTreeMap::new();
    sidecars.insert(src_path.clone(), sidecar.clone());

    let ops = vec![
        PatchOp {
            target_file: src_path.clone(),
            handle: "@fn:0".to_owned(),
            expect_body_hash: sidecar.functions[0].body_hash.clone(),
            expect_sig_hash: sidecar.functions[0].sig_hash.clone(),
            expect_file_hash: sidecar.file_hash.clone(),
            start_byte: None,
            end_byte: None,
            new_content: "pub fn alpha(x: U32) -> U32 ! {} { x + 10 }".to_owned(),
        },
        PatchOp {
            target_file: src_path.clone(),
            handle: "@fn:1".to_owned(),
            expect_body_hash: sidecar.functions[1].body_hash.clone(),
            expect_sig_hash: sidecar.functions[1].sig_hash.clone(),
            expect_file_hash: sidecar.file_hash.clone(),
            start_byte: None,
            end_byte: None,
            new_content: "pub fn beta(y: U32) -> U32 ! {} { y + 20 }".to_owned(),
        },
    ];
    apply_batch_patch(&cache_dir, &sidecars, &ops).map_err(|e| format!("{e:?}"))?;
    let updated = fs::read_to_string(&src_path).map_err(|e| e.to_string())?;
    assert!(updated.starts_with("// header comment\n"));
    assert!(updated.contains("x + 10"));
    assert!(updated.contains("y + 20"));
    check_source(&src_path.display().to_string(), &updated).map_err(|e| format!("{e:?}"))?;

    // Overlapping spans must be rejected with OverlapSpan.
    let fresh_mod =
        check_source(&src_path.display().to_string(), &updated).map_err(|e| format!("{e:?}"))?;
    let fresh_sc = build_sidecar(&fresh_mod, &updated, 2);
    let mut fresh_map = BTreeMap::new();
    fresh_map.insert(src_path.clone(), fresh_sc.clone());
    let overlap_ops = vec![
        PatchOp {
            target_file: src_path.clone(),
            handle: "@fn:0".to_owned(),
            expect_body_hash: fresh_sc.functions[0].body_hash.clone(),
            expect_sig_hash: fresh_sc.functions[0].sig_hash.clone(),
            expect_file_hash: fresh_sc.file_hash.clone(),
            start_byte: Some(0),
            end_byte: Some(25),
            new_content: "a".to_owned(),
        },
        PatchOp {
            target_file: src_path.clone(),
            handle: "@fn:1".to_owned(),
            expect_body_hash: fresh_sc.functions[1].body_hash.clone(),
            expect_sig_hash: fresh_sc.functions[1].sig_hash.clone(),
            expect_file_hash: fresh_sc.file_hash.clone(),
            start_byte: Some(20),
            end_byte: Some(40),
            new_content: "b".to_owned(),
        },
    ];
    assert!(matches!(
        apply_batch_patch(&cache_dir, &fresh_map, &overlap_ops),
        Err(CasError::OverlapSpan(_))
    ));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cas_multi_file_batch_patch_and_concurrent_edit_stale_exit() -> Result<(), String> {
    let dir = temp_dir("cas-multi");
    let a_path = dir.join("a.sn");
    let b_path = dir.join("b.sn");
    let a_src = "pub fn fa(x: U32) -> U32 ! {} { x + 1 }\n";
    let b_src = "pub fn fb(y: U32) -> U32 ! {} { y + 2 }\n";
    fs::write(&a_path, a_src).map_err(|e| e.to_string())?;
    fs::write(&b_path, b_src).map_err(|e| e.to_string())?;
    let a_mod = check_source(&a_path.display().to_string(), a_src).map_err(|e| format!("{e:?}"))?;
    let b_mod = check_source(&b_path.display().to_string(), b_src).map_err(|e| format!("{e:?}"))?;
    let a_sc = build_sidecar(&a_mod, a_src, 4);
    let b_sc = build_sidecar(&b_mod, b_src, 4);
    let cache_dir = dir.join("cache");
    let _ = write_sidecar(&cache_dir, &a_sc, MAX_CACHE_BYTES)?;
    let _ = write_sidecar(&cache_dir, &b_sc, MAX_CACHE_BYTES)?;

    let mut sidecars = BTreeMap::new();
    sidecars.insert(a_path.clone(), a_sc.clone());
    sidecars.insert(b_path.clone(), b_sc.clone());

    let ops = vec![
        PatchOp {
            target_file: a_path.clone(),
            handle: "@fn:0".to_owned(),
            expect_body_hash: a_sc.functions[0].body_hash.clone(),
            expect_sig_hash: a_sc.functions[0].sig_hash.clone(),
            expect_file_hash: a_sc.file_hash.clone(),
            start_byte: None,
            end_byte: None,
            new_content: "pub fn fa(x: U32) -> U32 ! {} { x + 11 }".to_owned(),
        },
        PatchOp {
            target_file: b_path.clone(),
            handle: "@fn:0".to_owned(),
            expect_body_hash: b_sc.functions[0].body_hash.clone(),
            expect_sig_hash: b_sc.functions[0].sig_hash.clone(),
            expect_file_hash: b_sc.file_hash.clone(),
            start_byte: None,
            end_byte: None,
            new_content: "pub fn fb(y: U32) -> U32 ! {} { y + 22 }".to_owned(),
        },
    ];
    apply_batch_patch(&cache_dir, &sidecars, &ops).map_err(|e| format!("{e:?}"))?;
    assert!(
        fs::read_to_string(&a_path)
            .map_err(|e| e.to_string())?
            .contains("x + 11")
    );
    assert!(
        fs::read_to_string(&b_path)
            .map_err(|e| e.to_string())?
            .contains("y + 22")
    );

    // Concurrent edit invalidates prior sidecar.
    assert!(matches!(
        apply_batch_patch(&cache_dir, &sidecars, &ops),
        Err(CasError::StaleHandle(_))
    ));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cas_recursive_eviction_priority_and_lock_skip() -> Result<(), String> {
    let dir = temp_dir("cas-evict");
    let cache_dir = dir.join("cache");
    let ir_dir = cache_dir.join("ir");
    let leases_dir = cache_dir.join("leases");
    fs::create_dir_all(&ir_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&leases_dir).map_err(|e| e.to_string())?;

    let lock_file = cache_dir.join(".lock");
    let fresh_tmp = leases_dir.join(".1_deadbeef.yaml.tmp.9999");
    let ir_file = ir_dir.join("abc.cache");
    let lease_file = leases_dir.join("1_deadbeef.yaml");

    fs::write(&lock_file, "").map_err(|e| e.to_string())?;
    fs::write(&fresh_tmp, vec![b't'; 128]).map_err(|e| e.to_string())?;
    fs::write(&ir_file, vec![b'i'; 200]).map_err(|e| e.to_string())?;
    fs::write(&lease_file, vec![b'l'; 100]).map_err(|e| e.to_string())?;

    let evicted = enforce_cache_cap(&cache_dir, 150)?;
    assert_eq!(evicted, 1);
    assert!(!ir_file.exists(), "ir/ must evict before leases/");
    assert!(lease_file.exists(), "leases/ should stay under cap");
    assert!(lock_file.exists(), ".lock must never be evicted");
    assert!(fresh_tmp.exists(), "fresh .tmp.* must never be evicted");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cas_jsonl_span_level_k_inv_12_redaction() {
    let d = Diagnostic {
        code: "K_INV_12".to_owned(),
        file: "sec.sn".to_owned(),
        span: Span::single(3, 5),
        fn_name: "send".to_owned(),
        message: "Bad token SRX-PQC-SK1:abcd1234 in call".to_owned(),
        fix_kind: FixKind::PqcUnsafe,
        delta: "leak ghp_secret999 here".to_owned(),
    };
    let line = format_diagnostic_jsonl(&d, 2, "@fn:0", 7);
    assert!(line.contains("Bad token [REDACTED:K-INV-12] in call"));
    assert!(line.contains("leak [REDACTED:K-INV-12] here"));
    assert!(!line.contains("SRX-PQC-SK1"));
    assert!(!line.contains("abcd1234"));
    assert!(!line.contains("ghp_secret999"));
}

#[test]
fn cli_cas_patch_fails_closed_after_concurrent_edit() -> Result<(), String> {
    let dir = temp_dir("cas-cli");
    let src_path = dir.join("target.sn");
    let patch_path = dir.join("patch.sn");
    let cache_dir = dir.join("cache");
    let orig = "pub fn f(x: U32) -> U32 ! {} { x + 1 }\n";
    let modified = "pub fn f(x: U32) -> U32 ! {} { x + 999 }\n";
    fs::write(&src_path, orig).map_err(|e| e.to_string())?;
    fs::write(&patch_path, "pub fn f(x: U32) -> U32 ! {} { x + 2 }").map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let idx_out = Command::new(bin)
        .args([
            "cas-index",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--epoch",
            "5",
            &src_path.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        idx_out.status.success(),
        "cas-index failed: {}",
        String::from_utf8_lossy(&idx_out.stderr)
    );

    // Concurrent edit on disk invalidates epoch 5 lease.
    fs::write(&src_path, modified).map_err(|e| e.to_string())?;

    let patch_out = Command::new(bin)
        .args([
            "cas-patch",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--epoch",
            "5",
            "--target",
            &src_path.display().to_string(),
            "--handle",
            "@fn:0",
            "--patch-file",
            &patch_path.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        patch_out.status.code(),
        Some(2),
        "expected exit 2 on stale lease, got {:?}: {}",
        patch_out.status.code(),
        String::from_utf8_lossy(&patch_out.stderr)
    );
    let after = fs::read_to_string(&src_path).map_err(|e| e.to_string())?;
    assert_eq!(after, modified, "stale patch must not alter disk file");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase3_probes_check_and_emit_c11() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    let tc = C11Toolchain::detect();

    for probe in ["blood", "rp2350"] {
        let sn_path = manifest_dir.join(format!("../../probes/{probe}/main.sn"));
        let src = fs::read_to_string(&sn_path)
            .map_err(|e| format!("failed reading {}: {e}", sn_path.display()))?;
        let ast1 = parse_module(&sn_path.display().to_string(), &src)
            .map_err(|e| format!("{probe} parse failed: {e:?}"))?;
        let once = format_module(&ast1);
        let ast2 = parse_module(&sn_path.display().to_string(), &once)
            .map_err(|e| format!("{probe} re-parse failed: {e:?}"))?;
        let twice = format_module(&ast2);
        assert_eq!(once, twice, "{probe} formatter is not idempotent");

        let module = check_source(&sn_path.display().to_string(), &src)
            .map_err(|e| format!("{probe} check failed: {e:?}"))?;
        assert_eq!(
            module.no_trap_fns,
            module.functions.len(),
            "{probe} expected all functions annotated @no_trap"
        );
        assert!(
            module.requires_guard_fns >= 1,
            "{probe} expected at least one requires-else guard"
        );
        let artifacts =
            emit_c11(&module, probe).map_err(|e| format!("{probe} emit_c11 failed: {e:?}"))?;
        assert!(!artifacts.c_source.contains("setjmp"));
        assert!(
            artifacts
                .header_source
                .contains("#define SRX_ABI_VERSION 1u")
        );

        let dir = temp_dir(&format!("probe-{probe}"));
        let out_dir = dir.join("out");
        let abi_dir = dir.join("abi");
        write_artifacts(&artifacts, &out_dir, &abi_dir, probe)?;
        let c_path = out_dir.join(format!("{probe}.c"));
        let obj_path = out_dir.join(format!("{probe}.{}", tc.obj_ext()));
        let res = tc.compile_obj(&abi_dir, &c_path, &obj_path, false, SanMode::None, false);
        let _ = fs::remove_dir_all(&dir);
        res.map_err(|e| format!("probe '{probe}' failed strict ISO C11 compile: {e}"))?;
    }
    Ok(())
}

#[test]
fn phase3_bench_manifest_defines_30_three_arm_tasks() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let yaml = fs::read_to_string(manifest_dir.join("../../bench/llm/tasks.yaml"))
        .map_err(|e| format!("failed reading tasks.yaml: {e}"))?;
    assert!(yaml.contains("min_runs: 3"));
    assert!(yaml.contains("stdlib_index_max_tokens: 2000"));
    assert!(yaml.contains("turn_prompt_max_tokens: 4000"));
    for arm in ["raw_rust", "constrained_rust", "shulini_minimal"] {
        assert!(yaml.contains(arm), "tasks.yaml missing arm '{arm}'");
    }
    let task_count = yaml
        .lines()
        .filter(|line| line.trim_start().starts_with("- id: \"T-"))
        .count();
    assert!(task_count >= 30, "expected >= 30 tasks, got {task_count}");
    Ok(())
}

#[test]
fn v_sn_03_ten_thousand_loc_check_runs_without_smt() -> Result<(), String> {
    let mut src = String::with_capacity(200_000);
    for i in 0..2_500usize {
        src.push_str(&format!(
            "fn f{i}(x: U32) -> U32 ! {{}} {{\n    let y = x + 1\n    y\n}}\n"
        ));
    }
    assert_eq!(src.lines().count(), 10_000);

    // Warm-up run.
    let warm = check_source("bench10k.sn", &src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(warm.functions.len(), 2_500);

    // Take the best of 3 runs to avoid parallel-test scheduler preemption flakes.
    let mut best_ms = u128::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let module = check_source("bench10k.sn", &src).map_err(|e| format!("{e:?}"))?;
        let elapsed_ms = start.elapsed().as_millis();
        assert_eq!(module.functions.len(), 2_500);
        best_ms = best_ms.min(elapsed_ms);
    }

    let budget_ms: u128 = if cfg!(debug_assertions) { 5_000 } else { 100 };
    assert!(
        best_ms <= budget_ms,
        "V-SN-03 10k LOC check best of 3 took {best_ms} ms (budget {budget_ms} ms)"
    );

    // Phase E extension: 10,000 lines of @no_trap + requires ... else <err> functions.
    let mut nt_src = String::with_capacity(280_000);
    for i in 0..2_000usize {
        nt_src.push_str(&format!(
            "@no_trap\nfn nt{i}(x: U32) -> U32 ! {{}} requires x > 0 && x < 4294967295 else 1 {{\n    let y: U32 = x + 1\n    y\n}}\n"
        ));
    }
    assert_eq!(nt_src.lines().count(), 10_000);
    let nt_warm = check_source("bench10k_notrap.sn", &nt_src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(nt_warm.no_trap_fns, 2_000);
    assert_eq!(nt_warm.requires_guard_fns, 2_000);
    let mut nt_best_ms = u128::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let module = check_source("bench10k_notrap.sn", &nt_src).map_err(|e| format!("{e:?}"))?;
        let elapsed_ms = start.elapsed().as_millis();
        assert_eq!(module.functions.len(), 2_000);
        assert_eq!(module.no_trap_fns, 2_000);
        assert_eq!(module.requires_guard_fns, 2_000);
        nt_best_ms = nt_best_ms.min(elapsed_ms);
    }
    assert!(
        nt_best_ms <= budget_ms,
        "V-SN-03 10k LOC @no_trap check best of 3 took {nt_best_ms} ms (budget {budget_ms} ms)"
    );
    Ok(())
}

#[test]
fn v_sn_04_emitted_c11_passes_ubsan_and_has_zero_setjmp_symbols() -> Result<(), String> {
    let src = "\
extern fn tick() -> Unit ! {Timer}
pub fn step(x: U32) -> U32 ! {Timer} {
    tick()
    x
}
";
    let module = check_source("ubsan.sn", src).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "ubsan").map_err(|e| format!("{e:?}"))?;

    let dir = temp_dir("ubsan");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "ubsan")?;
    let c_path = out_dir.join("ubsan.c");
    let tc = C11Toolchain::detect();
    let o_path = out_dir.join(format!("ubsan.{}", tc.obj_ext()));

    if let Err(err) = tc.compile_obj(&abi_dir, &c_path, &o_path, false, SanMode::Ubsan, false) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }

    let sym_res = tc.inspect_symbols(&o_path);
    let _ = fs::remove_dir_all(&dir);
    let text = sym_res?;
    for forbidden in ["setjmp", "longjmp", "_setjmp", "_longjmp"] {
        let hit = text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|tok| tok == forbidden);
        assert!(!hit, "forbidden symbol '{forbidden}' found in ubsan object");
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct C11Toolchain {
    inner: srx_sn::cc_driver::CcToolchain,
}

impl C11Toolchain {
    fn detect() -> Self {
        let inner = srx_sn::cc_driver::CcToolchain::detect()
            .ok()
            .flatten()
            .unwrap_or_else(|| srx_sn::cc_driver::CcToolchain {
                bin: if cfg!(windows) {
                    "cl.exe".to_owned()
                } else {
                    "cc".to_owned()
                },
                driver: if cfg!(windows) {
                    srx_sn::cc_driver::CcDriver::MsvcCl
                } else {
                    srx_sn::cc_driver::CcDriver::GnuClang
                },
                c_std: srx_sn::cc_driver::CStd::C11,
            });
        Self { inner }
    }

    fn obj_ext(&self) -> &'static str {
        self.inner.obj_ext()
    }

    fn map_san(&self, san: SanMode) -> Result<SanMode, String> {
        let default = if self.inner.driver == srx_sn::cc_driver::CcDriver::MsvcCl
            || cfg!(target_os = "windows")
        {
            SanMode::None
        } else {
            san
        };
        sanitizer::selected(&self.inner, default)
    }

    fn compile_obj(
        &self,
        include_dir: &Path,
        src: &Path,
        obj: &Path,
        opt: bool,
        san: SanMode,
        repro: bool,
    ) -> Result<(), String> {
        let rel_repro =
            if repro && src.parent() == Some(include_dir) && obj.parent() == Some(include_dir) {
                match (src.file_name(), obj.file_name()) {
                    (Some(src_name), Some(obj_name)) => Some((src_name, obj_name)),
                    _ => None,
                }
            } else {
                None
            };
        let opts = srx_sn::cc_driver::CompileOpts {
            opt: if opt { "-O2" } else { "" },
            repro,
            compile_only: true,
            san: self.map_san(san)?,
            ..srx_sn::cc_driver::CompileOpts::default()
        };
        let mut cmd = if let Some((src_name, obj_name)) = rel_repro {
            let mut c = self.inner.build_command(
                &[Path::new(".")],
                &[Path::new(src_name)],
                Path::new(obj_name),
                &opts,
            )?;
            c.current_dir(include_dir);
            c
        } else {
            self.inner
                .build_command(&[include_dir], &[src], obj, &opts)?
        };
        let out = cmd
            .output()
            .map_err(|e| format!("failed spawning {}: {e}", self.inner.bin))?;
        if !out.status.success() {
            return Err(format!(
                "{} failed compiling {}:\n{}\n{}",
                self.inner.bin,
                src.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_and_link(
        &self,
        work_dir: &Path,
        include_dir: &Path,
        inputs: &[&Path],
        out_bin: &Path,
        opt: bool,
        debug: bool,
        san: SanMode,
    ) -> Result<(), String> {
        let opts = srx_sn::cc_driver::CompileOpts {
            opt: if opt { "-O2" } else { "" },
            debug,
            san: self.map_san(san)?,
            ..srx_sn::cc_driver::CompileOpts::default()
        };
        let mut cmd = self
            .inner
            .build_command(&[include_dir], inputs, out_bin, &opts)?;
        cmd.current_dir(work_dir);
        let out = cmd
            .output()
            .map_err(|e| format!("failed spawning {}: {e}", self.inner.bin))?;
        if !out.status.success() {
            return Err(format!(
                "{} failed linking {}:\n{}\n{}",
                self.inner.bin,
                out_bin.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    }

    fn inspect_symbols(&self, obj: &Path) -> Result<String, String> {
        let out = if self.inner.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
            Command::new("dumpbin")
                .args(["/NOLOGO", "/SYMBOLS"])
                .arg(obj)
                .output()
                .or_else(|_| Command::new("llvm-objdump").args(["-t"]).arg(obj).output())
        } else {
            Command::new("nm")
                .arg(obj)
                .output()
                .or_else(|_| Command::new("llvm-objdump").args(["-t"]).arg(obj).output())
        }
        .map_err(|e| format!("failed inspecting symbols on {}: {e}", obj.display()))?;
        if !out.status.success() {
            return Err(format!(
                "symbol inspector failed on {}:\n{}",
                obj.display(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

fn compile_link_and_run_c11(
    label: &str,
    sn_src: &str,
    driver_c: &str,
) -> Result<std::process::Output, String> {
    compile_link_and_run_c11_with_opts(label, sn_src, driver_c, srx_sn::c11::C11Options::default())
}

fn compile_link_and_run_c11_with_opts(
    label: &str,
    sn_src: &str,
    driver_c: &str,
    opts: srx_sn::c11::C11Options,
) -> Result<std::process::Output, String> {
    let module = check_source(&format!("{label}.sn"), sn_src)
        .map_err(|e| format!("{label} check failed: {e:?}"))?;
    let artifacts = srx_sn::c11::emit_c11_with_options(&module, label, opts)
        .map_err(|e| format!("{label} emit failed: {e:?}"))?;

    let dir = temp_dir(label);
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, label)?;

    let driver_path = out_dir.join("driver.c");
    fs::write(&driver_path, driver_c).map_err(|e| format!("failed writing driver.c: {e}"))?;

    let bin_path = out_dir.join(format!("{label}_bin{}", std::env::consts::EXE_SUFFIX));
    let c_path = out_dir.join(format!("{label}.c"));
    let tc = C11Toolchain::detect();
    if let Err(err) = tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&c_path, &driver_path],
        &bin_path,
        false,
        false,
        SanMode::Ubsan,
    ) {
        let c_dump = artifacts.c_source;
        let _ = fs::remove_dir_all(&dir);
        return Err(format!("{err}\n--- C ---\n{c_dump}"));
    }

    let run = Command::new(&bin_path)
        .output()
        .map_err(|e| format!("failed executing {label}_bin: {e}"))?;
    let _ = fs::remove_dir_all(&dir);
    Ok(run)
}

#[test]
fn emitted_c11_executes_arithmetic_control_flow_structs_and_match_under_ubsan() -> Result<(), String>
{
    let sn_src = "\
pub enum Mode {
    Idle,
    Active,
    Fault,
}

pub struct Pair {
    left: U64,
    right: U64,
}

extern fn bump() -> Bool ! {Io}

pub fn arith(acc: U64, frame: U64) -> U64 ! {} {
    let sum = acc + frame
    let diff = sum - 3
    let prod = diff * 2
    let quot = prod / 4
    let quot = quot + helper_after(10)
    quot
}

pub fn wrap_sum(a: U64, b: U64) -> U64 ! {} {
    wrap_add(a, b)
}

pub fn cmp_lt(a: U64, b: U64) -> Bool ! {} {
    a < b
}

pub fn short_and(flag: Bool) -> Bool ! {Io} {
    flag && bump()
}

pub fn short_or(flag: Bool) -> Bool ! {Io} {
    flag || bump()
}

pub fn choose(flag: Bool, a: U64, b: U64) -> U64 ! {} {
    let res = if flag {
        a + 10
    } else {
        b + 20
    }
    res
}

pub fn match_int(code: U64) -> U64 ! {} {
    match code {
        0 => 100,
        1 => 200,
        _ => 999,
    }
}

pub fn match_mode(m: U64) -> U64 ! {} {
    match m {
        Idle => 1,
        Active => 2,
        Fault => 3,
        _ => 0,
    }
}

pub fn make_and_sum(x: U64, y: U64) -> U64 ! {} {
    let p = Pair { left: x, right: y }
    sum_pair(p)
}

pub fn sum_pair(p: Pair) -> U64 ! {} {
    p.left + p.right
}

fn helper_after(v: U64) -> U64 ! {} {
    v * 3
}
";

    let ast = parse_module("exec_all.sn", sn_src).map_err(|e| format!("{e:?}"))?;
    let once = format_module(&ast);
    let ast2 = parse_module("exec_all.sn", &once).map_err(|e| format!("{e:?}"))?;
    assert_eq!(once, format_module(&ast2), "match int formatter round-trip");

    let driver_c = r#"
#include "exec_all.h"
#include <stdint.h>
#include <stdio.h>

static uint64_t g_bumps = 0u;

uint8_t bump(void) {
    g_bumps += 1u;
    return 1u;
}

int main(void) {
    /* ((10 + 5) - 3) * 2 / 4 + (10 * 3) = 6 + 30 = 36 */
    if (sn_arith(10u, 5u) != 36u) { fprintf(stderr, "arith failed\n"); return 1; }

    /* Modular U64 wrap-around without UBSan trap. */
    if (sn_wrap_sum(UINT64_MAX, 1u) != 0u) { fprintf(stderr, "wrap_add failed\n"); return 2; }
    if (sn_wrap_sum(UINT64_MAX, 5u) != 4u) { fprintf(stderr, "wrap_add 5 failed\n"); return 3; }

    if (sn_cmp_lt(2u, 5u) != 1u || sn_cmp_lt(5u, 2u) != 0u) {
        fprintf(stderr, "cmp_lt failed\n"); return 4;
    }

    /* Short-circuit && and || must not invoke bump() when decided by LHS. */
    g_bumps = 0u;
    if (sn_short_and(0u) != 0u || g_bumps != 0u) { fprintf(stderr, "short_and false\n"); return 5; }
    if (sn_short_and(1u) != 1u || g_bumps != 1u) { fprintf(stderr, "short_and true\n"); return 6; }
    g_bumps = 0u;
    if (sn_short_or(1u) != 1u || g_bumps != 0u) { fprintf(stderr, "short_or true\n"); return 7; }
    if (sn_short_or(0u) != 1u || g_bumps != 1u) { fprintf(stderr, "short_or false\n"); return 8; }

    if (sn_choose(1u, 5u, 7u) != 15u || sn_choose(0u, 5u, 7u) != 27u) {
        fprintf(stderr, "choose failed\n"); return 9;
    }

    if (sn_match_int(0u) != 100u || sn_match_int(1u) != 200u || sn_match_int(42u) != 999u) {
        fprintf(stderr, "match_int failed\n"); return 10;
    }

    if (sn_match_mode(SRX_MODE_IDLE) != 1u
        || sn_match_mode(SRX_MODE_ACTIVE) != 2u
        || sn_match_mode(SRX_MODE_FAULT) != 3u
        || sn_match_mode(99u) != 0u) {
        fprintf(stderr, "match_mode failed\n"); return 11;
    }

    if (sn_make_and_sum(19u, 23u) != 42u) {
        fprintf(stderr, "make_and_sum failed\n"); return 12;
    }
    srx_Pair_t pair = { 100u, 234u };
    if (sn_sum_pair(pair) != 334u) {
        fprintf(stderr, "sum_pair ABI failed\n"); return 13;
    }
    return 0;
}
"#;

    let run = compile_link_and_run_c11("exec_all", sn_src, driver_c)?;
    assert!(
        run.status.success(),
        "exec_all binary failed ({:?}): stderr={}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[ignore = "runs the full 10-second POSIX smoke probe; sanitizer CI runs it explicitly"]
fn pi_zero_echo_probe_executes_host_smoke() -> Result<(), String> {
    let run = compile_link_and_run_c11(
        "echo",
        include_str!("../../../probes/pizero/echo.sn"),
        include_str!("../../../probes/pizero/driver.c"),
    )?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && run.stderr.is_empty(),
        "Pi Zero host smoke failed ({:?}): stdout={stdout} stderr={}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    for expected in ["mode=host_smoke", "samples=300", "status=SMOKE"] {
        assert!(stdout.lines().any(|line| line == expected), "{stdout}");
    }
    print!("{stdout}");
    Ok(())
}

#[test]
fn phase3_probes_link_and_execute_with_mock_externs_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let tc = C11Toolchain::detect();

    // Blood probe: emit blood.c/blood.h and verify bit-for-bit parity with baseline.c via bench_driver.c.
    let blood_sn = fs::read_to_string(manifest_dir.join("../../probes/blood/main.sn"))
        .map_err(|e| format!("failed reading blood probe: {e}"))?;
    let blood_mod =
        check_source("blood.sn", &blood_sn).map_err(|e| format!("blood check failed: {e:?}"))?;
    let blood_art =
        emit_c11(&blood_mod, "blood").map_err(|e| format!("blood emit failed: {e:?}"))?;
    let blood_dir = temp_dir("blood-parity");
    let blood_out = blood_dir.join("out");
    let blood_abi = blood_dir.join("abi");
    write_artifacts(&blood_art, &blood_out, &blood_abi, "blood")?;
    let baseline_src = fs::read_to_string(manifest_dir.join("../../probes/blood/baseline.c"))
        .map_err(|e| format!("failed reading baseline.c: {e}"))?;
    let driver_src = fs::read_to_string(manifest_dir.join("../../probes/blood/bench_driver.c"))
        .map_err(|e| format!("failed reading bench_driver.c: {e}"))?;
    let baseline_path = blood_out.join("baseline.c");
    let driver_path = blood_out.join("bench_driver.c");
    let blood_c_path = blood_out.join("blood.c");
    fs::write(&baseline_path, baseline_src).map_err(|e| e.to_string())?;
    fs::write(
        &driver_path,
        format!("#define SRX_BENCH_ITERS 8u\n#define SRX_BENCH_ROUNDS 1000u\n{driver_src}"),
    )
    .map_err(|e| e.to_string())?;
    let blood_bin = blood_out.join(if cfg!(windows) {
        "blood_parity.exe"
    } else {
        "blood_parity"
    });
    tc.compile_and_link(
        &blood_out,
        &blood_abi,
        &[&blood_c_path, &baseline_path, &driver_path],
        &blood_bin,
        false,
        false,
        SanMode::Ubsan,
    )?;
    let blood_run = Command::new(&blood_bin)
        .output()
        .map_err(|e| format!("failed running blood_parity: {e}"))?;
    let _ = fs::remove_dir_all(&blood_dir);
    assert!(
        blood_run.status.success(),
        "blood_parity failed ({:?}): stdout={} stderr={}",
        blood_run.status.code(),
        String::from_utf8_lossy(&blood_run.stdout),
        String::from_utf8_lossy(&blood_run.stderr)
    );
    let blood_stdout = String::from_utf8_lossy(&blood_run.stdout);
    assert!(
        blood_stdout.contains("blood_parity ok"),
        "unexpected blood_parity stdout: {blood_stdout}"
    );

    // RP2350 probe: check under MCU_RP2350 and test looping core1_drain (early-stop + limit-stop).
    let rp_sn = fs::read_to_string(manifest_dir.join("../../probes/rp2350/main.sn"))
        .map_err(|e| format!("failed reading rp2350 probe: {e}"))?;
    let rp_mcu_mod = srx_sn::check_source_with_profile(
        "rp2350.sn",
        &rp_sn,
        srx_sn::ir::TargetProfile::MCU_RP2350,
    )
    .map_err(|e| format!("rp2350 MCU_RP2350 check failed: {e:?}"))?;
    let rp_driver = r#"
#include "rp2350_exec.h"
#include <stdint.h>
#include <stdio.h>

static uint64_t g_queue[16];
static size_t g_head = 0u;
static size_t g_tail = 0u;
static uint32_t g_wfe = 0u;

uint64_t spsc_pop(void) {
    if (g_tail >= g_head) { return 0u; }
    return g_queue[g_tail++];
}
uint8_t spsc_push(uint32_t seq, uint64_t payload) {
    (void)seq;
    if (g_head >= 16u) { return 0u; }
    g_queue[g_head++] = payload;
    return 1u;
}
void wfe_tick(void) { g_wfe += 1u; }

int main(void) {
    if (!sn_core0_step(1u, 11u)) {
        fprintf(stderr, "core0_step first push failed\n");
        return 1;
    }
    if (sn_core1_drain(0u) != 0u || g_tail != 0u) {
        fprintf(stderr, "core1_drain zero-limit guard did not short-circuit\n");
        return 6;
    }
    if (!sn_core0_step(2u, 22u) || !sn_core0_step(3u, 33u)) {
        fprintf(stderr, "core0_step push failed\n");
        return 1;
    }
    if (g_wfe != 3u) {
        fprintf(stderr, "wfe count mismatch: %u\n", g_wfe);
        return 2;
    }
    if (sn_core1_drain(10u) != 3u) {
        fprintf(stderr, "core1_drain early-stop mismatch\n");
        return 3;
    }
    g_head = 0u;
    g_tail = 0u;
    if (!sn_core0_step(4u, 44u) || !sn_core0_step(5u, 55u) || !sn_core0_step(6u, 66u)) {
        fprintf(stderr, "second batch push failed\n");
        return 4;
    }
    if (sn_core1_drain(2u) != 2u) {
        fprintf(stderr, "core1_drain limit-stop mismatch\n");
        return 5;
    }
    return 0;
}
"#;
    let rp_run = compile_link_and_run_c11("rp2350_exec", &rp_sn, rp_driver)?;
    assert!(
        rp_run.status.success(),
        "rp2350_exec failed ({:?}): {}",
        rp_run.status.code(),
        String::from_utf8_lossy(&rp_run.stderr)
    );

    // End-to-end RP2350 --trap-sink=platform linkage with sn_trap_rp2350.c under ISO C11 + UBSan.
    let plat_art = c11::emit_c11_with_options(
        &rp_mcu_mod,
        "rp2350_plat",
        c11::C11Options {
            target_profile: srx_sn::ir::TargetProfile::MCU_RP2350,
            trap_sink: c11::TrapSink::Platform,
            ..c11::C11Options::default()
        },
    )
    .map_err(|e| format!("rp2350 platform emit failed: {e:?}"))?;
    let parsed_map = c11::parse_source_map_v2_yaml(&plat_art.source_map_yaml)?;
    assert_eq!(parsed_map.schema_version, 2);
    assert_eq!(parsed_map.profile, "rp2350");
    assert_eq!(parsed_map.trap_sink, "platform");
    assert!(
        !parsed_map.trap_sites.is_empty(),
        "expected platform trap sites for RP2350 state machine"
    );

    let plat_dir = temp_dir("rp2350-platform-link");
    let plat_out = plat_dir.join("out");
    let plat_abi = plat_dir.join("abi");
    write_artifacts(&plat_art, &plat_out, &plat_abi, "rp2350_plat")?;
    let plat_c = plat_out.join("rp2350_plat.c");
    let shim_c = manifest_dir.join("../../probes/rp2350/sn_trap_rp2350.c");
    let plat_driver_path = plat_out.join("plat_driver.c");
    let plat_driver_src = r#"
#include "rp2350_plat.h"
#include <stdint.h>
#include <stdio.h>

#ifdef __cplusplus
extern "C" {
#endif
int sn_trap_read_and_clear_boot_record(
    uint32_t watchdog_reason,
    uint32_t *out_fault_kind_word,
    uint32_t *out_site_id);
#ifdef __cplusplus
}
#endif

static uint64_t g_queue[16];
static size_t g_head = 0u;
static size_t g_tail = 0u;
static uint32_t g_wfe = 0u;

uint64_t spsc_pop(void) {
    if (g_tail >= g_head) { return 0u; }
    return g_queue[g_tail++];
}
uint8_t spsc_push(uint32_t seq, uint64_t payload) {
    (void)seq;
    if (g_head >= 16u) { return 0u; }
    g_queue[g_head++] = payload;
    return 1u;
}
void wfe_tick(void) { g_wfe += 1u; }

int main(void) {
    uint32_t fw = 0u;
    uint32_t sid = 0u;
    if (!sn_core0_step(1u, 11u) || !sn_core0_step(2u, 22u) || !sn_core0_step(3u, 33u)) {
        fprintf(stderr, "platform core0_step push failed\n");
        return 1;
    }
    if (g_wfe != 3u) {
        fprintf(stderr, "platform wfe count mismatch: %u\n", g_wfe);
        return 2;
    }
    if (sn_core1_drain(0u) != 0u || g_tail != 0u) {
        fprintf(stderr, "platform core1_drain zero-limit guard did not short-circuit\n");
        return 3;
    }
    if (sn_core1_drain(10u) != 3u) {
        fprintf(stderr, "platform core1_drain drain mismatch\n");
        return 4;
    }
    if (sn_trap_read_and_clear_boot_record(1u, &fw, &sid) != 0) {
        fprintf(stderr, "unexpected trap record: fw=0x%08X sid=0x%08X\n", fw, sid);
        return 5;
    }
    return 0;
}
"#;
    fs::write(&plat_driver_path, plat_driver_src).map_err(|e| e.to_string())?;
    let plat_bin = plat_out.join(if cfg!(windows) {
        "rp2350_plat_exec.exe"
    } else {
        "rp2350_plat_exec"
    });
    let plat_extra: &[&str] = if tc.inner.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        &["/experimental:c11atomics"]
    } else {
        &[]
    };
    let plat_opts = srx_sn::cc_driver::CompileOpts {
        san: tc.map_san(SanMode::Ubsan)?,
        extra_flags: plat_extra,
        defines: &["SN_TRAP_HOST_MOCK=1"],
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut plat_cmd = tc.inner.build_command(
        &[plat_abi.as_path()],
        &[
            plat_c.as_path(),
            shim_c.as_path(),
            plat_driver_path.as_path(),
        ],
        &plat_bin,
        &plat_opts,
    )?;
    plat_cmd.current_dir(&plat_out);
    let plat_cc = plat_cmd
        .output()
        .map_err(|e| format!("failed spawning {}: {e}", tc.inner.bin))?;
    if !plat_cc.status.success() {
        let _ = fs::remove_dir_all(&plat_dir);
        return Err(format!(
            "rp2350_plat compile/link failed:\n{}\n{}",
            String::from_utf8_lossy(&plat_cc.stdout),
            String::from_utf8_lossy(&plat_cc.stderr)
        ));
    }
    let plat_run = Command::new(&plat_bin)
        .output()
        .map_err(|e| format!("failed running rp2350_plat_exec: {e}"))?;
    let _ = fs::remove_dir_all(&plat_dir);
    assert!(
        plat_run.status.success(),
        "rp2350_plat_exec failed ({:?}): {}",
        plat_run.status.code(),
        String::from_utf8_lossy(&plat_run.stderr)
    );

    Ok(())
}

#[test]
#[cfg(unix)]
#[ignore = "run with the ISO C11 sanitizer matrix"]
fn rp2350_emitted_probe_uses_spsc_across_threads() -> Result<(), String> {
    let dir = temp_dir("rp2350-threads");
    let run = (|| {
        let name = "rp2350_threads";
        let source = include_str!("../../../probes/rp2350/main.sn");
        let module = check_source("rp2350.sn", source).map_err(|e| format!("{e:?}"))?;
        let artifacts = emit_c11(&module, name).map_err(|e| format!("{e:?}"))?;
        let abi = dir.join("abi");
        write_artifacts(&artifacts, &dir, &abi, name)?;

        let tc = C11Toolchain::detect();
        let options = srx_sn::cc_driver::CompileOpts {
            opt: "-O1",
            debug: true,
            san: tc.map_san(SanMode::Ubsan)?,
            extra_flags: &["-pthread"],
            ..srx_sn::cc_driver::CompileOpts::default()
        };
        let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sanitizer/spsc_threads.c");
        let binary = dir.join(name);
        let build = tc
            .inner
            .build_command(
                &[&abi],
                &[&dir.join("rp2350_threads.c"), &harness],
                &binary,
                &options,
            )?
            .output()
            .map_err(|e| format!("compile SPSC harness: {e}"))?;
        if !build.status.success() {
            return Err(format!(
                "compile SPSC harness: {}",
                String::from_utf8_lossy(&build.stderr)
            ));
        }
        let run = Command::new(&binary)
            .output()
            .map_err(|e| format!("run SPSC harness: {e}"))?;
        if !run.status.success() {
            return Err(format!(
                "SPSC harness failed ({}): {}",
                run.status,
                String::from_utf8_lossy(&run.stderr)
            ));
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&dir);
    run
}

#[test]
fn wave1_lint_rules_sn_checks_emits_and_matches_tracked_abi_header() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let rules_path = manifest_dir.join("../../wave1/lint/rules.sn");
    let tracked_h_path = manifest_dir.join("../../wave1/lint/abi/rules.h");
    let runtime_c_path = manifest_dir.join("../../wave1/lint/runtime.c");

    let src = fs::read_to_string(&rules_path)
        .map_err(|e| format!("failed reading wave1/lint/rules.sn: {e}"))?;
    let ast = parse_module("rules.sn", &src).map_err(|e| format!("parse failed: {e:?}"))?;
    let once = format_module(&ast);
    assert_eq!(
        once, src,
        "wave1/lint/rules.sn is not canonically formatted"
    );
    let ast2 = parse_module("rules.sn", &once).map_err(|e| format!("reparse failed: {e:?}"))?;
    assert_eq!(once, format_module(&ast2), "formatter not idempotent");

    let module = check_source("rules.sn", &src).map_err(|e| format!("check failed: {e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave1/lint/rules.sn expected all functions annotated @no_trap"
    );
    let artifacts = emit_c11(&module, "rules").map_err(|e| format!("emit_c11 failed: {e:?}"))?;
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(
        artifacts
            .header_source
            .contains("#define SRX_ABI_VERSION 1u")
    );

    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("failed reading tracked rules.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, tracked_h,
        "tracked wave1/lint/abi/rules.h drifted from emit_c11 output"
    );

    let dir = temp_dir("wave1-lint");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "rules")?;

    let bin_path = out_dir.join(format!("srx-lint-sn{}", std::env::consts::EXE_SUFFIX));
    let rules_c = out_dir.join("rules.c");
    let tc = C11Toolchain::detect();
    if let Err(err) = tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&rules_c, &runtime_c_path],
        &bin_path,
        false,
        false,
        SanMode::Ubsan,
    ) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }

    let help = Command::new(&bin_path)
        .arg("--help")
        .output()
        .map_err(|e| format!("failed running --help: {e}"))?;
    let version = Command::new(&bin_path)
        .arg("--version")
        .output()
        .map_err(|e| format!("failed running --version: {e}"))?;

    let sample_md = out_dir.join("sample.md");
    fs::write(&sample_md, "We don't utilize compiling tools.\n")
        .map_err(|e| format!("failed writing sample.md: {e}"))?;
    let lint_json = Command::new(&bin_path)
        .args(["--json"])
        .arg(&sample_md)
        .output()
        .map_err(|e| format!("failed running --json: {e}"))?;
    let _ = fs::remove_dir_all(&dir);

    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("srx-lint"));
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("srx-lint "));
    assert_eq!(lint_json.status.code(), Some(1));
    let json_text = String::from_utf8_lossy(&lint_json.stdout);
    assert!(json_text.contains("\"rule_id\": \"STE-001\""));
    assert!(json_text.contains("\"rule_id\": \"STE-002\""));
    assert!(json_text.contains("\"rule_id\": \"STE-003\""));
    Ok(())
}

#[test]
fn wave1_proto_sn_checks_emits_matches_abi_and_executes_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let proto_path = manifest_dir.join("../../wave1/proto/proto.sn");
    let tracked_h_path = manifest_dir.join("../../wave1/proto/abi/proto.h");
    let runner_c_path = manifest_dir.join("../../wave1/proto/parity_runner.c");

    let src = fs::read_to_string(&proto_path)
        .map_err(|e| format!("failed reading wave1/proto/proto.sn: {e}"))?;
    let ast = parse_module("proto.sn", &src).map_err(|e| format!("parse failed: {e:?}"))?;
    let once = format_module(&ast);
    assert_eq!(
        once, src,
        "wave1/proto/proto.sn is not canonically formatted"
    );
    let ast2 = parse_module("proto.sn", &once).map_err(|e| format!("reparse failed: {e:?}"))?;
    assert_eq!(once, format_module(&ast2), "formatter not idempotent");

    let module = check_source("proto.sn", &src).map_err(|e| format!("check failed: {e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave1/proto/proto.sn expected all functions annotated @no_trap"
    );
    assert!(
        module.requires_guard_fns >= 1,
        "wave1/proto/proto.sn expected at least one requires-else guard"
    );
    let artifacts = emit_c11(&module, "proto").map_err(|e| format!("emit_c11 failed: {e:?}"))?;
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(
        artifacts
            .header_source
            .contains("#define SRX_ABI_VERSION 1u")
    );

    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("failed reading tracked proto.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, tracked_h,
        "tracked wave1/proto/abi/proto.h drifted from emit_c11 output"
    );

    let dir = temp_dir("wave1-proto");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "proto")?;

    let bin_path = out_dir.join(format!("proto_parity{}", std::env::consts::EXE_SUFFIX));
    let proto_c = out_dir.join("proto.c");
    let tc = C11Toolchain::detect();
    if let Err(err) = tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&proto_c, &runner_c_path],
        &bin_path,
        false,
        false,
        SanMode::Ubsan,
    ) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }

    let run = Command::new(&bin_path)
        .output()
        .map_err(|e| format!("failed running proto_parity: {e}"))?;
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "proto_parity failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

#[test]
fn wave3_runtime_sn_checks_emits_matches_abi_and_executes_under_asan_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let rt_path = manifest_dir.join("../../wave3/runtime/runtime.sn");
    let tracked_h_path = manifest_dir.join("../../wave3/runtime/abi/runtime.h");
    let harness_c_path = manifest_dir.join("../../wave3/runtime/runtime_harness.c");

    let src = fs::read_to_string(&rt_path)
        .map_err(|e| format!("failed reading wave3/runtime/runtime.sn: {e}"))?;
    let ast = parse_module("runtime.sn", &src).map_err(|e| format!("parse failed: {e:?}"))?;
    let once = format_module(&ast);
    assert_eq!(
        once, src,
        "wave3/runtime/runtime.sn is not canonically formatted"
    );
    let ast2 = parse_module("runtime.sn", &once).map_err(|e| format!("reparse failed: {e:?}"))?;
    assert_eq!(once, format_module(&ast2), "formatter not idempotent");

    let module = check_source("runtime.sn", &src).map_err(|e| format!("check failed: {e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave3/runtime/runtime.sn expected all functions annotated @no_trap"
    );
    assert!(
        module.requires_guard_fns >= 1,
        "wave3/runtime/runtime.sn expected at least one requires-else guard"
    );
    let artifacts = emit_c11(&module, "runtime").map_err(|e| format!("emit_c11 failed: {e:?}"))?;
    assert!(
        artifacts
            .c_source
            .contains("typedef struct Frame_rt_slot_cancel_step")
    );
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(!artifacts.c_source.contains("longjmp"));
    assert!(
        artifacts
            .header_source
            .contains("#define SRX_ABI_VERSION 1u")
    );

    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("failed reading tracked runtime.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, tracked_h,
        "tracked wave3/runtime/abi/runtime.h drifted from emit_c11 output"
    );

    let dir = temp_dir("wave3-runtime");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "runtime")?;

    let bin_path = out_dir.join(format!("runtime_parity{}", std::env::consts::EXE_SUFFIX));
    let runtime_c = out_dir.join("runtime.c");
    let tc = C11Toolchain::detect();
    if let Err(err) = tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&runtime_c, &harness_c_path],
        &bin_path,
        false,
        false,
        SanMode::AsanUbsan,
    ) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }

    let run = Command::new(&bin_path)
        .output()
        .map_err(|e| format!("failed running runtime_parity: {e}"))?;
    let _ = fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "runtime_parity failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        stdout.contains("cancels=10000"),
        "unexpected runtime_parity output: {stdout}"
    );
    Ok(())
}

#[test]
fn formatter_preserves_precedence_struct_lit_in_if_and_executes_unary_rem_under_ubsan()
-> Result<(), String> {
    let raw_src = "\
pub enum Mode {
    Idle,
    Active,
}

pub struct Pair {
    a: U64,
    b: U64,
}

pub fn mul_add(a: U64, b: U64, c: U64) -> U64 ! {} {
    (a + b) * c
}

pub fn sub_sub(a: U64, b: U64, c: U64) -> U64 ! {} {
    a - (b - c)
}

pub fn sub_add(a: U64, b: U64, c: U64) -> U64 ! {} {
    a - (b + c)
}

pub fn div_mul(a: U64, b: U64, c: U64) -> U64 ! {} {
    a / (b * c)
}

pub fn or_and(a: Bool, b: Bool, c: Bool) -> Bool ! {} {
    (a || b) && c
}

pub fn not_and(a: Bool, b: Bool) -> Bool ! {} {
    !(a && b)
}

pub fn rem_op(x: U64, y: U64) -> U64 ! {} {
    x % y
}

pub fn neg_add(x: I64, y: I64) -> I64 ! {} {
    -x + y
}

pub fn is_active(mode: U64) -> Bool ! {} {
    if mode == Active {
        true
    } else {
        false
    }
}

pub fn check_pair(p: Pair) -> Bool ! {} {
    (p.a + p.b) == 3
}

pub fn if_with_struct_lit() -> U64 ! {} {
    if check_pair(Pair { a: 1, b: 2 }) {
        77
    } else {
        0
    }
}
";

    // Re-parse strictly through the canonical formatter output.
    let ast1 = parse_module("prec.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    assert!(formatted.contains("(a + b) * c"));
    assert!(formatted.contains("a - (b - c)"));
    assert!(formatted.contains("a - (b + c)"));
    assert!(formatted.contains("a / (b * c)"));
    assert!(formatted.contains("(a || b) && c"));
    assert!(formatted.contains("!(a && b)"));
    assert!(formatted.contains("x % y"));
    let ast2 = parse_module("prec.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");

    let driver_c = r#"
#include "prec_exec.h"
#include <stdio.h>

int main(void) {
    if (sn_mul_add(2u, 3u, 4u) != 20u) { fprintf(stderr, "mul_add\n"); return 1; }
    if (sn_sub_sub(10u, 4u, 1u) != 7u) { fprintf(stderr, "sub_sub\n"); return 2; }
    if (sn_sub_add(10u, 4u, 1u) != 5u) { fprintf(stderr, "sub_add\n"); return 3; }
    if (sn_div_mul(24u, 2u, 3u) != 4u) { fprintf(stderr, "div_mul\n"); return 4; }
    if (sn_or_and(0u, 1u, 0u) != 0u || sn_or_and(1u, 0u, 1u) != 1u) {
        fprintf(stderr, "or_and\n"); return 5;
    }
    if (sn_not_and(1u, 0u) != 1u || sn_not_and(1u, 1u) != 0u) {
        fprintf(stderr, "not_and\n"); return 6;
    }
    if (sn_rem_op(17u, 5u) != 2u) { fprintf(stderr, "rem_op\n"); return 7; }
    if (sn_neg_add(5, 5) != 0) { fprintf(stderr, "neg_add\n"); return 8; }
    if (sn_is_active(SRX_MODE_ACTIVE) != 1u || sn_is_active(SRX_MODE_IDLE) != 0u) {
        fprintf(stderr, "is_active\n"); return 9;
    }
    if (sn_if_with_struct_lit() != 77u) { fprintf(stderr, "if_with_struct_lit\n"); return 10; }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("prec_exec", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "prec_exec failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    // SN-INV-01 rejects unary operator on Secret<T>.
    let bad_secret = "pub fn bad(k: Secret<Bytes>) -> Bool ! {} {\n    !k\n}\n";
    let Err(errs) = check_source("bad_secret.sn", bad_secret) else {
        return Err("expected SN_INV_01 error on !k".to_owned());
    };
    assert!(errs.iter().any(|d| d.code == "SN_INV_01"));
    Ok(())
}

#[test]
fn g7_source_map_resolves_c_trap_and_scrubs_secrets() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = "\
pub fn div_or_trap(a: U64, b: U64) -> U64 ! {} {
    a / b
}

pub fn ok_add(a: U64, b: U64) -> U64 ! {} {
    a + b
}
";
    let module = check_source("trap_mod.sn", src).map_err(|e| format!("check failed: {e:?}"))?;
    let artifacts = emit_c11(&module, "trap_mod").map_err(|e| format!("emit_c11 failed: {e:?}"))?;

    let entries = c11::parse_source_map_yaml(&artifacts.source_map_yaml)?;
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        assert!(entry.c_start_line >= 1);
        assert!(entry.c_start_line <= entry.c_end_line);
        assert!(!entry.body_hash.is_empty());
    }

    let by_sym = c11::lookup_trap_by_c_symbol(&artifacts.source_map_yaml, "sn_div_or_trap")?;
    let by_prefixed = c11::lookup_trap_by_c_symbol(&artifacts.source_map_yaml, "_sn_div_or_trap")?;
    let by_fn = c11::lookup_trap_by_c_symbol(&artifacts.source_map_yaml, "div_or_trap")?;
    assert_eq!(by_sym, by_prefixed);
    assert_eq!(by_sym, by_fn);
    assert_eq!(by_sym.file, "trap_mod.sn");
    assert_eq!(by_sym.fn_path, "div_or_trap");
    assert_eq!(
        c11::lookup_trap_by_c_line(&artifacts.source_map_yaml, by_sym.c_start_line)?,
        by_sym
    );
    assert_eq!(
        c11::lookup_trap_by_c_line(&artifacts.source_map_yaml, by_sym.c_end_line)?,
        by_sym
    );
    assert!(c11::lookup_trap_by_c_line(&artifacts.source_map_yaml, u32::MAX).is_err());

    let dir = temp_dir("g7-trap");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "trap_mod")?;
    let map_path = out_dir.join("trap_mod.map.yaml");
    let driver_path = out_dir.join("driver.c");
    let bin_path = out_dir.join(format!("trap_bin{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &driver_path,
        "#include \"trap_mod.h\"\nint main(void) { return (int)sn_div_or_trap(10u, 0u); }\n",
    )
    .map_err(|e| format!("failed writing trap driver: {e}"))?;

    let trap_c = out_dir.join("trap_mod.c");
    let tc = C11Toolchain::detect();
    tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&trap_c, &driver_path],
        &bin_path,
        false,
        true,
        SanMode::None,
    )?;

    let trap_run = Command::new(&bin_path)
        .output()
        .map_err(|e| format!("failed running trap_bin: {e}"))?;
    assert!(
        !trap_run.status.success(),
        "expected divide-by-zero trap to abort"
    );

    let sn_bin = env!("CARGO_BIN_EXE_srx-sn");
    let expected = c11::format_trap_report(&by_sym)?;
    for flag in ["--symbol", "--line"] {
        let arg_val = if flag == "--symbol" {
            "sn_div_or_trap".to_owned()
        } else {
            by_sym.c_start_line.to_string()
        };
        let out = Command::new(sn_bin)
            .args(["map-trap", "--map"])
            .arg(&map_path)
            .args([flag, &arg_val])
            .output()
            .map_err(|e| format!("failed running srx-sn map-trap: {e}"))?;
        assert!(
            out.status.success(),
            "map-trap {flag} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }

    let _ = fs::remove_dir_all(&dir);

    for (rel, crate_name) in [
        ("wave1/lint/rules.sn", "rules"),
        ("wave1/proto/proto.sn", "proto"),
        ("wave3/runtime/runtime.sn", "runtime"),
    ] {
        let wsrc = fs::read_to_string(manifest_dir.join("../..").join(rel))
            .map_err(|e| format!("failed reading {rel}: {e}"))?;
        let wmod = check_source(rel, &wsrc).map_err(|e| format!("check {rel} failed: {e:?}"))?;
        let wart = emit_c11(&wmod, crate_name).map_err(|e| format!("emit {rel} failed: {e:?}"))?;
        c11::scrub_source_map_for_diagnostics(&wart.source_map_yaml)?;
    }

    for leaked in [
        "file: \"SRX-PQC-SK1:canary\"",
        "fn_path: \"SRX-PQC-WRAP1:canary\"",
        "body_hash: \"ghp_123456\"",
    ] {
        assert!(
            c11::scrub_source_map_for_diagnostics(leaked).is_err(),
            "expected K-INV-12 scrub to reject '{leaked}'"
        );
    }
    Ok(())
}

#[test]
fn wave4_stage2_bootstrap_fixed_point_and_lex_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let lexer_sn = manifest_dir.join("../../wave4/stage2/lexer.sn");
    let tracked_h_path = manifest_dir.join("../../wave4/stage2/abi/lexer.h");
    let driver_c = manifest_dir.join("../../wave4/stage2/stage2_driver.c");

    let src = fs::read_to_string(&lexer_sn)
        .map_err(|e| format!("failed reading wave4/stage2/lexer.sn: {e}"))?;
    let ast = parse_module("lexer.sn", &src).map_err(|e| format!("parse failed: {e:?}"))?;
    let once = format_module(&ast);
    assert_eq!(
        once, src,
        "wave4/stage2/lexer.sn is not canonically formatted"
    );
    let ast2 = parse_module("lexer.sn", &once).map_err(|e| format!("reparse failed: {e:?}"))?;
    assert_eq!(once, format_module(&ast2), "formatter not idempotent");

    let module = check_source("lexer.sn", &src).map_err(|e| format!("check failed: {e:?}"))?;
    let artifacts = emit_c11(&module, "lexer").map_err(|e| format!("emit_c11 failed: {e:?}"))?;
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(!artifacts.c_source.contains("longjmp"));
    assert!(
        artifacts
            .header_source
            .contains("#define SRX_ABI_VERSION 1u")
    );

    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("failed reading tracked lexer.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, tracked_h,
        "tracked wave4/stage2/abi/lexer.h drifted from emit_c11 output"
    );

    let dir = temp_dir("wave4-stage2");
    let s2a_dir = dir.join("stage2a");
    let s2a_abi = s2a_dir.join("abi");
    let s2b_dir = dir.join("stage2b");
    let s2c_dir = dir.join("stage2c");
    fs::create_dir_all(&s2b_dir).map_err(|e| format!("mkdir stage2b: {e}"))?;
    fs::create_dir_all(&s2c_dir).map_err(|e| format!("mkdir stage2c: {e}"))?;
    write_artifacts(&artifacts, &s2a_dir, &s2a_abi, "lexer")?;

    let tc = C11Toolchain::detect();
    let obj_name = format!("lexer.{}", tc.obj_ext());
    let s2a_bin = s2a_dir.join(format!("stage2a{}", std::env::consts::EXE_SUFFIX));
    let s2a_c = s2a_dir.join("lexer.c");
    if let Err(err) = tc.compile_and_link(
        &s2a_dir,
        &s2a_abi,
        &[&s2a_c, &driver_c],
        &s2a_bin,
        true,
        false,
        SanMode::Ubsan,
    ) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }

    let st = Command::new(&s2a_bin)
        .arg("--self-test")
        .output()
        .map_err(|e| format!("failed running stage2a --self-test: {e}"))?;
    assert!(
        st.status.success(),
        "stage2a --self-test failed: {}",
        String::from_utf8_lossy(&st.stderr)
    );

    let corpus = [
        "probes/blood/main.sn",
        "probes/rp2350/main.sn",
        "wave1/lint/rules.sn",
        "wave1/proto/proto.sn",
        "wave3/runtime/runtime.sn",
        "wave4/stage2/lexer.sn",
        "wave4/stage2/parser.sn",
        "wave4/stage2/checker.sn",
        "wave4/stage2/emitter.sn",
        "wave4/stage2/cas.sn",
    ];
    for rel in corpus {
        let full = manifest_dir.join("../..").join(rel);
        let text = fs::read_to_string(&full).map_err(|e| format!("read {rel}: {e}"))?;
        let rust_count = srx_sn::frontend::lex_token_count(rel, &text)
            .map_err(|e| format!("rust lex {rel}: {e:?}"))?;
        let out = Command::new(&s2a_bin)
            .arg("--lex")
            .arg(&full)
            .output()
            .map_err(|e| format!("stage2a --lex {rel}: {e}"))?;
        assert!(
            out.status.success(),
            "stage2a --lex {rel} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let s2_count = stdout
            .lines()
            .find_map(|l| l.strip_prefix("token_count: "))
            .and_then(|v| v.trim().parse::<usize>().ok())
            .ok_or_else(|| format!("missing token_count for {rel}: {stdout}"))?;
        assert_eq!(s2_count, rust_count, "token_count mismatch on {rel}");
    }

    // Verify all 16 bitwise and compound assignment operators match Stage 1 token counts.
    let ops_fixture = dir.join("all_ops.sn");
    let ops_src = "\
pub fn all_ops(a: U64, b: U64) -> U64 ! {} {
    let x = (a & b) | (a ^ (~b))
    x = (x << 1) >> 1
    x += 1
    x -= 1
    x *= 2
    x /= 2
    x %= 7
    x &= 15
    x |= 3
    x ^= 5
    x <<= 2
    x >>= 1
    let mask = 0xFF_00 | 0b1010_0101 | 0o755
    let big = 1_000_000
    for i in 0x0..0x10 {
        x += i
    }
    x + mask + big
}
";
    fs::write(&ops_fixture, ops_src).map_err(|e| format!("write all_ops.sn: {e}"))?;
    let rust_ops_count = srx_sn::frontend::lex_token_count("all_ops.sn", ops_src)
        .map_err(|e| format!("rust lex all_ops.sn: {e:?}"))?;
    let ops_out = Command::new(&s2a_bin)
        .arg("--lex")
        .arg(&ops_fixture)
        .output()
        .map_err(|e| format!("stage2a --lex all_ops.sn: {e}"))?;
    assert!(
        ops_out.status.success(),
        "stage2a --lex all_ops.sn failed: {}",
        String::from_utf8_lossy(&ops_out.stderr)
    );
    let ops_stdout = String::from_utf8_lossy(&ops_out.stdout);
    let s2_ops_count = ops_stdout
        .lines()
        .find_map(|l| l.strip_prefix("token_count: "))
        .and_then(|v| v.trim().parse::<usize>().ok())
        .ok_or_else(|| format!("missing token_count for all_ops.sn: {ops_stdout}"))?;
    assert_eq!(
        s2_ops_count, rust_ops_count,
        "token_count mismatch on all_ops.sn"
    );

    for (name, bad_radix) in [
        ("bad_hex.sn", "pub fn f() -> U64 ! {} { 0x1G }\n"),
        ("bad_bin.sn", "pub fn f() -> U64 ! {} { 0b2 }\n"),
        ("bad_empty_hex.sn", "pub fn f() -> U64 ! {} { 0x }\n"),
    ] {
        let p = dir.join(name);
        fs::write(&p, bad_radix).map_err(|e| format!("write {name}: {e}"))?;
        let out = Command::new(&s2a_bin)
            .arg("--lex")
            .arg(&p)
            .output()
            .map_err(|e| format!("stage2a --lex {name}: {e}"))?;
        assert_eq!(
            out.status.code(),
            Some(1),
            "stage2a did not reject the invalid radix literal in {name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Stage 2a runs with the selected sanitizer. Stage 2b and 2c use plain
    // objects for the independent G8 fixed-point comparison.
    let emit_b = Command::new(&s2a_bin)
        .arg("--bootstrap-emit")
        .arg(&lexer_sn)
        .arg(s2a_dir.join("lexer.c"))
        .arg(s2a_abi.join("lexer.h"))
        .arg(s2b_dir.join("lexer.c"))
        .arg(s2b_dir.join("lexer.h"))
        .output()
        .map_err(|e| format!("stage2a bootstrap-emit: {e}"))?;
    assert!(emit_b.status.success(), "stage2a bootstrap-emit failed");

    let repro_dir = dir.join("repro");
    fs::create_dir_all(&repro_dir).map_err(|e| format!("create repro dir: {e}"))?;
    let compile_obj = |stage_dir: &PathBuf| -> Result<(), String> {
        let repro_src = repro_dir.join("lexer.c");
        let repro_hdr = repro_dir.join("lexer.h");
        let repro_obj = repro_dir.join(&obj_name);
        let obj = stage_dir.join(&obj_name);
        let _ = fs::remove_file(&repro_obj);
        fs::copy(stage_dir.join("lexer.c"), &repro_src)
            .map_err(|e| format!("copy repro lexer.c: {e}"))?;
        fs::copy(stage_dir.join("lexer.h"), &repro_hdr)
            .map_err(|e| format!("copy repro lexer.h: {e}"))?;
        tc.compile_obj(
            &repro_dir,
            &repro_src,
            &repro_obj,
            true,
            SanMode::None,
            true,
        )?;
        fs::copy(&repro_obj, &obj).map_err(|e| format!("copy repro obj: {e}"))?;
        let _ = fs::remove_file(&repro_obj);
        Ok(())
    };
    let link_stage = |stage_dir: &PathBuf, name: &str| -> Result<PathBuf, String> {
        let bin = stage_dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let obj = stage_dir.join(&obj_name);
        tc.compile_and_link(
            stage_dir,
            stage_dir,
            &[&obj, &driver_c],
            &bin,
            true,
            false,
            SanMode::None,
        )?;
        Ok(bin)
    };

    compile_obj(&s2b_dir)?;
    let s2b_bin = link_stage(&s2b_dir, "stage2b")?;

    let emit_c = Command::new(&s2b_bin)
        .arg("--bootstrap-emit")
        .arg(&lexer_sn)
        .arg(s2b_dir.join("lexer.c"))
        .arg(s2b_dir.join("lexer.h"))
        .arg(s2c_dir.join("lexer.c"))
        .arg(s2c_dir.join("lexer.h"))
        .output()
        .map_err(|e| format!("stage2b bootstrap-emit: {e}"))?;
    assert!(emit_c.status.success(), "stage2b bootstrap-emit failed");

    compile_obj(&s2c_dir)?;
    let s2c_bin = link_stage(&s2c_dir, "stage2c")?;

    for name in ["lexer.c", "lexer.h", obj_name.as_str()] {
        let b_bytes = fs::read(s2b_dir.join(name)).map_err(|e| format!("read 2b/{name}: {e}"))?;
        let c_bytes = fs::read(s2c_dir.join(name)).map_err(|e| format!("read 2c/{name}: {e}"))?;
        assert_eq!(
            srx_sn::sha256::sha256_hex(&b_bytes),
            srx_sn::sha256::sha256_hex(&c_bytes),
            "G8 fixed-point mismatch on {name}"
        );
    }

    let lex_b = Command::new(&s2b_bin)
        .arg("--lex")
        .arg(&lexer_sn)
        .output()
        .map_err(|e| format!("stage2b --lex: {e}"))?;
    let lex_c = Command::new(&s2c_bin)
        .arg("--lex")
        .arg(&lexer_sn)
        .output()
        .map_err(|e| format!("stage2c --lex: {e}"))?;
    assert!(lex_b.status.success() && lex_c.status.success());
    assert_eq!(lex_b.stdout, lex_c.stdout);

    let bad_path = dir.join("forbidden.sn");
    fs::write(&bad_path, "pub fn bad() -> U64 ! {} { async }\n")
        .map_err(|e| format!("write bad.sn: {e}"))?;
    let bad_out = Command::new(&s2b_bin)
        .arg("--lex")
        .arg(&bad_path)
        .output()
        .map_err(|e| format!("stage2b bad.sn: {e}"))?;
    assert!(
        !bad_out.status.success(),
        "stage2b accepted forbidden keyword 'async'"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g15_stdlib_index_fits_2000_token_budget_and_ebnf_matches_frontend() -> Result<(), String> {
    let index = srx_sn::guide::render_stdlib_index();
    let tokens = srx_sn::guide::validate_stdlib_index(&index, 2000)?;
    assert_eq!(index, srx_sn::guide::render_stdlib_index());
    assert!(
        tokens <= 1500,
        "expected conservative stdlib index <= 1500 tokens, got {tokens}"
    );
    assert!(srx_sn::guide::validate_stdlib_index(&index, 10).is_err());

    for needle in [
        "ArenaSlice",
        "FrameArena",
        "SlabPool16",
        "SlabPool",
        "trap_add_u64",
        "Secret<T>",
        "validate_suite_for_profile",
        "EntropyHealth",
        "VerificationFailed",
        "CoreReactor",
        "BlockFfiPools",
        "SpscRing",
        "keygen",
        "kem_encap",
        "kem_decap",
        "sign",
        "verify",
        "seal",
        "open",
        "wrap",
        "unwrap",
        "ct_eq",
    ] {
        assert!(index.contains(needle), "stdlib index missing '{needle}'");
    }
    for rust_only in ["sha256_digest", "ConditionedEntropy", "sha512_digest"] {
        assert!(
            !index.contains(rust_only),
            "stdlib index must omit Rust-only helper '{rust_only}'"
        );
    }

    let crypto_index = srx_sn::guide::render_crypto_index();
    let crypto_tokens = srx_sn::guide::estimate_token_count(&crypto_index);
    assert!(
        crypto_tokens <= srx_sn::guide::MAX_CRYPTO_INDEX_TOKENS,
        "sn-base-crypto index exceeded 260 tokens: got {crypto_tokens}"
    );
    assert!(index.contains(&crypto_index));

    let ebnf = srx_sn::guide::render_llguidance_ebnf();
    let rule_count = srx_sn::guide::validate_ebnf_grammar(ebnf)?;
    assert!(
        rule_count >= 20,
        "expected >= 20 Lark EBNF rules, got {rule_count}"
    );
    assert!(srx_sn::guide::validate_ebnf_grammar("start: \"async\"").is_err());

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let idx_ok = Command::new(bin)
        .args(["stdlib-index", "--max-tokens", "2000"])
        .output()
        .map_err(|e| format!("run stdlib-index ok: {e}"))?;
    assert!(idx_ok.status.success());
    assert_eq!(String::from_utf8_lossy(&idx_ok.stdout), index);

    let idx_fail = Command::new(bin)
        .args(["stdlib-index", "--max-tokens", "10"])
        .output()
        .map_err(|e| format!("run stdlib-index fail: {e}"))?;
    assert_eq!(idx_fail.status.code(), Some(1));

    let ebnf_ok = Command::new(bin)
        .arg("grammar-ebnf")
        .output()
        .map_err(|e| format!("run grammar-ebnf: {e}"))?;
    assert!(ebnf_ok.status.success());
    assert_eq!(String::from_utf8_lossy(&ebnf_ok.stdout), ebnf);
    Ok(())
}

#[test]
fn v01_ebnf_matches_frontend_constructs_and_rejects_drift() -> Result<(), String> {
    let ebnf = srx_sn::guide::render_llguidance_ebnf();
    let rule_count = srx_sn::guide::validate_ebnf_grammar(ebnf)?;
    assert!(
        rule_count >= 30,
        "expected >= 30 synced EBNF rules, got {rule_count}"
    );
    assert!(
        !ebnf.contains("FLOAT"),
        "EBNF must not advertise unlexable FLOAT literals"
    );
    assert!(
        ebnf.contains("\"::\""),
        "EBNF must advertise :: paths after t-v02-modules"
    );
    assert!(
        ebnf.contains("\"use\""),
        "EBNF must advertise use declarations after t-v02-modules"
    );

    // Negative validator checks: missing required token, undefined RHS rule, FLOAT re-entry.
    for token in ["\"loop\"", "\"?\"", "\"const\""] {
        let mutated = ebnf.replace(token, "\"removed\"");
        assert!(
            srx_sn::guide::validate_ebnf_grammar(&mutated).is_err(),
            "expected validator to reject missing {token}"
        );
    }
    let dangling = format!("{ebnf}\nextra_rule: missing_rule\n");
    assert!(
        srx_sn::guide::validate_ebnf_grammar(&dangling).is_err(),
        "expected validator to reject undefined RHS non-terminal"
    );
    let with_float = format!("{ebnf}\nFLOAT: /[0-9]+\\.[0-9]+/\n");
    assert!(
        srx_sn::guide::validate_ebnf_grammar(&with_float).is_err(),
        "expected validator to reject unsupported FLOAT terminal"
    );

    // Showcase module exercising every construct in LLGUIDANCE_EBNF.
    let showcase = r#"
const LOCAL_CAP: U64 = 16
pub const GLOBAL_CAP: U64 = 32

pub struct Pair {
    a: U64,
    b: U64,
}

pub enum State {
    Idle,
    Active(U64),
}

extern fn host_ping(v: U64) -> U64 ! {Io};
extern fn host_tick()

@crypto_leaf fn raw_key_stub(k: Secret<U64>) -> U64 ! {PqcKem} {
    return 0
}

fn helper(x: U64) {
    let y: U64 = x + 1
    if y == 0 {
        return
    }
}

pub fn exercise(a: U64, b: U64, arr: [U64; 4], s: Pair) -> U64 ! {Alloc, Io} requires a >= 0 ensures b >= 0 {
    let x: U64 = (a + b) - (a * 0x1) / 0b1 % 0o7 + 1_0;
    let flag: Bool = (a < b) && (a <= b) || (a > b) && (a >= b) && (a == b) || (a != b);
    let bits: U64 = ((a & b) | (a ^ (~b))) << 1 >> 1;
    let z = -1;
    let p = Pair { a: x, b: bits };
    let v = p.a + arr[0] + s.b;
    for i in 0..4 {
        p.a += i;
    }
    let m = match v {
        0 => 1,
        1 => 2,
        other => other,
        _ => 0,
    };
    let n = v.wrapping_add(1);
    let mut_val = n;
    mut_val = m;
    mut_val += 1;
    mut_val -= 1;
    mut_val *= 2;
    mut_val /= 2;
    mut_val %= 5;
    mut_val &= 15;
    mut_val |= 3;
    mut_val ^= 1;
    mut_val <<= 1;
    mut_val >>= 1;
    p.a += 1;
    while !flag {
        if mut_val == 0 {
            continue;
        }
        break;
    }
    let out = if a == 0 {
        0
    } else if a == 1 {
        1
    } else {
        loop {
            break;
        }
        try_call(z)?
    };
    helper(out);
    return out + LOCAL_CAP + GLOBAL_CAP;
}
"#;
    let ast1 = parse_module("ebnf_showcase.sn", showcase)
        .map_err(|e| format!("showcase parse failed: {e:?}"))?;
    let fmt1 = format_module(&ast1);
    let ast2 =
        parse_module("ebnf_showcase.sn", &fmt1).map_err(|e| format!("showcase reparse: {e:?}"))?;
    assert_eq!(fmt1, format_module(&ast2), "showcase formatter drift");

    // Confirm frontend.rs still rejects FLOAT and invalid single-segment use, and accepts :: paths.
    assert!(
        parse_module("bad_float.sn", "pub fn f() -> U64 ! {} { 3.14 }").is_err(),
        "expected frontend.rs to reject float literal"
    );
    assert!(
        parse_module("bad_use.sn", "use Foo\npub fn f() -> U64 ! {} { 0 }").is_err(),
        "expected frontend.rs to reject single-segment use declaration"
    );
    assert!(
        parse_module("good_path.sn", "pub fn f() -> U64 ! {} { Foo::Bar }").is_ok(),
        "expected frontend.rs to accept :: path after t-v02-modules"
    );
    Ok(())
}

#[test]
fn v01_real_types_option_result_tagged_enum_and_arrays_under_ubsan() -> Result<(), String> {
    let raw_src = "\
pub struct Pair {
    hi: U32,
    lo: U32,
}

pub struct ArrayHolder {
    slots: [U32; 4],
    tag: U8,
}

pub enum Packet {
    Empty,
    Byte(U8),
    PairVal(Pair),
}

pub fn make_opt(present: Bool, v: U64) -> Option<U64> ! {} {
    if present {
        Some(v)
    } else {
        None
    }
}

pub fn opt_try_add(present: Bool, v: U64) -> Option<U64> ! {} {
    let x = make_opt(present, v)?
    Some(x + 10)
}

pub fn unwrap_opt_or(o: Option<U64>, fallback: U64) -> U64 ! {} {
    match o {
        Some(v) => v,
        None => fallback,
    }
}

pub fn make_res(ok_flag: Bool, v: U64, code: U32) -> Result<U64, U32> ! {} {
    if ok_flag {
        Ok(v)
    } else {
        Err(code)
    }
}

pub fn res_try_mul(ok_flag: Bool, v: U64, code: U32) -> Result<U64, U32> ! {} {
    let x = make_res(ok_flag, v, code)?
    Ok(x * 3)
}

pub fn eval_res(r: Result<U64, U32>) -> U64 ! {} {
    match r {
        Ok(v) => v + 1,
        Err(e) => e + 1000,
    }
}

pub fn make_packet(kind: U64, b: U8, hi: U32, lo: U32) -> Packet ! {} {
    if kind == 0 {
        Empty
    } else if kind == 1 {
        Byte(b)
    } else {
        PairVal(Pair { hi: hi, lo: lo })
    }
}

pub fn eval_packet(p: Packet) -> U64 ! {} {
    match p {
        Empty => 0,
        Byte(b) => b + 10,
        PairVal(pr) => pr.hi * 100 + pr.lo,
    }
}

pub fn array_sum_and_mutate(idx: U64) -> U64 ! {} {
    let a: [U64; 4] = [10, 20, 30, 40]
    a[1] = 99
    a[2] += 5
    let r: [U64; 4] = [7; 4]
    a[idx] + r[0] + r[3]
}

pub fn nested_opt_res(ok_flag: Bool, v: U64) -> U64 ! {} {
    let inner: Result<U64, U32> = make_res(ok_flag, v, 9)
    let outer: Option<Result<U64, U32>> = Some(inner)
    match outer {
        Some(res) => eval_res(res),
        None => 0,
    }
}

pub fn struct_array_sum(v: U32) -> U64 ! {} {
    let h = ArrayHolder { slots: [v, v + 1, v + 2, v + 3], tag: 5 }
    h.slots[0] + h.slots[3] + h.tag
}
";

    let ast1 = parse_module("real_types.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    let ast2 = parse_module("real_types.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");

    let module = check_source("real_types.sn", &formatted).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "real_types").map_err(|e| format!("{e:?}"))?;

    // Header must contain real typedefs, not uint64_t erasure.
    assert!(
        artifacts
            .header_source
            .contains("typedef struct srx_opt_u64")
    );
    assert!(
        artifacts
            .header_source
            .contains("typedef struct srx_res_u64_u32")
    );
    assert!(
        artifacts
            .header_source
            .contains("typedef struct srx_Packet")
    );
    assert!(
        artifacts
            .header_source
            .contains("typedef struct srx_arr_u32_4")
    );

    // Negative SN_INV_01 check: enum variant payload storing Secret<T> must fail closed.
    let bad_secret = "pub enum BadSecret { Leak(Secret<U64>) }\n";
    let bad_res = check_source("bad_secret.sn", bad_secret);
    assert!(
        bad_res
            .err()
            .is_some_and(|errs| errs.iter().any(|d| d.code == "SN_INV_01")),
        "expected SN_INV_01 for Secret<T> inside enum variant"
    );

    let driver_c = r#"
#include "real_types.h"
#include <stdio.h>

int main(int argc, char **argv) {
    if (argc > 1 && argv[1][0] == 'o') {
        (void)sn_array_sum_and_mutate(4u);
        return 0;
    }
    srx_opt_u64_t o1 = sn_opt_try_add(1u, 32u);
    if (o1.is_some != 1u || o1.value != 42u) {
        fprintf(stderr, "opt_try_add some mismatch\n");
        return 1;
    }
    srx_opt_u64_t o0 = sn_opt_try_add(0u, 32u);
    if (o0.is_some != 0u) {
        fprintf(stderr, "opt_try_add none mismatch\n");
        return 2;
    }
    if (sn_unwrap_opt_or(o1, 7u) != 42u || sn_unwrap_opt_or(o0, 7u) != 7u) {
        fprintf(stderr, "unwrap_opt_or mismatch\n");
        return 3;
    }
    srx_res_u64_u32_t r1 = sn_res_try_mul(1u, 11u, 9u);
    if (r1.is_ok != 1u || r1.data.ok != 33u) {
        fprintf(stderr, "res_try_mul ok mismatch\n");
        return 4;
    }
    srx_res_u64_u32_t r0 = sn_res_try_mul(0u, 11u, 9u);
    if (r0.is_ok != 0u || r0.data.err != 9u) {
        fprintf(stderr, "res_try_mul err mismatch\n");
        return 5;
    }
    if (sn_eval_res(r1) != 34u || sn_eval_res(r0) != 1009u) {
        fprintf(stderr, "eval_res mismatch\n");
        return 6;
    }
    if (sn_eval_packet(sn_make_packet(0u, 0u, 0u, 0u)) != 0u) {
        fprintf(stderr, "packet empty mismatch\n");
        return 7;
    }
    if (sn_eval_packet(sn_make_packet(1u, 5u, 0u, 0u)) != 15u) {
        fprintf(stderr, "packet byte mismatch\n");
        return 8;
    }
    if (sn_eval_packet(sn_make_packet(2u, 0u, 3u, 7u)) != 307u) {
        fprintf(stderr, "packet pair mismatch\n");
        return 9;
    }
    if (sn_array_sum_and_mutate(1u) != 113u || sn_array_sum_and_mutate(2u) != 49u) {
        fprintf(stderr, "array_sum_and_mutate mismatch\n");
        return 10;
    }
    if (sn_nested_opt_res(1u, 20u) != 21u || sn_nested_opt_res(0u, 20u) != 1009u) {
        fprintf(stderr, "nested_opt_res mismatch\n");
        return 11;
    }
    if (sn_struct_array_sum(10u) != 28u) {
        fprintf(stderr, "struct_array_sum mismatch\n");
        return 12;
    }
    return 0;
}
"#;

    let dir = temp_dir("real-types-ubsan");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "real_types")?;
    let driver_path = dir.join("driver.c");
    fs::write(&driver_path, driver_c).map_err(|e| format!("write driver.c: {e}"))?;
    let tc = C11Toolchain::detect();
    let bin = dir.join(format!("real_types{}", std::env::consts::EXE_SUFFIX));
    let c_path = out_dir.join("real_types.c");
    tc.compile_and_link(
        &dir,
        &abi_dir,
        &[&c_path, &driver_path],
        &bin,
        false,
        false,
        SanMode::Ubsan,
    )?;

    let ok_run = Command::new(&bin)
        .output()
        .map_err(|e| format!("run real_types: {e}"))?;
    if !ok_run.status.success() {
        let _ = fs::remove_dir_all(&dir);
        return Err(format!(
            "real_types failed (status {:?}): {}",
            ok_run.status,
            String::from_utf8_lossy(&ok_run.stderr)
        ));
    }

    let oob_run = Command::new(&bin)
        .arg("o")
        .output()
        .map_err(|e| format!("run real_types oob: {e}"))?;
    let _ = fs::remove_dir_all(&dir);
    assert!(
        !oob_run.status.success(),
        "expected out-of-bounds array index a[4] to trap"
    );
    Ok(())
}

#[test]
fn wave4_stage2_parser_sn_checks_emits_matches_abi_and_runs_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let parser_sn = manifest_dir.join("../../wave4/stage2/parser.sn");
    let lexer_sn = manifest_dir.join("../../wave4/stage2/lexer.sn");
    let tracked_h = manifest_dir.join("../../wave4/stage2/abi/parser.h");
    let driver_c = manifest_dir.join("../../wave4/stage2/parser_driver.c");

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let fmt_ok = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&parser_sn)
        .status()
        .map_err(|e| format!("fmt check parser.sn: {e}"))?;
    assert!(fmt_ok.success(), "parser.sn failed fmt --check");

    let src = fs::read_to_string(&parser_sn).map_err(|e| format!("read parser.sn: {e}"))?;
    let module = check_source("parser.sn", &src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave4/stage2/parser.sn expected all functions annotated @no_trap"
    );
    let artifacts = emit_c11(&module, "parser").map_err(|e| format!("{e:?}"))?;
    let expected_h = fs::read_to_string(&tracked_h).map_err(|e| format!("read parser.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, expected_h,
        "G16 ABI drift on wave4/stage2/abi/parser.h"
    );

    let dir = temp_dir("stage2-parser");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "parser")?;

    let tc = C11Toolchain::detect();
    let parser_bin = dir.join(format!("parser_check{}", std::env::consts::EXE_SUFFIX));
    let parser_c = out_dir.join("parser.c");
    tc.compile_and_link(
        &dir,
        &abi_dir,
        &[&parser_c, &driver_c],
        &parser_bin,
        true,
        false,
        SanMode::Ubsan,
    )?;

    let run = Command::new(&parser_bin)
        .arg(&lexer_sn)
        .arg(&parser_sn)
        .output()
        .map_err(|e| format!("run parser_check: {e}"))?;
    assert!(
        run.status.success(),
        "parser_check failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn wave4_stage2_checker_sn_checks_emits_matches_abi_and_runs_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let checker_sn = manifest_dir.join("../../wave4/stage2/checker.sn");
    let tracked_h = manifest_dir.join("../../wave4/stage2/abi/checker.h");
    let driver_c = manifest_dir.join("../../wave4/stage2/checker_driver.c");

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let fmt_ok = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&checker_sn)
        .status()
        .map_err(|e| format!("fmt check checker.sn: {e}"))?;
    assert!(fmt_ok.success(), "checker.sn failed fmt --check");

    let src = fs::read_to_string(&checker_sn).map_err(|e| format!("read checker.sn: {e}"))?;
    let module = check_source("checker.sn", &src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave4/stage2/checker.sn expected all functions annotated @no_trap"
    );
    let artifacts = emit_c11(&module, "checker").map_err(|e| format!("{e:?}"))?;
    let expected_h = fs::read_to_string(&tracked_h).map_err(|e| format!("read checker.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, expected_h,
        "G16 ABI drift on wave4/stage2/abi/checker.h"
    );

    let dir = temp_dir("stage2-checker");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "checker")?;

    let tc = C11Toolchain::detect();
    let checker_bin = dir.join(format!("stage2_checker{}", std::env::consts::EXE_SUFFIX));
    let checker_c = out_dir.join("checker.c");
    tc.compile_and_link(
        &dir,
        &abi_dir,
        &[&checker_c, &driver_c],
        &checker_bin,
        true,
        false,
        SanMode::Ubsan,
    )?;

    let corpus = [
        "probes/blood/main.sn",
        "probes/rp2350/main.sn",
        "wave1/lint/rules.sn",
        "wave1/proto/proto.sn",
        "wave3/runtime/runtime.sn",
        "wave4/stage2/lexer.sn",
        "wave4/stage2/parser.sn",
        "wave4/stage2/checker.sn",
    ];
    let mut run_cmd = Command::new(&checker_bin);
    for rel in corpus {
        run_cmd.arg(manifest_dir.join("../..").join(rel));
    }
    let run = run_cmd
        .output()
        .map_err(|e| format!("run stage2_checker: {e}"))?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "stage2_checker failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        stdout.contains("stage2 checker ok:"),
        "unexpected stage2_checker output: {stdout}"
    );

    let negatives = [
        (
            "neg_pub_seam.sn",
            "pub fn missing_eff(x: U32) -> U32 { x }\n",
        ),
        (
            "neg_direct_rec.sn",
            "pub fn rec(n: U32) -> U32 ! {Io} { rec(n) }\n",
        ),
        (
            "neg_mutual_rec.sn",
            "fn a(n: U32) -> U32 ! {Io} { b(n) }\nfn b(n: U32) -> U32 ! {Io} { a(n) }\n",
        ),
        (
            "neg_eff_leak.sn",
            "fn pure_fn(n: U32) -> U32 ! {} { io_fn(n) }\nfn io_fn(n: U32) -> U32 ! {Io} { n }\n",
        ),
        (
            "neg_secret_eq.sn",
            "pub fn leak(s: Secret<Seed32>) -> Bool ! {} { s == s }\n",
        ),
    ];
    for (name, body) in negatives {
        let neg_path = dir.join(name);
        fs::write(&neg_path, body).map_err(|e| format!("write {name}: {e}"))?;
        let neg_out = Command::new(&checker_bin)
            .arg(&neg_path)
            .output()
            .map_err(|e| format!("run stage2_checker {name}: {e}"))?;
        assert_eq!(
            neg_out.status.code(),
            Some(1),
            "stage2_checker did not reject {name}: {}",
            String::from_utf8_lossy(&neg_out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn wave4_stage2_emitter_sn_checks_emits_matches_abi_and_verifies_headers_under_ubsan()
-> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let emitter_sn = manifest_dir.join("../../wave4/stage2/emitter.sn");
    let tracked_h = manifest_dir.join("../../wave4/stage2/abi/emitter.h");
    let driver_c = manifest_dir.join("../../wave4/stage2/emitter_driver.c");

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let fmt_ok = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&emitter_sn)
        .status()
        .map_err(|e| format!("fmt check emitter.sn: {e}"))?;
    assert!(fmt_ok.success(), "emitter.sn failed fmt --check");

    let src = fs::read_to_string(&emitter_sn).map_err(|e| format!("read emitter.sn: {e}"))?;
    let module = check_source("emitter.sn", &src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        module.no_trap_fns,
        module.functions.len(),
        "wave4/stage2/emitter.sn expected all functions annotated @no_trap"
    );
    assert!(
        module.requires_guard_fns >= 1,
        "wave4/stage2/emitter.sn expected at least one requires-else guard"
    );
    let artifacts = emit_c11(&module, "emitter").map_err(|e| format!("{e:?}"))?;
    let expected_h = fs::read_to_string(&tracked_h).map_err(|e| format!("read emitter.h: {e}"))?;
    assert_eq!(
        artifacts.header_source, expected_h,
        "G16 ABI drift on wave4/stage2/abi/emitter.h"
    );

    let dir = temp_dir("stage2-emitter");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "emitter")?;

    let tc = C11Toolchain::detect();
    let emitter_bin = dir.join(format!("stage2_emitter{}", std::env::consts::EXE_SUFFIX));
    let emitter_c = out_dir.join("emitter.c");
    tc.compile_and_link(
        &dir,
        &abi_dir,
        &[&emitter_c, &driver_c],
        &emitter_bin,
        true,
        false,
        SanMode::Ubsan,
    )?;

    let mut run_cmd = Command::new(&emitter_bin);
    for (sn_rel, crate_name, h_rel) in [
        ("wave4/stage2/lexer.sn", "lexer", "wave4/stage2/abi/lexer.h"),
        (
            "wave4/stage2/parser.sn",
            "parser",
            "wave4/stage2/abi/parser.h",
        ),
        (
            "wave4/stage2/checker.sn",
            "checker",
            "wave4/stage2/abi/checker.h",
        ),
        (
            "wave4/stage2/emitter.sn",
            "emitter",
            "wave4/stage2/abi/emitter.h",
        ),
        ("wave4/stage2/cas.sn", "cas", "wave4/stage2/abi/cas.h"),
    ] {
        run_cmd
            .arg("--verify-header")
            .arg(manifest_dir.join("../..").join(sn_rel))
            .arg(crate_name)
            .arg(manifest_dir.join("../..").join(h_rel));
    }
    for rel in [
        "probes/blood/main.sn",
        "probes/rp2350/main.sn",
        "wave1/lint/rules.sn",
        "wave1/proto/proto.sn",
        "wave3/runtime/runtime.sn",
        "wave4/stage2/lexer.sn",
        "wave4/stage2/parser.sn",
        "wave4/stage2/checker.sn",
        "wave4/stage2/emitter.sn",
        "wave4/stage2/cas.sn",
    ] {
        run_cmd.arg(manifest_dir.join("../..").join(rel));
    }
    let run = run_cmd
        .output()
        .map_err(|e| format!("run stage2_emitter: {e}"))?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "stage2_emitter failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        stdout.contains("stage2 emitter ok: headers=5 files=10"),
        "unexpected stage2_emitter output: {stdout}"
    );

    for (name, body) in [
        (
            "neg_crypto_leaf.sn",
            "@crypto_leaf\npub fn bad() -> U32 ! {} { 0 }\n",
        ),
        (
            "neg_secret_field.sn",
            "pub struct BadSec { k: Secret<Seed32> }\n",
        ),
    ] {
        let neg_path = dir.join(name);
        fs::write(&neg_path, body).map_err(|e| format!("write {name}: {e}"))?;
        let neg_out = Command::new(&emitter_bin)
            .arg(&neg_path)
            .output()
            .map_err(|e| format!("run stage2_emitter {name}: {e}"))?;
        assert_eq!(
            neg_out.status.code(),
            Some(1),
            "stage2_emitter did not reject {name}: {}",
            String::from_utf8_lossy(&neg_out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn wave4_stage2_cas_sn_and_unified_five_module_link_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cas_sn = manifest_dir.join("../../wave4/stage2/cas.sn");
    let tracked_cas_h = manifest_dir.join("../../wave4/stage2/abi/cas.h");
    let driver_c = manifest_dir.join("../../wave4/stage2/srx_sn_stage2.c");

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let fmt_ok = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&cas_sn)
        .status()
        .map_err(|e| format!("fmt check cas.sn: {e}"))?;
    assert!(fmt_ok.success(), "cas.sn failed fmt --check");

    let dir = temp_dir("stage2-five-module");
    let tc = C11Toolchain::detect();
    let mut obj_paths = Vec::with_capacity(5);
    let mut cas_abi_dir = PathBuf::new();

    for name in ["lexer", "parser", "checker", "emitter", "cas"] {
        let sn_path = manifest_dir.join(format!("../../wave4/stage2/{name}.sn"));
        let tracked_h = manifest_dir.join(format!("../../wave4/stage2/abi/{name}.h"));
        let src = fs::read_to_string(&sn_path).map_err(|e| format!("read {name}.sn: {e}"))?;
        let module = check_source(&format!("{name}.sn"), &src).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            module.no_trap_fns,
            module.functions.len(),
            "wave4/stage2/{name}.sn expected all functions annotated @no_trap"
        );
        if name == "emitter" {
            assert!(
                module.requires_guard_fns >= 1,
                "wave4/stage2/emitter.sn expected at least one requires-else guard"
            );
        }
        let artifacts = emit_c11(&module, name).map_err(|e| format!("{e:?}"))?;
        let expected_h =
            fs::read_to_string(&tracked_h).map_err(|e| format!("read {name}.h: {e}"))?;
        assert_eq!(
            artifacts.header_source, expected_h,
            "G16 ABI drift on wave4/stage2/abi/{name}.h"
        );
        if name == "cas" {
            assert_eq!(
                artifacts.header_source,
                fs::read_to_string(&tracked_cas_h).map_err(|e| format!("read cas.h: {e}"))?,
                "cas.h mismatch"
            );
        }

        let mod_out = dir.join(format!("{name}_out"));
        let mod_abi = dir.join(format!("{name}_abi"));
        write_artifacts(&artifacts, &mod_out, &mod_abi, name)?;
        if name == "cas" {
            cas_abi_dir = mod_abi.clone();
        }
        let obj_path = dir.join(format!("{name}.{}", tc.obj_ext()));
        let c_path = mod_out.join(format!("{name}.c"));
        tc.compile_obj(&mod_abi, &c_path, &obj_path, true, SanMode::Ubsan, false)?;
        obj_paths.push(obj_path);
    }

    let linked_bin = dir.join(format!("srx_sn_stage2{}", std::env::consts::EXE_SUFFIX));
    let mut link_inputs: Vec<&Path> = obj_paths.iter().map(PathBuf::as_path).collect();
    link_inputs.push(driver_c.as_path());
    tc.compile_and_link(
        &dir,
        &cas_abi_dir,
        &link_inputs,
        &linked_bin,
        true,
        false,
        SanMode::Ubsan,
    )?;

    let mut run_cmd = Command::new(&linked_bin);
    let corpus_paths: Vec<PathBuf> = [
        "probes/blood/main.sn",
        "probes/rp2350/main.sn",
        "wave1/lint/rules.sn",
        "wave1/proto/proto.sn",
        "wave3/runtime/runtime.sn",
        "wave4/stage2/lexer.sn",
        "wave4/stage2/parser.sn",
        "wave4/stage2/checker.sn",
        "wave4/stage2/emitter.sn",
        "wave4/stage2/cas.sn",
    ]
    .iter()
    .map(|rel| manifest_dir.join("../..").join(rel))
    .collect();
    for p in &corpus_paths {
        run_cmd.arg(p);
    }
    let run = run_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2: {e}"))?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "srx_sn_stage2 failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        stdout.contains("srx-sn-stage2 linked ok: modules=5 files=10 leases=10"),
        "unexpected srx_sn_stage2 output: {stdout}"
    );

    let help_out = Command::new(&linked_bin)
        .arg("--help")
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --help: {e}"))?;
    assert!(
        help_out.status.success(),
        "srx_sn_stage2 --help failed: {}",
        String::from_utf8_lossy(&help_out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&help_out.stdout).contains("--verify-header"),
        "missing --verify-header in --help"
    );

    let bad_flag = Command::new(&linked_bin)
        .arg("--bogus")
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --bogus: {e}"))?;
    assert_eq!(
        bad_flag.status.code(),
        Some(2),
        "expected exit 2 on --bogus"
    );

    let self_out = Command::new(&linked_bin)
        .arg("--self-test")
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --self-test: {e}"))?;
    assert!(
        self_out.status.success()
            && String::from_utf8_lossy(&self_out.stdout)
                .contains("srx-sn-stage2 self-test ok: modules=5"),
        "srx_sn_stage2 --self-test failed: {}",
        String::from_utf8_lossy(&self_out.stderr)
    );

    let lex_out = Command::new(&linked_bin)
        .arg("--lex")
        .arg(manifest_dir.join("../../wave4/stage2/lexer.sn"))
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --lex: {e}"))?;
    let lex_stdout = String::from_utf8_lossy(&lex_out.stdout);
    assert!(
        lex_out.status.success()
            && lex_stdout.contains("token_count:")
            && lex_stdout.contains("stream_digest:"),
        "srx_sn_stage2 --lex failed: {}",
        String::from_utf8_lossy(&lex_out.stderr)
    );

    let mut parse_cmd = Command::new(&linked_bin);
    parse_cmd.arg("--parse");
    for p in &corpus_paths {
        parse_cmd.arg(p);
    }
    let parse_out = parse_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --parse: {e}"))?;
    assert!(
        parse_out.status.success()
            && String::from_utf8_lossy(&parse_out.stdout).contains("stage2 parser ok: files=10"),
        "srx_sn_stage2 --parse failed: {}",
        String::from_utf8_lossy(&parse_out.stderr)
    );

    let mut check_cmd = Command::new(&linked_bin);
    check_cmd.arg("--check");
    for p in &corpus_paths {
        check_cmd.arg(p);
    }
    let check_out = check_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --check: {e}"))?;
    assert!(
        check_out.status.success()
            && String::from_utf8_lossy(&check_out.stdout).contains("stage2 checker ok: files=10"),
        "srx_sn_stage2 --check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let mut vh_cmd = Command::new(&linked_bin);
    vh_cmd.arg("--verify-header");
    for name in ["lexer", "parser", "checker", "emitter", "cas"] {
        vh_cmd
            .arg(manifest_dir.join(format!("../../wave4/stage2/{name}.sn")))
            .arg(name)
            .arg(manifest_dir.join(format!("../../wave4/stage2/abi/{name}.h")));
    }
    let vh_out = vh_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --verify-header: {e}"))?;
    assert!(
        vh_out.status.success()
            && String::from_utf8_lossy(&vh_out.stdout)
                .contains("srx-sn-stage2 verify-header ok: headers=5"),
        "srx_sn_stage2 --verify-header failed: {}",
        String::from_utf8_lossy(&vh_out.stderr)
    );

    let mut cas_cmd = Command::new(&linked_bin);
    cas_cmd.arg("--cas-check");
    for p in &corpus_paths {
        cas_cmd.arg(p);
    }
    let cas_out = cas_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --cas-check: {e}"))?;
    assert!(
        cas_out.status.success()
            && String::from_utf8_lossy(&cas_out.stdout)
                .contains("srx-sn-stage2 linked ok: modules=5 files=10 leases=10"),
        "srx_sn_stage2 --cas-check failed: {}",
        String::from_utf8_lossy(&cas_out.stderr)
    );

    let mut all_cmd = Command::new(&linked_bin);
    all_cmd.arg("--all");
    for p in &corpus_paths {
        all_cmd.arg(p);
    }
    let all_out = all_cmd
        .output()
        .map_err(|e| format!("run srx_sn_stage2 --all: {e}"))?;
    assert!(
        all_out.status.success()
            && String::from_utf8_lossy(&all_out.stdout)
                .contains("srx-sn-stage2 all ok: modules=5 files=10"),
        "srx_sn_stage2 --all failed: {}",
        String::from_utf8_lossy(&all_out.stderr)
    );

    // Negative fixtures rejected by unified --lex and --check subcommands.
    let bad_kw = dir.join("bad_kw.sn");
    fs::write(&bad_kw, "pub fn f() -> U64 ! {} { async }\n").map_err(|e| format!("write: {e}"))?;
    let bad_kw_lex = Command::new(&linked_bin)
        .arg("--lex")
        .arg(&bad_kw)
        .output()
        .map_err(|e| format!("run --lex bad_kw: {e}"))?;
    assert!(
        !bad_kw_lex.status.success(),
        "--lex accepted forbidden 'async'"
    );
    let bad_kw_chk = Command::new(&linked_bin)
        .arg("--check")
        .arg(&bad_kw)
        .output()
        .map_err(|e| format!("run --check bad_kw: {e}"))?;
    assert!(
        !bad_kw_chk.status.success(),
        "--check accepted forbidden 'async'"
    );

    let bad_sec = dir.join("bad_sec.sn");
    fs::write(
        &bad_sec,
        "pub fn leak(k: Secret<U64>) -> U64 ! {} { k.clone() }\n",
    )
    .map_err(|e| format!("write: {e}"))?;
    let bad_sec_chk = Command::new(&linked_bin)
        .arg("--check")
        .arg(&bad_sec)
        .output()
        .map_err(|e| format!("run --check bad_sec: {e}"))?;
    assert!(
        !bad_sec_chk.status.success(),
        "--check accepted Secret<U64>.clone()"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn bitwise_ops_shift_traps_and_else_if_round_trip_and_execute_under_ubsan() -> Result<(), String> {
    let raw_src = "\
pub fn bit_pack(r: U64, g: U64, b: U64) -> U64 ! {} {
    ((r & 31) << 11) | ((g & 63) << 5) | (b & 31)
}

pub fn bit_mix(a: U64, b: U64) -> U64 ! {} {
    (a ^ b) & (~b)
}

pub fn shift_nested(x: U64, a: U64, b: U64) -> U64 ! {} {
    x << (a << b)
}

pub fn bit_cmp(flags: U64) -> Bool ! {} {
    flags & 128 == 128
}

pub fn shift_right(x: U64, n: U64) -> U64 ! {} {
    x >> n
}

pub fn shift_left(x: U64, n: U64) -> U64 ! {} {
    x << n
}

pub fn classify(x: U64) -> U64 ! {} {
    if x == 0 {
        10
    } else if x == 1 {
        20
    } else if x == 2 {
        30
    } else {
        40
    }
}
";

    let ast1 = parse_module("bitwise.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    assert!(
        formatted.contains("x << (a << b)"),
        "formatter dropped right-nested shift parens:\n{formatted}"
    );
    let ast2 = parse_module("bitwise.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");

    let driver_c = r#"
#include "bitwise_exec.h"
#include <stdint.h>
#include <stdio.h>

int main(void) {
    if (sn_bit_pack(31u, 63u, 31u) != 65535u) { fprintf(stderr, "bit_pack\n"); return 1; }
    if (sn_bit_mix(0xF0u, 0x3Cu) != ((0xF0u ^ 0x3Cu) & (~(uint64_t)0x3Cu))) {
        fprintf(stderr, "bit_mix\n"); return 2;
    }
    if (sn_shift_nested(1u, 1u, 2u) != 16u) { fprintf(stderr, "shift_nested\n"); return 3; }
    if (sn_bit_cmp(128u) != 1u || sn_bit_cmp(64u) != 0u) {
        fprintf(stderr, "bit_cmp\n"); return 4;
    }
    if (sn_shift_left(1u, 63u) != (UINT64_C(1) << 63)) {
        fprintf(stderr, "shift_left\n"); return 5;
    }
    if (sn_shift_right(0xF000u, 12u) != 0xFu) {
        fprintf(stderr, "shift_right\n"); return 6;
    }
    if (sn_classify(0u) != 10u || sn_classify(1u) != 20u
        || sn_classify(2u) != 30u || sn_classify(3u) != 40u) {
        fprintf(stderr, "classify\n"); return 7;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("bitwise_exec", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "bitwise_exec failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    let shl_trap_driver = r#"
#include "shl_trap.h"
int main(void) { return (int)sn_shift_left(1u, 64u); }
"#;
    let shl_trap = compile_link_and_run_c11("shl_trap", &formatted, shl_trap_driver)?;
    assert!(
        !shl_trap.status.success(),
        "expected shift_left(1, 64) to trap cleanly"
    );

    let shr_trap_driver = r#"
#include "shr_trap.h"
int main(void) { return (int)sn_shift_right(1u, 64u); }
"#;
    let shr_trap = compile_link_and_run_c11("shr_trap", &formatted, shr_trap_driver)?;
    assert!(
        !shr_trap.status.success(),
        "expected shift_right(1, 64) to trap cleanly"
    );

    for bad_expr in ["k & 1", "k ^ k", "k << 1", "~k"] {
        let bad_src =
            format!("pub fn bad(k: Secret<Bytes>) -> U64 ! {{}} {{\n    {bad_expr}\n}}\n");
        let Err(errs) = check_source("bad_secret_bit.sn", &bad_src) else {
            return Err(format!("expected SN_INV_01 error on '{bad_expr}'"));
        };
        assert!(
            errs.iter().any(|d| d.code == "SN_INV_01"),
            "missing SN_INV_01 for '{bad_expr}': {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn agent_introspection_graph_budget_and_fix_plan_cli_contracts() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let sn_bin = env!("CARGO_BIN_EXE_srx-sn");

    let checker_sn = manifest_dir.join("../../wave4/stage2/checker.sn");
    let checker_src =
        fs::read_to_string(&checker_sn).map_err(|e| format!("read checker.sn: {e}"))?;
    let checker_mod = check_source(&checker_sn.display().to_string(), &checker_src)
        .map_err(|e| format!("check checker.sn: {e:?}"))?;

    let graph_out = Command::new(sn_bin)
        .args(["graph", "--json"])
        .arg(&checker_sn)
        .output()
        .map_err(|e| format!("run srx-sn graph: {e}"))?;
    assert!(
        graph_out.status.success(),
        "graph failed: {}",
        String::from_utf8_lossy(&graph_out.stderr)
    );
    let graph_stdout = String::from_utf8_lossy(&graph_out.stdout);
    assert!(graph_stdout.contains("\"schema_version\":1"));
    assert!(graph_stdout.contains("\"abi_version\":1"));
    assert!(graph_stdout.contains("\"handle\":\"@fn:0\""));
    assert!(graph_stdout.contains("\"functions\":["));
    assert!(graph_stdout.contains("\"edges\":["));
    assert!(
        !graph_stdout.contains(&checker_mod.source_hash),
        "graph JSON leaked raw 64-hex source hash"
    );

    let budget_files = [
        manifest_dir.join("../../probes/blood/main.sn"),
        manifest_dir.join("../../probes/rp2350/main.sn"),
        manifest_dir.join("../../wave4/stage2/lexer.sn"),
        manifest_dir.join("../../wave4/stage2/cas.sn"),
    ];
    let mut budget_cmd = Command::new(sn_bin);
    budget_cmd.args(["budget", "--json", "--max-sram-bytes", "262144"]);
    for f in &budget_files {
        budget_cmd.arg(f);
    }
    let budget_out = budget_cmd
        .output()
        .map_err(|e| format!("run srx-sn budget: {e}"))?;
    assert!(
        budget_out.status.success(),
        "budget failed: {}",
        String::from_utf8_lossy(&budget_out.stderr)
    );
    let budget_stdout = String::from_utf8_lossy(&budget_out.stdout);
    assert!(budget_stdout.contains("\"within_rp2350_sram\":true"));
    assert!(budget_stdout.contains("\"within_budget\":true"));
    assert!(budget_stdout.contains("\"estimated_tokens\""));

    let tight_out = Command::new(sn_bin)
        .args(["budget", "--json", "--max-sram-bytes", "1"])
        .arg(manifest_dir.join("../../wave4/stage2/lexer.sn"))
        .output()
        .map_err(|e| format!("run tight srx-sn budget: {e}"))?;
    assert_eq!(tight_out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&tight_out.stdout).contains("\"within_budget\":false"));

    let dir = temp_dir("fix-plan");
    let clean_path = dir.join("clean.sn");
    let fmt_path = dir.join("unfmt.sn");
    let secret_path = dir.join("secret.sn");

    let clean_src = "pub fn id(x: U64) -> U64 ! {} {\n    x\n}\n";
    let unfmt_src = "extern fn tick() -> Unit ! {Timer}\nextern fn ping() -> Unit ! {Io}\npub fn run() -> Unit ! {Timer, Io} {\n    tick()\n    ping()\n}\n";
    let secret_src = "pub fn bad(k: Secret<Bytes>) -> U64 ! {} {\n    k & 1\n}\n";

    fs::write(&clean_path, clean_src).map_err(|e| e.to_string())?;
    fs::write(&fmt_path, unfmt_src).map_err(|e| e.to_string())?;
    fs::write(&secret_path, secret_src).map_err(|e| e.to_string())?;

    let clean_out = Command::new(sn_bin)
        .args(["fix-plan", "--json"])
        .arg(&clean_path)
        .output()
        .map_err(|e| format!("run fix-plan clean: {e}"))?;
    assert!(clean_out.status.success());
    let clean_text = String::from_utf8_lossy(&clean_out.stdout);
    assert!(clean_text.contains("\"status\":\"clean\""));
    assert!(clean_text.contains("\"auto_fixable_count\":0"));
    assert!(clean_text.contains("\"human_approval_count\":0"));

    let fmt_out = Command::new(sn_bin)
        .args(["fix-plan", "--json"])
        .arg(&fmt_path)
        .output()
        .map_err(|e| format!("run fix-plan unfmt: {e}"))?;
    assert!(fmt_out.status.success());
    let fmt_text = String::from_utf8_lossy(&fmt_out.stdout);
    assert!(fmt_text.contains("\"status\":\"needs_repair\""));
    assert!(fmt_text.contains("\"code\":\"FMT_DRIFT\""));
    assert!(fmt_text.contains("\"auto_fixable\":true"));
    assert!(fmt_text.contains("\"requires_human_approval\":false"));

    let sec_out = Command::new(sn_bin)
        .args(["fix-plan", "--json"])
        .arg(&secret_path)
        .output()
        .map_err(|e| format!("run fix-plan secret: {e}"))?;
    assert!(sec_out.status.success());
    let sec_text = String::from_utf8_lossy(&sec_out.stdout);
    assert!(sec_text.contains("\"status\":\"needs_repair\""));
    assert!(sec_text.contains("\"code\":\"SN_INV_01\""));
    assert!(sec_text.contains("\"auto_fixable\":false"));
    assert!(sec_text.contains("\"requires_human_approval\":true"));
    assert!(sec_text.contains("\"action\":\"reject_pqc_unsafe_op\""));

    let scrubbed = srx_sn::inspect::render_fix_plan_json(
        "leak.sn",
        &[srx_sn::inspect::RepairItem {
            code: "SN_INV_01".to_owned(),
            line: 1,
            col: 1,
            fn_name: "bad".to_owned(),
            handle: "@fn:0".to_owned(),
            fix_kind: FixKind::PqcUnsafe,
            action: "reject_pqc_unsafe_op".to_owned(),
            message: "SRX-PQC-SK1:secret-material".to_owned(),
            edits: Vec::new(),
        }],
    );
    assert!(scrubbed.contains("[REDACTED:K-INV-12]"));
    assert!(!scrubbed.contains("secret-material"));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn while_assign_continue_and_early_return_round_trip_and_execute_under_ubsan() -> Result<(), String>
{
    let raw_src = "\
extern fn ping() -> Unit ! {Io}

pub fn sum_even(n: U64) -> U64 ! {} {
    let i = 0
    let acc = 0
    while i < n {
        i = i + 1
        if (i & 1) == 1 {
            continue
        }
        acc = acc + i
    }
    acc
}

pub fn find_threshold(limit: U64, target: U64) -> U64 ! {} {
    let i = 0
    while i < limit && i < 100 {
        if i * i >= target {
            return i
        }
        i = i + 1
    }
    return limit
}

pub fn count_until_break(limit: U64) -> U64 ! {} {
    let i = 0
    while i < limit {
        if i == 5 {
            break
        }
        i = i + 1
    }
    i
}

pub fn unit_early(flag: Bool) -> Unit ! {Io} {
    if flag {
        return
    }
    ping()
}
";

    let ast1 = parse_module("cf.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    let ast2 = parse_module("cf.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");

    let driver_c = r#"
#include "cf_exec.h"
#include <stdint.h>
#include <stdio.h>

static uint32_t g_pings = 0u;
void ping(void) { g_pings += 1u; }

int main(void) {
    if (sn_sum_even(10u) != 30u || sn_sum_even(0u) != 0u) {
        fprintf(stderr, "sum_even\n"); return 1;
    }
    if (sn_find_threshold(20u, 25u) != 5u || sn_find_threshold(4u, 25u) != 4u) {
        fprintf(stderr, "find_threshold\n"); return 2;
    }
    if (sn_count_until_break(20u) != 5u || sn_count_until_break(3u) != 3u) {
        fprintf(stderr, "count_until_break\n"); return 3;
    }
    g_pings = 0u;
    sn_unit_early(1u);
    if (g_pings != 0u) { fprintf(stderr, "unit_early true\n"); return 4; }
    sn_unit_early(0u);
    if (g_pings != 1u) { fprintf(stderr, "unit_early false\n"); return 5; }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("cf_exec", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "cf_exec failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    let bad_assign = "\
pub fn bad(a: Secret<Bytes>, b: Secret<Bytes>) -> Unit ! {} {
    let k = a
    k = b
}
";
    let Err(errs) = check_source("bad_secret_assign.sn", bad_assign) else {
        return Err("expected SN_INV_01 error on secret reassignment".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "SN_INV_01"),
        "missing SN_INV_01 for secret reassignment: {errs:?}"
    );
    Ok(())
}

#[test]
fn nested_generics_compound_assign_and_field_mutation_under_ubsan() -> Result<(), String> {
    let raw_src = "\
struct Inner {
    x: U32,
    tag: U8,
}

struct Wrap<T> {
    inner: T,
}

struct Outer {
    count: U64,
    inner: Inner,
    port: U16,
}

pub fn nested_ty_smoke(a: Option<Result<U64, U32>>, b: Wrap<Wrap<Wrap<U8>>>) -> U64 ! {} {
    let keep_a = a
    let keep_b = b
    42
}

pub fn compound_ops(seed: U64) -> U64 ! {} {
    let acc = seed
    acc += 10
    acc -= 2
    acc *= 3
    acc /= 2
    acc %= 100
    acc |= 5
    acc &= 127
    acc ^= 3
    acc <<= 2
    acc >>= 1
    acc
}

pub fn mutate_nested(base: U64) -> U64 ! {} {
    let st = Outer {
        count: base,
        inner: Inner { x: 7, tag: 1 },
        port: 80,
    }
    st.count += 4
    st.inner.x ^= 3
    st.inner.tag |= 4
    st.port <<= 2
    st.count + st.inner.x + st.inner.tag + st.port
}

pub fn shift_assign_trap(v: U64, sh: U64) -> U64 ! {} {
    let cur = v
    cur <<= sh
    cur
}
";

    let ast1 = parse_module("gen_assign.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    let ast2 = parse_module("gen_assign.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");
    assert!(
        formatted.contains("Option<Result<U64, U32>>")
            && formatted.contains("Wrap<Wrap<Wrap<U8>>>")
            && formatted.contains("st.inner.x ^= 3"),
        "unexpected formatted output:\n{formatted}"
    );

    let driver_c = r#"
#include "gen_assign_exec.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    uint64_t expected_compound = ((((((((((12ull + 10ull) - 2ull) * 3ull) / 2ull) % 100ull) | 5ull) & 127ull) ^ 3ull) << 2u) >> 1u);
    uint64_t expected_nested = (10ull + 4ull) + (7ull ^ 3ull) + (1ull | 4ull) + (80ull << 2u);
    if (argc > 1 && argv[1][0] == 't') {
        (void)sn_shift_assign_trap(1u, 64u);
        return 0;
    }
    if (sn_compound_ops(12u) != expected_compound) {
        fprintf(stderr, "compound_ops mismatch\n");
        return 1;
    }
    if (sn_mutate_nested(10u) != expected_nested) {
        fprintf(stderr, "mutate_nested mismatch\n");
        return 2;
    }
    if (sn_shift_assign_trap(3u, 4u) != 48u) {
        fprintf(stderr, "shift_assign_trap valid mismatch\n");
        return 3;
    }
    return 0;
}
"#;
    let dir = temp_dir("gen-assign-ubsan");
    let module = check_source("gen_assign.sn", &formatted).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "gen_assign_exec").map_err(|e| format!("{e:?}"))?;
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "gen_assign_exec")?;
    let driver_path = dir.join("driver.c");
    fs::write(&driver_path, driver_c).map_err(|e| format!("write driver.c: {e}"))?;
    let tc = C11Toolchain::detect();
    let bin = dir.join(format!("gen_assign_exec{}", std::env::consts::EXE_SUFFIX));
    let c_path = out_dir.join("gen_assign_exec.c");
    tc.compile_and_link(
        &dir,
        &abi_dir,
        &[&c_path, &driver_path],
        &bin,
        false,
        false,
        SanMode::Ubsan,
    )?;

    let ok_run = Command::new(&bin)
        .output()
        .map_err(|e| format!("run gen_assign_exec: {e}"))?;
    assert!(
        ok_run.status.success(),
        "gen_assign_exec failed ({:?}): {}",
        ok_run.status.code(),
        String::from_utf8_lossy(&ok_run.stderr)
    );
    let trap_run = Command::new(&bin)
        .arg("t")
        .output()
        .map_err(|e| format!("run gen_assign_exec trap: {e}"))?;
    assert!(
        !trap_run.status.success(),
        "expected shift-assign <<= 64 to trigger srx_sn_trap"
    );
    let _ = fs::remove_dir_all(&dir);

    for (label, bad_src) in [
        (
            "compound_secret",
            "pub fn f(s: Secret<U64>) -> Unit ! {} {\n    s += 1\n}\n",
        ),
        (
            "field_secret",
            "pub fn f(s: Secret<U64>) -> Unit ! {} {\n    s.x = 1\n}\n",
        ),
        (
            "assign_secret_to_local",
            "pub fn f(s: Secret<U64>) -> Unit ! {} {\n    let out = 0\n    out = s\n}\n",
        ),
        (
            "assign_secret_to_field",
            "struct Box { x: U64 }\npub fn f(s: Secret<U64>) -> Unit ! {} {\n    let p = Box { x: 0 }\n    p.x = s\n}\n",
        ),
    ] {
        let Err(errs) = check_source(label, bad_src) else {
            return Err(format!("expected SN_INV_01 error on {label}"));
        };
        assert!(
            errs.iter().any(|d| d.code == "SN_INV_01"),
            "missing SN_INV_01 on {label}: {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn signed_i32_i64_structs_div_rem_neg_and_cmp_execute_under_ubsan() -> Result<(), String> {
    let src = "\
pub struct SignedRect {
    x: I32,
    y: I32,
    dx: I64,
}

pub fn make_rect(x: I32, y: I32, dx: I64) -> SignedRect ! {} {
    SignedRect { x: x, y: y, dx: dx }
}

pub fn sdiv(a: I32, b: I32) -> I32 ! {} {
    a / b
}

pub fn srem(a: I32, b: I32) -> I32 ! {} {
    a % b
}

pub fn neg_i32(x: I32) -> I32 ! {} {
    -x
}

pub fn clamp_sym(v: I32, lim: I32) -> I32 ! {} {
    if v < -lim {
        -lim
    } else {
        if v > lim {
            lim
        } else {
            v
        }
    }
}

pub fn compound_signed(x: I32) -> I32 ! {} {
    let acc: I32 = x
    acc -= 10
    acc /= 2
    acc
}

pub fn compound_rem(x: I32) -> I32 ! {} {
    let acc: I32 = x
    acc %= 3
    acc
}

pub fn eq_signed(a: I32, b: I64) -> Bool ! {} {
    a == b
}

pub fn oled_neg_scale(w: I32) -> I32 ! {} {
    w * 3 / 2
}
";
    let module = check_source("signed_c11.sn", src).map_err(|e| format!("check: {e:?}"))?;
    let artifacts = emit_c11(&module, "signed_c11").map_err(|e| format!("emit: {e:?}"))?;
    assert!(artifacts.header_source.contains("int32_t x;"));
    assert!(artifacts.header_source.contains("int32_t y;"));
    assert!(artifacts.header_source.contains("int64_t dx;"));
    assert!(!artifacts.header_source.contains("uint32_t x;"));
    assert!(!artifacts.header_source.contains("uint64_t dx;"));

    let driver_c = r#"
#include "signed_c11.h"
#include <stdio.h>

int main(void) {
    srx_SignedRect_t r = sn_make_rect(-12, 5, -9000000000LL);
    if (r.x != -12 || r.y != 5 || r.dx != -9000000000LL) {
        fprintf(stderr, "rect\n"); return 1;
    }
    if (sn_sdiv(-7, 2) != -3 || sn_sdiv(7, -2) != -3 || sn_sdiv(-9, -3) != 3) {
        fprintf(stderr, "sdiv\n"); return 2;
    }
    if (sn_srem(-7, 2) != -1 || sn_srem(7, -2) != 1 || sn_srem(-9, -3) != 0) {
        fprintf(stderr, "srem\n"); return 3;
    }
    if (sn_neg_i32(4) != -4 || sn_neg_i32(-4) != 4) {
        fprintf(stderr, "neg\n"); return 4;
    }
    if (sn_clamp_sym(-10, 6) != -6 || sn_clamp_sym(10, 6) != 6 || sn_clamp_sym(-3, 6) != -3) {
        fprintf(stderr, "clamp\n"); return 5;
    }
    if (sn_compound_signed(3) != -3) {
        fprintf(stderr, "compound_signed=%d\n", (int)sn_compound_signed(3)); return 6;
    }
    if (sn_compound_rem(-7) != -1) {
        fprintf(stderr, "compound_rem=%d\n", (int)sn_compound_rem(-7)); return 7;
    }
    if (sn_eq_signed(-5, -5LL) != 1u || sn_eq_signed(-5, 5LL) != 0u) {
        fprintf(stderr, "eq_signed\n"); return 8;
    }
    if (sn_oled_neg_scale(-4) != -6 || sn_oled_neg_scale(4) != 6) {
        fprintf(stderr, "oled_neg_scale\n"); return 9;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("signed_c11", src, driver_c)?;
    assert!(
        run.status.success(),
        "signed_c11 failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

#[test]
fn radix_literals_and_for_range_loops_execute_under_ubsan() -> Result<(), String> {
    let raw_src = "\
const LIMIT: U64 = 0x10

pub fn radix_sum() -> U64 ! {} {
    let a = 0xFF_00
    let b = 0X1a_2B
    let c = 0b1010_0101
    let d = 0o755
    let e = 1_000_000
    a + b + c + d + e
}

pub fn range_flow() -> U64 ! {} {
    let acc = 0
    for i in 0..LIMIT {
        if i == 2 {
            continue
        }
        if i == 6 {
            break
        }
        acc += i
    }
    acc
}

pub fn range_early_return(target: U64) -> U64 ! {} {
    for i in 0..10 {
        if i == target {
            return i * 3
        }
    }
    99
}

pub fn nested_range(rows: U64, cols: U64) -> U64 ! {} {
    let acc = 0
    for r in 0..rows {
        for c in 0..cols {
            acc += r * 10 + c
        }
    }
    acc
}

pub fn signed_range() -> I64 ! {} {
    let acc: I64 = 0
    for i in -3..4 {
        acc += i
    }
    acc
}

pub fn wildcard_and_empty() -> U64 ! {} {
    let count = 0
    for _ in 0..5 {
        count += 1
    }
    for j in 5..5 {
        count += j + 100
    }
    for k in 8..3 {
        count += k + 200
    }
    count
}

pub fn end_eval_once() -> U64 ! {} {
    let n = 4
    let ticks = 0
    for i in 0..n {
        n += 10
        ticks += i
    }
    ticks
}
";

    let ast1 = parse_module("radix_for.sn", raw_src).map_err(|e| format!("parse1: {e:?}"))?;
    let formatted = format_module(&ast1);
    let ast2 = parse_module("radix_for.sn", &formatted).map_err(|e| format!("parse2: {e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");
    assert!(
        formatted.contains("for i in 0..LIMIT {"),
        "unexpected formatted for-range:\n{formatted}"
    );

    let driver_c = r#"
#include "radix_for_exec.h"
#include <stdint.h>
#include <stdio.h>

int main(void) {
    uint64_t expected_radix = 0xFF00ull + 0x1A2Bull + 0xA5ull + 0755ull + 1000000ull;
    if (sn_radix_sum() != expected_radix) {
        fprintf(stderr, "radix_sum\n"); return 1;
    }
    if (sn_range_flow() != (0u + 1u + 3u + 4u + 5u)) {
        fprintf(stderr, "range_flow\n"); return 2;
    }
    if (sn_range_early_return(4u) != 12u || sn_range_early_return(20u) != 99u) {
        fprintf(stderr, "range_early_return\n"); return 3;
    }
    if (sn_nested_range(3u, 2u) != (0u + 1u + 10u + 11u + 20u + 21u)) {
        fprintf(stderr, "nested_range\n"); return 4;
    }
    if (sn_signed_range() != 0) {
        fprintf(stderr, "signed_range\n"); return 5;
    }
    if (sn_wildcard_and_empty() != 5u) {
        fprintf(stderr, "wildcard_and_empty\n"); return 6;
    }
    if (sn_end_eval_once() != 6u) {
        fprintf(stderr, "end_eval_once\n"); return 7;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("radix_for_exec", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "radix_for_exec failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    for (label, bad_src, expected_code) in [
        (
            "empty_hex",
            "pub fn f() -> U64 ! {} { 0x }\n",
            "LEX_INT_LITERAL",
        ),
        (
            "under_hex",
            "pub fn f() -> U64 ! {} { 0x_ }\n",
            "LEX_INT_LITERAL",
        ),
        (
            "bad_hex_dig",
            "pub fn f() -> U64 ! {} { 0x1G }\n",
            "LEX_INT_LITERAL",
        ),
        (
            "bad_bin_dig",
            "pub fn f() -> U64 ! {} { 0b2 }\n",
            "LEX_INT_LITERAL",
        ),
        (
            "bad_oct_dig",
            "pub fn f() -> U64 ! {} { 0o8 }\n",
            "LEX_INT_LITERAL",
        ),
        (
            "overflow_hex",
            "pub fn f() -> U64 ! {} { 0x1_0000_0000_0000_0000 }\n",
            "LEX_INT_RANGE",
        ),
        (
            "overflow_dec",
            "pub fn f() -> U64 ! {} { 18446744073709551616 }\n",
            "LEX_INT_RANGE",
        ),
        (
            "secret_end",
            "pub fn f(k: Secret<U64>) -> Unit ! {} {\n    for i in 0..k {\n        let _x = i\n    }\n}\n",
            "SN_INV_01",
        ),
        (
            "secret_start",
            "pub fn f(k: Secret<U64>) -> Unit ! {} {\n    for i in k..10 {\n        let _x = i\n    }\n}\n",
            "SN_INV_01",
        ),
    ] {
        let Err(errs) = check_source(label, bad_src) else {
            return Err(format!("expected {expected_code} error on {label}"));
        };
        assert!(
            errs.iter().any(|d| d.code == expected_code),
            "missing {expected_code} on {label}: {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn u64_full_range_literals_and_newline_paren_separation_execute_under_ubsan() -> Result<(), String>
{
    let src = "\
const FNV1A_OFFSET_BASIS: U64 = 0xcbf2_9ce4_8422_2325
const FNV1A_PRIME: U64 = 0x0000_0100_0000_01b3
const U64_MAX_VAL: U64 = 0xFFFF_FFFF_FFFF_FFFF
const HIGH_BIT: U64 = 0x8000_0000_0000_0000

pub fn fnv1a64_init() -> U64 ! {} {
    FNV1A_OFFSET_BASIS
}

pub fn fnv1a64_step(hash: U64, byte: U8) -> U64 ! {} {
    let b: U64 = byte
    wrap_mul(hash ^ b, FNV1A_PRIME)
}

pub fn u64_max() -> U64 ! {} {
    18_446_744_073_709_551_615
}

pub fn u64_max_const() -> U64 ! {} {
    U64_MAX_VAL
}

pub fn high_bit_const() -> U64 ! {} {
    HIGH_BIT
}

pub fn i64_min() -> I64 ! {} {
    -9223372036854775808
}

pub fn newline_paren_math(a: U64) -> U64 ! {} {
    let x = a
    (x + 1) * 2
}
";
    let parsed = parse_module("u64_nl.sn", src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&parsed);
    assert!(
        formatted.contains("let x = a\n    (x + 1) * 2"),
        "formatter merged newline paren or dropped precedence parens:\n{formatted}"
    );
    let _module = check_source("u64_nl.sn", &formatted).map_err(|e| format!("check: {e:?}"))?;

    let driver_c = r#"
#include "u64_nl.h"
#include <limits.h>
#include <stdint.h>
#include <stdio.h>

int main(void) {
    const char *msg = "Prangri";
    uint64_t h_got = sn_fnv1a64_init();
    uint64_t h_exp = 0xcbf29ce484222325ull;
    size_t i = 0u;
    for (i = 0u; msg[i] != '\0'; ++i) {
        uint8_t byte = (uint8_t)msg[i];
        h_got = sn_fnv1a64_step(h_got, byte);
        h_exp = (h_exp ^ (uint64_t)byte) * 0x00000100000001b3ull;
    }
    if (h_got != h_exp) {
        fprintf(stderr, "fnv1a64 mismatch got=%016llx exp=%016llx\n",
            (unsigned long long)h_got, (unsigned long long)h_exp);
        return 1;
    }
    if (sn_u64_max() != UINT64_MAX || sn_u64_max_const() != UINT64_MAX) {
        fprintf(stderr, "u64_max mismatch\n");
        return 2;
    }
    if (sn_high_bit_const() != 0x8000000000000000ull) {
        fprintf(stderr, "high_bit mismatch\n");
        return 3;
    }
    if (sn_i64_min() != INT64_MIN) {
        fprintf(stderr, "i64_min mismatch got=%lld\n", (long long)sn_i64_min());
        return 4;
    }
    if (sn_newline_paren_math(5ull) != 12ull) {
        fprintf(stderr, "newline_paren_math mismatch\n");
        return 5;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("u64_nl", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "u64_nl failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

#[test]
fn v01_yield_hoisting_multi_block_subframes_and_offset_slices_under_ubsan() -> Result<(), String> {
    let src = "\
pub struct Metric {
    count: U32,
    total: U64,
}

extern fn step_u8(x: U8) -> U8 ! {Io}
extern fn step_timer(seed: U64) -> U64 ! {Timer}
extern fn step_emit(tag: U32, msg: Str) -> U64 ! {Io}

fn pure_mix(a: U64, b: U64) -> U64 ! {} {
    a + b + 3
}

pub fn child_small(x: U8) -> U8 ! {Io} {
    let out = step_u8(x)
    out
}

pub fn child_large(a: U64, b: U64, msg: Str) -> U64 ! {Io, Timer} {
    let t0 = step_timer(a)
    let m = Metric { count: msg.len, total: pure_mix(t0, b) }
    let maybe: Option<U64> = Some(m.total)
    let e0 = step_emit(m.count, msg)
    let saved = match maybe {
        Some(v) => v,
        None => 0,
    }
    let t1 = step_timer(e0 + saved)
    t1 + m.total + msg.len
}

pub fn parent_pipeline(seed: U64, label: Str) -> U64 ! {Io, Timer} {
    let s: U8 = 7
    let small = child_small(s)
    let small_u64: U64 = small
    let large = child_large(seed, small_u64, label)
    large + small_u64
}

pub fn loop_yield(rounds: U32) -> U64 ! {Timer} {
    let i: U32 = 0
    let acc: U64 = 0
    while i < rounds {
        acc = step_timer(acc + i)
        i += 1
    }
    acc
}
";
    let ast = parse_module("yield_hoist.sn", src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&ast);
    let module = check_source("yield_hoist.sn", &formatted).map_err(|e| format!("check: {e:?}"))?;

    let small_fn = module
        .functions
        .iter()
        .find(|f| f.name == "child_small")
        .ok_or("missing child_small")?;
    let large_fn = module
        .functions
        .iter()
        .find(|f| f.name == "child_large")
        .ok_or("missing child_large")?;
    let parent_fn = module
        .functions
        .iter()
        .find(|f| f.name == "parent_pipeline")
        .ok_or("missing parent_pipeline")?;

    // Pure helpers must not occupy suspension subframes.
    assert!(
        !large_fn
            .frame_layout
            .subframe_unions
            .iter()
            .any(|(c, _)| c == "pure_mix"),
        "pure_mix leaked into subframe_unions: {:?}",
        large_fn.frame_layout.subframe_unions
    );
    assert_eq!(large_fn.frame_layout.yield_points.len(), 3);
    assert!(large_fn.frame_layout.state_count >= 4);
    assert!(
        large_fn
            .frame_layout
            .live_slots
            .iter()
            .all(|s| s.ty.is_pointer_free())
    );
    assert!(
        large_fn
            .frame_layout
            .live_slots
            .iter()
            .any(|s| matches!(s.ty, srx_sn::ir::IrTy::Str) && s.size == 16)
    );
    assert!(
        large_fn
            .frame_layout
            .live_slots
            .iter()
            .any(|s| matches!(s.ty, srx_sn::ir::IrTy::Option(_)) && s.size == 16)
    );

    // Subframe sizes must be computed (not hardcoded 32) and siblings must overlap via max().
    let small_bytes = small_fn.frame_layout.frame_bytes;
    let large_bytes = large_fn.frame_layout.frame_bytes;
    assert_ne!(small_bytes, large_bytes);
    assert_ne!(large_bytes, 32);
    assert!(
        parent_fn
            .frame_layout
            .subframe_unions
            .contains(&("child_small".to_owned(), small_bytes)),
        "missing computed child_small subframe in {:?}",
        parent_fn.frame_layout.subframe_unions
    );
    assert!(
        parent_fn
            .frame_layout
            .subframe_unions
            .contains(&("child_large".to_owned(), large_bytes)),
        "missing computed child_large subframe in {:?}",
        parent_fn.frame_layout.subframe_unions
    );
    let parent_header_and_locals = parent_fn
        .frame_layout
        .live_slots
        .iter()
        .map(|s| s.offset + s.size)
        .max()
        .unwrap_or(8);
    assert!(
        parent_fn.frame_layout.frame_bytes < parent_header_and_locals + small_bytes + large_bytes,
        "disjoint sibling subframes did not overlap: frame={} locals={} small={} large={}",
        parent_fn.frame_layout.frame_bytes,
        parent_header_and_locals,
        small_bytes,
        large_bytes
    );

    let artifacts = emit_c11(&module, "yield_hoist").map_err(|e| format!("emit: {e:?}"))?;
    assert!(
        artifacts
            .c_source
            .contains("typedef struct Frame_child_large")
    );
    assert!(artifacts.c_source.contains(&format!(
        "SRX_STATIC_ASSERT(sizeof(Frame_child_large_t) == {}u,",
        large_bytes
    )));
    assert!(artifacts.c_source.contains("srx_slice_t"));
    assert!(artifacts.c_source.contains("while (sn_done == 0u)"));
    for st in 0..4 {
        assert!(
            artifacts.c_source.contains(&format!("case {st}u:")),
            "missing state case {st}u in emitted C11"
        );
    }
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(!artifacts.c_source.contains("longjmp"));

    // Verify zero raw pointer fields exist inside any Frame_*_t struct.
    let mut scan = artifacts.c_source.as_str();
    while let Some(pos) = scan.find("typedef struct Frame_") {
        let after = &scan[pos..];
        let end = after
            .find("} Frame_")
            .ok_or("unterminated Frame_ struct typedef")?;
        let frame_def = &after[..end];
        assert!(
            !frame_def.contains('*'),
            "raw pointer found inside Frame_ struct:\n{frame_def}"
        );
        scan = &after[end + 8..];
    }

    let driver_c = r#"
#include "yield_hoist.h"
#include <stdint.h>
#include <stdio.h>

static uint32_t g_trace[16];
static uint32_t g_trace_len = 0u;

static void record(uint32_t id) {
    if (g_trace_len < 16u) {
        g_trace[g_trace_len] = id;
        g_trace_len += 1u;
    }
}

uint8_t step_u8(uint8_t x) {
    record(1u);
    return (uint8_t)(x + 2u);
}

uint64_t step_timer(uint64_t seed) {
    record(2u);
    return seed + 10u;
}

uint64_t step_emit(uint32_t tag, srx_slice_t msg) {
    record(3u);
    if (tag != msg.len || msg.arena_id != 7u || msg.offset != 13u) {
        return 0u;
    }
    return (uint64_t)msg.len * 100u + (uint64_t)msg.offset;
}

int main(void) {
    srx_slice_t label = {7u, 13u, 5u, 0u};
    uint64_t got = sn_parent_pipeline(100ull, label);
    /*
      small = step_u8(7) = 9
      t0 = step_timer(100) = 110
      m.total = pure_mix(110, 9) = 122
      e0 = step_emit(5, label) = 513
      saved = 122
      t1 = step_timer(513 + 122) = 645
      large = 645 + 122 + 5 = 772
      parent = 772 + 9 = 781
    */
    if (got != 781ull) {
        fprintf(stderr, "parent_pipeline mismatch: got=%llu exp=781\n",
            (unsigned long long)got);
        return 1;
    }
    if (g_trace_len != 4u || g_trace[0] != 1u || g_trace[1] != 2u ||
        g_trace[2] != 3u || g_trace[3] != 2u) {
        fprintf(stderr, "trace mismatch len=%u\n", g_trace_len);
        return 2;
    }
    g_trace_len = 0u;
    uint64_t loop_got = sn_loop_yield(3u);
    /* i=0: 0+0+10=10, i=1: 10+1+10=21, i=2: 21+2+10=33 */
    if (loop_got != 33ull || g_trace_len != 3u) {
        fprintf(stderr, "loop_yield mismatch: got=%llu len=%u\n",
            (unsigned long long)loop_got, g_trace_len);
        return 3;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("yield_hoist", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "yield_hoist failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    // Ensure SN_IR_03 still rejects LockGuard held across yielding calls.
    let lock_src = "\
extern fn acquire_lock() -> LockGuard ! {}
extern fn yield_io() -> U64 ! {Io}
pub fn bad_lock() -> U64 ! {Io} {
    let g = acquire_lock()
    yield_io()
}
";
    let lock_errs = check_source("bad_lock.sn", lock_src)
        .err()
        .ok_or("expected SN_IR_03 for LockGuard held across yield")?;
    assert!(lock_errs.iter().any(|d| d.code == "SN_IR_03"));

    // Ensure SN_IR_02 still rejects effectful recursion.
    let rec_src = "\
extern fn yield_io() -> U64 ! {Io}
pub fn bad_rec(n: U64) -> U64 ! {Io} {
    let _ = yield_io()
    if n == 0 {
        0
    } else {
        bad_rec(n - 1)
    }
}
";
    let rec_errs = check_source("bad_rec.sn", rec_src)
        .err()
        .ok_or("expected SN_IR_02 for effectful recursion")?;
    assert!(rec_errs.iter().any(|d| d.code == "SN_IR_02"));

    Ok(())
}

#[test]
fn v02_modules_manifest_visibility_lockfile_and_c11_under_ubsan() -> Result<(), String> {
    let dir = temp_dir("v02-modules");
    let math_src_dir = dir.join("mathlib/src");
    let app_src_dir = dir.join("app/src");
    fs::create_dir_all(&math_src_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&app_src_dir).map_err(|e| e.to_string())?;

    fs::write(
        dir.join("mathlib/sn.toml"),
        "[package]\nname = \"mathlib\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        math_src_dir.join("lib.sn"),
        "pub fn scale(x: U64) -> U64 ! {} {\n    x * 2 + secret_helper()\n}\n\nfn secret_helper() -> U64 ! {} {\n    1\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        math_src_dir.join("vec.sn"),
        "pub struct Vec2 {\n    x: U64,\n    y: U64,\n}\n\npub const BIAS: U64 = 5\n\npub fn dot(a: Vec2, b: Vec2) -> U64 ! {} {\n    a.x * b.x + a.y * b.y\n}\n",
    )
    .map_err(|e| e.to_string())?;

    fs::write(
        dir.join("app/sn.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nmathlib = { path = \"../mathlib\" }\n",
    )
    .map_err(|e| e.to_string())?;
    let geom_path = app_src_dir.join("geometry.sn");
    let geom_src = "\
struct Hidden {
    v: U64,
}

pub enum Shape {
    Circle(U64),
    Square(U64),
}

pub fn area(s: Shape) -> U64 ! {} {
    match s {
        Shape::Circle(r) => r * r * 3,
        Shape::Square(w) => w * w,
    }
}
";
    fs::write(&geom_path, geom_src).map_err(|e| e.to_string())?;
    fs::write(
        app_src_dir.join("io_helper.sn"),
        "extern fn ext_tick(v: U64) -> U64 ! {Timer}\n\npub fn timed_bump(v: U64) -> U64 ! {Timer} {\n    let t = ext_tick(v)\n    t + 4\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let app_lib_src = "\
pub use geometry::Shape
use mathlib::vec::Vec2
use mathlib::vec::dot as vec_dot

pub fn run_app(r: U64) -> U64 ! {Timer} {
    let v1 = Vec2 { x: r, y: 2 }
    let v2 = Vec2 { x: 3, y: mathlib::vec::BIAS }
    let d = vec_dot(v1, v2)
    let a = geometry::area(Shape::Circle(r))
    let s = mathlib::scale(d + a)
    let out = io_helper::timed_bump(s)
    out
}
";
    let app_lib_path = app_src_dir.join("lib.sn");
    let parsed = parse_module("lib.sn", app_lib_src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&parsed);
    let reparsed = parse_module("lib.sn", &formatted).map_err(|e| format!("reparse: {e:?}"))?;
    assert_eq!(
        formatted,
        format_module(&reparsed),
        "use/:: fmt not idempotent"
    );
    fs::write(&app_lib_path, &formatted).map_err(|e| e.to_string())?;

    let manifest_path = dir.join("app/sn.toml");
    let (loaded, ir) =
        srx_sn::pkg::check_package(&manifest_path).map_err(|e| format!("pkg check: {e:?}"))?;
    let app_pos = loaded
        .module_order
        .iter()
        .position(|m| m == "app")
        .ok_or("missing app in module_order")?;
    assert_eq!(app_pos, loaded.module_order.len() - 1);

    let run_fn = ir
        .functions
        .iter()
        .find(|f| f.name == "run_app")
        .ok_or("missing run_app")?;
    assert!(
        run_fn
            .frame_layout
            .subframe_unions
            .iter()
            .any(|(callee, _)| callee == "io_helper__timed_bump"),
        "expected cross-module io_helper__timed_bump subframe, got {:?}",
        run_fn.frame_layout.subframe_unions
    );

    // Lockfile generation and SHA-256 tamper rejection.
    let lock_text = srx_sn::pkg::render_lockfile(&loaded.lock);
    srx_sn::pkg::verify_lockfile(&lock_text, &loaded.lock)?;
    fs::write(&geom_path, format!("{geom_src}\n")).map_err(|e| e.to_string())?;
    let (reloaded, _) =
        srx_sn::pkg::check_package(&manifest_path).map_err(|e| format!("recheck: {e:?}"))?;
    assert!(
        srx_sn::pkg::verify_lockfile(&lock_text, &reloaded.lock).is_err(),
        "expected sn.lock drift after editing geometry.sn"
    );
    fs::write(&geom_path, geom_src).map_err(|e| e.to_string())?;

    // Strict ISO C11 + UBSan execution across multi-file + cross-package graph.
    let artifacts = emit_c11(&ir, "app").map_err(|e| format!("emit_c11: {e:?}"))?;
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "app")?;
    let driver_path = out_dir.join("driver.c");
    fs::write(
        &driver_path,
        r#"
#include "app.h"
#include <stdint.h>
#include <stdio.h>

uint64_t ext_tick(uint64_t v) {
    return v + 10ull;
}

int main(void) {
    /*
      r = 4
      v1 = {4, 2}, v2 = {3, 5} -> dot = 12 + 10 = 22
      area(Circle(4)) = 4 * 4 * 3 = 48
      scale(22 + 48) = scale(70) = 70 * 2 + 1 = 141
      timed_bump(141) = (141 + 10) + 4 = 155
    */
    uint64_t got = sn_run_app(4ull);
    if (got != 155ull) {
        fprintf(stderr, "sn_run_app mismatch: got=%llu exp=155\n",
            (unsigned long long)got);
        return 1;
    }
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let bin_path = out_dir.join(format!("app_bin{}", std::env::consts::EXE_SUFFIX));
    let app_c = out_dir.join("app.c");
    let tc = C11Toolchain::detect();
    tc.compile_and_link(
        &out_dir,
        &abi_dir,
        &[&app_c, &driver_path],
        &bin_path,
        false,
        false,
        SanMode::Ubsan,
    )?;
    let run = Command::new(&bin_path)
        .output()
        .map_err(|e| format!("run app_bin: {e}"))?;
    assert!(
        run.status.success(),
        "app_bin failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    // Negative visibility, cycle, missing-module, and unresolved-symbol checks.
    fs::write(
        &app_lib_path,
        "pub fn bad() -> U64 ! {} {\n    mathlib::secret_helper()\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let priv_fn_errs = srx_sn::pkg::check_package(&manifest_path)
        .err()
        .ok_or("expected MOD_PRIVATE for mathlib::secret_helper")?;
    assert!(priv_fn_errs.iter().any(|d| d.code == "MOD_PRIVATE"));

    fs::write(
        &app_lib_path,
        "use geometry::Hidden\npub fn bad() -> U64 ! {} {\n    0\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let priv_ty_errs = srx_sn::pkg::check_package(&manifest_path)
        .err()
        .ok_or("expected MOD_PRIVATE for geometry::Hidden")?;
    assert!(priv_ty_errs.iter().any(|d| d.code == "MOD_PRIVATE"));

    fs::write(
        &app_lib_path,
        "use ghost::run\npub fn bad() -> U64 ! {} {\n    0\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let not_found_errs = srx_sn::pkg::check_package(&manifest_path)
        .err()
        .ok_or("expected MOD_NOT_FOUND for ghost::run")?;
    assert!(not_found_errs.iter().any(|d| d.code == "MOD_NOT_FOUND"));

    fs::write(
        &app_lib_path,
        "use geometry::no_such_fn\npub fn bad() -> U64 ! {} {\n    0\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let unresolved_errs = srx_sn::pkg::check_package(&manifest_path)
        .err()
        .ok_or("expected MOD_UNRESOLVED for geometry::no_such_fn")?;
    assert!(unresolved_errs.iter().any(|d| d.code == "MOD_UNRESOLVED"));

    fs::write(
        app_src_dir.join("cyc_a.sn"),
        "pub fn fa() -> U64 ! {} {\n    cyc_b::fb()\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        app_src_dir.join("cyc_b.sn"),
        "pub fn fb() -> U64 ! {} {\n    cyc_a::fa()\n}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &app_lib_path,
        "pub fn bad() -> U64 ! {} {\n    cyc_a::fa()\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let cyc_errs = srx_sn::pkg::check_package(&manifest_path)
        .err()
        .ok_or("expected MOD_CYCLE for cyc_a <-> cyc_b")?;
    assert!(cyc_errs.iter().any(|d| d.code == "MOD_CYCLE"));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn v02_generics_monomorphization_and_closed_interfaces_under_ubsan() -> Result<(), String> {
    let src = "\
extern fn ext_step(v: U64) -> U64 ! {Timer}

pub struct Pair<A, B> {
    first: A,
    second: B,
}

pub enum Either<L, R> {
    Left(L),
    Right(R),
}

pub struct Rect {
    w: U64,
    h: U64,
}

pub struct Circle {
    r: U64,
}

pub interface Measurable {
    fn score(self: Self) -> U64 ! {}
}

pub interface Stepper {
    fn step(self: Self, n: U64) -> U64 ! {Timer}
}

impl Measurable for Rect {
    fn score(self: Rect) -> U64 ! {} {
        self.w * self.h
    }
}

impl Measurable for Circle {
    fn score(self: Circle) -> U64 ! {} {
        self.r * self.r * 3
    }
}

impl Stepper for Rect {
    fn step(self: Rect, n: U64) -> U64 ! {Timer} {
        let base = ext_step(self.w + n)
        base + self.h
    }
}

impl Stepper for Circle {
    fn step(self: Circle, n: U64) -> U64 ! {Timer} {
        let base = ext_step(self.r + n)
        base * 2
    }
}

fn swap<A, B>(p: Pair<A, B>) -> Pair<B, A> ! {} {
    Pair { first: p.second, second: p.first }
}

fn double_score<T: Measurable>(x: T) -> U64 ! {} {
    x.score() * 2
}

pub fn run_generics(w: U64, h: U64, r: U64) -> U64 ! {} {
    let p: Pair<U64, U32> = Pair::<U64, U32> { first: w, second: as_u32_wrap(h) }
    let s1: Pair<U32, U64> = swap::<U64, U32>(p)
    let s2: Pair<U64, U32> = swap(s1)
    let opt: Option<Pair<U64, U32>> = Some(s2)
    let arr: [Pair<U32, U32>; 2] = [Pair { first: 1, second: 2 }, Pair { first: 3, second: 4 }]
    let from_opt = match opt {
        Some(v) => v.first + v.second,
        None => 0,
    }
    let e1: Either<U64, U32> = Either::<U64, U32>::Left(from_opt)
    let e2: Either<Bool, U64> = Right(r)
    let v1 = match e1 {
        Left(x) => x,
        Right(y) => y,
    }
    let v2 = match e2 {
        Left(flag) => if flag { 1 } else { 0 },
        Right(n) => n,
    }
    let rc = Rect { w: w, h: h }
    let ci = Circle { r: r }
    let bounded = double_score(rc) + double_score(ci)
    let m1: Measurable = Measurable::Rect(rc)
    let m2: Measurable = Measurable::Circle(ci)
    let dispatched = m1.score() + m2.score()
    v1 + v2 + arr[0].first + arr[1].second + bounded + dispatched
}

pub fn run_yielding_interface(w: U64, h: U64, r: U64) -> U64 ! {Timer} {
    let st1: Stepper = Stepper::Rect(Rect { w: w, h: h })
    let st2: Stepper = Stepper::Circle(Circle { r: r })
    let a = st1.step(2)
    let b = st2.step(3)
    a + b
}
";
    let ast = parse_module("generics.sn", src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&ast);
    let ast2 = parse_module("generics.sn", &formatted).map_err(|e| format!("reparse: {e:?}"))?;
    assert_eq!(
        formatted,
        format_module(&ast2),
        "generics/interface formatter not idempotent:\n{formatted}"
    );

    let module = check_source("generics.sn", &formatted).map_err(|e| format!("check: {e:?}"))?;
    let artifacts = emit_c11(&module, "generics").map_err(|e| format!("emit: {e:?}"))?;
    assert!(
        artifacts.c_source.contains("srx_Pair__u64__u32_t")
            || artifacts.header_source.contains("srx_Pair__u64__u32_t")
    );
    assert!(
        artifacts.c_source.contains("srx_Either__u64__u32_t")
            || artifacts.header_source.contains("srx_Either__u64__u32_t")
    );
    assert!(
        artifacts.c_source.contains("srx_Measurable_t")
            || artifacts.header_source.contains("srx_Measurable_t")
    );
    assert!(
        artifacts.c_source.contains("SRX_STATIC_ASSERT(sizeof(")
            || artifacts
                .header_source
                .contains("SRX_STATIC_ASSERT(sizeof(")
    );
    assert!(
        !artifacts.c_source.contains("(*"),
        "unexpected function pointer in C11 output"
    );
    assert!(!artifacts.c_source.contains("setjmp"));
    assert!(!artifacts.c_source.contains("longjmp"));

    let driver_c = r#"
#include "generics.h"
#include <stdint.h>
#include <stdio.h>

uint64_t ext_step(uint64_t v) {
    return v + 10ull;
}

int main(void) {
    /*
      w=3, h=4, r=2
      from_opt = 3+4 = 7, v1 = 7, v2 = 2
      arr[0].first = 1, arr[1].second = 4
      Rect.score = 12, Circle.score = 12
      bounded = 24 + 24 = 48
      dispatched = 12 + 12 = 24
      run_generics = 7 + 2 + 1 + 4 + 48 + 24 = 86
    */
    uint64_t got = sn_run_generics(3ull, 4ull, 2ull);
    if (got != 86ull) {
        fprintf(stderr, "run_generics mismatch: got=%llu exp=86\n", (unsigned long long)got);
        return 1;
    }
    /*
      st1 = Rect(3,4), step(2) = ext_step(3+2) + 4 = 15 + 4 = 19
      st2 = Circle(2), step(3) = ext_step(2+3) * 2 = 15 * 2 = 30
      total = 49
    */
    uint64_t ygot = sn_run_yielding_interface(3ull, 4ull, 2ull);
    if (ygot != 49ull) {
        fprintf(stderr, "run_yielding_interface mismatch: got=%llu exp=49\n",
            (unsigned long long)ygot);
        return 2;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("generics", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "generics failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    // Negative tests: unsatisfied bound, missing method, effect leak, undeclared generic, arity, Secret<T>.
    let bad_bound = "\
pub struct Plain { x: U64 }
pub interface Measurable { fn score(self: Self) -> U64 ! {} }
fn double_score<T: Measurable>(x: T) -> U64 ! {} { x.score() * 2 }
pub fn f(p: Plain) -> U64 ! {} { double_score(p) }
";
    let errs = check_source("bad_bound.sn", bad_bound)
        .err()
        .ok_or("expected GEN_BOUND_UNSAT")?;
    assert!(errs.iter().any(|d| d.code == "GEN_BOUND_UNSAT"), "{errs:?}");

    let bad_missing = "\
pub struct Plain { x: U64 }
pub interface Measurable { fn score(self: Self) -> U64 ! {} }
impl Measurable for Plain {}
pub fn f() -> U64 ! {} { 0 }
";
    let errs = check_source("bad_missing.sn", bad_missing)
        .err()
        .ok_or("expected GEN_IMPL_MISSING")?;
    assert!(
        errs.iter().any(|d| d.code == "GEN_IMPL_MISSING"),
        "{errs:?}"
    );

    let bad_eff = "\
extern fn ping() -> U64 ! {Io}
pub struct Plain { x: U64 }
pub interface Measurable { fn score(self: Self) -> U64 ! {} }
impl Measurable for Plain {
    fn score(self: Plain) -> U64 ! {Io} { ping() }
}
pub fn f() -> U64 ! {} { 0 }
";
    let errs = check_source("bad_eff.sn", bad_eff)
        .err()
        .ok_or("expected GEN_IMPL_EFFECT")?;
    assert!(errs.iter().any(|d| d.code == "GEN_IMPL_EFFECT"), "{errs:?}");

    let bad_bogus = "pub fn f(x: Bogus<U64>) -> U64 ! {} { 0 }\n";
    let errs = check_source("bad_bogus.sn", bad_bogus)
        .err()
        .ok_or("expected GEN_UNRESOLVED_TYPE")?;
    assert!(
        errs.iter().any(|d| d.code == "GEN_UNRESOLVED_TYPE"),
        "{errs:?}"
    );

    let bad_arity = "\
pub struct Pair<A, B> { first: A, second: B }
pub fn f(x: Pair<U64>) -> U64 ! {} { 0 }
";
    let errs = check_source("bad_arity.sn", bad_arity)
        .err()
        .ok_or("expected GEN_ARITY")?;
    assert!(errs.iter().any(|d| d.code == "GEN_ARITY"), "{errs:?}");

    let bad_secret = "\
pub struct Pair<A, B> { first: A, second: B }
pub fn f(x: Pair<Secret<U64>, U32>) -> U64 ! {} { 0 }
";
    let errs = check_source("bad_secret.sn", bad_secret)
        .err()
        .ok_or("expected SN_INV_01 on Pair<Secret<U64>, U32>")?;
    assert!(errs.iter().any(|d| d.code == "SN_INV_01"), "{errs:?}");

    Ok(())
}

#[test]
fn v02_borrows_handles_and_memory_rules_under_ubsan() -> Result<(), String> {
    let src = "\
extern fn ext_tick(v: U64) -> U64 ! {Timer}

pub struct Point {
    x: U64,
    y: U64,
}

pub struct Node {
    val: U64,
    gen: U32,
}

fn read_sum(p: &Point) -> U64 ! {} {
    p.x + p.y
}

fn shift_point(p: &mut Point, dx: U64, dy: U64) -> Unit ! {} {
    p.x += dx
    p.y += dy
}

fn forward_shift(p: &mut Point, d: U64) -> U64 ! {} {
    shift_point(p, d, d * 2)
    read_sum(p)
}

fn add_to_scalar(dst: &mut U64, delta: U64) -> Unit ! {} {
    dst += delta
}

fn bump_array(arr: &mut [U64; 4], idx: U64, delta: U64) -> Unit ! {} {
    arr[idx] += delta
}

fn slab_lookup(nodes: &[Node; 2], h: Handle<Node>) -> Option<U64> ! {} {
    if !h.is_valid() {
        return None
    }
    let idx: U32 = h.index()
    if idx >= 2 {
        return None
    }
    let node = nodes[idx]
    if node.gen == h.generation() {
        Some(node.val)
    } else {
        None
    }
}

pub fn run_borrows_and_handles(x: U64, y: U64) -> U64 ! {Timer} {
    let pt = Point { x: x, y: y }
    let s1 = forward_shift(&mut pt, 3)
    let acc: U64 = 10
    add_to_scalar(&mut acc, 5)
    let nums: [U64; 4] = [1, 2, 3, 4]
    bump_array(&mut nums, 2, 7)

    let h_ok: Handle<Node> = Handle::<Node>::new(1, 7)
    let h_stale: Handle<Node> = handle_new(1, 6)
    let t = ext_tick(s1 + acc + nums[2])
    let pool: [Node; 2] = [Node { val: 11, gen: 1 }, Node { val: 42, gen: 7 }]
    let found = match slab_lookup(&pool, h_ok) {
        Some(v) => v,
        None => 0,
    }
    let stale = match slab_lookup(&pool, h_stale) {
        Some(v) => v,
        None => 99,
    }
    t + found + stale + pt.x + pt.y
}
";
    let ast = parse_module("mem_model.sn", src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&ast);
    let ast2 = parse_module("mem_model.sn", &formatted).map_err(|e| format!("reparse: {e:?}"))?;
    assert_eq!(
        formatted,
        format_module(&ast2),
        "borrow/handle formatter not idempotent:\n{formatted}"
    );
    let module = check_source("mem_model.sn", &formatted).map_err(|e| format!("check: {e:?}"))?;
    let run_fn = module
        .functions
        .iter()
        .find(|f| f.name == "run_borrows_and_handles")
        .ok_or("missing run_borrows_and_handles")?;
    assert!(
        run_fn
            .frame_layout
            .live_slots
            .iter()
            .all(|s| s.ty.is_pointer_free()),
        "yielding frame contained raw pointer: {:?}",
        run_fn.frame_layout.live_slots
    );
    assert!(
        run_fn
            .frame_layout
            .live_slots
            .iter()
            .any(|s| matches!(s.ty, srx_sn::ir::IrTy::Handle(_)) && s.size == 8)
    );

    let driver_c = r#"
#include "mem_model.h"
#include <stdint.h>
#include <stdio.h>

uint64_t ext_tick(uint64_t v) {
    return v + 100ull;
}

int main(void) {
    /*
      x=4, y=5
      forward_shift(&mut pt, 3): pt=(7, 11), s1=18
      acc=15, nums[2]=10
      t = ext_tick(18 + 15 + 10) = 143
      found = 42, stale = 99
      total = 143 + 42 + 99 + 7 + 11 = 302
    */
    uint64_t got = sn_run_borrows_and_handles(4ull, 5ull);
    if (got != 302ull) {
        fprintf(stderr, "mem_model mismatch: got=%llu exp=302\n", (unsigned long long)got);
        return 1;
    }
    return 0;
}
"#;
    let run = compile_link_and_run_c11("mem_model", &formatted, driver_c)?;
    assert!(
        run.status.success(),
        "mem_model failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );

    // SN-MEM-01: non-storable borrows, no escape, no mutation through &T, no mutable aliasing.
    let mem01_cases = [
        ("struct_field", "pub struct Bad { r: &U64 }\n"),
        ("enum_variant", "pub enum Bad { V(&mut U64) }\n"),
        ("return_ref", "pub fn bad(x: &U64) -> &U64 ! {} { x }\n"),
        (
            "return_opt_ref",
            "pub fn bad(x: &U64) -> Option<&U64> ! {} { Some(x) }\n",
        ),
        (
            "let_borrow",
            "pub fn bad() -> U64 ! {} {\n    let x = 1\n    let r = &x\n    0\n}\n",
        ),
        (
            "let_copy_ref",
            "fn bad(x: &U64) -> U64 ! {} {\n    let r = x\n    0\n}\n",
        ),
        (
            "mutate_shared",
            "fn bad(x: &U64) -> Unit ! {} {\n    x = 2\n}\n",
        ),
        (
            "alias_mut_shared",
            "fn f(a: &mut U64, b: &U64) -> Unit ! {} {}\npub fn bad() -> Unit ! {} {\n    let x = 1\n    f(&mut x, &x)\n}\n",
        ),
        (
            "alias_mut_mut",
            "fn f(a: &mut U64, b: &mut U64) -> Unit ! {} {}\npub fn bad() -> Unit ! {} {\n    let x = 1\n    f(&mut x, &mut x)\n}\n",
        ),
    ];
    for (label, bad_src) in mem01_cases {
        let errs = check_source(label, bad_src)
            .err()
            .ok_or_else(|| format!("expected SN_MEM_01 for {label}"))?;
        assert!(
            errs.iter().any(|d| d.code == "SN_MEM_01"),
            "missing SN_MEM_01 for {label}: {errs:?}"
        );
    }

    // SN-MEM-02: borrows cannot cross yielding function boundaries (G12).
    let yield_param =
        "extern fn tick() -> U64 ! {Timer}\npub fn bad(x: &mut U64) -> U64 ! {Timer} { tick() }\n";
    let errs = check_source("yield_param.sn", yield_param)
        .err()
        .ok_or("expected SN_MEM_02 for yielding fn with &mut param")?;
    assert!(errs.iter().any(|d| d.code == "SN_MEM_02"), "{errs:?}");

    let yield_arg = "extern fn ext_mut(p: &mut U64) -> U64 ! {Io}\npub fn bad() -> U64 ! {Io} {\n    let x = 1\n    ext_mut(&mut x)\n}\n";
    let errs = check_source("yield_arg.sn", yield_arg)
        .err()
        .ok_or("expected SN_MEM_02 for borrow passed to yielding call")?;
    assert!(errs.iter().any(|d| d.code == "SN_MEM_02"), "{errs:?}");

    // SN-MEM-03: ! {Alloc} allowed on HostOsSlab, rejected on McuStaticVault (RP2350, G5).
    let alloc_src = "extern fn heap_alloc(n: U64) -> U64 ! {Alloc}\npub fn f() -> U64 ! {Alloc} { heap_alloc(16) }\n";
    assert!(
        srx_sn::check_source_with_profile(
            "alloc.sn",
            alloc_src,
            srx_sn::ir::TargetProfile::HostOsSlab
        )
        .is_ok()
    );
    let mcu_errs = srx_sn::check_source_with_profile(
        "alloc.sn",
        alloc_src,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .err()
    .ok_or("expected SN_MEM_03 on McuStaticVault")?;
    assert!(
        mcu_errs.iter().any(|d| d.code == "SN_MEM_03"),
        "{mcu_errs:?}"
    );

    // SN-MEM-03 via CLI `--profile mcu`.
    let dir = temp_dir("mem03-cli");
    let alloc_path = dir.join("alloc.sn");
    fs::write(&alloc_path, alloc_src).map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cli_host = Command::new(bin)
        .args(["check", "--profile", "host"])
        .arg(&alloc_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(cli_host.status.success(), "expected host profile check ok");
    let cli_mcu = Command::new(bin)
        .args(["check", "--profile", "mcu"])
        .arg(&alloc_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!cli_mcu.status.success(), "expected mcu profile rejection");
    assert!(
        String::from_utf8_lossy(&cli_mcu.stderr).contains("SN_MEM_03"),
        "expected SN_MEM_03 in stderr: {}",
        String::from_utf8_lossy(&cli_mcu.stderr)
    );
    let _ = fs::remove_dir_all(&dir);

    // SN-MEM-04: Secret<T> forbidden inside Handle<T>, SlabPool<T>, and FrameArena<T>.
    for bad_ty in [
        "Handle<Secret<U64>>",
        "SlabPool<Secret<U64>>",
        "FrameArena<Secret<U64>>",
    ] {
        let bad_src = format!("pub fn bad(x: {bad_ty}) -> U64 ! {{}} {{ 0 }}\n");
        let errs = check_source("bad_mem04.sn", &bad_src)
            .err()
            .ok_or_else(|| format!("expected SN_MEM_04 for {bad_ty}"))?;
        assert!(
            errs.iter().any(|d| d.code == "SN_MEM_04"),
            "missing SN_MEM_04 for {bad_ty}: {errs:?}"
        );
    }

    Ok(())
}

#[test]
fn cp2_span_free_body_hash_and_pass3_merkle_dep_env_hash() -> Result<(), String> {
    let v1 = "\
pub fn leaf(x: U64) -> U64 ! {} {
    x + 1
}
pub fn caller(x: U64) -> U64 ! {} {
    leaf(x)
}
";
    let v1_comments = "\
// leading comment shifts every line and byte span
pub fn leaf(x: U64) -> U64 ! {} {
    // inner comment
    x + 1
}
pub fn caller(x: U64) -> U64 ! {} {
    leaf(x)
}
";
    let m1 = check_source("h1.sn", v1).map_err(|e| format!("{e:?}"))?;
    let m1c = check_source("h1.sn", v1_comments).map_err(|e| format!("{e:?}"))?;
    assert_eq!(m1.functions[0].body_hash, m1c.functions[0].body_hash);
    assert_eq!(m1.functions[1].body_hash, m1c.functions[1].body_hash);
    assert_ne!(m1.source_hash, m1c.source_hash);

    // Changing leaf's return type changes leaf.sig_hash and propagates into caller.dep_env_hash.
    let v2 = "\
pub fn leaf(x: U64) -> U32 ! {} {
    as_u32_wrap(x + 1)
}
pub fn caller(x: U64) -> U64 ! {} {
    leaf(x)
}
";
    let m2 = check_source("h1.sn", v2).map_err(|e| format!("{e:?}"))?;
    assert_ne!(m1.functions[0].sig_hash, m2.functions[0].sig_hash);
    assert_ne!(m1.functions[1].dep_env_hash, m2.functions[1].dep_env_hash);
    assert_eq!(m1.functions[1].body_hash, m2.functions[1].body_hash);
    Ok(())
}

#[test]
fn cp2_contracts_validation_and_c11_trap_execution() -> Result<(), String> {
    // Default emit-c11 erases contracts; host --contracts=trap enforces them at runtime.
    let src = "\
pub fn bounded_inc(x: U64) -> U64 ! {} requires x < 10 ensures result > x {
    x + 1
}
";
    let src_no_contracts = "\
pub fn bounded_inc(x: U64) -> U64 ! {} {
    x + 1
}
";
    let module = check_source("contract.sn", src).map_err(|e| format!("{e:?}"))?;
    let module_plain =
        check_source("contract.sn", src_no_contracts).map_err(|e| format!("{e:?}"))?;
    assert_eq!(module.functions[0].contracts.len(), 2);
    // body_hash stays contract-free while contract_hash and sig_hash track contracts.
    assert_eq!(
        module.functions[0].body_hash,
        module_plain.functions[0].body_hash
    );
    assert_ne!(
        module.functions[0].contract_hash,
        module_plain.functions[0].contract_hash
    );
    assert_ne!(
        module.functions[0].sig_hash,
        module_plain.functions[0].sig_hash
    );

    let erased = emit_c11(&module, "contract").map_err(|e| format!("{e:?}"))?;
    let plain = emit_c11(&module_plain, "contract").map_err(|e| format!("{e:?}"))?;
    assert_eq!(erased.c_source, plain.c_source);
    assert_eq!(erased.header_source, plain.header_source);
    assert!(!erased.c_source.contains("if (!("));

    let trap_opts = srx_sn::c11::C11Options {
        contract_mode: srx_sn::c11::ContractMode::Trap,
        target_profile: srx_sn::ir::TargetProfile::HOST,
        ..srx_sn::c11::C11Options::default()
    };
    let trapped = srx_sn::c11::emit_c11_with_options(&module, "contract", trap_opts)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        trapped
            .c_source
            .contains("if (!(sn_v_x < 10u)) { srx_sn_trap(); }")
            || trapped.c_source.contains("srx_sn_trap();")
    );

    // map-trap --line resolves the narrowest contract line entry; --symbol keeps outer fn entry.
    let trap_line = trapped
        .c_source
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("srx_sn_trap();") && l.contains("if (!("))
        .map(|(idx, _)| u32::try_from(idx + 1).unwrap_or(1))
        .ok_or_else(|| "missing contract trap line".to_owned())?;
    let by_line = srx_sn::c11::lookup_trap_by_c_line(&trapped.source_map_yaml, trap_line)?;
    let by_sym = srx_sn::c11::lookup_trap_by_c_symbol(&trapped.source_map_yaml, "sn_bounded_inc")?;
    assert_eq!(by_line.fn_path, "bounded_inc");
    assert_eq!(by_line.line, 1);
    assert!(by_sym.c_start_line <= by_line.c_start_line);
    assert!(by_sym.c_end_line >= by_line.c_end_line);

    // Reject --contracts=trap on RP2350 profile.
    let mcu_opts = srx_sn::c11::C11Options {
        contract_mode: srx_sn::c11::ContractMode::Trap,
        target_profile: srx_sn::ir::TargetProfile::MCU_RP2350,
        ..srx_sn::c11::C11Options::default()
    };
    assert!(
        srx_sn::c11::emit_c11_with_options(&module, "contract", mcu_opts)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "C11_CONTRACT_TRAP_MCU"))
    );

    let driver_ok = r#"
#include "contract_ok.h"
#include <stdio.h>
int main(void) {
    uint64_t r = sn_bounded_inc(5u);
    if (r != 6u) { fprintf(stderr, "bad r=%llu\n", (unsigned long long)r); return 2; }
    return 0;
}
"#;
    let out_ok = compile_link_and_run_c11_with_opts("contract_ok", src, driver_ok, trap_opts)?;
    assert!(out_ok.status.success(), "expected ok contract run");

    let driver_trap = r#"
#include "contract_trap.h"
int main(void) {
    (void)sn_bounded_inc(20u);
    return 0;
}
"#;
    let out_trap =
        compile_link_and_run_c11_with_opts("contract_trap", src, driver_trap, trap_opts)?;
    assert!(!out_trap.status.success(), "expected requires trap on x=20");

    // Reject impure calls, non-Bool, Secret<T>, and `result`-shadowing contracts.
    let bad_eff = "\
extern fn ping() -> Bool ! {Io}
pub fn f(x: U64) -> U64 ! {} requires ping() { x }
";
    assert!(
        check_source("bad_eff.sn", bad_eff)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_IMPURE"))
    );

    let bad_ty = "pub fn f(x: U64) -> U64 ! {} requires x + 1 { x }\n";
    assert!(
        check_source("bad_ty.sn", bad_ty)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_NOT_BOOL"))
    );

    let bad_sec = "pub fn f(k: Secret<Bytes>) -> U64 ! {} requires ct_eq(k, k) { 0 }\n";
    assert!(
        check_source("bad_sec.sn", bad_sec)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "SN_INV_01"))
    );

    let bad_shadow = "pub fn f(result: U64) -> U64 ! {} ensures result > 0 { result }\n";
    assert!(
        check_source("bad_shadow.sn", bad_shadow)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_SHADOW_RESULT"))
    );

    Ok(())
}

#[test]
fn cp2_lexical_lock_guard_and_no_substring_false_positive() -> Result<(), String> {
    // Plain integer named `my_lock` must NOT trigger SN_IR_03.
    let ok_name = "\
extern fn yield_io() -> Unit ! {Io}
pub fn f() -> Unit ! {Io} {
    let my_lock: U64 = 1
    yield_io()
}
";
    assert!(check_source("ok_name.sn", ok_name).is_ok());

    // Explicit unlock releases LockGuard before yielding call.
    let ok_unlock = "\
extern fn acquire() -> LockGuard ! {}
extern fn unlock(g: LockGuard) -> Unit ! {}
extern fn yield_io() -> Unit ! {Io}
pub fn f() -> Unit ! {Io} {
    let g = acquire()
    unlock(g)
    yield_io()
}
";
    assert!(check_source("ok_unlock.sn", ok_unlock).is_ok());

    // LockGuard scoped inside `if` block does NOT leak past block exit.
    let ok_scope = "\
extern fn acquire() -> LockGuard ! {}
extern fn yield_io() -> Unit ! {Io}
pub fn f(flag: Bool) -> Unit ! {Io} {
    if flag {
        let g = acquire()
    }
    yield_io()
}
";
    assert!(check_source("ok_scope.sn", ok_scope).is_ok());

    // LockGuard held inside nested `if` block rejects yielding call.
    let bad_nested = "\
extern fn acquire() -> LockGuard ! {}
extern fn yield_io() -> Unit ! {Io}
pub fn f(flag: Bool) -> Unit ! {Io} {
    if flag {
        let g = acquire()
        yield_io()
    }
}
";
    assert!(
        check_source("bad_nested.sn", bad_nested)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "SN_IR_03"))
    );

    Ok(())
}

#[test]
fn cp2_recursive_secret_taint_and_allow_secret_extern() -> Result<(), String> {
    // Untagged extern touching Secret<T> fails closed.
    let bad_ext = "extern fn raw_sink(k: Secret<Bytes>) -> Unit ! {}\n";
    assert!(
        check_source("bad_ext.sn", bad_ext)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "SN_INV_01"))
    );

    // @allow_secret opts in explicit extern declaration.
    let ok_ext = "\
@allow_secret
extern fn raw_sink(k: Secret<Bytes>) -> Unit ! {}
pub fn run(k: Secret<Bytes>) -> Unit ! {} {
    raw_sink(k)
}
";
    let formatted = srx_sn::frontend::format_module(
        &srx_sn::frontend::parse_module("ok_ext.sn", ok_ext).map_err(|e| format!("{e:?}"))?,
    );
    assert!(formatted.contains("@allow_secret"));
    assert!(check_source("ok_ext.sn", &formatted).is_ok());

    // Method call not in allowlist on Secret<T> fails closed.
    let bad_method = "pub fn f(k: Secret<Bytes>) -> U64 ! {} { k.custom_leak() }\n";
    assert!(
        check_source("bad_method.sn", bad_method)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "SN_INV_01"))
    );

    // Secret in struct literal or if condition fails closed.
    let bad_if = "pub fn f(k: Secret<Bool>) -> U64 ! {} { if k { 1 } else { 0 } }\n";
    assert!(
        check_source("bad_if.sn", bad_if)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "SN_INV_01"))
    );

    Ok(())
}

#[test]
fn cp2_mcu_rp2350_checks_c11_crypto_scan_freestanding_memcpy_and_cli() -> Result<(), String> {
    // Aes256GcmSivHostOnly rejected on RP2350.
    let host_only = "pub fn f() -> U64 ! {} { let _s = \"Aes256GcmSivHostOnly\"\n 0 }\n";
    assert!(
        srx_sn::check_source_with_profile(
            "ho.sn",
            host_only,
            srx_sn::ir::TargetProfile::MCU_RP2350
        )
        .err()
        .is_some_and(|e| e.iter().any(|d| d.code == "PQC_PROFILE"))
    );

    // Pure recursion rejected on RP2350 with MCU_REC, allowed on Host.
    let pure_rec = "\
pub fn fact(n: U64) -> U64 ! {} {
    if n == 0 { 1 } else { n * fact(n - 1) }
}
";
    assert!(check_source("rec.sn", pure_rec).is_ok());
    assert!(
        srx_sn::check_source_with_profile(
            "rec.sn",
            pure_rec,
            srx_sn::ir::TargetProfile::MCU_RP2350
        )
        .err()
        .is_some_and(|e| e.iter().any(|d| d.code == "MCU_REC"))
    );

    // Secondary 4-token crypto scan in c11.rs.
    for tok in ["subtle", "zeroize", "HostOsSlab", "McuStaticVault"] {
        let src = format!("pub fn use_{tok}() -> U64 ! {{}} {{ 0 }}\n");
        let m = check_source("tok.sn", &src).map_err(|e| format!("{e:?}"))?;
        let err = emit_c11(&m, "tok")
            .err()
            .ok_or_else(|| format!("expected C11_NO_CRYPTO for {tok}"))?;
        assert!(err.iter().any(|d| d.code == "C11_NO_CRYPTO"), "{err:?}");
    }

    // Freestanding srx_sn_memcpy emitted when needed and <string.h> guarded inside __STDC_HOSTED__.
    let clean = check_source(
        "clean.sn",
        "pub fn add_i64(a: I64, b: I64) -> I64 ! {} { wrap_add(a, b) }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let art = emit_c11(&clean, "clean").map_err(|e| format!("{e:?}"))?;
    assert!(art.c_source.contains("static void srx_sn_memcpy("));
    assert!(
        art.c_source
            .contains("/* Generated by srx-sn Backend Tier 1")
    );

    // CLI budget --json emits "advisory":true and check --json reports real @fn:k handle.
    let dir = temp_dir("cp2-cli");
    let ok_path = dir.join("ok.sn");
    let bad_path = dir.join("bad.sn");
    fs::write(&ok_path, "pub fn alpha() -> U64 ! {} { 1 }\n").map_err(|e| e.to_string())?;
    fs::write(
        &bad_path,
        "pub fn alpha() -> U64 ! {} { 1 }\npub fn beta(k: Secret<Bytes>) -> Bool ! {} { k == k }\n",
    )
    .map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let budget_out = Command::new(bin)
        .args(["budget", "--json"])
        .arg(&ok_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(budget_out.status.success());
    let b_str = String::from_utf8_lossy(&budget_out.stdout);
    assert!(b_str.contains("\"advisory\":true"), "got: {b_str}");
    assert!(
        b_str.contains("\"crypto_arena_bytes\":24576"),
        "got: {b_str}"
    );

    let check_out = Command::new(bin)
        .args(["check", "--json"])
        .arg(&bad_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(check_out.status.code(), Some(1));
    let c_str = String::from_utf8_lossy(&check_out.stdout);
    assert!(c_str.contains("\"h\":\"@fn:1\""), "got: {c_str}");

    // Unknown flag on check returns exit 3.
    let bad_flag = Command::new(bin)
        .args(["check", "--bogus-flag"])
        .arg(&ok_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad_flag.status.code(), Some(3));

    // cas-patch --batch-manifest applies multi-op patch end-to-end.
    let cache_dir = dir.join("cache");
    let target = dir.join("mod.sn");
    let target_src = "pub fn a() -> U64 ! {} {\n    1\n}\n\npub fn b() -> U64 ! {} {\n    2\n}\n";
    fs::write(&target, target_src).map_err(|e| e.to_string())?;
    let idx_out = Command::new(bin)
        .args(["cas-index", "--epoch", "1", "--cache-dir"])
        .arg(&cache_dir)
        .arg(&target)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        idx_out.status.success(),
        "{}",
        String::from_utf8_lossy(&idx_out.stderr)
    );
    let sc =
        srx_sn::cas::load_lease_sidecar(&cache_dir, 1, &target).map_err(|e| format!("{e:?}"))?;
    let patch_file = dir.join("patch.sn");
    fs::write(&patch_file, "pub fn b() -> U64 ! {} {\n    99\n}\n").map_err(|e| e.to_string())?;
    let manifest_path = dir.join("batch.json");
    let escape_json_path = |p: &Path| {
        p.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    };
    let manifest = format!(
        "[{{\"target_file\":\"{}\",\"handle\":\"{}\",\"expect_body_hash\":\"{}\",\"expect_sig_hash\":\"{}\",\"expect_file_hash\":\"{}\",\"patch_file\":\"{}\"}}]",
        escape_json_path(&target),
        sc.functions[1].handle,
        sc.functions[1].body_hash,
        sc.functions[1].sig_hash,
        sc.file_hash,
        escape_json_path(&patch_file)
    );
    fs::write(&manifest_path, manifest).map_err(|e| e.to_string())?;
    let bp_out = Command::new(bin)
        .args(["cas-patch", "--epoch", "1", "--cache-dir"])
        .arg(&cache_dir)
        .arg("--batch-manifest")
        .arg(&manifest_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        bp_out.status.success(),
        "{}",
        String::from_utf8_lossy(&bp_out.stderr)
    );
    let patched = fs::read_to_string(&target).map_err(|e| e.to_string())?;
    assert!(
        patched.contains("99") && patched.contains("pub fn a()"),
        "got: {patched}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cp3_guide_single_source_and_crate_export_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let index = srx_sn::guide::render_stdlib_index();
    let crypto = srx_sn::guide::render_crypto_index();
    assert!(index.contains(&crypto));
    assert!(index.contains("non_yielding:"));
    assert!(!index.contains("Stage 1"));
    assert!(!crypto.contains("Stage 1"));
    assert!(
        srx_sn::guide::estimate_token_count(&index) <= 1500,
        "stdlib index exceeded 1500 tokens"
    );
    assert!(
        srx_sn::guide::estimate_token_count(&crypto) <= srx_sn::guide::MAX_CRYPTO_INDEX_TOKENS,
        "crypto index exceeded 260 tokens"
    );

    let parse_pub_mods = |rel: &str| -> Result<Vec<String>, String> {
        let path = manifest_dir.join(rel);
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("failed reading {}: {e}", path.display()))?;
        let mut mods = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("pub mod ")
                && let Some(name) = rest.strip_suffix(';')
            {
                mods.push(name.trim().to_owned());
            }
        }
        Ok(mods)
    };

    let base_mods = parse_pub_mods("../sn-base/src/lib.rs")?;
    let sys_mods = parse_pub_mods("../sn-sys/src/lib.rs")?;
    assert!(!base_mods.is_empty() && !sys_mods.is_empty());

    let excluded = [
        "aead", "ed25519", "mldsa65", "mlkem768", "slhdsa", "vault", "x25519",
    ];
    for m in base_mods.into_iter().chain(sys_mods) {
        if excluded.contains(&m.as_str()) {
            assert!(
                index.contains("tier1_excluded:") && index.contains(&m),
                "excluded module '{m}' missing from tier1_excluded in guide.rs"
            );
        } else {
            assert!(
                index.contains(&m),
                "exported module '{m}' missing from guide::render_stdlib_index()"
            );
        }
    }
    Ok(())
}

#[test]
fn cp3_sn_base_target_profile_source_parity() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let crypto_rs = fs::read_to_string(manifest_dir.join("../sn-sys/src/crypto.rs"))
        .map_err(|e| format!("failed reading sn-sys/src/crypto.rs: {e}"))?;
    let start = crypto_rs
        .find("pub enum TargetProfile")
        .ok_or("missing pub enum TargetProfile in sn-sys/src/crypto.rs")?;
    let tail = &crypto_rs[start..];
    let body_start = tail.find('{').ok_or("missing '{' in TargetProfile")?;
    let body_end = tail.find('}').ok_or("missing '}' in TargetProfile")?;
    let variants: Vec<&str> = tail[body_start + 1..body_end]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(variants, vec!["Host", "McuRp2350"]);
    assert_eq!(srx_sn::ir::TargetProfile::HOST.canonical_name(), "host");
    assert_eq!(
        srx_sn::ir::TargetProfile::MCU_RP2350.canonical_name(),
        "rp2350"
    );
    Ok(())
}

#[test]
fn cp3_c11_nm_object_symbol_allowlist() -> Result<(), String> {
    let tc = C11Toolchain::detect();
    let sn_src = "\
extern fn io_step(v: U64) -> U64 ! {Io}
pub fn combine(a: U64, b: U64) -> U64 ! {Io} {
    let x = io_step(a + b)
    x ^ (a << 1)
}
pub fn check_tag(a: Secret<Bytes>, b: Secret<Bytes>) -> Bool ! {} {
    ct_eq(a, b)
}
";
    let module = check_source("allow.sn", sn_src).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "allow").map_err(|e| format!("{e:?}"))?;
    let dir = temp_dir("cp3-nm-allow");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "allow")?;
    let c_path = out_dir.join("allow.c");
    let obj_path = out_dir.join(format!("allow.{}", tc.obj_ext()));
    tc.compile_obj(&abi_dir, &c_path, &obj_path, false, SanMode::None, false)?;
    let syms = tc.inspect_symbols(&obj_path)?;
    let _ = fs::remove_dir_all(&dir);

    for forbidden in [
        "malloc",
        "free",
        "sbrk",
        "setjmp",
        "longjmp",
        "subtle",
        "zeroize",
        "McuStaticVault",
        "HostOsSlab",
    ] {
        assert!(
            !syms.contains(forbidden),
            "forbidden symbol '{forbidden}' found in nm output:\n{syms}"
        );
    }

    let allowed_sn: &[&str] = &[
        "srx_sn_trap",
        "srx_sn_memcpy",
        "srx_sn_wrap_add_u64",
        "srx_sn_wrap_sub_u64",
        "srx_sn_wrap_mul_u64",
        "srx_sn_div_u64",
        "srx_sn_rem_u64",
        "srx_sn_u64_to_i64",
        "srx_sn_div_i64",
        "srx_sn_rem_i64",
        "srx_sn_shl_u64",
        "srx_sn_shr_u64",
        "srx_sn_pun_u64",
        "sn_combine",
        "sn_check_tag",
        "srx_sn_tadd_u",
        "srx_sn_tsub_u",
        "srx_sn_tmul_u",
        "srx_sn_tadd_s",
        "srx_sn_tsub_s",
        "srx_sn_tmul_s",
        "srx_sn_tneg_s",
        "srx_sn_trange_s",
        "srx_sn_wrap_s",
        "srx_sn_ct_eq",
    ];
    for line in syms.lines() {
        let raw_sym = if let Some((_, rhs)) = line.split_once('|') {
            let tok = rhs.split_whitespace().next().unwrap_or("");
            if let Some(mangled) = tok.strip_prefix('?') {
                mangled.split('@').next().unwrap_or(mangled)
            } else {
                tok
            }
        } else {
            let Some(tok) = line.split_whitespace().last() else {
                continue;
            };
            tok
        };
        let norm = raw_sym.strip_prefix('_').unwrap_or(raw_sym);
        if norm.starts_with("sn_") || norm.starts_with("srx_sn_") {
            assert!(
                allowed_sn.contains(&norm),
                "unexpected sn symbol '{norm}' in nm output:\n{syms}"
            );
        }
    }
    Ok(())
}

#[test]
fn phase_a_contract_parser_scoping_mutation_and_crypto_leaf_hygiene() -> Result<(), String> {
    // Uppercase identifier before `{` must NOT consume the function body as a struct literal.
    let upper = "\
const MAX_VAL: U64 = 100
pub fn bounded(x: U64) -> U64 ! {} requires x <= MAX_VAL ensures result >= x {
    x
}
";
    let m = check_source("upper.sn", upper).map_err(|e| format!("{e:?}"))?;
    assert_eq!(m.functions[0].contracts.len(), 2);

    // Unbound identifier, `result` in requires, `result` on Unit, and single-file const `result` collision.
    let unbound = "pub fn f(x: U64) -> U64 ! {} requires nope > 0 { x }\n";
    assert!(
        check_source("unbound.sn", unbound)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_UNBOUND_IDENT"))
    );
    let res_in_req = "pub fn f(x: U64) -> U64 ! {} requires result > 0 { x }\n";
    assert!(
        check_source("res_in_req.sn", res_in_req)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_UNBOUND_IDENT"))
    );
    let unit_res = "pub fn f(x: U64) -> Unit ! {} ensures result == 0 { }\n";
    assert!(
        check_source("unit_res.sn", unit_res)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_UNIT_RESULT"))
    );
    let const_col = "\
const result: U64 = 5
pub fn f(x: U64) -> U64 ! {} ensures result >= x { x }
";
    assert!(
        check_source("const_col.sn", const_col)
            .err()
            .is_some_and(|e| e.iter().any(|d| d.code == "CONTRACT_SHADOW_RESULT"))
    );

    // Unsupported contract expression forms and floats.
    for (name, src, code) in [
        (
            "if_ct.sn",
            "pub fn f(x: U64) -> U64 ! {} requires if x > 0 { true } else { false } { x }\n",
            "CONTRACT_UNSUPPORTED_EXPR",
        ),
        (
            "try_ct.sn",
            "pub fn f(x: Option<U64>) -> U64 ! {} requires x? == 1 { 0 }\n",
            "CONTRACT_UNSUPPORTED_EXPR",
        ),
        (
            "float_ct.sn",
            "pub fn f(x: F64) -> U64 ! {} requires x == x { 0 }\n",
            "CONTRACT_UNSUPPORTED_EXPR",
        ),
        (
            "borrow_ct.sn",
            "pub fn f(x: U64) -> U64 ! {} requires &x == &x { x }\n",
            "CONTRACT_UNSUPPORTED_EXPR",
        ),
        (
            "mut_param.sn",
            "pub fn f(x: U64) -> U64 ! {} ensures result > x {\n    x = x + 1\n    x\n}\n",
            "CONTRACT_MUTATED_PARAM",
        ),
        (
            "mut_arr.sn",
            "pub fn f(a: [U64; 4]) -> U64 ! {} ensures result == a[0] {\n    a[0] = 9\n    a[0]\n}\n",
            "CONTRACT_MUTATED_PARAM",
        ),
        (
            "leaf_ct.sn",
            "@crypto_leaf\npub fn f(x: U64) -> U64 ! {} requires x > 0 { x }\n",
            "SN_INV_01",
        ),
    ] {
        let errs = check_source(name, src)
            .err()
            .ok_or_else(|| format!("expected failure on {name}"))?;
        assert!(
            errs.iter().any(|d| d.code == code),
            "{name}: expected {code}, got {errs:?}"
        );
    }

    // Generic function and impl method carrying `ensures result >= x`.
    let generic_src = "\
pub interface Bump {
    fn bump(self: Adder, x: U64) -> U64 ! {}
}
pub struct Adder {
    delta: U64,
}
impl Bump for Adder {
    fn bump(self: Adder, x: U64) -> U64 ! {} ensures result >= x {
        x + self.delta
    }
}
pub fn id<T>(x: T) -> T ! {} ensures result == result {
    x
}
pub fn run(a: Adder, x: U64) -> U64 ! {} {
    id::<U64>(a.bump(x))
}
";
    let gm = check_source("gen_ct.sn", generic_src).map_err(|e| format!("{e:?}"))?;
    assert!(gm.functions.iter().any(|f| !f.contracts.is_empty()));

    // Multi-file package where another module defines `const result` must NOT collide.
    let dir = temp_dir("pkg_const_result");
    fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    fs::write(
        dir.join("sn.toml"),
        "[package]\nname = \"ctpkg\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(dir.join("src/other.sn"), "pub const result: U64 = 7\n")
        .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("src/main.sn"),
        "use other::result\npub fn f(x: U64) -> U64 ! {} ensures result >= x {\n    x + 1\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let (_loaded, pm) =
        srx_sn::pkg::check_package(&dir.join("sn.toml")).map_err(|e| format!("{e:?}"))?;
    assert!(pm.functions.iter().any(|f| f.contracts.len() == 1));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

fn run_xtask_bench(args: &[&str]) -> Result<std::process::Output, String> {
    static BUILT: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or_else(|| "failed locating repo root".to_owned())?;
    let binary = BUILT
        .get_or_init(|| build_xtask_bench(repo_root))
        .as_ref()
        .map_err(Clone::clone)?;
    Command::new(binary)
        .current_dir(repo_root)
        .arg("bench")
        .args(args)
        .output()
        .map_err(|e| format!("failed running {} bench {args:?}: {e}", binary.display()))
}

fn build_xtask_bench(repo_root: &Path) -> Result<PathBuf, String> {
    let target_dir = repo_root.join(
        std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| PathBuf::from("crates/sn-xtask/target"), PathBuf::from),
    );
    let out = Command::new(env!("CARGO"))
        .current_dir(repo_root)
        .args(["build", "--quiet", "--manifest-path"])
        .arg(repo_root.join("crates/sn-xtask/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir)
        .output()
        .map_err(|e| format!("failed building sn-xtask: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo build sn-xtask failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let binary = target_dir
        .join("debug")
        .join(format!("sn-xtask{}", std::env::consts::EXE_SUFFIX));
    if !binary.is_file() {
        return Err(format!("cargo build did not produce {}", binary.display()));
    }
    Ok(binary)
}

#[test]
fn cp3_rp2350_check_sram_script_contract() -> Result<(), String> {
    let self_test = run_xtask_bench(&["sram", "--self-test"])?;
    assert!(
        self_test.status.success(),
        "bench sram --self-test failed: stdout={} stderr={}",
        String::from_utf8_lossy(&self_test.stdout),
        String::from_utf8_lossy(&self_test.stderr)
    );

    let default_run = run_xtask_bench(&["sram"])?;
    assert!(
        default_run.status.success(),
        "bench sram default failed: stdout={} stderr={}",
        String::from_utf8_lossy(&default_run.stdout),
        String::from_utf8_lossy(&default_run.stderr)
    );
    let out_str = String::from_utf8_lossy(&default_run.stdout);
    assert!(
        out_str.contains("\"status\":"),
        "expected JSON status in bench sram output: {out_str}"
    );
    Ok(())
}

#[test]
fn phase_a_cas_lock_contracts_emit_candidate_and_json_handles() -> Result<(), String> {
    let dir = temp_dir("cas_lock");
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cache_dir = dir.join("cache");
    let target = dir.join("mod.sn");
    let orig = "\
pub fn helper(x: U64) -> U64 ! {} {
    x + 1
}

pub fn opt_me(x: U64) -> U64 ! {} requires x < 100 ensures result >= x {
    x + x
}
";
    fs::write(&target, orig).map_err(|e| e.to_string())?;

    let idx = Command::new(bin)
        .args(["cas-index", "--epoch", "1", "--cache-dir"])
        .arg(&cache_dir)
        .arg(&target)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        idx.status.success(),
        "{}",
        String::from_utf8_lossy(&idx.stderr)
    );

    // 1. Weakening contract fails closed with exit 2 and FixKind::ContractChange, zero disk write.
    let weak = dir.join("weak.sn");
    fs::write(
        &weak,
        "pub fn opt_me(x: U64) -> U64 ! {} requires x < 100 ensures true {\n    x + x\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let weak_out = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "1",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--target",
            &target.display().to_string(),
            "--handle",
            "@fn:1",
            "--patch-file",
            &weak.display().to_string(),
            "--lock-contracts",
            "--json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(weak_out.status.code(), Some(2));
    let weak_json = String::from_utf8_lossy(&weak_out.stdout);
    assert!(
        weak_json.contains("\"fix_kind\":\"contract_change\""),
        "got: {weak_json}"
    );
    assert!(
        weak_json.contains("\"requires_human_approval\":true"),
        "got: {weak_json}"
    );
    assert_eq!(
        fs::read_to_string(&target).map_err(|e| e.to_string())?,
        orig
    );

    // 2. Adding a second fn inside patch fails single-FnDecl splice check with exit 2.
    let splice = dir.join("splice.sn");
    fs::write(
        &splice,
        "pub fn opt_me(x: U64) -> U64 ! {} requires x < 100 ensures result >= x { x * 2 }\npub fn sneaked() -> U64 ! {} { 0 }\n",
    )
    .map_err(|e| e.to_string())?;
    let splice_out = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "1",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--target",
            &target.display().to_string(),
            "--handle",
            "@fn:1",
            "--patch-file",
            &splice.display().to_string(),
            "--lock-contracts",
            "--json",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(splice_out.status.code(), Some(2));

    // 3. Valid optimization with --emit-candidate writes candidate without mutating target.
    let good = dir.join("good.sn");
    fs::write(
        &good,
        "pub fn opt_me(x: U64) -> U64 ! {} requires x < 100 ensures result >= x {\n    x * 2\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let cand = dir.join("candidate.sn");
    let cand_out = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "1",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--target",
            &target.display().to_string(),
            "--handle",
            "@fn:1",
            "--patch-file",
            &good.display().to_string(),
            "--lock-contracts",
            "--emit-candidate",
            &cand.display().to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        cand_out.status.success(),
        "{}",
        String::from_utf8_lossy(&cand_out.stderr)
    );
    assert_eq!(
        fs::read_to_string(&target).map_err(|e| e.to_string())?,
        orig
    );
    assert!(
        fs::read_to_string(&cand)
            .map_err(|e| e.to_string())?
            .contains("x * 2")
    );

    // 4. Valid optimization without --emit-candidate commits atomically.
    let ok_out = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "1",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--target",
            &target.display().to_string(),
            "--handle",
            "@fn:1",
            "--patch-file",
            &good.display().to_string(),
            "--lock-contracts",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        ok_out.status.success(),
        "{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert!(
        fs::read_to_string(&target)
            .map_err(|e| e.to_string())?
            .contains("x * 2")
    );

    // 5. `check --json` reports assigned `@fn:k` handle (here `@fn:1`, not `@fn:0`).
    let bad = dir.join("bad.sn");
    fs::write(
        &bad,
        "pub fn ok_fn(x: U64) -> U64 ! {} { x }\npub fn bad_fn(x: U64) -> U64 ! {} requires x + 1 { x }\n",
    )
    .map_err(|e| e.to_string())?;
    let chk = Command::new(bin)
        .args(["check", "--json"])
        .arg(&bad)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(chk.status.code(), Some(1));
    let chk_json = String::from_utf8_lossy(&chk.stdout);
    assert!(chk_json.contains("\"h\":\"@fn:1\""), "got: {chk_json}");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_a_contracts_trap_early_return_try_unit_and_yield() -> Result<(), String> {
    let trap_opts = srx_sn::c11::C11Options {
        contract_mode: srx_sn::c11::ContractMode::Trap,
        target_profile: srx_sn::ir::TargetProfile::HOST,
        ..srx_sn::c11::C11Options::default()
    };
    let early_ret = "\
pub fn pick(x: U64) -> U64 ! {} ensures result > 0 {
    if x == 0 {
        return 0
    }
    x
}
";
    let driver_early = r#"
#include "ct_early.h"
int main(void) {
    (void)sn_pick(0u);
    return 0;
}
"#;
    let out_early =
        compile_link_and_run_c11_with_opts("ct_early", early_ret, driver_early, trap_opts)?;
    assert!(
        !out_early.status.success(),
        "expected ensures trap on early return 0"
    );

    let try_src = "\
pub fn unwrap_or_err(v: Option<U64>) -> Option<U64> ! {} ensures result.is_some == 1 {
    let inner = v?
    Some(inner)
}
";
    let try_mod = check_source("ct_try.sn", try_src).map_err(|e| format!("{e:?}"))?;
    let try_art = srx_sn::c11::emit_c11_with_options(&try_mod, "ct_try", trap_opts)
        .map_err(|e| format!("{e:?}"))?;
    assert!(try_art.c_source.matches("srx_sn_trap();").count() >= 2);

    let unit_src = "pub fn noop(x: U64) -> Unit ! {} requires x > 0 ensures x > 0 { }\n";
    let unit_mod = check_source("ct_unit.sn", unit_src).map_err(|e| format!("{e:?}"))?;
    let unit_art = srx_sn::c11::emit_c11_with_options(&unit_mod, "ct_unit", trap_opts)
        .map_err(|e| format!("{e:?}"))?;
    assert!(unit_art.c_source.contains("srx_sn_trap();"));

    let yield_src = "\
extern fn tick() -> Unit ! {Timer}
pub fn yfn(x: U64) -> U64 ! {Timer} requires x > 0 ensures result > x {
    tick()
    x + 1
}
";
    let yield_mod = check_source("ct_yield.sn", yield_src).map_err(|e| format!("{e:?}"))?;
    let yield_art = srx_sn::c11::emit_c11_with_options(&yield_mod, "ct_yield", trap_opts)
        .map_err(|e| format!("{e:?}"))?;
    assert!(yield_art.c_source.matches("srx_sn_trap();").count() >= 2);
    Ok(())
}

#[test]
fn phase_a_ten_thousand_loc_with_contracts_within_100ms() -> Result<(), String> {
    let mut src = String::with_capacity(280_000);
    for i in 0..2_500usize {
        src.push_str(&format!(
            "fn f{i}(x: U32) -> U32 ! {{}} requires x < 1000 ensures result >= x {{\n    let y = x + 1\n    y\n}}\n"
        ));
    }
    assert_eq!(src.lines().count(), 10_000);
    let _ = check_source("bench10k_ct.sn", &src).map_err(|e| format!("{e:?}"))?;
    let mut best_ms = u128::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let module = check_source("bench10k_ct.sn", &src).map_err(|e| format!("{e:?}"))?;
        let elapsed_ms = start.elapsed().as_millis();
        assert_eq!(module.functions.len(), 2_500);
        best_ms = best_ms.min(elapsed_ms);
    }
    let budget_ms: u128 = if cfg!(debug_assertions) { 5_000 } else { 100 };
    assert!(
        best_ms <= budget_ms,
        "10k LOC with contracts took {best_ms} ms (budget {budget_ms} ms)"
    );
    Ok(())
}

#[test]
fn v02_sn_stdlib_packages_verify_locks_mcu_profile_and_execute_under_ubsan() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let tc = C11Toolchain::detect();

    for pkg_dir in ["stdlib/sn-base", "stdlib/sn-sys"] {
        let src_dir = repo_root.join(pkg_dir).join("src");
        let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("sn") {
                continue;
            }
            let raw = fs::read_to_string(&path).map_err(|e| format!("read {path:?}: {e}"))?;
            let ast = parse_module(&path.display().to_string(), &raw)
                .map_err(|e| format!("parse {path:?}: {e:?}"))?;
            let formatted = format_module(&ast);
            assert_eq!(raw, formatted, "non-canonical formatting in {path:?}");
        }
    }

    let base_manifest = repo_root.join("stdlib/sn-base/sn.toml");
    let sys_manifest = repo_root.join("stdlib/sn-sys/sn.toml");

    let (base_pkg, base_ir) = srx_sn::pkg::check_package_with_profile(
        &base_manifest,
        srx_sn::ir::TargetProfile::HostOsSlab,
    )
    .map_err(|e| format!("check sn_base host: {e:?}"))?;
    let (sys_pkg, sys_ir) = srx_sn::pkg::check_package_with_profile(
        &sys_manifest,
        srx_sn::ir::TargetProfile::HostOsSlab,
    )
    .map_err(|e| format!("check sn_sys host: {e:?}"))?;
    assert!(
        base_ir.no_trap_fns >= 30,
        "expected >= 30 @no_trap fns in sn_base, got {}",
        base_ir.no_trap_fns
    );
    assert!(
        base_ir.requires_guard_fns >= 12,
        "expected >= 12 requires-else guards in sn_base, got {}",
        base_ir.requires_guard_fns
    );
    assert!(
        sys_ir.no_trap_fns >= 24,
        "expected >= 24 @no_trap fns in sn_sys, got {}",
        sys_ir.no_trap_fns
    );
    assert!(
        sys_ir.requires_guard_fns >= 6,
        "expected >= 6 requires-else guards in sn_sys, got {}",
        sys_ir.requires_guard_fns
    );

    // Full sn_base includes host-only Aes256GcmSivHostOnly policy; McuStaticVault must reject it (G17.4).
    let mcu_base_errs = srx_sn::pkg::check_package_with_profile(
        &base_manifest,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .err()
    .ok_or("expected PQC_PROFILE rejection for full sn_base under McuStaticVault")?;
    assert!(
        mcu_base_errs.iter().any(|d| d.code == "PQC_PROFILE"),
        "expected PQC_PROFILE on McuStaticVault, got: {mcu_base_errs:?}"
    );

    // MCU-eligible stdlib modules compile cleanly under McuStaticVault with zero Alloc (G5).
    for rel in [
        "stdlib/sn-base/src/math.sn",
        "stdlib/sn-base/src/slice.sn",
        "stdlib/sn-base/src/lease.sn",
        "stdlib/sn-sys/src/spsc.sn",
    ] {
        let path = repo_root.join(rel);
        let src = fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))?;
        let mcu_ir =
            srx_sn::check_source_with_profile(rel, &src, srx_sn::ir::TargetProfile::McuStaticVault)
                .map_err(|e| format!("check {rel} mcu: {e:?}"))?;
        for f in &mcu_ir.functions {
            assert!(
                !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
                "{rel}::{} unexpectedly requires Alloc",
                f.name
            );
        }
    }

    for (name, ir_mod) in [("sn_base", &base_ir), ("sn_sys", &sys_ir)] {
        for f in &ir_mod.functions {
            assert!(
                !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
                "{name}::{} unexpectedly requires Alloc",
                f.name
            );
        }
        let max_struct_bytes = ir_mod.structs.iter().map(|s| s.size).sum::<usize>();
        let max_frame_bytes = ir_mod
            .functions
            .iter()
            .map(|f| f.frame_layout.frame_bytes)
            .max()
            .unwrap_or(0);
        assert!(
            max_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
            "{name} exceeds 256 KiB static SRAM budget: structs={max_struct_bytes} frame={max_frame_bytes}"
        );
    }

    let base_lock = fs::read_to_string(repo_root.join("stdlib/sn-base/sn.lock"))
        .map_err(|e| format!("read sn_base sn.lock: {e}"))?;
    srx_sn::pkg::verify_lockfile(&base_lock, &base_pkg.lock)?;
    let sys_lock = fs::read_to_string(repo_root.join("stdlib/sn-sys/sn.lock"))
        .map_err(|e| format!("read sn_sys sn.lock: {e}"))?;
    srx_sn::pkg::verify_lockfile(&sys_lock, &sys_pkg.lock)?;

    let dir = temp_dir("v02-sn-stdlib-ubsan");

    // Cross-package MCU app importing non-host-only sn_base + sn_sys modules passes McuStaticVault (G5).
    let mcu_app_dir = dir.join("mcu_app");
    let mcu_src_dir = mcu_app_dir.join("src");
    fs::create_dir_all(&mcu_src_dir).map_err(|e| e.to_string())?;
    let base_abs = manifest_dep_path(&repo_root.join("stdlib/sn-base"));
    let sys_abs = manifest_dep_path(&repo_root.join("stdlib/sn-sys"));
    let mcu_manifest = mcu_app_dir.join("sn.toml");
    fs::write(
        &mcu_manifest,
        format!(
            "[package]\nname = \"mcu_app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{base_abs}\" }}\nsn_sys = {{ path = \"{sys_abs}\" }}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        mcu_src_dir.join("lib.sn"),
        r#"use sn_base::math::trap_add_u64
use sn_base::slice::arena_new
use sn_base::lease::slab_new
use sn_sys::spsc::spsc_new
use sn_sys::reactor::reactor_new
use sn_sys::reactor::IdleWaitMode

pub fn mcu_smoke() -> U32 ! {} {
    let _a = arena_new(1)
    let _p = slab_new(2)
    let _s = spsc_new()
    let _r = reactor_new(2, IdleWaitMode::WfiWfeTickless)
    match trap_add_u64(1, 2) {
        Ok(v) => v & 4294967295,
        Err(_e) => 0,
    }
}
"#,
    )
    .map_err(|e| e.to_string())?;
    let (_mcu_pkg, mcu_ir) = srx_sn::pkg::check_package_with_profile(
        &mcu_manifest,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .map_err(|e| format!("check mcu_app under McuStaticVault: {e:?}"))?;
    for f in &mcu_ir.functions {
        assert!(
            !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
            "mcu_app::{} unexpectedly requires Alloc",
            f.name
        );
    }
    for (crate_name, ir_mod, driver_c) in [
        (
            "sn_base",
            &base_ir,
            r#"
#include "sn_base.h"
#include <stdint.h>
SRX_STATIC_ASSERT(sizeof(srx_slice__ArenaSlice_t) == 16u, "ArenaSlice must be 16 B");
SRX_STATIC_ASSERT(sizeof(srx_crypto__PqcSuiteMeta_t) == 24u, "PqcSuiteMeta must be 24 B");
SRX_STATIC_ASSERT(sizeof(srx_crypto__PqcEnvelopeHeader_t) == 24u, "PqcEnvelopeHeader must be 24 B");
int main(void) {
    return sn_sn_base_self_test() == 0u ? 0 : 1;
}
"#,
        ),
        (
            "sn_sys",
            &sys_ir,
            r#"
#include "sn_sys.h"
#include <stdint.h>
SRX_STATIC_ASSERT(sizeof(srx_spsc__SpscRing16_t) > 0u, "SpscRing16 must be sized");
SRX_STATIC_ASSERT(sizeof(srx_reactor__CoreReactor16_t) > 0u, "CoreReactor16 must be sized");
int main(void) {
    return sn_sn_sys_parity_suite() == 0u ? 0 : 1;
}
"#,
        ),
    ] {
        let out_dir = dir.join(crate_name);
        let abi_dir = out_dir.join("abi");
        let artifacts = srx_sn::c11::emit_c11(ir_mod, crate_name)
            .map_err(|e| format!("emit_c11 {crate_name}: {e:?}"))?;
        srx_sn::c11::write_artifacts(&artifacts, &out_dir, &abi_dir, crate_name)?;
        let c_path = out_dir.join(format!("{crate_name}.c"));
        let driver_path = out_dir.join("driver.c");
        let bin_path = out_dir.join(format!("run{}", std::env::consts::EXE_SUFFIX));
        fs::write(&driver_path, driver_c).map_err(|e| e.to_string())?;
        tc.compile_and_link(
            &out_dir,
            &abi_dir,
            &[&c_path, &driver_path],
            &bin_path,
            false,
            false,
            SanMode::Ubsan,
        )?;
        let run = Command::new(&bin_path)
            .output()
            .map_err(|e| format!("run {crate_name}: {e}"))?;
        assert!(
            run.status.success(),
            "{crate_name} parity failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    let stdlib_idx = srx_sn::guide::render_stdlib_index();
    let idx_tokens =
        srx_sn::guide::validate_stdlib_index(&stdlib_idx, srx_sn::guide::MAX_STDLIB_INDEX_TOKENS)?;
    assert!(
        idx_tokens <= srx_sn::guide::MAX_STDLIB_INDEX_TOKENS,
        "stdlib index exceeded token cap: {idx_tokens}"
    );
    assert!(stdlib_idx.contains("stdlib/sn-base"));
    assert!(stdlib_idx.contains("stdlib/sn-sys"));
    Ok(())
}

#[test]
fn v02_field_index_assign_enforces_sn_mem_01_and_executes_under_ubsan() -> Result<(), String> {
    let bad_src = r#"
pub struct BoxArr {
    arr: [U32; 4],
}

pub fn bad(b: &BoxArr) -> U32 ! {} {
    b.arr[0] = 1
    b.arr[0]
}
"#;
    let errs = check_source("bad_field_idx.sn", bad_src)
        .err()
        .ok_or("expected SN_MEM_01 for immutable field-index assign")?;
    assert!(
        errs.iter().any(|d| d.code == "SN_MEM_01"),
        "expected SN_MEM_01, got: {errs:?}"
    );

    let ok_src = r#"
pub struct BoxArr {
    arr: [U32; 4],
}

pub struct Outer {
    inner: BoxArr,
}

pub fn add_slot(b: &mut BoxArr, idx: U32, delta: U32) -> U32 ! {} {
    b.arr[idx] += delta
    b.arr[idx]
}

pub fn run_test() -> U32 ! {} {
    let o = Outer {
        inner: BoxArr {
            arr: [1, 2, 3, 4],
        },
    }
    o.inner.arr[2] += 10
    let updated = add_slot(&mut o.inner, 1, 20)
    o.inner.arr[2] + updated
}
"#;
    let ast = parse_module("ok_field_idx.sn", ok_src).map_err(|e| format!("parse: {e:?}"))?;
    let formatted = format_module(&ast);
    let reparsed =
        parse_module("ok_field_idx.sn", &formatted).map_err(|e| format!("reparse: {e:?}"))?;
    assert_eq!(formatted, format_module(&reparsed), "fmt not idempotent");

    let driver = r#"
#include "field_idx_exec.h"
int main(void) {
    return sn_run_test() == 35u ? 0 : 1;
}
"#;
    let run = compile_link_and_run_c11("field_idx_exec", &formatted, driver)?;
    assert!(
        run.status.success(),
        "field_idx_exec failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

#[test]
fn cp4_bench_blood_harness_verifiers_and_fixtures() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bench_dir = manifest_dir.join("../../bench/blood");
    let tasks_yaml = manifest_dir.join("../../bench/llm/tasks.yaml");

    // Protected tasks.yaml retains exact 30 tasks and all 20 verifier labels are covered.
    let tasks_text = fs::read_to_string(&tasks_yaml).map_err(|e| e.to_string())?;
    let task_count = tasks_text
        .lines()
        .filter(|line| line.trim_start().starts_with("- id: \"T-"))
        .count();
    assert_eq!(task_count, 30, "protected tasks.yaml must stay at 30 tasks");

    let eval_text = fs::read_to_string(bench_dir.join("eval.yaml")).map_err(|e| e.to_string())?;
    assert!(eval_text.contains("5b22354522fbf5e11ea254f064f26bdf06eeab5a"));
    assert!(eval_text.contains("shulini_minimal"));

    let tasks_yaml_str = tasks_yaml.to_string_lossy().into_owned();
    let verify_out = run_xtask_bench(&["verify", "--self-test", "--check-tasks", &tasks_yaml_str])?;
    assert!(
        verify_out.status.success(),
        "bench verify failed: stdout={} stderr={}",
        String::from_utf8_lossy(&verify_out.stdout),
        String::from_utf8_lossy(&verify_out.stderr)
    );

    let tok_out = run_xtask_bench(&["bpe", "--self-test"])?;
    assert!(
        tok_out.status.success(),
        "bench bpe failed: stderr={}",
        String::from_utf8_lossy(&tok_out.stderr)
    );

    let gen_self = run_xtask_bench(&["fixtures", "--self-test"])?;
    assert!(
        gen_self.status.success(),
        "bench fixtures --self-test failed: stderr={}",
        String::from_utf8_lossy(&gen_self.stderr)
    );

    let dir = temp_dir("cp4-fixture");
    let fixture_path = dir.join("synth200.sn");
    let fixture_path_str = fixture_path.to_string_lossy().into_owned();
    let gen_out = run_xtask_bench(&[
        "fixtures",
        "--loc",
        "200",
        "--seed",
        "42",
        "--out",
        &fixture_path_str,
    ])?;
    assert!(gen_out.status.success());
    let fixture_src = fs::read_to_string(&fixture_path).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&dir);
    check_source("synth200.sn", &fixture_src)
        .map_err(|e| format!("generated fixture failed check_source: {e:?}"))?;
    Ok(())
}

#[test]
fn cp4_run_g0_script_self_test() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bench_dir = manifest_dir.join("../../bench/blood");
    let self_out = run_xtask_bench(&["g0", "--self-test"])?;
    assert!(
        self_out.status.success(),
        "bench g0 --self-test failed: stdout={} stderr={}",
        String::from_utf8_lossy(&self_out.stdout),
        String::from_utf8_lossy(&self_out.stderr)
    );
    let results_md = fs::read_to_string(bench_dir.join("RESULTS.md")).map_err(|e| e.to_string())?;
    assert!(results_md.contains("5b22354522fbf5e11ea254f064f26bdf06eeab5a"));
    assert!(results_md.contains("0x22940573bdb2c518"));
    Ok(())
}

#[test]
fn cp4_c11_const_div_rem_shift_fast_path_and_traps() -> Result<(), String> {
    let src = "\
pub fn fast_ops(i: U32, v: U64) -> U64 ! {} {
    let r = i % 3
    let q = i / 5
    let s = (v >> 17) | (v << 13)
    s + r + q
}
pub fn dyn_ops(a: U64, b: U64, sh: U64) -> U64 ! {} {
    let r = a % b
    let q = a / b
    let s = (a >> sh) | (a << sh)
    s + r + q
}
pub fn trap_const(a: U64) -> U64 ! {} {
    let r = a % 0
    let s = a >> 64
    r + s
}
";
    let module = check_source("fast_ops.sn", src).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "fast_ops").map_err(|e| format!("{e:?}"))?;
    let c = &artifacts.c_source;
    assert!(c.contains("% 3u"), "expected narrow U32 % 3u fast path");
    assert!(c.contains("/ 5u"), "expected narrow U32 / 5u fast path");
    assert!(c.contains(">> 17u"), "expected direct >> 17u fast path");
    assert!(c.contains("<< 13u"), "expected direct << 13u fast path");
    assert!(
        c.contains("= srx_sn_rem_u64("),
        "expected srx_sn_rem_u64 trap for dynamic/zero RHS"
    );
    assert!(
        c.contains("= srx_sn_div_u64("),
        "expected srx_sn_div_u64 trap for dynamic RHS"
    );
    assert!(
        c.contains("= srx_sn_shr_u64("),
        "expected srx_sn_shr_u64 trap for dynamic/>=64 RHS"
    );
    assert!(
        c.contains("= srx_sn_shl_u64("),
        "expected srx_sn_shl_u64 trap for dynamic RHS"
    );
    Ok(())
}

#[test]
fn cp5_guide_pull_cards_budget_and_fuzzy_errors() -> Result<(), String> {
    let idx = srx_sn::guide::render_stdlib_index();
    let idx_tokens =
        srx_sn::guide::validate_stdlib_index(&idx, srx_sn::guide::MAX_STDLIB_INDEX_TOKENS)?;
    assert!(idx_tokens <= srx_sn::guide::MAX_STDLIB_INDEX_TOKENS);

    let crypto_idx = srx_sn::guide::render_crypto_index();
    for topic in srx_sn::guide::GUIDE_TOPICS {
        let card = srx_sn::guide::render_guide_card(topic)?;
        let tok = srx_sn::guide::validate_guide_card(&card, srx_sn::guide::MAX_GUIDE_CARD_TOKENS)?;
        assert!(tok <= srx_sn::guide::MAX_GUIDE_CARD_TOKENS);
        assert!(card.contains(&format!("topic: {topic}\n")));
        if topic == "crypto" {
            for line in crypto_idx.lines() {
                assert!(card.contains(line), "crypto card missing line: {line}");
            }
        }
        if topic == "slice" {
            assert!(
                card.contains("arena_write_byte(&mut FrameArena256, ArenaSlice, U32, U8)"),
                "slice card missing arena_write_byte signature"
            );
            assert!(
                card.contains("SliceError("),
                "slice card missing SliceError variants"
            );
        }
        if topic == "reactor" {
            assert!(
                card.contains("reactor_submit_io(&mut CoreReactor16, U32)"),
                "reactor card missing reactor_submit_io signature"
            );
        }
        if topic == "spsc" {
            assert!(
                card.contains("spsc_new()->SpscRing16"),
                "spsc card missing spsc_new signature"
            );
        }
    }

    assert_eq!(srx_sn::guide::suggest_guide_topic("cripto"), Some("crypto"));
    assert_eq!(
        srx_sn::guide::suggest_guide_topic("sn-base::slc"),
        Some("slice")
    );
    assert_eq!(
        srx_sn::guide::suggest_guide_topic("sn_sys::react"),
        Some("reactor")
    );

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let ok = Command::new(bin)
        .args(["guide", "crypto"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let out = String::from_utf8_lossy(&ok.stdout);
    assert!(out.contains("topic: crypto"));
    assert!(out.contains("SN-INV-01"));

    let bad = Command::new(bin)
        .args(["guide", "cripto"])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad.status.code(), Some(3));
    let bad_err = String::from_utf8_lossy(&bad.stderr);
    assert!(bad_err.contains("crypto"), "expected fuzzy hint: {bad_err}");

    let missing = Command::new(bin)
        .arg("guide")
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(missing.status.code(), Some(3));
    Ok(())
}

#[test]
fn cp5_const_generics_inline_str_buf_sn_mem_04_and_rp2350_lint() -> Result<(), String> {
    // 1. Parse + format idempotence for const generics.
    let fmt_src = "\
struct InlineStr<const N: U32> {
    len: U32,
    data: [U8; N],
}

struct InlineBuf<T, const N: U32> {
    len: U32,
    data: [T; N],
}

fn make_s<const N: U32>() -> InlineStr<N> ! {} {
    InlineStr { len: 0, data: [0; N] }
}

pub fn use_s() -> U32 ! {} {
    let s = make_s::<32>()
    s.len
}
";
    let ast1 =
        srx_sn::frontend::parse_module("fmt_cg.sn", fmt_src).map_err(|e| format!("{e:?}"))?;
    let printed1 = srx_sn::frontend::format_module(&ast1);
    let ast2 =
        srx_sn::frontend::parse_module("fmt_cg.sn", &printed1).map_err(|e| format!("{e:?}"))?;
    let printed2 = srx_sn::frontend::format_module(&ast2);
    assert_eq!(printed1, printed2, "formatter not idempotent:\n{printed1}");

    // 2. EBNF validates cleanly with const generics.
    let ebnf_rules = srx_sn::guide::validate_ebnf_grammar(srx_sn::guide::render_llguidance_ebnf())?;
    assert!(ebnf_rules > 40);

    // 3. SN_MEM_04 rejects Secret<T> inside InlineBuf/InlineStr type positions and calls.
    let mem04_ty = "\
struct InlineBuf<T, const N: U32> { len: U32, data: [T; N] }
pub fn bad(b: InlineBuf<Secret<Bytes>, 8>) -> U32 ! {} { b.len }
";
    let e_ty = check_source("m04_ty.sn", mem04_ty)
        .err()
        .ok_or_else(|| "expected SN_MEM_04".to_owned())?;
    assert!(
        e_ty.iter().any(|d| d.code == "SN_MEM_04"),
        "expected SN_MEM_04, got {e_ty:?}"
    );

    let mem04_call = "\
fn inline_buf_new<T, const N: U32>(v: T) -> U32 ! {} { N }
pub fn bad(k: Secret<Bytes>) -> U32 ! {} { inline_buf_new::<Secret<Bytes>, 8>(k) }
";
    let e_call = check_source("m04_call.sn", mem04_call)
        .err()
        .ok_or_else(|| "expected SN_MEM_04".to_owned())?;
    assert!(
        e_call.iter().any(|d| d.code == "SN_MEM_04"),
        "expected SN_MEM_04 on call, got {e_call:?}"
    );

    // 4. GEN_CONST_ARG rejects mismatched type vs const int slots.
    let bad_const = "\
struct InlineStr<const N: U32> { len: U32, data: [U8; N] }
pub fn bad(s: InlineStr<U32>) -> U32 ! {} { s.len }
";
    let e_bc = check_source("bad_const.sn", bad_const)
        .err()
        .ok_or_else(|| "expected GEN_CONST_ARG".to_owned())?;
    assert!(
        e_bc.iter().any(|d| d.code == "GEN_CONST_ARG"),
        "expected GEN_CONST_ARG for type in const slot, got {e_bc:?}"
    );

    let bad_ty = "\
struct InlineBuf<T, const N: U32> { len: U32, data: [T; N] }
pub fn bad(b: InlineBuf<16, 16>) -> U32 ! {} { b.len }
";
    let e_bt = check_source("bad_ty.sn", bad_ty)
        .err()
        .ok_or_else(|| "expected GEN_CONST_ARG".to_owned())?;
    assert!(
        e_bt.iter().any(|d| d.code == "GEN_CONST_ARG"),
        "expected GEN_CONST_ARG for int in type slot, got {e_bt:?}"
    );

    // 5. RP2350 max-N lint checks (> 256 B warning, > 4096 B error; HOST allows).
    let mcu_cfg = srx_sn::CompileConfig {
        target_profile: srx_sn::ir::TargetProfile::MCU_RP2350,
        ..srx_sn::CompileConfig::default()
    };
    let s256 = "\
struct InlineStr<const N: U32> { len: U32, data: [U8; N] }
pub fn ok(s: InlineStr<256>) -> U32 ! {} { s.len }
";
    let ir256 = srx_sn::check_source_with_config("s256.sn", s256, &mcu_cfg)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        ir256.warnings.is_empty(),
        "expected 0 warnings at 256 B, got {:?}",
        ir256.warnings
    );

    let s512 = "\
struct InlineStr<const N: U32> { len: U32, data: [U8; N] }
pub fn warn(s: InlineStr<512>) -> U32 ! {} { s.len }
";
    let ir512 = srx_sn::check_source_with_config("s512.sn", s512, &mcu_cfg)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        ir512.warnings.iter().any(|w| w.code == "MCU_INLINE_WARN"),
        "expected MCU_INLINE_WARN at 512 B, got {:?}",
        ir512.warnings
    );

    let s4097 = "\
struct InlineStr<const N: U32> { len: U32, data: [U8; N] }
pub fn err(s: InlineStr<4097>) -> U32 ! {} { s.len }
";
    let e4097 = srx_sn::check_source_with_config("s4097.sn", s4097, &mcu_cfg)
        .err()
        .ok_or_else(|| "expected MCU_INLINE_CAP".to_owned())?;
    assert!(
        e4097.iter().any(|d| d.code == "MCU_INLINE_CAP"),
        "expected MCU_INLINE_CAP at 4097 B, got {e4097:?}"
    );
    let ir_host = check_source("s4097_host.sn", s4097).map_err(|e| format!("{e:?}"))?;
    assert!(ir_host.warnings.is_empty());

    let b513 = "\
struct InlineBuf<T, const N: U32> { len: U32, data: [T; N] }
pub fn err(b: InlineBuf<U64, 513>) -> U32 ! {} { b.len }
";
    let e513 = srx_sn::check_source_with_config("b513.sn", b513, &mcu_cfg)
        .err()
        .ok_or_else(|| "expected MCU_INLINE_CAP".to_owned())?;
    assert!(
        e513.iter().any(|d| d.code == "MCU_INLINE_CAP"),
        "expected MCU_INLINE_CAP at 4104 B, got {e513:?}"
    );

    // 6. End-to-end execution parity under C11 UBSan and Backend Tier 2 WASM.
    let e2e_src = "\
struct InlineStr<const N: U32> { len: U32, data: [U8; N] }
struct InlineBuf<T, const N: U32> { len: U32, data: [T; N] }
fn str_new<const N: U32>() -> InlineStr<N> ! {} { InlineStr { len: 0, data: [0; N] } }
fn buf_new<T, const N: U32>(fill: T) -> InlineBuf<T, N> ! {} { InlineBuf { len: 0, data: [fill; N] } }
fn str_cap<const N: U32>(_s: &InlineStr<N>) -> U32 ! {} { N }
fn buf_cap<T, const N: U32>(_b: &InlineBuf<T, N>) -> U32 ! {} { N }
pub fn cg_parity(x: U64) -> U64 ! {} {
    let s = str_new::<8>()
    let b = buf_new::<U64, 4>(x)
    s.data[0] = 65
    b.data[3] + s.data[0] + str_cap(&s) + buf_cap(&b)
}
";
    let ir = check_source("cg_parity.sn", e2e_src).map_err(|e| format!("{e:?}"))?;
    let c_art = emit_c11(&ir, "cg_parity").map_err(|e| format!("{e:?}"))?;
    let w_art = srx_sn::wasm::emit_wasm(&ir, "cg_parity").map_err(|e| format!("{e:?}"))?;

    let dir = temp_dir("cg_parity");
    let abi_dir = dir.join("abi");
    let out_dir = dir.join("out");
    write_artifacts(&c_art, &out_dir, &abi_dir, "cg_parity")?;
    srx_sn::wasm::write_wasm_artifacts(&w_art, &out_dir, "cg_parity")?;

    let driver = dir.join("driver.c");
    fs::write(
        &driver,
        "\
#include <stdio.h>
#include \"cg_parity.h\"
int main(void) {
    uint64_t r = sn_cg_parity(100u);
    if (r != 177u) {
        fprintf(stderr, \"unexpected %llu\\n\", (unsigned long long)r);
        return 1;
    }
    return 0;
}
",
    )
    .map_err(|e| e.to_string())?;
    let tc = C11Toolchain::detect();
    let bin = dir.join(format!("driver{}", std::env::consts::EXE_SUFFIX));
    let cg_c = out_dir.join("cg_parity.c");
    let cg_opts = srx_sn::cc_driver::CompileOpts {
        san: tc.map_san(SanMode::Ubsan)?,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.inner.build_command(
        &[abi_dir.as_path()],
        &[cg_c.as_path(), driver.as_path()],
        &bin,
        &cg_opts,
    )?;
    cmd.current_dir(&dir);
    let build = cmd.output().map_err(|e| e.to_string())?;
    assert!(
        build.status.success(),
        "C11 compile failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&bin).output().map_err(|e| e.to_string())?;
    assert!(
        run.status.success(),
        "C11 runtime failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let wasm_path = out_dir.join("cg_parity.wasm");
        let js = format!(
            "const fs = require('fs');\n\
             const bytes = fs.readFileSync('{}');\n\
             const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));\n\
             const r = inst.exports.cg_parity(100n);\n\
             if (r !== 177n) throw new Error('expected 177n, got ' + r);\n",
            wasm_path.to_string_lossy().replace('\\', "/")
        );
        let nr = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            nr.status.success(),
            "WASM run failed: {}",
            String::from_utf8_lossy(&nr.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn render_fix_plan_json_delegates_requires_human_approval() {
    use srx_sn::inspect::{RepairItem, render_fix_plan_json};

    let make = |code: &str, fix_kind: FixKind| RepairItem {
        code: code.to_owned(),
        line: 1,
        col: 1,
        fn_name: "f".to_owned(),
        handle: "@fn:0".to_owned(),
        fix_kind,
        action: "fix".to_owned(),
        message: "msg".to_owned(),
        edits: Vec::new(),
    };
    let items = vec![
        make("M1", FixKind::Mechanical),
        make("S1", FixKind::StaleHandle),
        make("S2", FixKind::SplitRequired),
        make("C1", FixKind::ContractChange),
        make("P1", FixKind::PqcUnsafe),
    ];
    let json = render_fix_plan_json("a.sn", &items);
    assert!(json.contains("\"auto_fixable_count\":1"), "{json}");
    assert!(json.contains("\"human_approval_count\":2"), "{json}");
    assert!(
        json.contains("\"code\":\"M1\"")
            && json.contains("\"fix_kind\":\"mechanical\",\"action\":\"fix\",\"auto_fixable\":true,\"requires_human_approval\":false"),
        "{json}"
    );
    assert!(
        json.contains("\"fix_kind\":\"stale_handle\",\"action\":\"fix\",\"auto_fixable\":false,\"requires_human_approval\":false"),
        "{json}"
    );
    assert!(
        json.contains("\"fix_kind\":\"split_required\",\"action\":\"fix\",\"auto_fixable\":false,\"requires_human_approval\":false"),
        "{json}"
    );
    assert!(
        json.contains("\"fix_kind\":\"contract_change\",\"action\":\"fix\",\"auto_fixable\":false,\"requires_human_approval\":true"),
        "{json}"
    );
    assert!(
        json.contains("\"fix_kind\":\"pqc_unsafe\",\"action\":\"fix\",\"auto_fixable\":false,\"requires_human_approval\":true"),
        "{json}"
    );
}

#[test]
fn width_accurate_shift_traps_c11_and_wasm() -> Result<(), String> {
    let src = "\
pub fn shl_u8(x: U8, n: U64) -> U8 ! {} { x << n }
pub fn shl_u16(x: U16, n: U64) -> U16 ! {} { x << n }
pub fn shl_u32(x: U32, n: U64) -> U32 ! {} { x << n }
pub fn shr_u32(x: U32, n: U64) -> U32 ! {} { x >> n }
pub fn shl_assign_u32(x: U32, n: U64) -> U32 ! {} {
    let v: U32 = x
    v <<= n
    v
}
pub fn shl_const_u8_oob(x: U8) -> U8 ! {} { x << 8 }
pub fn shl_const_u32_ok(x: U32) -> U32 ! {} { x << 31 }
";
    let module = check_source("shift_widths.sn", src).map_err(|e| format!("{e:?}"))?;
    let c_art = emit_c11(&module, "shift_widths").map_err(|e| format!("{e:?}"))?;
    let c = &c_art.c_source;
    assert!(
        c.contains("srx_sn_shl_u64((uint64_t)(sn_v_x), (uint64_t)(sn_v_n), 8u)"),
        "expected U8 width 8u:\n{c}"
    );
    assert!(
        c.contains("srx_sn_shl_u64((uint64_t)(sn_v_x), (uint64_t)(sn_v_n), 16u)"),
        "expected U16 width 16u:\n{c}"
    );
    assert!(
        c.contains("srx_sn_shl_u64((uint64_t)(sn_v_x), (uint64_t)(sn_v_n), 32u)"),
        "expected U32 width 32u:\n{c}"
    );
    assert!(
        c.contains("srx_sn_shr_u64((uint64_t)(sn_v_x), (uint64_t)(sn_v_n), 32u)"),
        "expected U32 shr width 32u:\n{c}"
    );
    assert!(
        c.contains("srx_sn_shl_u64((uint64_t)(sn_v_v_0), (uint64_t)(sn_v_n), 32u)"),
        "expected U32 <<= width 32u:\n{c}"
    );
    assert!(
        c.contains("srx_sn_shl_u64((uint64_t)(sn_v_x), (uint64_t)((uint64_t)8ull), 8u)"),
        "expected U8 << 8 to bypass fast path and trap:\n{c}"
    );
    assert!(
        c.contains("<< 31u"),
        "expected U32 << 31 to keep direct fast path:\n{c}"
    );

    let wasm_art =
        srx_sn::wasm::emit_wasm(&module, "shift_widths").map_err(|e| format!("{e:?}"))?;
    assert!(!wasm_art.wasm_bytes.is_empty());

    let dir = temp_dir("width_shift_traps");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&c_art, &out_dir, &abi_dir, "shift_widths")?;

    let ok_driver = dir.join("ok.c");
    fs::write(
        &ok_driver,
        "#include <stdint.h>\n\
         #include \"shift_widths.h\"\n\
         int main(void) {\n\
             if (sn_shl_u8(1u, 7u) != 128u) return 1;\n\
             if (sn_shl_u16(1u, 15u) != 32768u) return 2;\n\
             if (sn_shl_u32(1u, 31u) != 2147483648u) return 3;\n\
             if (sn_shr_u32(2147483648u, 31u) != 1u) return 4;\n\
             if (sn_shl_assign_u32(1u, 31u) != 2147483648u) return 5;\n\
             if (sn_shl_const_u32_ok(1u) != 2147483648u) return 6;\n\
             return 0;\n\
         }\n",
    )
    .map_err(|e| e.to_string())?;
    let tc = C11Toolchain::detect();
    let ok_bin = dir.join(format!("ok{}", std::env::consts::EXE_SUFFIX));
    let sw_c = out_dir.join("shift_widths.c");
    let sw_opts = srx_sn::cc_driver::CompileOpts {
        san: tc.map_san(SanMode::Ubsan)?,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd = tc.inner.build_command(
        &[abi_dir.as_path()],
        &[sw_c.as_path(), ok_driver.as_path()],
        &ok_bin,
        &sw_opts,
    )?;
    cmd.current_dir(&dir);
    let build = cmd.output().map_err(|e| e.to_string())?;
    assert!(
        build.status.success(),
        "C11 compile failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&ok_bin).output().map_err(|e| e.to_string())?;
    assert!(
        run.status.success(),
        "valid narrow shifts failed: {:?}",
        run.status
    );

    for (name, call) in [
        ("u8_shl_8", "sn_shl_u8(1u, 8u)"),
        ("u16_shl_16", "sn_shl_u16(1u, 16u)"),
        ("u32_shl_32", "sn_shl_u32(1u, 32u)"),
        ("u32_shr_32", "sn_shr_u32(1u, 32u)"),
        ("u32_shl_assign_32", "sn_shl_assign_u32(1u, 32u)"),
        ("u8_const_8", "sn_shl_const_u8_oob(1u)"),
    ] {
        let drv = dir.join(format!("{name}.c"));
        fs::write(
            &drv,
            format!(
                "#include <stdint.h>\n#include \"shift_widths.h\"\nint main(void) {{ return (int){call}; }}\n"
            ),
        )
        .map_err(|e| e.to_string())?;
        let bin = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let mut tcmd = tc.inner.build_command(
            &[abi_dir.as_path()],
            &[sw_c.as_path(), drv.as_path()],
            &bin,
            &srx_sn::cc_driver::CompileOpts::default(),
        )?;
        tcmd.current_dir(&dir);
        let tb = tcmd.output().map_err(|e| e.to_string())?;
        assert!(
            tb.status.success(),
            "trap build failed for {name}:\n{}",
            String::from_utf8_lossy(&tb.stderr)
        );
        let tr = Command::new(&bin).output().map_err(|e| e.to_string())?;
        assert!(
            !tr.status.success(),
            "expected {call} to trap cleanly, got {:?}",
            tr.status
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_a_attrs_and_requires_else_parse_format_roundtrip() -> Result<(), String> {
    let src = "\
struct ErrPod {
    code: U32,
}

@trusted_extern
@no_trap
@allow_secret
extern fn ext_leaf(x: U64) -> U64 ! {}

interface Guarded {
    fn check(x: U64) -> Result<U64, U32> ! {}
}

impl Guarded for ErrPod {
    @no_trap
    fn check(self: ErrPod, x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(self.code) {
        Ok(x)
    }
}

@no_trap
@crypto_leaf
pub fn leaf_fn(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) ensures x > 0 {
    Ok(x)
}

pub fn pod_fn(x: U64) -> ErrPod ! {} requires x > 0 else (ErrPod { code: 7 }) requires x < 10 else (if x == 10 { ErrPod { code: 10 } } else { ErrPod { code: 11 } }) {
    ErrPod { code: 0 }
}
";
    let parsed = srx_sn::frontend::parse_module("seam.sn", src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(parsed.functions[0].origin_module, "seam.sn");
    assert!(parsed.functions[0].attrs.is_crypto_leaf);
    assert!(parsed.functions[0].attrs.is_no_trap);
    assert!(parsed.externs[0].attrs.is_allow_secret);
    assert!(parsed.externs[0].attrs.is_no_trap);
    assert!(parsed.externs[0].attrs.is_trusted_extern);
    assert!(parsed.impls[0].methods[0].attrs.is_no_trap);
    assert!(parsed.impls[0].methods[0].contracts[0].fallback.is_some());

    let formatted = srx_sn::frontend::format_module(&parsed);
    assert!(
        formatted.contains("@allow_secret\n@no_trap\n@trusted_extern\nextern fn ext_leaf"),
        "expected alphabetical extern attrs:\n{formatted}"
    );
    assert!(
        formatted.contains("@crypto_leaf\n@no_trap\npub fn leaf_fn"),
        "expected alphabetical fn attrs:\n{formatted}"
    );
    assert!(formatted.contains("else (ErrPod { code: 7 })"));
    assert!(formatted.contains("else (if x == 10"));

    // Idempotent parse -> format -> parse roundtrip (ignoring byte/line spans).
    let reparsed =
        srx_sn::frontend::parse_module("seam.sn", &formatted).map_err(|e| format!("{e:?}"))?;
    let reformatted = srx_sn::frontend::format_module(&reparsed);
    assert_eq!(formatted, reformatted);

    // Invalid attributes fail with SYN_ATTR.
    for (name, bad) in [
        (
            "dup.sn",
            "@no_trap\n@no_trap\npub fn f() -> U64 ! {} { 0 }\n",
        ),
        ("unk.sn", "@bogus\npub fn f() -> U64 ! {} { 0 }\n"),
        (
            "allow_fn.sn",
            "@allow_secret\npub fn f() -> U64 ! {} { 0 }\n",
        ),
        (
            "trust_fn.sn",
            "@trusted_extern\npub fn f() -> U64 ! {} { 0 }\n",
        ),
        ("leaf_ext.sn", "@crypto_leaf\nextern fn e() -> U64 ! {}\n"),
        ("attr_struct.sn", "@no_trap\nstruct S { x: U64 }\n"),
        ("attr_const.sn", "@no_trap\nconst C: U64 = 1\n"),
        ("attr_use.sn", "@no_trap\nuse foo::bar\n"),
    ] {
        let err = match srx_sn::frontend::parse_module(name, bad) {
            Ok(_) => return Err(format!("expected SYN_ATTR for {name}")),
            Err(e) => e,
        };
        assert!(
            err.iter().any(|d| d.code == "SYN_ATTR"),
            "expected SYN_ATTR for {name}, got {err:?}"
        );
    }

    // Invalid contract fallbacks / extern contracts fail with SYN_CONTRACT_FALLBACK.
    for (name, bad) in [
        (
            "ens_else.sn",
            "pub fn f(x: U64) -> U64 ! {} ensures result > 0 else 0 { x }\n",
        ),
        (
            "ext_req.sn",
            "extern fn e(x: U64) -> U64 ! {} requires x > 0\n",
        ),
        (
            "bare_if.sn",
            "pub fn f(x: U64) -> U64 ! {} requires x > 0 else if x == 0 { 1 } else { 2 } { x }\n",
        ),
    ] {
        let err = match srx_sn::frontend::parse_module(name, bad) {
            Ok(_) => return Err(format!("expected SYN_CONTRACT_FALLBACK for {name}")),
            Err(e) => e,
        };
        assert!(
            err.iter().any(|d| d.code == "SYN_CONTRACT_FALLBACK"),
            "expected SYN_CONTRACT_FALLBACK for {name}, got {err:?}"
        );
    }
    Ok(())
}

#[test]
fn phase_a_mono_and_pkg_preserve_attrs_fallbacks_and_extern_conflicts() -> Result<(), String> {
    let mono_src = "\
struct Wrap {
    val: U64,
}

interface Measurable {
    fn get_val(self: Self) -> Result<Self, U32> ! {}
}

impl Measurable for Wrap {
    @no_trap
    fn get_val(self: Self) -> Result<Self, U32> ! {} requires self.val > 0 else Ok(self) {
        Ok(self)
    }
}

@no_trap
pub fn wrap_nonzero<T>(x: T, ok: Bool) -> Result<T, U32> ! {} requires ok else Ok(x) {
    Ok(x)
}

pub fn entry(w: Wrap) -> Result<U64, U32> ! {} {
    let _r: Result<Wrap, U32> = Measurable::get_val(w)
    wrap_nonzero::<U64>(5, true)
}
";
    let ast = srx_sn::frontend::parse_module("mono.sn", mono_src).map_err(|e| format!("{e:?}"))?;
    let mono = srx_sn::mono::monomorphize_module(&ast).map_err(|e| format!("{e:?}"))?;
    let wrap_fn = mono
        .functions
        .iter()
        .find(|f| f.name.starts_with("wrap_nonzero__"))
        .ok_or("missing monomorphized wrap_nonzero")?;
    assert!(wrap_fn.attrs.is_no_trap);
    assert_eq!(wrap_fn.origin_module, "mono.sn");
    assert!(wrap_fn.contracts[0].fallback.is_some());
    let impl_fn = mono
        .functions
        .iter()
        .find(|f| f.name.starts_with("impl__Measurable__Wrap__get_val"))
        .ok_or("missing lowered impl method")?;
    assert!(impl_fn.attrs.is_no_trap);
    assert!(impl_fn.contracts[0].fallback.is_some());

    // Multi-module package: path rewriting in fallback, origin_module, and extern attr conflict.
    let dir = temp_dir("phase_a_pkg");
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    fs::write(
        dir.join("sn.toml"),
        "[package]\nname = \"seampkg\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src_dir.join("errs.sn"),
        "pub const ERR_ZERO: U32 = 42\n@trusted_extern\nextern fn shared_ext(x: U64) -> U64 ! {}\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src_dir.join("main.sn"),
        "\
use errs::ERR_ZERO
@trusted_extern
extern fn shared_ext(x: U64) -> U64 ! {}
@no_trap
pub fn checked(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(errs::ERR_ZERO) {
    Ok(shared_ext(x))
}
",
    )
    .map_err(|e| e.to_string())?;

    let pkg = srx_sn::pkg::load_package(&dir.join("sn.toml")).map_err(|e| format!("{e:?}"))?;
    let checked_fn = pkg
        .merged_module
        .functions
        .iter()
        .find(|f| f.name == "checked")
        .ok_or("missing checked fn in merged_module")?;
    assert_eq!(checked_fn.origin_module, "seampkg");
    let fb = checked_fn.contracts[0]
        .fallback
        .as_ref()
        .ok_or("missing fallback in merged_module")?;
    let fb_str = format!("{fb:?}");
    assert!(
        fb_str.contains("errs__ERR_ZERO"),
        "expected rewritten qualified fallback path, got {fb_str}"
    );

    // Conflicting extern attributes across modules fail with SYN_ATTR.
    fs::write(
        src_dir.join("main.sn"),
        "\
use errs::ERR_ZERO
@no_trap
@trusted_extern
extern fn shared_ext(x: U64) -> U64 ! {}
pub fn checked(x: U64) -> U64 ! {} { x + ERR_ZERO }
",
    )
    .map_err(|e| e.to_string())?;
    let conflict = match srx_sn::pkg::load_package(&dir.join("sn.toml")) {
        Ok(_) => return Err("expected extern attribute conflict".to_owned()),
        Err(e) => e,
    };
    assert!(
        conflict.iter().any(|d| d.code == "SYN_ATTR"),
        "expected SYN_ATTR on extern conflict, got {conflict:?}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_a_guide_ebnf_and_stdlib_index() -> Result<(), String> {
    let ebnf = srx_sn::guide::render_llguidance_ebnf();
    srx_sn::guide::validate_ebnf_grammar(ebnf)?;
    for needle in [
        "fn_attr:",
        "extern_attr:",
        "contract_fallback_expr:",
        "\"allow_secret\"",
        "\"no_trap\"",
        "\"trusted_extern\"",
    ] {
        assert!(ebnf.contains(needle), "EBNF missing {needle}");
    }
    let no_fb = ebnf.replace("contract_fallback_expr:", "removed_rule:");
    assert!(srx_sn::guide::validate_ebnf_grammar(&no_fb).is_err());
    let no_nt = ebnf.replace("\"no_trap\"", "\"removed\"");
    assert!(srx_sn::guide::validate_ebnf_grammar(&no_nt).is_err());

    let idx = srx_sn::guide::render_stdlib_index();
    let _tokens =
        srx_sn::guide::validate_stdlib_index(&idx, srx_sn::guide::MAX_STDLIB_INDEX_TOKENS)?;
    for needle in ["@no_trap", "arr_get", "slice_get"] {
        assert!(idx.contains(needle), "stdlib index missing {needle}");
    }
    Ok(())
}

#[test]
fn phase_b_fault_kind_discriminants_and_ir_hashes() -> Result<(), String> {
    use srx_sn::fault::SnFaultKind;
    let expected = [
        (1u8, SnFaultKind::AddOverflow, "AddOverflow"),
        (2, SnFaultKind::SubUnderflow, "SubUnderflow"),
        (3, SnFaultKind::MulOverflow, "MulOverflow"),
        (4, SnFaultKind::DivByZero, "DivByZero"),
        (5, SnFaultKind::DivOverflow, "DivOverflow"),
        (6, SnFaultKind::ShiftRange, "ShiftRange"),
        (7, SnFaultKind::Bounds, "Bounds"),
        (8, SnFaultKind::RequiresFailed, "RequiresFailed"),
        (9, SnFaultKind::EnsuresFailed, "EnsuresFailed"),
        (10, SnFaultKind::InvalidState, "InvalidState"),
        (11, SnFaultKind::TryUnwrap, "TryUnwrap"),
    ];
    assert_eq!(SnFaultKind::from_u8(0), None);
    assert_eq!(SnFaultKind::from_u8(12), None);
    for (num, kind, name) in expected {
        assert_eq!(kind.as_u8(), num);
        assert_eq!(SnFaultKind::from_u8(num), Some(kind));
        assert_eq!(kind.as_str(), name);
    }

    let empty_ext = check_source("e0.sn", "pub fn f(x: U64) -> U64 ! {} { x }\n")
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        empty_ext.extern_attrs_hash,
        srx_sn::sha256::sha256_hex(b"externs:empty\n")
    );
    assert_eq!(empty_ext.no_trap_fns, 0);
    assert_eq!(empty_ext.requires_guard_fns, 0);
    assert_eq!(empty_ext.trap_sites_checked, 0);

    let ext_a = check_source(
        "ea.sn",
        "extern fn ext(x: U64) -> U64 ! {}\npub fn f(x: U64) -> U64 ! {} { x }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let ext_b = check_source(
        "eb.sn",
        "@trusted_extern\nextern fn ext(x: U64) -> U64 ! {}\npub fn f(x: U64) -> U64 ! {} { x }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let ext_c = check_source(
        "ec.sn",
        "@trusted_extern\n@no_trap\nextern fn ext(x: U64) -> U64 ! {}\npub fn f(x: U64) -> U64 ! {} { x }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    assert_ne!(ext_a.extern_attrs_hash, ext_b.extern_attrs_hash);
    assert_ne!(ext_b.extern_attrs_hash, ext_c.extern_attrs_hash);

    let plain = check_source(
        "p.sn",
        "pub fn g(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) { Ok(x) }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let fb_changed = check_source(
        "p2.sn",
        "pub fn g(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(2) { Ok(x) }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let nt = check_source(
        "nt.sn",
        "@no_trap\npub fn g(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) { Ok(10 / x) }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    assert_ne!(
        plain.functions[0].contract_hash,
        fb_changed.functions[0].contract_hash
    );
    assert_ne!(
        plain.functions[0].contract_hash,
        nt.functions[0].contract_hash
    );
    assert_eq!(nt.no_trap_fns, 1);
    assert_eq!(nt.requires_guard_fns, 1);
    assert!(nt.trap_sites_checked >= 1);
    Ok(())
}

#[test]
fn phase_b_contract_fallback_validation_rules() -> Result<(), String> {
    let ok_src = "\
enum ProtoErr {
    Bad,
}
struct ErrPod {
    code: U32,
}
@no_trap
fn mk_err(c: U32) -> Result<U64, ProtoErr> ! {} {
    Err(ProtoErr::Bad)
}
pub fn r_err(x: U64) -> Result<U64, ProtoErr> ! {} requires x > 0 else Err(ProtoErr::Bad) {
    Ok(x)
}
pub fn r_ok(x: U64) -> Result<U64, ProtoErr> ! {} requires x > 0 else Ok(0) {
    Ok(x)
}
pub fn r_opt(x: U64) -> Option<U64> ! {} requires x > 0 else None {
    Some(x)
}
pub fn r_pod(p: &ErrPod, x: U64) -> ErrPod ! {} requires x > 0 else (ErrPod { code: p.code }) {
    ErrPod { code: 0 }
}
pub fn r_call(x: U64) -> Result<U64, ProtoErr> ! {} requires x > 0 else mk_err(1) {
    Ok(x)
}
";
    let ir = check_source("fb_ok.sn", ok_src).map_err(|e| format!("{e:?}"))?;
    let r_call = ir
        .functions
        .iter()
        .find(|f| f.name == "r_call")
        .ok_or("missing r_call")?;
    assert!(r_call.body_callees.iter().any(|c| c == "mk_err"));
    assert!(
        ir.dep_edges
            .iter()
            .any(|(src, dst)| src == "r_call" && dst == "mk_err")
    );

    // @crypto_leaf @no_trap (without contracts) passes check_source but fails emit_c11.
    let leaf_nt = check_source(
        "leaf_nt.sn",
        "@crypto_leaf\n@no_trap\npub fn secret_step(x: U64) -> U64 ! {} { wrap_add(x, 1) }\n",
    )
    .map_err(|e| format!("{e:?}"))?;
    let c11_err = match srx_sn::c11::emit_c11(&leaf_nt, "leaf_nt") {
        Ok(_) => return Err("expected emit_c11 to reject @crypto_leaf".to_owned()),
        Err(e) => e,
    };
    assert!(
        c11_err.iter().any(|d| d.code == "C11_NO_CRYPTO"),
        "expected C11_NO_CRYPTO, got {c11_err:?}"
    );

    for (name, src, code) in [
        (
            "unit_fb.sn",
            "pub fn f(x: U64) -> Unit ! {} requires x > 0 else 0 {}\n",
            "SN_CONTRACT_UNIT_FALLBACK",
        ),
        (
            "bad_ty.sn",
            "pub fn f(x: U64) -> Result<U64, U32> ! {} requires x > 0 else true { Ok(x) }\n",
            "SN_CONTRACT_FALLBACK_TYPE",
        ),
        (
            "impure_fb.sn",
            "extern fn io_err() -> Result<U64, U32> ! {Io}\npub fn f(x: U64) -> Result<U64, U32> ! {} requires x > 0 else io_err() { Ok(x) }\n",
            "CONTRACT_IMPURE",
        ),
        (
            "secret_fb.sn",
            "pub fn f(k: Secret<U64>, x: U64) -> U64 ! {} requires x > 0 else k { x }\n",
            "SN_INV_01",
        ),
        (
            "borrow_fb.sn",
            "pub fn f(x: &U64) -> U64 ! {} requires true else x { 0 }\n",
            "SN_MEM_01",
        ),
        (
            "untrusted_ext.sn",
            "@no_trap\nextern fn e(x: U64) -> U64 ! {}\n",
            "SN_NO_TRAP_EXTERN_TRUST",
        ),
        (
            "plain_req_nt.sn",
            "@no_trap\npub fn f(x: U64) -> U64 ! {} requires x > 0 { x }\n",
            "SN_NO_TRAP_REQUIRES_ELSE",
        ),
    ] {
        let errs = match check_source(name, src) {
            Ok(_) => return Err(format!("expected {code} for {name}")),
            Err(e) => e,
        };
        assert!(
            errs.iter().any(|d| d.code == code),
            "expected {code} for {name}, got {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn phase_b_no_trap_passing_patterns() -> Result<(), String> {
    let src = "\
const CAP: U64 = 4
const SDIV: I64 = 2

@trusted_extern
@no_trap
extern fn mmio_read(a: U32) -> U32 ! {}

@no_trap
fn helper(x: U64) -> U64 ! {} {
    wrap_sub(wrap_add(wrap_mul(x, 3), 1), 2)
}

@no_trap
pub fn shifts_and_masks(a: U8, b: U64, s: U64, u: U64, buf: [U8; 256]) -> U64 ! {} {
    let _x: U8 = a << (s & 7)
    let _y: U64 = b >> (s & 63)
    let idx: U8 = u & 255
    let _v: U8 = buf[idx]
    let m: U64 = u % 256
    let _v2: U8 = buf[m]
    let acc: U64 = 0
    for i in 0..4 {
        let _b: U8 = buf[i]
        acc = wrap_add(acc, 1)
    }
    for j in 0..CAP {
        let _b2: U8 = buf[j]
        acc = wrap_add(acc, 1)
    }
    let _r: U32 = mmio_read(1)
    wrap_add(helper(acc), u & 3)
}

@no_trap
pub fn entry_guards(d: U64, idx: U64, buf: [U8; 4], empty: [U8; 0], z: U64) -> Result<U64, U32> ! {}
    requires 0 != d && CAP > idx else Err(1)
    requires z < 0 else Err(2)
    ensures d != 0
{
    let _e: U8 = empty[z]
    let _b: U8 = buf[idx]
    Ok(wrap_add(wrap_add(100 / d, u_zero()), 100 % d))
}

@no_trap
fn u_zero() -> U64 ! {} { 0 }

@no_trap
pub fn signed_guards(a: I64, d: I64, s: I64, idx: I64, buf: [U8; 4]) -> Result<I64, U32> ! {}
    requires d > 0 && idx >= 0 && idx < 4 else Err(1)
    requires s != 0 && s != -1 else Err(2)
{
    let _b: U8 = buf[idx]
    let _q1: I64 = a / d
    let _q2: I64 = a / s
    let _q3: I64 = 10 / SDIV
    Ok(wrap_add(wrap_add(_q1, _q2), _q3))
}

@no_trap
pub fn try_signed_lit_div(d: I64, opt: Option<U64>) -> Result<I64, U32> ! {}
    requires d != 0 else Err(1)
{
    let _o: Option<U64> = opt
    Ok(42 / d)
}

@no_trap
pub fn try_opt_ok(o: Option<U64>) -> Option<U64> ! {} {
    let v: U64 = o?
    Some(v)
}

@no_trap
pub fn try_res_ok(r: Result<U64, U32>) -> Result<U64, U32> ! {} {
    let v: U64 = r?
    Ok(v)
}
";
    let ir = check_source("nt_pass.sn", src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(ir.no_trap_fns, 8);

    // Also verify stdlib/sn-base trap_div_u64 is allowlisted via pkg::load_package.
    let dir = temp_dir("phase_b_stdlib_nt");
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let sn_base_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("stdlib")
        .join("sn-base");
    fs::write(
        dir.join("sn.toml"),
        format!(
            "[package]\nname = \"ntapp\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{}\" }}\n",
            sn_base_dir.display().to_string().replace('\\', "/")
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src_dir.join("main.sn"),
        "\
use sn_base::math::trap_div_u64
@no_trap
pub fn safe_div(a: U64, b: U64) -> U64 ! {} {
    match trap_div_u64(a, b) {
        Ok(v) => v,
        Err(_) => 0,
    }
}
",
    )
    .map_err(|e| e.to_string())?;
    let (_pkg, pkg_ir) =
        srx_sn::pkg::check_package(&dir.join("sn.toml")).map_err(|e| format!("{e:?}"))?;
    assert!(
        pkg_ir
            .functions
            .iter()
            .any(|f| f.name == "safe_div" && f.attrs.is_no_trap)
    );
    assert!(
        pkg_ir.no_trap_fns >= 10,
        "expected safe_div + sn_base::math @no_trap fns, got {}",
        pkg_ir.no_trap_fns
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_b_no_trap_failing_patterns() -> Result<(), String> {
    for (name, src) in [
        (
            "trap_req.sn",
            "@no_trap\npub fn f(b: U64) -> Result<U64, U32> ! {} requires 1 / b > 0 else Err(1) { Ok(b) }\n",
        ),
        (
            "self_ref_fb.sn",
            "@no_trap\npub fn f(b: U64) -> Result<U64, U32> ! {} requires b != 0 else Err(1 / b) { Ok(b) }\n",
        ),
        (
            "narrow_signed.sn",
            "@no_trap\npub fn f(u: U64, buf: [U8; 256]) -> U8 ! {} {\n    let idx: I8 = as_i8_wrap(u & 255)\n    buf[idx]\n}\n",
        ),
        (
            "over_wide_mask.sn",
            "@no_trap\npub fn f(u: U64, buf: [U8; 256]) -> U8 ! {} {\n    let idx: U16 = u & 300\n    buf[idx]\n}\n",
        ),
        (
            "mut_backedge.sn",
            "@no_trap\npub fn f(d: U64) -> Result<U64, U32> ! {} requires d != 0 else Err(1) {\n    loop {\n        d = 0\n        break\n    }\n    Ok(10 / d)\n}\n",
        ),
        (
            "mut_borrow_inv.sn",
            "@no_trap\nfn bump(p: &mut U64) -> Unit ! {} {}\n@no_trap\npub fn f(d: U64) -> Result<U64, U32> ! {} requires d != 0 else Err(1) {\n    bump(&mut d)\n    Ok(10 / d)\n}\n",
        ),
        (
            "shadow_let.sn",
            "@no_trap\npub fn f(d: U64) -> Result<U64, U32> ! {} requires d != 0 else Err(1) {\n    let d: U64 = 0\n    Ok(10 / d)\n}\n",
        ),
        (
            "shadow_for.sn",
            "@no_trap\npub fn f(d: U64) -> Result<U64, U32> ! {} requires d != 0 else Err(1) {\n    let acc: U64 = 0\n    for d in 0..2 {\n        acc = acc + 10 / d\n    }\n    Ok(acc)\n}\n",
        ),
        (
            "shadow_match.sn",
            "@no_trap\npub fn f(d: U64, o: Option<U64>) -> Result<U64, U32> ! {} requires d != 0 else Err(1) {\n    Ok(match o {\n        Some(d) => 10 / d,\n        None => 0,\n    })\n}\n",
        ),
        (
            "signed_ne0.sn",
            "@no_trap\npub fn f(a: I64, b: I64) -> Result<I64, U32> ! {} requires b != 0 else Err(1) { Ok(a / b) }\n",
        ),
        (
            "signed_single_bound.sn",
            "@no_trap\npub fn f(idx: I64, buf: [U8; 4]) -> Result<U8, U32> ! {} requires idx < 4 else Err(1) { Ok(buf[idx]) }\n",
        ),
        (
            "signed_rem_idx.sn",
            "@no_trap\npub fn f(x: I64, buf: [U8; 4]) -> U8 ! {} { buf[x % 4] }\n",
        ),
        (
            "signed_and_idx.sn",
            "@no_trap\npub fn f(x: I64, buf: [U8; 4]) -> U8 ! {} { buf[x & 3] }\n",
        ),
        (
            "unmasked_shift.sn",
            "@no_trap\npub fn f(x: U64, s: U64) -> U64 ! {} { x << s }\n",
        ),
        (
            "unchecked_idx.sn",
            "@no_trap\npub fn f(i: U64, buf: [U8; 4]) -> U8 ! {} { buf[i] }\n",
        ),
        (
            "empty_unchecked_idx.sn",
            "@no_trap\npub fn f(i: U64, buf: [U8; 0]) -> U8 ! {} { buf[i] }\n",
        ),
        (
            "non_nt_callee.sn",
            "fn risky(x: U64) -> U64 ! {} { x }\n@no_trap\npub fn f(x: U64) -> U64 ! {} { risky(x) }\n",
        ),
        (
            "spoof_trap_div.sn",
            "fn trap_div_u64(a: U64, b: U64) -> U64 ! {} { a / b }\n@no_trap\npub fn f(a: U64, b: U64) -> U64 ! {} { trap_div_u64(a, b) }\n",
        ),
        (
            "try_mismatch.sn",
            "@no_trap\npub fn f(r: Result<U64, U32>) -> Result<U64, U64> ! {} {\n    let v: U64 = r?\n    Ok(v)\n}\n",
        ),
    ] {
        let errs = match check_source(name, src) {
            Ok(_) => return Err(format!("expected SN_NO_TRAP_VIOLATION for {name}")),
            Err(e) => e,
        };
        assert!(
            errs.iter().any(|d| d.code == "SN_NO_TRAP_VIOLATION"),
            "expected SN_NO_TRAP_VIOLATION for {name}, got {errs:?}"
        );
    }
    Ok(())
}

#[test]
fn phase_c_cas_schema_v3_lock_contracts_single_and_batch() -> Result<(), String> {
    assert_eq!(SIDECAR_SCHEMA_VERSION, 3);
    let dir = temp_dir("phase_c_cas_v3");
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let cache_dir = dir.join("cache");
    let target = dir.join("seam.sn");
    let orig = "\
@trusted_extern
@no_trap
extern fn hw_tick(x: U32) -> U32 ! {}

@no_trap
pub fn safe_step(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) {
    let _t: U32 = hw_tick(1)
    Ok(wrap_add(x, 1))
}
";
    fs::write(&target, orig).map_err(|e| e.to_string())?;
    let idx = Command::new(bin)
        .args(["cas-index", "--epoch", "2", "--cache-dir"])
        .arg(&cache_dir)
        .arg(&target)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        idx.status.success(),
        "{}",
        String::from_utf8_lossy(&idx.stderr)
    );

    let sc = load_lease_sidecar(&cache_dir, 2, &target).map_err(|e| format!("{e:?}"))?;
    assert_eq!(sc.schema_version, 3);
    assert!(!sc.extern_attrs_hash.is_empty());
    assert!(!sc.functions[0].contract_hash.is_empty());

    // 1. Single-op removing @no_trap (even without --json) emits JSONL on stdout, text on stderr, exits 2.
    let drop_nt = dir.join("drop_nt.sn");
    fs::write(
        &drop_nt,
        "pub fn safe_step(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) {\n    let _t: U32 = hw_tick(1)\n    Ok(wrap_add(x, 1))\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let out1 = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "2",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--target",
            &target.display().to_string(),
            "--handle",
            "@fn:0",
            "--patch-file",
            &drop_nt.display().to_string(),
            "--lock-contracts",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(out1.status.code(), Some(2));
    let out1_stdout = String::from_utf8_lossy(&out1.stdout);
    assert!(
        out1_stdout.contains("\"h\":\"@fn:0\""),
        "got: {out1_stdout}"
    );
    assert!(
        out1_stdout.contains("\"code\":\"CONTRACT_LOCKED\""),
        "got: {out1_stdout}"
    );
    assert!(
        out1_stdout.contains("\"fix_kind\":\"contract_change\""),
        "got: {out1_stdout}"
    );
    assert!(
        out1_stdout.contains("\"requires_human_approval\":true"),
        "got: {out1_stdout}"
    );
    assert!(!out1.stderr.is_empty(), "expected stderr error summary");
    assert_eq!(
        fs::read_to_string(&target).map_err(|e| e.to_string())?,
        orig
    );

    // 2. --batch-manifest changing requires ... else fallback exits 2 and leaves target unchanged.
    let target_json = target.display().to_string().replace('\\', "\\\\");
    let lease = &sc.functions[0];
    let bad_batch = dir.join("bad_batch.json");
    let bad_fn = "@no_trap\npub fn safe_step(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(9) {\n    let _t: U32 = hw_tick(1)\n    Ok(wrap_add(x, 1))\n}\n";
    let bad_fn_json = bad_fn.replace('\n', "\\n");
    fs::write(
        &bad_batch,
        format!(
            "[{{\"target_file\":\"{}\",\"handle\":\"@fn:0\",\"expect_body_hash\":\"{}\",\"expect_sig_hash\":\"{}\",\"expect_file_hash\":\"{}\",\"new_content\":\"{bad_fn_json}\"}}]",
            target_json,
            lease.body_hash,
            lease.sig_hash,
            sc.file_hash,
        ),
    )
    .map_err(|e| e.to_string())?;
    let out2 = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "2",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--batch-manifest",
            &bad_batch.display().to_string(),
            "--lock-contracts",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(out2.status.code(), Some(2));
    let out2_stdout = String::from_utf8_lossy(&out2.stdout);
    assert!(
        out2_stdout.contains("\"code\":\"CONTRACT_LOCKED\""),
        "got: {out2_stdout}"
    );
    assert!(
        out2_stdout.contains("\"h\":\"@fn:0\""),
        "got: {out2_stdout}"
    );
    assert_eq!(
        fs::read_to_string(&target).map_err(|e| e.to_string())?,
        orig
    );

    // 3. Batch patch injecting/altering @trusted_extern triggers EXTERN_ATTRS_LOCKED / capability_change.
    let ext_batch = dir.join("ext_batch.json");
    let ext_fn = "@trusted_extern\nextern fn extra_hw() -> U32 ! {}\n@no_trap\npub fn safe_step(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) {\n    let _t: U32 = hw_tick(1)\n    Ok(wrap_add(x, 1))\n}\n";
    let ext_fn_json = ext_fn.replace('\n', "\\n");
    fs::write(
        &ext_batch,
        format!(
            "[{{\"target_file\":\"{}\",\"handle\":\"@fn:0\",\"expect_body_hash\":\"{}\",\"expect_sig_hash\":\"{}\",\"expect_file_hash\":\"{}\",\"new_content\":\"{ext_fn_json}\"}}]",
            target_json,
            lease.body_hash,
            lease.sig_hash,
            sc.file_hash,
        ),
    )
    .map_err(|e| e.to_string())?;
    let out3 = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "2",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--batch-manifest",
            &ext_batch.display().to_string(),
            "--lock-contracts",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(out3.status.code(), Some(2));
    let out3_stdout = String::from_utf8_lossy(&out3.stdout);
    assert!(
        out3_stdout.contains("\"h\":\"@file\""),
        "got: {out3_stdout}"
    );
    assert!(
        out3_stdout.contains("\"code\":\"EXTERN_ATTRS_LOCKED\""),
        "got: {out3_stdout}"
    );
    assert!(
        out3_stdout.contains("\"fix_kind\":\"capability_change\""),
        "got: {out3_stdout}"
    );
    assert!(
        out3_stdout.contains("\"requires_human_approval\":true"),
        "got: {out3_stdout}"
    );
    assert_eq!(
        fs::read_to_string(&target).map_err(|e| e.to_string())?,
        orig
    );

    // 4. Valid --batch-manifest body refactor with --profile rp2350 commits cleanly with empty stdout.
    let ok_batch = dir.join("ok_batch.json");
    let ok_fn = "@no_trap\npub fn safe_step(x: U64) -> Result<U64, U32> ! {} requires x > 0 else Err(1) {\n    let _t: U32 = hw_tick(2)\n    Ok(wrap_add(x, 2))\n}\n";
    let ok_fn_json = ok_fn.replace('\n', "\\n");
    fs::write(
        &ok_batch,
        format!(
            "[{{\"target_file\":\"{}\",\"handle\":\"@fn:0\",\"expect_body_hash\":\"{}\",\"expect_sig_hash\":\"{}\",\"expect_file_hash\":\"{}\",\"new_content\":\"{ok_fn_json}\"}}]",
            target_json,
            lease.body_hash,
            lease.sig_hash,
            sc.file_hash,
        ),
    )
    .map_err(|e| e.to_string())?;
    let out4 = Command::new(bin)
        .args([
            "cas-patch",
            "--epoch",
            "2",
            "--profile",
            "rp2350",
            "--cache-dir",
            &cache_dir.display().to_string(),
            "--batch-manifest",
            &ok_batch.display().to_string(),
            "--lock-contracts",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        out4.status.success(),
        "{}",
        String::from_utf8_lossy(&out4.stderr)
    );
    assert!(
        out4.stdout.is_empty(),
        "expected empty stdout on success, got: {}",
        String::from_utf8_lossy(&out4.stdout)
    );
    assert!(
        fs::read_to_string(&target)
            .map_err(|e| e.to_string())?
            .contains("wrap_add(x, 2)")
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_d_requires_else_bypasses_ensures_non_yielding_yielding_and_wasm() -> Result<(), String> {
    use srx_sn::c11::{C11Options, ContractMode};

    let src = "\
extern fn tick_io(n: U64) -> U64 ! {Io}

pub fn guard_pure(x: U64) -> U64 ! {} requires x > 0 else 7 ensures false {
    x + 1
}

pub fn guard_yield(x: U64) -> U64 ! {Io} requires x > 0 else 9 ensures false {
    let t: U64 = tick_io(x)
    t + 1
}
";
    let module = check_source("pd_guard.sn", src).map_err(|e| format!("{e:?}"))?;
    let dir = temp_dir("phase-d-guard");
    let tc = C11Toolchain::detect();

    for (label, mode) in [("erase", ContractMode::Erase), ("trap", ContractMode::Trap)] {
        let opts = C11Options {
            contract_mode: mode,
            ..C11Options::default()
        };
        let art = srx_sn::c11::emit_c11_with_options(&module, "pd_guard", opts)
            .map_err(|e| format!("{label} c11 emit: {e:?}"))?;
        let out_dir = dir.join(format!("c_{label}"));
        let abi_dir = dir.join(format!("abi_{label}"));
        write_artifacts(&art, &out_dir, &abi_dir, "pd_guard")?;

        let driver = out_dir.join("driver.c");
        fs::write(
            &driver,
            "#include <stdint.h>\n\
             #include \"pd_guard.h\"\n\
             uint64_t tick_io(uint64_t n) { return n * 2u; }\n\
             uint64_t sn_tick_io(uint64_t n) { return n * 2u; }\n\
             int main(void) {\n\
                 if (sn_guard_pure(0u) != 7u) return 1;\n\
                 if (sn_guard_yield(0u) != 9u) return 2;\n\
                 return 0;\n\
             }\n",
        )
        .map_err(|e| e.to_string())?;
        let bin = out_dir.join(format!("driver{}", std::env::consts::EXE_SUFFIX));
        let pd_guard_c = out_dir.join("pd_guard.c");
        let mut cmd = tc.inner.build_command(
            &[abi_dir.as_path()],
            &[pd_guard_c.as_path(), driver.as_path()],
            &bin,
            &srx_sn::cc_driver::CompileOpts::default(),
        )?;
        cmd.current_dir(&out_dir);
        let cc = cmd.output().map_err(|e| e.to_string())?;
        assert!(
            cc.status.success(),
            "{label} compile failed:\n{}\n{}",
            String::from_utf8_lossy(&cc.stdout),
            String::from_utf8_lossy(&cc.stderr)
        );
        let run = Command::new(&bin).output().map_err(|e| e.to_string())?;
        assert!(
            run.status.success(),
            "{label} driver exited {:?}",
            run.status.code()
        );

        let w_opts = srx_sn::wasm::WasmOptions {
            contract_mode: mode,
            ..srx_sn::wasm::WasmOptions::default()
        };
        let w_art = srx_sn::wasm::emit_wasm_with_options(&module, "pd_guard", w_opts)
            .map_err(|e| format!("{label} wasm emit: {e:?}"))?;
        let wasm_path = out_dir.join("pd_guard.wasm");
        fs::write(&wasm_path, &w_art.wasm_bytes).map_err(|e| e.to_string())?;

        if Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            let js = format!(
                "const fs = require('fs');\n\
                 const bytes = fs.readFileSync('{}');\n\
                 const env = {{ tick_io: (n) => n * 2n, sn_tick_io: (n) => n * 2n }};\n\
                 const imports = {{ env, 'shulni:pd_guard/host': env }};\n\
                 const mod = new WebAssembly.Module(bytes);\n\
                 const needed = WebAssembly.Module.imports(mod);\n\
                 const impObj = {{}};\n\
                 for (const item of needed) {{\n\
                     if (!impObj[item.module]) impObj[item.module] = {{}};\n\
                     impObj[item.module][item.name] = (n) => n * 2n;\n\
                 }}\n\
                 const inst = new WebAssembly.Instance(mod, impObj);\n\
                 if (inst.exports.guard_pure(0n) !== 7n) throw new Error('pure guard mismatch');\n\
                 if (inst.exports.guard_yield(0n) !== 9n) throw new Error('yield guard mismatch');\n",
                wasm_path.to_string_lossy().replace('\\', "/")
            );
            let nr = Command::new("node")
                .args(["-e", &js])
                .output()
                .map_err(|e| e.to_string())?;
            assert!(
                nr.status.success(),
                "{label} wasm failed: {}",
                String::from_utf8_lossy(&nr.stderr)
            );
        }
    }

    // Verify ensures trap still fires on the passing-guard path under ContractMode::Trap.
    let trap_art = srx_sn::c11::emit_c11_with_options(
        &module,
        "pd_guard",
        C11Options {
            contract_mode: ContractMode::Trap,
            ..C11Options::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    assert!(trap_art.c_source.contains("srx_sn_trap();"));

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_d_zero_trap_site_omits_headers_and_helpers_under_werror() -> Result<(), String> {
    let src = "\
@no_trap
pub fn wrap_mix(a: U64, b: U64) -> U64 ! {} {
    wrap_sub(wrap_mul(wrap_add(a, b), 3), 1)
}
";
    let module = check_source("pd_notrap.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = emit_c11(&module, "pd_notrap").map_err(|e| format!("{e:?}"))?;
    for forbidden in [
        "srx_sn_trap",
        "sn_platform_trap",
        "<stdlib.h>",
        "<string.h>",
    ] {
        assert!(
            !art.c_source.contains(forbidden),
            "unexpected '{forbidden}' in pure @no_trap C11:\n{}",
            art.c_source
        );
    }
    let dir = temp_dir("phase-d-notrap");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&art, &out_dir, &abi_dir, "pd_notrap")?;
    let tc = C11Toolchain::detect();
    let obj = out_dir.join(format!("pd_notrap.{}", tc.obj_ext()));
    let pd_notrap_c = out_dir.join("pd_notrap.c");
    let opts = srx_sn::cc_driver::CompileOpts {
        compile_only: true,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut cmd =
        tc.inner
            .build_command(&[abi_dir.as_path()], &[pd_notrap_c.as_path()], &obj, &opts)?;
    let cc = cmd.output().map_err(|e| e.to_string())?;
    assert!(
        cc.status.success(),
        "compile failed:\n{}\n{}",
        String::from_utf8_lossy(&cc.stdout),
        String::from_utf8_lossy(&cc.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_d_platform_trap_sink_split_div_limit_and_map_trap_dir() -> Result<(), String> {
    use srx_sn::c11::{C11Options, TrapSink, parse_source_map_v2_yaml};
    use srx_sn::inspect::{compute_corpus_budget, render_budget_json, render_graph_json};

    let src = "\
@no_trap
pub fn clean_id(x: U64) -> U64 ! {} requires x > 0 else 1 { x }
pub fn div_i(a: I64, b: I64) -> I64 ! {} { a / b }
pub fn rem_i(a: I64, b: I64) -> I64 ! {} { a % b }
";
    let dir = temp_dir("phase-d-platform");
    let sn_path = dir.join("pd_plat.sn");
    fs::write(&sn_path, src).map_err(|e| e.to_string())?;
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    let bin = env!("CARGO_BIN_EXE_srx-sn");

    let emit_out = Command::new(bin)
        .args([
            "emit-c11",
            "--trap-sink",
            "platform",
            "--emit-trap-shim",
            "--out-dir",
            &out_dir.display().to_string(),
            "--abi-dir",
            &abi_dir.display().to_string(),
        ])
        .arg(&sn_path)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        emit_out.status.success(),
        "emit-c11 failed: {}",
        String::from_utf8_lossy(&emit_out.stderr)
    );

    let shim_path = out_dir.join("sn_trap_runtime.c");
    assert!(shim_path.exists(), "expected sn_trap_runtime.c");
    let tc = C11Toolchain::detect();
    let shim_obj = out_dir.join(format!("sn_trap_runtime.{}", tc.obj_ext()));
    let shim_opts = srx_sn::cc_driver::CompileOpts {
        compile_only: true,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut shim_cmd =
        tc.inner
            .build_command(&[], &[shim_path.as_path()], &shim_obj, &shim_opts)?;
    let sc = shim_cmd.output().map_err(|e| e.to_string())?;
    assert!(
        sc.status.success(),
        "sn_trap_runtime.c compile failed: {}",
        String::from_utf8_lossy(&sc.stderr)
    );

    // Parse emitted .map.yaml v2 and verify split DivByZero (4) vs DivOverflow (5) via setjmp/longjmp hook.
    let map_path = out_dir.join("pd_plat.map.yaml");
    let map_yaml = fs::read_to_string(&map_path).map_err(|e| e.to_string())?;
    let parsed = parse_source_map_v2_yaml(&map_yaml)?;
    assert_eq!(parsed.schema_version, 2);
    assert_eq!(parsed.trap_sink, "platform");
    assert!(parsed.trap_sites.len() >= 2);

    let driver = out_dir.join("hook_driver.c");
    fs::write(
        &driver,
        "#include <setjmp.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include \"pd_plat.h\"\n\
         static jmp_buf g_jmp;\n\
         static volatile uint32_t g_fw = 0u;\n\
         static volatile uint32_t g_sid = 0u;\n\
         #ifdef __cplusplus\n\
         extern \"C\"\n\
         #endif\n\
         void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id) {\n\
             g_fw = fault_kind_word;\n\
             g_sid = site_id;\n\
             longjmp(g_jmp, 1);\n\
         }\n\
         #ifdef _MSC_VER\n\
         #pragma warning(push)\n\
         #pragma warning(disable: 4611)\n\
         #endif\n\
         int main(void) {\n\
             int64_t imin = (-9223372036854775807LL - 1LL);\n\
             if (setjmp(g_jmp) == 0) { (void)sn_div_i(10, 0); return 1; }\n\
             uint32_t fw_dz = g_fw, sid_dz = g_sid;\n\
             if ((fw_dz & 0xFFu) != 4u) return 2;\n\
             if (setjmp(g_jmp) == 0) { (void)sn_div_i(imin, -1); return 3; }\n\
             uint32_t fw_do = g_fw, sid_do = g_sid;\n\
             if ((fw_do & 0xFFu) != 5u) return 4;\n\
             if (setjmp(g_jmp) == 0) { (void)sn_rem_i(10, 0); return 5; }\n\
             if ((g_fw & 0xFFu) != 4u) return 6;\n\
             if (setjmp(g_jmp) == 0) { (void)sn_rem_i(imin, -1); return 7; }\n\
             if ((g_fw & 0xFFu) != 5u) return 8;\n\
             printf(\"%08X %08X %08X %08X\\n\", fw_dz, sid_dz, fw_do, sid_do);\n\
             return 0;\n\
         }\n\
         #ifdef _MSC_VER\n\
         #pragma warning(pop)\n\
         #endif\n",
    )
    .map_err(|e| e.to_string())?;
    let hook_bin = out_dir.join(format!("hook_driver{}", std::env::consts::EXE_SUFFIX));
    let pd_plat_c = out_dir.join("pd_plat.c");
    let mut hcmd = tc.inner.build_command(
        &[abi_dir.as_path()],
        &[pd_plat_c.as_path(), driver.as_path()],
        &hook_bin,
        &srx_sn::cc_driver::CompileOpts::default(),
    )?;
    let hc = hcmd.output().map_err(|e| e.to_string())?;
    assert!(
        hc.status.success(),
        "hook driver compile failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&hc.stdout),
        String::from_utf8_lossy(&hc.stderr)
    );
    let hr = Command::new(&hook_bin)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        hr.status.success(),
        "hook driver exited {:?}",
        hr.status.code()
    );
    let words: Vec<&str> = std::str::from_utf8(&hr.stdout)
        .map_err(|e| e.to_string())?
        .split_whitespace()
        .collect();
    assert_eq!(words.len(), 4);

    // Resolve both DivByZero and DivOverflow via map-trap --map-dir.
    for (fw, sid, expected) in [
        (words[0], words[1], "DivByZero"),
        (words[2], words[3], "DivOverflow"),
    ] {
        let mo = Command::new(bin)
            .args([
                "map-trap",
                "--map-dir",
                &out_dir.display().to_string(),
                "--fault",
                &format!("0x{fw}"),
                "--site",
                &format!("0x{sid}"),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            mo.status.success(),
            "map-trap failed for {expected}: {}",
            String::from_utf8_lossy(&mo.stderr)
        );
        let mt = String::from_utf8_lossy(&mo.stdout);
        assert!(mt.contains(expected), "expected {expected}, got: {mt}");
        assert!(mt.contains("div_i"), "expected fn name, got: {mt}");
    }

    // > 255 trap sites passes in Inline, fails with C11_TRAP_SITE_LIMIT in Platform.
    let mut big_src = String::from("pub fn many_divs(x: U64) -> U64 ! {} {\n");
    for i in 0..256u32 {
        big_src.push_str(&format!("    let _v{i}: U64 = 100 / x\n"));
    }
    big_src.push_str("    x\n}\n");
    let big_mod = check_source("big_traps.sn", &big_src).map_err(|e| format!("{e:?}"))?;
    assert!(
        srx_sn::c11::emit_c11_with_options(
            &big_mod,
            "big_traps",
            C11Options {
                trap_sink: TrapSink::Inline,
                ..C11Options::default()
            }
        )
        .is_ok()
    );
    let plat_err = match srx_sn::c11::emit_c11_with_options(
        &big_mod,
        "big_traps",
        C11Options {
            trap_sink: TrapSink::Platform,
            ..C11Options::default()
        },
    ) {
        Ok(_) => return Err("expected C11_TRAP_SITE_LIMIT for 256 trap sites".to_owned()),
        Err(e) => e,
    };
    assert!(
        plat_err.iter().any(|d| d.code == "C11_TRAP_SITE_LIMIT"),
        "expected C11_TRAP_SITE_LIMIT, got {plat_err:?}"
    );

    // map-trap error cases: --map + --map-dir (exit 3), mixed profile (exit 1),
    // duplicate mod_tag_24 (exit 1), and K-INV-12 secret leak (exit 1).
    let both = Command::new(bin)
        .args([
            "map-trap",
            "--map",
            &map_path.display().to_string(),
            "--map-dir",
            &out_dir.display().to_string(),
            "--fault",
            &format!("0x{}", words[0]),
            "--site",
            &format!("0x{}", words[1]),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(both.status.code(), Some(3));

    let mixed_dir = dir.join("mixed");
    fs::create_dir_all(&mixed_dir).map_err(|e| e.to_string())?;
    fs::write(mixed_dir.join("a.map.yaml"), &map_yaml).map_err(|e| e.to_string())?;
    let rp_map = map_yaml.replace("profile: \"host\"", "profile: \"rp2350\"");
    fs::write(mixed_dir.join("b.map.yaml"), rp_map).map_err(|e| e.to_string())?;
    let mix_out = Command::new(bin)
        .args([
            "map-trap",
            "--map-dir",
            &mixed_dir.display().to_string(),
            "--fault",
            &format!("0x{}", words[0]),
            "--site",
            &format!("0x{}", words[1]),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(mix_out.status.code(), Some(1));

    let dup_dir = dir.join("dup");
    fs::create_dir_all(&dup_dir).map_err(|e| e.to_string())?;
    fs::write(dup_dir.join("a.map.yaml"), &map_yaml).map_err(|e| e.to_string())?;
    let colliding_map = map_yaml.replace("pd_plat.sn", "other_mod.sn");
    fs::write(dup_dir.join("b.map.yaml"), colliding_map).map_err(|e| e.to_string())?;
    let dup_out = Command::new(bin)
        .args([
            "map-trap",
            "--map-dir",
            &dup_dir.display().to_string(),
            "--fault",
            &format!("0x{}", words[0]),
            "--site",
            &format!("0x{}", words[1]),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(dup_out.status.code(), Some(1));

    let leak_dir = dir.join("leak");
    fs::create_dir_all(&leak_dir).map_err(|e| e.to_string())?;
    let leak_yaml = map_yaml.replace("pd_plat.sn", "sk_live_secret.sn");
    fs::write(leak_dir.join("a.map.yaml"), leak_yaml).map_err(|e| e.to_string())?;
    let leak_out = Command::new(bin)
        .args([
            "map-trap",
            "--map-dir",
            &leak_dir.display().to_string(),
            "--fault",
            &format!("0x{}", words[0]),
            "--site",
            &format!("0x{}", words[1]),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(leak_out.status.code(), Some(1));

    // Verify inspect JSON counters and per-fn is_no_trap.
    let mod_ir = check_source("pd_plat.sn", src).map_err(|e| format!("{e:?}"))?;
    let graph = render_graph_json(&mod_ir);
    assert!(graph.contains("\"no_trap_fns\":1"), "graph: {graph}");
    assert!(graph.contains("\"requires_guard_fns\":1"), "graph: {graph}");
    assert!(graph.contains("\"trap_sites_checked\":"), "graph: {graph}");
    assert!(graph.contains("\"is_no_trap\":true"), "graph: {graph}");
    assert!(graph.contains("\"is_no_trap\":false"), "graph: {graph}");

    let budget = compute_corpus_budget(&[(&mod_ir, src)]);
    let (budget_json, _) = render_budget_json(&budget, None, None);
    assert!(
        budget_json.contains("\"no_trap_fns\":1"),
        "budget: {budget_json}"
    );
    assert!(
        budget_json.contains("\"requires_guard_fns\":1"),
        "budget: {budget_json}"
    );
    assert!(
        budget_json.contains("\"trap_sites_checked\":"),
        "budget: {budget_json}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_d_rp2350_trap_shim_host_mock_compile_and_exec() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let shim_c = manifest_dir.join("../../probes/rp2350/sn_trap_rp2350.c");
    assert!(shim_c.exists(), "missing {}", shim_c.display());
    let dir = temp_dir("phase-d-rp2350-shim");
    let tc = C11Toolchain::detect();

    // 1. Standalone freestanding-style object compile (without SN_TRAP_HOST_MOCK).
    let standalone_obj = dir.join(format!("sn_trap_rp2350.{}", tc.obj_ext()));
    let shim_extra: &[&str] = if tc.inner.driver == srx_sn::cc_driver::CcDriver::MsvcCl {
        &["/experimental:c11atomics"]
    } else {
        &[]
    };
    let c1_opts = srx_sn::cc_driver::CompileOpts {
        compile_only: true,
        extra_flags: shim_extra,
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut c1 = tc
        .inner
        .build_command(&[], &[shim_c.as_path()], &standalone_obj, &c1_opts)?;
    c1.current_dir(&dir);
    let r1 = c1.output().map_err(|e| e.to_string())?;
    assert!(
        r1.status.success(),
        "standalone shim compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&r1.stdout),
        String::from_utf8_lossy(&r1.stderr)
    );

    // 2. Host-mock driver verifying first-fault-wins, watchdog_reason==0 discard, and read+clear.
    let driver = dir.join("driver.c");
    fs::write(
        &driver,
        "#include <stdint.h>\n\
         #ifdef __cplusplus\nextern \"C\" {\n#endif\n\
         void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id);\n\
         int sn_trap_read_and_clear_boot_record(uint32_t watchdog_reason, uint32_t *out_fw, uint32_t *out_sid);\n\
         #ifdef __cplusplus\n}\n#endif\n\
         int main(void) {\n\
             uint32_t fw = 0u, sid = 0u;\n\
             sn_platform_trap(0x00112204u, 0x00AABB01u);\n\
             sn_platform_trap(0x00999905u, 0x00CCCC02u);\n\
             if (sn_trap_read_and_clear_boot_record(0u, &fw, &sid) != 0) return 1;\n\
             if (sn_trap_read_and_clear_boot_record(1u, &fw, &sid) != 0) return 2;\n\
             sn_platform_trap(0x00112204u, 0x00AABB01u);\n\
             sn_platform_trap(0x00999905u, 0x00CCCC02u);\n\
             if (sn_trap_read_and_clear_boot_record(1u, &fw, &sid) != 1) return 3;\n\
             if (fw != 0x00112204u || sid != 0x00AABB01u) return 4;\n\
             if (sn_trap_read_and_clear_boot_record(1u, &fw, &sid) != 0) return 5;\n\
             return 0;\n\
         }\n",
    )
    .map_err(|e| e.to_string())?;
    let bin = dir.join(format!("shim_test{}", std::env::consts::EXE_SUFFIX));
    let c2_opts = srx_sn::cc_driver::CompileOpts {
        extra_flags: shim_extra,
        defines: &["SN_TRAP_HOST_MOCK=1"],
        ..srx_sn::cc_driver::CompileOpts::default()
    };
    let mut c2 =
        tc.inner
            .build_command(&[], &[shim_c.as_path(), driver.as_path()], &bin, &c2_opts)?;
    c2.current_dir(&dir);
    let r2 = c2.output().map_err(|e| e.to_string())?;
    assert!(
        r2.status.success(),
        "host-mock compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&r2.stdout),
        String::from_utf8_lossy(&r2.stderr)
    );
    let r3 = Command::new(&bin).output().map_err(|e| e.to_string())?;
    assert!(
        r3.status.success(),
        "host-mock test exited {:?}",
        r3.status.code()
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn phase_e_remaining_seam_contract_regressions() -> Result<(), String> {
    use srx_sn::c11::{check_pkg_module_tag_collisions, compute_tag_24};
    use srx_sn::guide::{MAX_STDLIB_INDEX_TOKENS, render_stdlib_index, validate_stdlib_index};
    use srx_sn::pkg::LoadedModule;

    // 1. @allow_secret extern fn regression + impl @no_trap + parenthesized struct fallback.
    let reg_src = "\
@allow_secret
extern fn sink_secret(k: Secret<Bytes>) -> U32 ! {}

pub struct Pair {
    a: U64,
    b: U64,
}

pub interface Maker {
    fn make(x: U64) -> Pair ! {}
}

impl Maker for Pair {
    @no_trap
    fn make(x: U64) -> Pair ! {} requires x > 0 else (Pair { a: 0, b: 1 }) {
        Pair { a: x, b: wrap_add(x, 1) }
    }
}
";
    let reg_mod = check_source("pe_reg.sn", reg_src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(reg_mod.externs.len(), 1);
    assert!(reg_mod.externs[0].attrs.is_allow_secret);
    assert_eq!(reg_mod.no_trap_fns, 1);
    assert_eq!(reg_mod.requires_guard_fns, 1);

    // 2. Masked unsigned local binding passes @no_trap; I8 narrow and U16 wide fail.
    let mask_ok = "\
@no_trap
pub fn get_u8_masked(buf: [U8; 256], u: U64) -> U8 ! {} {
    let idx: U8 = u & 255
    buf[idx]
}
";
    assert!(check_source("pe_mask_ok.sn", mask_ok).is_ok());

    let mask_i8_bad = "\
@no_trap
pub fn get_i8_masked(buf: [U8; 256], u: U64) -> U8 ! {} {
    let idx: I8 = u & 255
    buf[idx]
}
";
    assert!(check_source("pe_mask_i8.sn", mask_i8_bad).is_err());

    let mask_wide_bad = "\
@no_trap
pub fn get_u16_wide(buf: [U8; 256], u: U64) -> U8 ! {} {
    let idx: U16 = u & 300
    buf[idx]
}
";
    assert!(check_source("pe_mask_wide.sn", mask_wide_bad).is_err());

    let align_gt_ok = "\
@no_trap
pub fn align_rem(n: U32, align: U32) -> U32 ! {} requires align > 1 else 0 {
    n % align
}
";
    assert!(check_source("pe_align_gt.sn", align_gt_ok).is_ok());

    // 3. Namespace tag determinism, non-zero invariant, and distinct-module check.
    let t_alpha = compute_tag_24("pkg::alpha");
    let t_beta = compute_tag_24("pkg::beta");
    assert_ne!(t_alpha, 0);
    assert_ne!(t_beta, 0);
    assert_eq!(t_alpha, compute_tag_24("pkg::alpha"));
    assert_ne!(t_alpha, t_beta);

    let dummy_ast = srx_sn::frontend::parse_module("dummy.sn", "pub fn f() -> U64 ! {} { 0 }\n")
        .map_err(|e| format!("{e:?}"))?;
    let mk_mod = |name: &str| LoadedModule {
        module_path: name.to_owned(),
        file_path: PathBuf::from(format!("{name}.sn")),
        rel_path: format!("{name}.sn"),
        source_hash: String::new(),
        ast: dummy_ast.clone(),
        raw_source: String::new(),
        imports: Vec::new(),
    };
    assert!(check_pkg_module_tag_collisions(&[mk_mod("alpha"), mk_mod("beta")]).is_ok());

    // 4. Verify protected ledgers: TrapKind (7 variants) and G15 stdlib index budget.
    let math_rs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sn-base/src/math.rs");
    let math_src = fs::read_to_string(&math_rs).map_err(|e| e.to_string())?;
    let enum_start = math_src
        .find("pub enum TrapKind {")
        .ok_or_else(|| "missing TrapKind enum in sn-base/src/math.rs".to_owned())?;
    let enum_body = &math_src[enum_start..];
    let enum_end = enum_body
        .find('}')
        .ok_or_else(|| "unterminated TrapKind enum".to_owned())?;
    let variants: Vec<&str> = enum_body[..enum_end]
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .collect();
    assert_eq!(
        variants.len(),
        7,
        "expected 7 TrapKind variants, got: {variants:?}"
    );

    let stdlib_idx = render_stdlib_index();
    let tokens = validate_stdlib_index(&stdlib_idx, MAX_STDLIB_INDEX_TOKENS)?;
    assert!(tokens <= MAX_STDLIB_INDEX_TOKENS);
    Ok(())
}

/// Runs `srx-sn check` on `src`, kills it after 10 s, and returns its combined output.
fn check_bounded(label: &str, src: &str) -> Result<String, String> {
    use std::io::Read;
    use std::time::{Duration, Instant};
    let dir = temp_dir(label);
    let src_path = dir.join("input.sn");
    fs::write(&src_path, src).map_err(|e| e.to_string())?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_srx-sn"))
        .arg("check")
        .arg(&src_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_string(&mut text);
            }
            text
        })
    };
    let out_t = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err_t = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = format!(
        "{}{}",
        out_t.join().unwrap_or_default(),
        err_t.join().unwrap_or_default()
    );
    let _ = fs::remove_dir_all(&dir);
    match status {
        None => Err(format!("srx-sn check did not finish within 10 s: {text}")),
        Some(s) if s.success() => Err(format!("expected check failure: {text}")),
        Some(_) => Ok(text),
    }
}

#[test]
fn mono_budget_stops_branching_generic_recursion_quickly() -> Result<(), String> {
    // Given: a generic fn that calls itself three ways per level with a growing type argument.
    let src = "\
fn f<T>(x: T) -> U64 ! {} {
    let a1: U64 = f::<[T; 1]>([x; 1])
    let a2: U64 = f::<[T; 2]>([x; 2])
    let a3: U64 = f::<[T; 3]>([x; 3])
    0
}
pub fn main() -> U64 ! {} { f::<U8>(1) }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-budget", src)?;
    // Then: the check reports the instance budget diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_BUDGET]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_type_size_stops_user_generic_name_growth_quickly() -> Result<(), String> {
    // Given: each recursion level wraps the type argument in a four-field generic struct.
    let src = "\
pub struct Q<A, B, C, D> { a: A, b: B, c: C, d: D }
fn f<T>() -> U64 ! {} { f::<Q<T, T, T, T>>() }
pub fn main() -> U64 ! {} { f::<U8>() }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-size-user", src)?;
    // Then: the check reports the type size diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_type_size_stops_builtin_generic_tree_growth_quickly() -> Result<(), String> {
    // Given: each recursion level doubles the type argument through builtin `Result`.
    let src = "\
fn f<T>() -> U64 ! {} { f::<Result<T, T>>() }
pub fn main() -> U64 ! {} { f::<U8>() }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-size-builtin", src)?;
    // Then: the check reports the type size diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_type_size_stops_struct_literal_name_growth_quickly() -> Result<(), String> {
    // Given: each recursion level passes a turbofish struct literal, so inference grows `T`.
    let src = "\
pub struct Q<A, B, C, D> { a: A, b: B, c: C, d: D }
fn f<T>(x: T) -> U64 ! {} { f(Q::<T, T, T, T> { a: x, b: x, c: x, d: x }) }
pub fn main() -> U64 ! {} { f::<U8>(1) }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-size-struct-lit", src)?;
    // Then: the check reports the type size diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_type_size_stops_enum_constructor_name_growth_quickly() -> Result<(), String> {
    // Given: each recursion level passes a turbofish enum constructor, so inference grows `T`.
    let src = "\
pub enum E<A, B, C, D> {
    V(A),
    W(B),
    X(C),
    Y(D),
}
fn f<T>(x: T) -> U64 ! {} { f(E::<T, T, T, T>::V(x)) }
pub fn main() -> U64 ! {} { f::<U8>(1) }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-size-enum-ctor", src)?;
    // Then: the check reports the type size diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_depth_is_reported_once_for_two_linear_generic_chains() -> Result<(), String> {
    // Given: two independent self-recursive chains; each wraps `T` in an array per level.
    let src = "\
fn g<T>(x: T) -> U64 ! {} { g::<[T; 1]>([x; 1]) }
fn h<T>(x: T) -> U64 ! {} { h::<[T; 2]>([x; 2]) }
pub fn main() -> U64 ! {} {
    let a: U64 = g::<U8>(1)
    h::<U8>(1)
}
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-depth-once", src)?;
    // Then: the check reports the depth diagnostic exactly once and no other mono limit.
    assert_eq!(text.matches("[GEN_MONO_DEPTH]").count(), 1, "{text}");
    assert_eq!(text.matches("[GEN_MONO_BUDGET]").count(), 0, "{text}");
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 0, "{text}");
    Ok(())
}

#[test]
fn mono_budget_stops_branching_const_generic_recursion_quickly() -> Result<(), String> {
    // Given: a const-generic fn that calls itself with three const args per level.
    let src = "\
fn f<T, const N: U32>(x: T) -> U64 ! {} {
    let a1: U64 = f::<[T; N], 1>([x; N])
    let a2: U64 = f::<[T; N], 2>([x; N])
    let a3: U64 = f::<[T; N], 3>([x; N])
    0
}
pub fn main() -> U64 ! {} { f::<U8, 1>(1) }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-budget-const", src)?;
    // Then: the check reports the instance budget diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_BUDGET]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_type_size_stops_const_generic_struct_name_growth_quickly() -> Result<(), String> {
    // Given: each level wraps `T` twice in a const-generic struct, so the const repeats in the name.
    let src = "\
pub struct Q<A, B, const N: U32> { a: A, b: B, c: [U8; N] }
fn f<T, const N: U32>() -> U64 ! {} { f::<Q<T, T, N>, N>() }
pub fn main() -> U64 ! {} { f::<U8, 4096>() }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-size-const", src)?;
    // Then: the check reports the type size diagnostic exactly once.
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 1, "{text}");
    Ok(())
}

#[test]
fn mono_depth_is_reported_once_for_nested_const_generic_struct_chain() -> Result<(), String> {
    // Given: each level wraps `T` once in a const-generic struct built by a struct literal.
    let src = "\
pub struct B<T, const N: U32> { len: U32, data: [T; N] }
fn f<T, const N: U32>(x: T) -> U64 ! {} { f::<B<T, N>, N>(B { len: 0, data: [x; N] }) }
pub fn main() -> U64 ! {} { f::<U8, 2>(1) }
";
    // When: `srx-sn check` runs under a wall-clock bound.
    let text = check_bounded("mono-depth-const", src)?;
    // Then: the check reports the depth diagnostic exactly once and no other mono limit.
    assert_eq!(text.matches("[GEN_MONO_DEPTH]").count(), 1, "{text}");
    assert_eq!(text.matches("[GEN_MONO_BUDGET]").count(), 0, "{text}");
    assert_eq!(text.matches("[GEN_MONO_TYPE_SIZE]").count(), 0, "{text}");
    Ok(())
}

#[test]
fn cp5_guide_card_examples_parse_and_check() -> Result<(), String> {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "missing repo root".to_owned())?;
    let base_abs = manifest_dep_path(&repo_root.join("stdlib/sn-base"));
    let sys_abs = manifest_dep_path(&repo_root.join("stdlib/sn-sys"));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let work =
        std::env::temp_dir().join(format!("srx-sn-guide-cards-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;

    for topic in srx_sn::guide::GUIDE_TOPICS {
        let card = srx_sn::guide::render_guide_card(topic)?;
        assert!(
            !card.contains("::{"),
            "guide card '{topic}' contains invalid grouped import:\n{card}"
        );
        let (_, rest) = card
            .split_once("example: |\n")
            .ok_or_else(|| format!("guide card '{topic}' missing example block"))?;
        let mut example = String::new();
        for line in rest.lines() {
            if let Some(stripped) = line.strip_prefix("  ") {
                example.push_str(stripped);
                example.push('\n');
            } else if line.trim().is_empty() {
                example.push('\n');
            } else {
                break;
            }
        }
        assert!(
            !example.trim().is_empty(),
            "guide card '{topic}' has empty example"
        );
        let module = srx_sn::frontend::parse_module("guide_example.sn", &example)
            .map_err(|e| format!("guide card '{topic}' failed parse: {e:?}\n{example}"))?;

        if topic == "crypto" {
            let _ir = srx_sn::ir::lower_and_check(&module, &example)
                .map_err(|e| format!("guide card '{topic}' failed ir check: {e:?}\n{example}"))?;
        } else {
            let pkg_dir = work.join(topic);
            let src_dir = pkg_dir.join("src");
            fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
            let manifest = pkg_dir.join("sn.toml");
            fs::write(
                &manifest,
                format!(
                    "[package]\nname = \"guide_{topic}\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{base_abs}\" }}\nsn_sys = {{ path = \"{sys_abs}\" }}\n"
                ),
            )
            .map_err(|e| e.to_string())?;
            fs::write(src_dir.join("lib.sn"), &example).map_err(|e| e.to_string())?;
            let (_pkg, _ir) = srx_sn::pkg::check_package(&manifest)
                .map_err(|e| format!("guide card '{topic}' failed pkg check: {e:?}\n{example}"))?;
        }
    }

    let _ = fs::remove_dir_all(&work);
    Ok(())
}

#[test]
fn g2_llama_gbnf_export_validates_and_matches_cli() -> Result<(), String> {
    let gbnf = srx_sn::guide::render_llama_gbnf();
    let rules = srx_sn::guide::validate_gbnf_grammar(gbnf)?;
    assert!(rules >= 35, "expected rich GBNF grammar, got {rules} rules");
    assert!(gbnf.contains("root ::= \"```sn\\n\""));
    assert!(gbnf.contains("let-name ::="));
    assert!(!gbnf.contains("\"t\" [A-Za-z0-9_]+"));
    assert!(gbnf.contains("assign-ident ::="));
    assert!(gbnf.contains("use-item ::="));
    assert!(gbnf.contains("val-path ::="));
    assert!(gbnf.contains("stmt-sep ::="));
    assert!(gbnf.contains("fn-attrs ::="));
    assert!(gbnf.contains(
        "extern-attrs ::= (\"@allow_secret\" ws)? (\"@trusted_extern\" ws)? (\"@no_trap\" ws)?"
    ));
    assert!(
        gbnf.contains("use-def ::= vis? \"use\" ws1 mod-path (ws1 \"as\" ws1 ident)? stmt-sep")
    );
    assert!(gbnf.contains(
        "const-def ::= vis? \"const\" ws1 ident ws \":\" ws type-expr ws \"=\" ws expr stmt-sep"
    ));
    assert!(gbnf.contains("extern-fn-def ::= extern-attrs \"extern\" ws1 \"fn\" ws1 ident ws \"(\" ws param-list? ws \")\" (ws \"->\" ws type-expr)? (ws effect-clause)? stmt-sep"));
    assert!(gbnf.contains("mod-path ::= use-item \"::\" use-item"));
    assert!(gbnf.contains("expr-path ::= val-ident"));
    assert!(gbnf.contains("type-ident ::= [A-Z] [A-Za-z0-9_]{0,47}"));
    assert!(gbnf.contains("ident ::= [A-Za-z_] [A-Za-z0-9_]{0,47}"));
    assert!(!gbnf.contains("\"n\" [a-z0-9_] [A-Za-z0-9_]{0,40}"));
    assert!(gbnf.contains("type-path ::= type-ident"));
    assert!(gbnf.contains(
        "method-suffix ::= \".\" (\"index\" | \"generation\" | \"is_valid\") ws \"(\" ws \")\""
    ));
    assert!(!gbnf.contains("\"clone\""));
    assert!(gbnf.contains("struct-path ::="));
    assert!(gbnf.contains("struct-lit ::= struct-path"));
    assert!(gbnf.contains(
        "for-stmt ::= \"for\" ws1 ident ws1 \"in\" ws1 ns-expr ws \"..\" ws ns-expr ws block"
    ));
    assert!(gbnf.contains("ns-expr ::= ns-logic-or"));

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let out = Command::new(bin)
        .args(["grammar-ebnf", "--gbnf"])
        .output()
        .map_err(|e| format!("failed spawning srx-sn grammar-ebnf --gbnf: {e}"))?;
    assert!(
        out.status.success(),
        "grammar-ebnf --gbnf failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), gbnf);
    Ok(())
}

#[test]
fn stdlib_import_hints_resolve_against_sn_stdlib_packages() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-base"));
    let sys_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-sys"));
    let work = temp_dir("stdlib-hints");
    let src_dir = work.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let manifest = work.join("sn.toml");
    fs::write(
        &manifest,
        format!(
            "[package]\nname = \"hints_parity\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{base_abs}\" }}\nsn_sys = {{ path = \"{sys_abs}\" }}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    let mut lib_src = String::new();
    for (_, path) in srx_sn::guide::STDLIB_IMPORT_HINTS {
        lib_src.push_str(&format!("use {path}\n"));
    }
    lib_src.push_str("pub fn ok() -> U32 ! {} { 0 }\n");
    fs::write(src_dir.join("lib.sn"), &lib_src).map_err(|e| e.to_string())?;
    srx_sn::pkg::check_package(&manifest)
        .map_err(|e| format!("STDLIB_IMPORT_HINTS failed pkg check: {e:?}"))?;
    let _ = fs::remove_dir_all(&work);
    Ok(())
}

#[test]
fn actionable_diagnostic_hints_cover_stdlib_builtins_unit_and_sn_mem_02() -> Result<(), String> {
    let check_hint = |name: &str, src: &str, needle: &str| {
        let errs = check_source(name, src)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            errs.contains(needle),
            "{name}: expected '{needle}' in:\n{errs}"
        );
    };
    check_hint(
        "frame_arena",
        "pub fn f(a: FrameArena256) -> U32 ! {} { 0 }\n",
        "use sn_base::slice::FrameArena256",
    );
    check_hint(
        "lower_u64",
        "pub fn f(a: u64) -> U32 ! {} { 0 }\n",
        "Shulni primitive 'U64'",
    );
    check_hint(
        "unit_value",
        "pub fn f() -> Unit ! {} { Unit }\n",
        "'Unit' is a type, not a value",
    );
    check_hint(
        "arena_write_byte",
        "pub fn f() -> U32 ! {} { arena_write_byte(0) }\n",
        "use sn_base::slice::arena_write_byte",
    );
    check_hint(
        "handle_invalid",
        "pub fn f() -> U32 ! {} { Handle::invalid() }\n",
        "no 'Handle::invalid'",
    );
    check_hint(
        "fix_add",
        "pub fn f() -> U32 ! {} { let _x = Fix::Add(1, 2)\n 0 }\n",
        "no 'Fix::Add'",
    );
    check_hint(
        "fixed_arena_new",
        "pub fn f() -> U32 ! {} { let _a = Fixed::arena_new(1)\n 0 }\n",
        "'Fixed' is not a Shulni type",
    );
    check_hint(
        "task_yield_now",
        "pub fn f() -> U32 ! {Task} { Task::yield_now() }\n",
        "declared on fn signatures",
    );
    check_hint(
        "sn_mem_02",
        "pub fn f(x: &U32) -> U32 ! {Io} { x }\n",
        "body makes no yielding calls; change '! {Io}' to '! {}' (keep borrow helpers pure)",
    );
    check_hint(
        "sn_mem_02_with_yielding_call",
        "extern fn do_io() -> U32 ! {Io}\npub fn f(x: &U32) -> U32 ! {Io} { do_io() }\n",
        "replace '&T'/'&mut T' on (x) with owned values or Handle<T>",
    );

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-base"));
    let sys_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-sys"));
    let check_pkg_hint = |slug: &str, src: &str, needle: &str| {
        let work = temp_dir(slug);
        let src_dir = work.join("src");
        let _ = fs::create_dir_all(&src_dir);
        let manifest = work.join("sn.toml");
        let _ = fs::write(
            &manifest,
            format!(
                "[package]\nname = \"hint_{slug}\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{base_abs}\" }}\nsn_sys = {{ path = \"{sys_abs}\" }}\n"
            ),
        );
        let _ = fs::write(src_dir.join("lib.sn"), src);
        let errs = srx_sn::pkg::check_package(&manifest)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("\n");
        let _ = fs::remove_dir_all(&work);
        assert!(
            errs.contains(needle),
            "{slug}: expected '{needle}' in:\n{errs}"
        );
    };
    check_pkg_hint(
        "builtin_handle",
        "use sn_base::Handle\npub fn ok() -> U32 ! {} { 0 }\n",
        "is a language builtin",
    );
    check_pkg_hint(
        "builtin_ct_eq",
        "use sn_base::crypto::ct_eq\npub fn ok() -> U32 ! {} { 0 }\n",
        "is a language builtin",
    );
    check_pkg_hint(
        "module_path_math",
        "use sn_base::math\npub fn ok() -> U32 ! {} { 0 }\n",
        "import an exact item",
    );
    check_pkg_hint(
        "variant_ring_full",
        "use sn_sys::spsc::RingFull\npub fn ok() -> U32 ! {} { 0 }\n",
        "variant of 'RingError'",
    );
    check_hint(
        "requires_as_call",
        "pub fn f(x: U32) -> U32 ! {} { requires(x > 0)\n x }\n",
        "not function calls",
    );
    check_hint(
        "ensures_as_call",
        "pub fn f(x: U32) -> U32 ! {} { ensures(result >= 0)\n x }\n",
        "not function calls",
    );
    check_hint(
        "bare_ring_full",
        "pub fn f() -> U32 ! {} { let _x = RingFull\n 0 }\n",
        "variant of 'RingError'",
    );
    check_hint(
        "extern_allow_secret_hint",
        "extern fn bad_kem(s: Secret<Bytes>) -> U64 ! {PqcKem}\npub fn ok() -> U32 ! {} { 0 }\n",
        "write '@allow_secret' on the line immediately before 'extern fn'",
    );
    check_hint(
        "const_generic_hint",
        "pub fn bad_arr(x: [U8; N]) -> U32 ! {} { 0 }\n",
        "declare '<const N: U32>'",
    );
    check_hint(
        "non_generic_arena_slice",
        "pub fn bad_gen(s: ArenaSlice<U8>) -> U32 ! {} { 0 }\n",
        "is non-generic; write 'ArenaSlice' without '<...>' type parameters",
    );
    check_hint(
        "rust_only_ct_eq_bytes_call",
        "pub fn f(a: U32, b: U32) -> Bool ! {} { ct_eq_bytes(a, b) }\n",
        "Rust host helper",
    );
    check_pkg_hint(
        "non_generic_mangled_arena_slice",
        "use sn_base::slice::ArenaSlice\npub fn bad_gen(s: ArenaSlice<U8>) -> U32 ! {} { 0 }\n",
        "is non-generic; write 'ArenaSlice' without '<...>' type parameters",
    );
    check_pkg_hint(
        "builtin_effect_pqc_kem",
        "use sn_base::crypto::PqcKem\npub fn ok() -> U32 ! {} { 0 }\n",
        "is an effect name",
    );
    check_pkg_hint(
        "rust_only_ct_eq_bytes_use",
        "use sn_base::crypto::ct_eq_bytes\npub fn ok() -> U32 ! {} { 0 }\n",
        "Rust host helper",
    );
    check_pkg_hint(
        "rust_only_arr_get_use",
        "use sn_base::slice::arr_get\npub fn ok() -> U32 ! {} { 0 }\n",
        "Rust host helpers",
    );
    check_hint(
        "rust_only_sha256_digest_call",
        "pub fn f() -> U32 ! {} { let _d = sha256_digest(0)\n 0 }\n",
        "do not compute a digest",
    );
    check_pkg_hint(
        "rust_only_sha256_digest_use",
        "use sn_sys::entropy::sha256_digest\npub fn ok() -> U32 ! {} { 0 }\n",
        "Rust host helper",
    );
    check_hint(
        "match_pat_bare_xwing",
        "pub fn f(x: U32) -> U32 ! {} { match x { XWing => 1, _ => 0 } }\n",
        "variant of 'CryptoSuite'",
    );
    check_hint(
        "match_pat_qualified_xwing",
        "pub fn f(x: U32) -> U32 ! {} { match x { CryptoSuite::XWing => 1, _ => 0 } }\n",
        "use sn_base::crypto::CryptoSuite",
    );
    check_hint(
        "unknown_struct_field_list",
        "pub struct Pt { x: U32, y: U32 }\npub fn f() -> U32 ! {} { let _p = Pt { z: 1 }\n 0 }\n",
        "Available fields: x, y.",
    );
    check_hint(
        "unknown_struct_effect_io",
        "pub fn f() -> U32 ! {} { let _p = Io { x: 1 }\n 0 }\n",
        "is an effect name for '! {Io}', not a struct",
    );
    check_hint(
        "unknown_type_effect_io",
        "pub fn f(x: Io) -> U32 ! {} { 0 }\n",
        "is an effect name for '! {Io}', not a type",
    );
    check_pkg_hint(
        "arity_arena_write_byte",
        "use sn_base::slice::FrameArena256\nuse sn_base::slice::ArenaSlice\nuse sn_base::slice::arena_write_byte\npub fn f(a: &mut FrameArena256, s: ArenaSlice) -> U32 ! {} { let _r = arena_write_byte(a, s, 0)\n 0 }\n",
        "Expected signature: arena_write_byte(&mut FrameArena256, ArenaSlice, U32, U8).",
    );
    check_hint(
        "mut_fused_ident",
        "pub fn f() -> U32 ! {} { let mutx = 0\n x = 1\n x }\n",
        "variable 'mutx' is in scope",
    );
    check_hint(
        "let_some_fused_call",
        "pub fn f(x: U32) -> U32 ! {} { letSome(x) }\n",
        "no 'if let' / 'while let'",
    );
    check_hint(
        "contract_unbound_u64_max",
        "pub fn f(x: U64) -> U64 ! {} requires x > 0 else U64_MAX { x }\n",
        "use sn_base::math::U64_MAX",
    );
    check_pkg_hint(
        "contract_fallback_surface_ty",
        "use sn_base::slice::SliceError\npub fn f(x: U32) -> Result<U8, SliceError> ! {} requires x > 0 else 0 { Ok(1) }\n",
        "Result<U8, SliceError>. Hint: wrap the fallback in 'Ok(...)' or 'Err(...)'.",
    );
    check_hint(
        "bad_method_on_result",
        "pub fn f(r: Result<Handle<U64>, U32>) -> Bool ! {} { r.is_valid() }\n",
        "on type Result<Handle<U64>, U32>. Hint: unwrap 'Result<Handle<U64>, U32>' with 'match' or '?'",
    );
    check_hint(
        "bad_try_surface_ty",
        "pub fn f(x: U64) -> Result<U64, U32> ! {} { let y = x?\n Ok(y) }\n",
        "requires Option or Result, found U64.",
    );
    check_pkg_hint(
        "pkg_available_exports",
        "use sn_sys::entropy::entropy_next_u8\npub fn ok() -> U32 ! {} { 0 }\n",
        "Available exports:",
    );
    check_pkg_hint(
        "pkg_available_exports_member",
        "use sn_sys::entropy::entropy_next_u8\npub fn ok() -> U32 ! {} { 0 }\n",
        "entropy_new",
    );
    check_pkg_hint(
        "pkg_available_variants",
        "use sn_base::slice::SliceError::Bogus\npub fn ok() -> U32 ! {} { 0 }\n",
        "Available variants:",
    );
    check_pkg_hint(
        "pkg_available_variants_member",
        "use sn_base::slice::SliceError::Bogus\npub fn ok() -> U32 ! {} { 0 }\n",
        "OutOfBounds",
    );
    check_hint(
        "break_in_match_arm",
        "pub fn f(x: U32) -> U32 ! {} { match x { 0 => break, _ => 1 } }\n",
        "not 'match' arm expressions",
    );
    check_hint(
        "extern_in_body",
        "pub fn f() -> U32 ! {} { extern }\n",
        "declare 'extern fn' at top level",
    );
    check_hint(
        "letmut_fused_ident",
        "pub fn f() -> U32 ! {} { letmut_count = 1\n letmut_count }\n",
        "do not write 'let mut'",
    );
    check_hint(
        "u64_from_le_bytes",
        "pub fn f(b: U8) -> U64 ! {} { U64::from_le_bytes(b) }\n",
        "bit shifts",
    );
    check_hint(
        "eff_leak_hint",
        "extern fn do_io() -> U32 ! {Io}\npub fn f() -> U32 ! {} { do_io() }\n",
        "add 'Io' to '! { ... }' on 'f'",
    );
    check_hint(
        "no_trap_callee_hint",
        "fn h() -> U32 ! {} { 1 }\n@no_trap pub fn f() -> U32 ! {} { h() }\n",
        "remove '@no_trap' from 'f' or mark 'h' with '@no_trap'",
    );
    check_hint(
        "bad_try_ret_hint",
        "fn step() -> Result<U32, U32> ! {} { Ok(1) }\npub fn f() -> U32 ! {} { step()? }\n",
        "found U32. Hint: change the return type to 'Result<..., E>' or handle it with 'match'.",
    );
    check_hint(
        "unknown_interface_hint",
        "pub struct S { x: U32 }\nimpl State for S { pub fn k(s: S) -> U32 ! {} { s.x } }\npub fn ok() -> U32 ! {} { 0 }\n",
        "declare 'interface State { ... }' before 'impl'",
    );
    check_hint(
        "fn_mut_banned_generic",
        "pub fn f(cb: FnMut<U32>) -> U32 ! {} { 0 }\n",
        "bans closures and function pointers",
    );
    check_hint(
        "fn_banned_named",
        "pub fn f(cb: Fn) -> U32 ! {} { 0 }\n",
        "bans closures and function pointers",
    );
    check_hint(
        "unbound_type_param_e",
        "pub fn f() -> Result<U32, E> ! {} { Ok(0) }\n",
        "declare '<E>' on the fn/struct or use a concrete type",
    );
    check_hint(
        "contract_not_bool_hint",
        "pub fn f(x: U64) -> U64 ! {} requires x { x }\n",
        "boolean comparison",
    );
    check_hint(
        "for_in_expr_hint",
        "pub fn f() -> U32 ! {} { let _x = for\n 0 }\n",
        "'for'/'while' are statements, not expressions",
    );
    check_hint(
        "generic_e_new_call",
        "pub fn f() -> U32 ! {} { E::new() }\n",
        "concrete struct/enum instead of generic placeholder 'E::new'",
    );
    assert!(
        srx_sn::guide::suggest_unknown_fn_hint("U32::zero")
            .is_some_and(|h| h.contains("integer literals")),
        "expected U32::zero hint"
    );
    assert!(
        srx_sn::guide::suggest_unknown_fn_hint("U64::max_value")
            .is_some_and(|h| h.contains("U64_MAX")),
        "expected U64::max_value hint"
    );
    assert!(
        srx_sn::guide::suggest_unknown_fn_hint("entropy::generate")
            .is_some_and(|h| h.contains("entropy_new")),
        "expected entropy::generate hint"
    );
    check_hint(
        "no_trap_extern_trust_hint",
        "@no_trap extern fn ext_f(x: U32) -> U32 ! {}\npub fn ok() -> U32 ! {} { 0 }\n",
        "add '@trusted_extern' before '@no_trap'",
    );
    check_hint(
        "sn_mem_02_call_site_hint",
        "extern fn wait_io(p: &U32) -> U32 ! {Io}\npub fn f(x: U32) -> U32 ! {Io} { wait_io(&x) }\n",
        "pass 'x' by value or Handle<T>, or make 'wait_io' pure",
    );
    check_hint(
        "sn_inv_01_borrow_hint",
        "pub fn f(s: Secret<Bytes>) -> U32 ! {} { let _r = &s\n 0 }\n",
        "pass Secret<T> by value",
    );
    check_hint(
        "bad_try_plain_value_hint",
        "pub fn f(x: U64) -> Result<U64, U32> ! {} { let y = x?\n Ok(y) }\n",
        "remove '?' if the expression already returns a plain value",
    );
    check_hint(
        "unknown_fn_fallback_hint",
        "pub fn f() -> U32 ! {} { missing_helper_xyz() }\n",
        "define this function locally or declare a bodyless 'extern fn' at top level",
    );
    for &(name, _) in srx_sn::guide::STDLIB_FN_SIGS {
        assert!(
            srx_sn::guide::suggest_stdlib_import(name).is_some(),
            "STDLIB_FN_SIGS entry '{name}' missing from STDLIB_IMPORT_HINTS"
        );
    }
    check_hint(
        "arena_alloc_zeroed_sig_hint",
        "pub fn f() -> U32 ! {} { let _r = arena_alloc_zeroed(0)\n 0 }\n",
        "(signature: arena_alloc_zeroed(&mut FrameArena256, U32) -> Result<ArenaSlice, SliceError>)",
    );
    check_hint(
        "arena_write_byte_sig_hint",
        "pub fn f() -> U32 ! {} { let _r = arena_write_byte(0)\n 0 }\n",
        "(signature: arena_write_byte(&mut FrameArena256, ArenaSlice, U32, U8) -> Result<U32, SliceError>)",
    );
    check_hint(
        "effect_ident_bare_io",
        "pub fn f() -> U32 ! {Io} { Io }\n",
        "'Io' is an effect declared on fn signatures",
    );
    check_hint(
        "effect_ident_qualified_io",
        "pub fn f() -> U32 ! {Io} { Io::read }\n",
        "'Io' is an effect declared on fn signatures",
    );
    check_hint(
        "effect_ident_pqcsign",
        "pub fn f() -> U32 ! {PqcSign} { PqcSign }\n",
        "'PqcSign' is an effect declared on fn signatures",
    );
    check_hint(
        "pqc_env_header_const_hint",
        "pub fn f() -> U32 ! {} { PqcEnvelopeHeader::MIN_SIZE }\n",
        "PQC_ENVELOPE_HEADER_BYTES",
    );
    check_hint(
        "pqc_env_header_method_hint",
        "pub fn f() -> U32 ! {} { PqcEnvelopeHeader::parse_suite() }\n",
        "envelope_header_validate",
    );
    check_hint(
        "lease_state_stale_hint",
        "pub fn f() -> U32 ! {} { let _s = LeaseState::Stale\n 0 }\n",
        "LeaseError::StaleGeneration",
    );
    check_hint(
        "unknown_custom_type_hint",
        "pub fn f(p: CorePacket) -> U32 ! {} { 0 }\n",
        "declare a local struct/enum 'CorePacket'",
    );
    check_hint(
        "no_trap_extern_reminder_hint",
        "extern fn ext_io() -> U32 ! {Io}\n@no_trap pub fn f() -> U32 ! {Io} { ext_io() }\n",
        "use '@trusted_extern @no_trap' if extern",
    );
    check_hint(
        "inline_qualified_stdlib_fn_hint",
        "pub fn f() -> U32 ! {} { let _e = sn_sys::entropy::entropy_new(0)\n 0 }\n",
        "add 'use sn_sys::entropy::entropy_new' at top level and call 'entropy_new' (signature: entropy_new(SiliconStepping) -> EntropyHealth)",
    );
    check_hint(
        "inline_qualified_stdlib_ident_hint",
        "pub fn f() -> U32 ! {} { let _e = sn_base::slice::SliceError\n 0 }\n",
        "move 'use sn_base::slice::SliceError' to top level",
    );
    check_hint(
        "inline_use_call_hint",
        "pub fn f() -> U32 ! {} { use(0)\n 0 }\n",
        "'use' imports must appear at top level",
    );
    for (callee, expected) in [
        ("FrameArena256::new", "arena_new"),
        ("SlabPool16::new", "slab_new"),
        ("SpscRing16::new", "spsc_new"),
        ("CoreReactor16::new", "reactor_new"),
        ("BlockFfiPools::new", "block_pools_new"),
        ("EntropyHealth::new", "entropy_new"),
    ] {
        assert!(
            srx_sn::guide::suggest_unknown_fn_hint(callee).is_some_and(|h| h.contains(expected)),
            "expected '{expected}' hint for '{callee}'"
        );
    }
    check_hint(
        "sn_mem_02_mixed_effects",
        "pub fn f(x: &U32) -> U32 ! {Io, Alloc} { x }\n",
        "remove 'Io' from '! { ... }'",
    );
    let undeclared_errs = check_source(
        "no_trap_undeclared.sn",
        "@no_trap pub fn f() -> U32 ! {} { missing_fn() }\n",
    )
    .err()
    .unwrap_or_default();
    assert!(
        undeclared_errs.iter().any(|d| d.code == "IR_UNKNOWN_FN"),
        "expected IR_UNKNOWN_FN for missing_fn: {undeclared_errs:?}"
    );
    assert!(
        !undeclared_errs
            .iter()
            .any(|d| d.code == "SN_NO_TRAP_VIOLATION"),
        "did not expect SN_NO_TRAP_VIOLATION for undeclared missing_fn: {undeclared_errs:?}"
    );
    let imported_errs = check_source(
        "no_trap_imported.sn",
        "use ext::foo\n@no_trap pub fn f() -> U32 ! {} { foo() }\n",
    )
    .err()
    .unwrap_or_default();
    assert!(
        imported_errs
            .iter()
            .any(|d| d.code == "SN_NO_TRAP_VIOLATION"),
        "expected SN_NO_TRAP_VIOLATION for use-imported foo: {imported_errs:?}"
    );
    check_hint(
        "sn_inv_01_return_hint",
        "pub fn f(s: Secret<Bytes>) -> U64 ! {} { s }\n",
        "return a non-secret value",
    );
    check_hint(
        "sn_ir_02_effectful_rec_hint",
        "pub fn f(n: U32) -> U32 ! {Io} { if n == 0 { 0 } else { f(n - 1) } }\n",
        "bounded 'for'/'while' loop",
    );
    check_hint(
        "unknown_all_caps_ident_hint",
        "pub fn f() -> U32 ! {} { DRM_FORMAT_C8 }\n",
        "declare 'const DRM_FORMAT_C8: U32 = ...' at top level",
    );
    check_hint(
        "unknown_qualified_ident_hint",
        "pub fn f() -> U32 ! {} { ExitCode::StaleHandle }\n",
        "declare the enum/type locally",
    );
    check_hint(
        "unknown_lower_ident_hint",
        "pub fn f() -> U32 ! {} { nonce }\n",
        "declare 'nonce' with 'let nonce = ...'",
    );
    check_hint(
        "bool_true_hint",
        "pub fn f() -> Bool ! {} { Bool::True }\n",
        "lowercase literals 'true' and 'false'",
    );
    check_hint(
        "bool_false_hint",
        "pub fn f() -> Bool ! {} { Bool::False }\n",
        "lowercase literals 'true' and 'false'",
    );
    let crypto_card = srx_sn::guide::render_guide_card("crypto")?;
    assert!(crypto_card.contains("! {PqcSign}"));
    assert!(crypto_card.contains("! {Entropy}"));
    assert!(crypto_card.contains("@trusted_extern @no_trap"));
    assert!(crypto_card.contains("@allow_secret extern fn kem_encap(h: Secret<Bytes>)"));
    assert!(crypto_card.contains(
        "@allow_secret extern fn pqc_verify(pk: Secret<Bytes>, msg: U64, sig: Secret<Bytes>)"
    ));
    assert!(crypto_card.contains(
        "pub fn verify(pk: Secret<Bytes>, msg: U64, sig: Secret<Bytes>) -> Bool ! {PqcSign}"
    ));
    let index = srx_sn::guide::render_stdlib_index();
    assert!(index.contains("VerificationFailed"));
    let base_card = srx_sn::guide::render_guide_card("base")?;
    assert!(base_card.contains("requires idx < 4 else 0"));
    assert!(base_card.contains("LeaseError::StaleGeneration"));
    assert!(base_card.contains("arena_read_byte(&arena, s, i)"));
    let slice_card = srx_sn::guide::render_guide_card("slice")?;
    assert!(slice_card.contains("arena_alloc_zeroed"));
    assert!(slice_card.contains("use sn_base::slice::ArenaSlice"));
    assert!(slice_card.contains("use sn_base::slice::SliceError"));
    assert!(slice_card.contains("arena_read_byte(a, s, i)"));
    assert!(slice_card.contains("Never call ArenaSlice::new"));
    assert!(!slice_card.contains("trap_add_u64"));
    assert!(!slice_card.contains("SRX_ABI_VERSION"));
    assert!(crypto_card.contains("@allow_secret"));
    assert!(crypto_card.contains("ct_eq(a, b)"));
    assert!(crypto_card.contains("pub fn nonce() -> U64 ! {Entropy} { rand_u64() }"));
    assert!(crypto_card.contains("-> Bool ! {PqcSign}"));
    let reactor_card = srx_sn::guide::render_guide_card("reactor")?;
    assert!(reactor_card.contains("extern fn yield_io() -> Unit ! {Io}"));
    assert!(reactor_card.contains("unlock(g)"));
    check_hint(
        "secret_new_hint",
        "pub fn f() -> U32 ! {} { let _s = Secret::new()\n 0 }\n",
        "no 'Secret::new'",
    );
    check_hint(
        "lock_guard_new_hint",
        "pub fn f() -> U32 ! {} { let _g = LockGuard::new()\n 0 }\n",
        "no '::new' constructor",
    );
    check_hint(
        "int_narrow_wrap_hint",
        "pub fn f(x: U64) -> U32 ! {} { x }\n",
        "as_u32_wrap",
    );
    check_hint(
        "sig_verify_hint",
        "pub fn f() -> Bool ! {PqcSign} { sig_verify(0, 0) }\n",
        "@allow_secret extern fn sig_verify",
    );
    check_hint(
        "pqc_verify_hint",
        "pub fn f() -> Bool ! {PqcSign} { pqc_verify(0, 0) }\n",
        "@allow_secret extern fn pqc_verify",
    );
    check_pkg_hint(
        "crypto_error_invalid_signature_hint",
        "use sn_base::crypto::CryptoError\npub fn f() -> Result<U32, CryptoError> ! {} { Err(CryptoError::InvalidSignature) }\n",
        "CryptoError::VerificationFailed",
    );
    check_hint(
        "bool_as_call_hint",
        "pub fn f() -> Bool ! {} { Bool() }\n",
        "type, not a function",
    );
    check_pkg_hint(
        "crypto_verb_import_hint",
        "use sn_base::crypto::kem_encap\npub fn ok() -> U32 ! {} { 0 }\n",
        "crypto-index verb",
    );
    check_hint(
        "rand_u64_hint",
        "pub fn f() -> U64 ! {Entropy} { rand_u64() }\n",
        "@trusted_extern @no_trap extern fn rand_u64",
    );
    check_hint(
        "silicon_stepping_default_hint",
        "pub fn f() -> U32 ! {} { SiliconStepping::default() }\n",
        "SiliconStepping::HostOs",
    );
    check_pkg_hint(
        "entropy_new_arity_hint",
        "use sn_sys::entropy::entropy_new\npub fn f() -> U32 ! {} { let _e = entropy_new()\n 0 }\n",
        "rand_u64",
    );
    check_hint(
        "contract_unbound_nonce_hint",
        "pub fn f() -> U64 ! {} ensures nonce > 0 { 1 }\n",
        "return 'rand_u64()'",
    );
    check_hint(
        "trap_add_u32_hint",
        "pub fn f(a: U32, b: U32) -> U32 ! {} { trap_add_u32(a, b) }\n",
        "trap_add_u64",
    );
    check_hint(
        "wildcard_read_hint",
        "pub fn f() -> U32 ! {} { _ }\n",
        "match pattern only",
    );
    check_hint(
        "handle_value_hint",
        "pub fn f() -> U32 ! {} { Handle }\n",
        "type, not a value",
    );
    check_hint(
        "yield_io_unknown_fn_hint",
        "pub fn f() -> Unit ! {Io} { yield_io() }\n",
        "extern fn yield_io() -> Unit ! {Io}",
    );
    check_hint(
        "bool_to_int_hint",
        "pub fn f(ok: Bool) -> U32 ! {} { ok }\n",
        "if cond { 1 } else { 0 }",
    );
    check_hint(
        "star_deref_hint",
        "pub fn f(p: &U32) -> U32 ! {} { *p }\n",
        "no '*' dereference",
    );
    check_pkg_hint(
        "slab_acquire_arity_hint",
        "use sn_base::lease::SlabPool16\nuse sn_base::lease::slab_acquire\npub fn f(pool: &mut SlabPool16) -> U32 ! {} { let _h = slab_acquire(pool, 0)\n 0 }\n",
        "one '&mut SlabPool16' argument",
    );
    check_pkg_hint(
        "arena_read_byte_arity_hint",
        "use sn_base::slice::FrameArena256\nuse sn_base::slice::ArenaSlice\nuse sn_base::slice::arena_read_byte\npub fn f(a: &FrameArena256, s: ArenaSlice) -> U32 ! {} { let _r = arena_read_byte(a, s)\n 0 }\n",
        "arena_read_byte(&arena, slice, index)",
    );
    check_pkg_hint(
        "arena_write_byte_arity_hint",
        "use sn_base::slice::FrameArena256\nuse sn_base::slice::ArenaSlice\nuse sn_base::slice::arena_write_byte\npub fn f(a: &mut FrameArena256, s: ArenaSlice) -> U32 ! {} { let _r = arena_write_byte(a, s, 0)\n 0 }\n",
        "arena_write_byte(&mut arena, slice, index, value)",
    );
    check_pkg_hint(
        "arena_reset_arity_hint",
        "use sn_base::slice::FrameArena256\nuse sn_base::slice::arena_reset\npub fn f(a: &mut FrameArena256) -> U32 ! {} { arena_reset(a, 0)\n 0 }\n",
        "arena_reset(&mut arena)",
    );
    check_pkg_hint(
        "yield_io_import_hint",
        "use sn_sys::reactor::yield_io\npub fn f() -> Unit ! {Io} { yield_io() }\n",
        "omit every 'use' import",
    );
    check_hint(
        "sn_inv_01_non_secret_param_hint",
        "fn consume(x: U64) -> U64 ! {} { x }\npub fn f(s: Secret<Bytes>) -> U64 ! {} { consume(s) }\n",
        "mark 'consume' with '@allow_secret'",
    );
    check_hint(
        "sn_mem_01_mut_borrow_hint",
        "fn bump(p: &mut U32) -> Unit ! {} {}\npub fn f(x: &U32) -> Unit ! {} { bump(&mut x) }\n",
        "change parameter 'x' from '&T' to '&mut T'",
    );
    assert!(
        srx_sn::guide::suggest_stdlib_item_typo_hint("sn_base::math", "trap_add_u32")
            .is_some_and(|h| h.contains("trap_add_u64")),
        "expected trap_add_u64 hint for trap_add_u32"
    );
    assert!(
        srx_sn::guide::suggest_stdlib_item_typo_hint("sn_base::slice", "arena_slice")
            .is_some_and(|h| h.contains("arena_alloc_zeroed")),
        "expected arena_alloc_zeroed hint for arena_slice"
    );
    Ok(())
}

#[test]
fn stdlib_variant_hints_resolve_against_sn_stdlib_packages() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-base"));
    let sys_abs = manifest_dep_path(&manifest_dir.join("../../stdlib/sn-sys"));
    let work = temp_dir("stdlib-variant-hints");
    let src_dir = work.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
    let manifest = work.join("sn.toml");
    fs::write(
        &manifest,
        format!(
            "[package]\nname = \"variant_hints_parity\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nsn_base = {{ path = \"{base_abs}\" }}\nsn_sys = {{ path = \"{sys_abs}\" }}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    let mut lib_src = String::new();
    for (_, _, path) in srx_sn::guide::STDLIB_VARIANT_HINTS {
        if seen.insert(*path) {
            lib_src.push_str(&format!("use {path}\n"));
        }
    }
    lib_src.push_str("pub fn ok() -> U32 ! {} {\n");
    for (idx, (variant, enum_name, _)) in srx_sn::guide::STDLIB_VARIANT_HINTS.iter().enumerate() {
        lib_src.push_str(&format!("    let _v{idx} = {enum_name}::{variant}\n"));
    }
    lib_src.push_str("    0\n}\n");
    fs::write(src_dir.join("lib.sn"), &lib_src).map_err(|e| e.to_string())?;
    srx_sn::pkg::check_package(&manifest)
        .map_err(|e| format!("STDLIB_VARIANT_HINTS failed pkg check: {e:?}\n{lib_src}"))?;
    let _ = fs::remove_dir_all(&work);
    Ok(())
}

/// Formats `src`, then checks both versions and compares each function's
/// span-free body hash, so the formatted program must keep the same AST.
fn assert_fmt_keeps_bodies(file: &str, src: &str) -> Result<String, String> {
    let before = check_source(file, src).map_err(|e| format!("{file} before fmt: {e:?}"))?;
    let ast = parse_module(file, src).map_err(|e| format!("{e:?}"))?;
    let formatted = format_module(&ast);
    let after = check_source(file, &formatted)
        .map_err(|e| format!("{file} after fmt: {e:?}\n{formatted}"))?;
    let hashes = |m: &srx_sn::ir::ModuleIr| {
        m.functions
            .iter()
            .map(|f| (f.name.clone(), f.body_hash.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        hashes(&before),
        hashes(&after),
        "fmt changed a function body:\n{formatted}"
    );
    let ast2 = parse_module(file, &formatted).map_err(|e| format!("{e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");
    Ok(formatted)
}

#[test]
fn fmt_keeps_semicolons_that_end_statements() -> Result<(), String> {
    let src = "\
fn g(x: I32) -> I32 {
    let a: I32 = x;
    a;
    -1
}

fn k(x: I32) -> I32 {
    let t: I32 = x * 2;
    -t
}

fn h(x: I32) -> Unit {
    return;
    let y: I32 = x;
}

fn r(x: I32) -> I32 {
    let a: I32 = x
    a
}
";
    let formatted = assert_fmt_keeps_bodies("semi.sn", src)?;
    // `;` is written only where the next statement would continue this one.
    assert!(
        formatted.contains("    let a: I32 = x\n    a\n}"),
        "unneeded `;` added:\n{formatted}"
    );
    Ok(())
}

#[test]
fn fmt_keeps_parentheses_that_group_operands() -> Result<(), String> {
    let src = "\
interface Inc {
    fn inc(self: I32) -> I32
}

fn mulrem(a: I32, b: I32, c: I32) -> I32 {
    a * (b % c)
}

fn muldiv(a: I32, b: I32, c: I32) -> I32 {
    a * (b / c)
}

fn addsub(a: I32, b: I32, c: I32) -> I32 {
    a + (b - c)
}

fn fsum(x: F64, y: F64, z: F64) -> F64 {
    x + (y + z)
}

fn recv(y: I32) -> I32 {
    (y + 1).inc()
}

impl Inc for I32 {
    fn inc(self: I32) -> I32 {
        self + 1
    }
}
";
    let before = check_source("parens.sn", src).map_err(|e| format!("before fmt: {e:?}"))?;
    let ast = parse_module("parens.sn", src).map_err(|e| format!("{e:?}"))?;
    let formatted = format_module(&ast);
    let after = check_source("parens.sn", &formatted)
        .map_err(|e| format!("after fmt: {e:?}\n{formatted}"))?;
    // The body hash is span-free, so equal hashes mean fmt kept each AST.
    let hashes = |m: &srx_sn::ir::ModuleIr| {
        m.functions
            .iter()
            .map(|f| (f.name.clone(), f.body_hash.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        hashes(&before),
        hashes(&after),
        "fmt regrouped:\n{formatted}"
    );
    let ast2 = parse_module("parens.sn", &formatted).map_err(|e| format!("{e:?}"))?;
    assert_eq!(formatted, format_module(&ast2), "formatter not idempotent");

    // Prefix and binary operands of a postfix form, and a borrowed sum.
    let src = "fn f(x: I64, p: P) -> Unit {\n    let r = &(a + b)\n    (-x).m()\n    (a + b).f\n    (-x)?\n}\n";
    let ast = parse_module("postfix.sn", src).map_err(|e| format!("{e:?}"))?;
    assert_eq!(format_module(&ast), src);
    Ok(())
}

#[test]
fn non_ascii_string_literal_keeps_utf8_bytes() -> Result<(), String> {
    // "é" is 2 UTF-8 bytes, the escaped "\é" maps to the same char, "😀" is 4 bytes.
    let src = "fn greet() -> Str {\n    \"é\\é😀\"\n}\n";
    let ast = parse_module("utf8.sn", src).map_err(|e| format!("{e:?}"))?;
    let tail = ast
        .functions
        .first()
        .and_then(|f| f.body.last())
        .ok_or("greet has no tail")?;
    let srx_sn::frontend::Stmt::Expr(srx_sn::frontend::Expr::Str(value, _)) = tail else {
        return Err(format!("unexpected tail: {tail:?}"));
    };
    assert_eq!(value, "éé😀", "literal value must decode as UTF-8");

    let once = format_module(&ast);
    assert_eq!(once, "fn greet() -> Str {\n    \"éé😀\"\n}\n");
    let ast2 = parse_module("utf8.sn", &once).map_err(|e| format!("{e:?}"))?;
    assert_eq!(once, format_module(&ast2), "formatter not idempotent");

    let module = check_source("utf8.sn", &once).map_err(|e| format!("{e:?}"))?;
    let artifacts = emit_c11(&module, "utf8").map_err(|e| format!("{e:?}"))?;
    assert!(
        artifacts.c_source.contains("SRX_SLICE_LIT(8u)"),
        "C11 slice length must be the UTF-8 byte length 8"
    );
    Ok(())
}

fn make_rfc_test_dir(label: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!(
        "srx-sn-rfc-p1-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[test]
fn rfc_p1_extern_conflicts_and_cross_pkg_bare_calls() -> Result<(), String> {
    // 1. Effect-stripping takeover across modules -> EXTERN_CONFLICT.
    let dir = make_rfc_test_dir("extern-eff")?;
    let src = dir.join("src");
    fs::create_dir_all(&src).map_err(|e| e.to_string())?;
    fs::write(
        dir.join("sn.toml"),
        "[package]\nname = \"ex_eff\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src.join("a.sn"),
        "extern fn ext_op(x: U64) -> U64 ! {Io}\npub fn call_a(x: U64) -> U64 ! {Io} { ext_op(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        src.join("main.sn"),
        "use a::call_a\nextern fn ext_op(x: U64) -> U64 ! {}\npub fn run(x: U64) -> U64 ! {Io} { call_a(x) + ext_op(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(errs) = srx_sn::pkg::load_package(&dir.join("sn.toml")) else {
        return Err("expected conflict".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "EXTERN_CONFLICT"),
        "expected EXTERN_CONFLICT for effect mismatch, got {errs:?}"
    );

    // 2. Param type mismatch -> EXTERN_CONFLICT.
    fs::write(
        src.join("main.sn"),
        "use a::call_a\nextern fn ext_op(x: U32) -> U64 ! {Io}\npub fn run(x: U64) -> U64 ! {Io} { call_a(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(errs) = srx_sn::pkg::load_package(&dir.join("sn.toml")) else {
        return Err("expected param mismatch".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "EXTERN_CONFLICT"),
        "expected EXTERN_CONFLICT for param mismatch, got {errs:?}"
    );

    // 3. Return type mismatch -> EXTERN_CONFLICT.
    fs::write(
        src.join("main.sn"),
        "use a::call_a\nextern fn ext_op(x: U64) -> U32 ! {Io}\npub fn run(x: U64) -> U64 ! {Io} { call_a(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(errs) = srx_sn::pkg::load_package(&dir.join("sn.toml")) else {
        return Err("expected ret mismatch".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "EXTERN_CONFLICT"),
        "expected EXTERN_CONFLICT for ret mismatch, got {errs:?}"
    );

    // 4. Bare cross-package extern call without local declaration -> EXTERN_FORBIDDEN.
    let ws = make_rfc_test_dir("bare-extern")?;
    let dep = ws.join("dep");
    let app = ws.join("app");
    fs::create_dir_all(dep.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(app.join("src")).map_err(|e| e.to_string())?;
    fs::write(
        dep.join("sn.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dep.join("src/lib.sn"),
        "extern fn hidden_ext(x: U64) -> U64 ! {}\npub fn helper(x: U64) -> U64 ! {} { hidden_ext(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        app.join("sn.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        app.join("src/main.sn"),
        "use dep::helper\npub fn run(x: U64) -> U64 ! {} { hidden_ext(helper(x)) }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(errs) = srx_sn::pkg::load_package(&app.join("sn.toml")) else {
        return Err("expected bare extern err".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "EXTERN_FORBIDDEN"),
        "expected EXTERN_FORBIDDEN for bare cross-pkg call, got {errs:?}"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&ws);
    Ok(())
}

#[test]
fn rfc_p1_manifest_dups_containment_and_cap_ceilings() -> Result<(), String> {
    // 1. Duplicate keys in [package] and inline table rejected.
    let dup_pkg = "[package]\nname = \"p\"\nname = \"q\"\nversion = \"0.1.0\"\n";
    assert!(srx_sn::pkg::parse_manifest(dup_pkg).is_err());
    let dup_inline = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[dependencies]\nd = { path = \"../d\", path = \"../e\" }\n";
    assert!(srx_sn::pkg::parse_manifest(dup_inline).is_err());

    // 2. Opt-in allowed_effects, allow_extern pre-dedup, diamond safety, legacy default, and --strict-caps.
    let ws = make_rfc_test_dir("caps-ws")?;
    let outside = make_rfc_test_dir("caps-outside")?;
    let lib_c = ws.join("lib_c");
    let lib_a = ws.join("lib_a");
    let lib_b = ws.join("lib_b");
    let root = ws.join("root");
    let ext_dep = outside.join("ext_dep");
    for d in [&lib_c, &lib_a, &lib_b, &root, &ext_dep] {
        fs::create_dir_all(d.join("src")).map_err(|e| e.to_string())?;
    }

    fs::write(
        ext_dep.join("sn.toml"),
        "[package]\nname = \"ext_dep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        ext_dep.join("src/lib.sn"),
        "pub fn val() -> U64 ! {} { 1 }\n",
    )
    .map_err(|e| e.to_string())?;

    // Pure shared library lib_c.
    fs::write(
        lib_c.join("sn.toml"),
        "[package]\nname = \"lib_c\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_c.join("src/lib.sn"),
        "pub fn pure_add(x: U64) -> U64 ! {} { x + 1 }\n",
    )
    .map_err(|e| e.to_string())?;

    // lib_a allows Io, lib_b allows {} (pure) — diamond passes while lib_c is pure.
    fs::write(
        lib_a.join("sn.toml"),
        "[package]\nname = \"lib_a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nlib_c = { path = \"../lib_c\", allowed_effects = [\"Io\"], allow_extern = false }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_a.join("src/lib.sn"),
        "use lib_c::pure_add\npub fn fa(x: U64) -> U64 ! {} { pure_add(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_b.join("sn.toml"),
        "[package]\nname = \"lib_b\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\nlib_c = { path = \"../lib_c\", allowed_effects = [], allow_extern = false }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_b.join("src/lib.sn"),
        "use lib_c::pure_add\npub fn fb(x: U64) -> U64 ! {} { pure_add(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        root.join("sn.toml"),
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\nlib_a = { path = \"../lib_a\" }\nlib_b = { path = \"../lib_b\" }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        root.join("src/main.sn"),
        "use lib_a::fa\nuse lib_b::fb\npub fn run(x: U64) -> U64 ! {} { fa(x) + fb(x) }\n",
    )
    .map_err(|e| e.to_string())?;

    // Default strict_caps succeeds on pure diamond.
    let _ = srx_sn::pkg::check_package(&root.join("sn.toml")).map_err(|e| format!("{e:?}"))?;

    // Adding an Io-effecting extern fn to lib_c violates lib_b's empty ceiling & allow_extern=false.
    fs::write(
        lib_c.join("src/lib.sn"),
        "extern fn io_tick(x: U64) -> U64 ! {Io}\npub fn pure_add(x: U64) -> U64 ! {Io} { io_tick(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_a.join("src/lib.sn"),
        "use lib_c::pure_add\npub fn fa(x: U64) -> U64 ! {Io} { pure_add(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_b.join("src/lib.sn"),
        "use lib_c::pure_add\npub fn fb(x: U64) -> U64 ! {Io} { pure_add(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        root.join("src/main.sn"),
        "use lib_a::fa\nuse lib_b::fb\npub fn run(x: U64) -> U64 ! {Io} { fa(x) + fb(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(errs) = srx_sn::pkg::check_package(&root.join("sn.toml")) else {
        return Err("expected ceiling violation".to_owned());
    };
    assert!(
        errs.iter().any(|d| d.code == "EFF_CEILING_EXCEEDED"),
        "expected EFF_CEILING_EXCEEDED, got {errs:?}"
    );
    assert!(
        errs.iter().any(|d| d.code == "EXTERN_FORBIDDEN"),
        "expected EXTERN_FORBIDDEN, got {errs:?}"
    );

    // Non-root dep absolute path escape -> MOD_PATH_TRAVERSAL.
    fs::write(
        lib_a.join("sn.toml"),
        format!(
            "[package]\nname = \"lib_a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\next_dep = {{ path = \"{}\" }}\n",
            manifest_dep_path(&ext_dep)
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        lib_a.join("src/lib.sn"),
        "use ext_dep::val\npub fn fa(x: U64) -> U64 ! {} { val() }\n",
    )
    .map_err(|e| e.to_string())?;
    let Err(esc_errs) = srx_sn::pkg::load_package(&root.join("sn.toml")) else {
        return Err("expected path escape".to_owned());
    };
    assert!(
        esc_errs.iter().any(|d| d.code == "MOD_PATH_TRAVERSAL"),
        "expected MOD_PATH_TRAVERSAL on non-root abs dep, got {esc_errs:?}"
    );

    // WorkspaceRoot rejects relative traversal outside workspace_root (and symlink escape).
    let esc_root = ws.join("esc_root");
    fs::create_dir_all(esc_root.join("src")).map_err(|e| e.to_string())?;
    let outside_name = outside
        .file_name()
        .ok_or_else(|| "missing outside dir name".to_owned())?
        .to_string_lossy()
        .into_owned();
    let rel_to_ext = format!("../../{outside_name}/ext_dep");
    fs::write(
        esc_root.join("sn.toml"),
        format!(
            "[package]\nname = \"esc_root\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\next_dep = {{ path = \"{rel_to_ext}\" }}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        esc_root.join("src/main.sn"),
        "use ext_dep::val\npub fn run() -> U64 ! {} { val() }\n",
    )
    .map_err(|e| e.to_string())?;
    let ws_cfg = srx_sn::CompileConfig {
        workspace_root: Some(ws.clone()),
        ..srx_sn::CompileConfig::default()
    };
    let Err(ws_errs) = srx_sn::pkg::check_package_with_config(&esc_root.join("sn.toml"), &ws_cfg)
    else {
        return Err("expected workspace_root traversal error".to_owned());
    };
    assert!(
        ws_errs.iter().any(|d| d.code == "MOD_PATH_TRAVERSAL"),
        "expected MOD_PATH_TRAVERSAL with workspace_root, got {ws_errs:?}"
    );

    // CLI --strict-caps rejects unapproved dep effect with exit code 1.
    let strict_ws = make_rfc_test_dir("strict-cli")?;
    let sdep = strict_ws.join("sdep");
    let sapp = strict_ws.join("sapp");
    fs::create_dir_all(sdep.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(sapp.join("src")).map_err(|e| e.to_string())?;
    fs::write(
        sdep.join("sn.toml"),
        "[package]\nname = \"sdep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        sdep.join("src/lib.sn"),
        "extern fn s_ext(x: U64) -> U64 ! {Io}\npub fn s_fn(x: U64) -> U64 ! {Io} { s_ext(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        sapp.join("sn.toml"),
        "[package]\nname = \"sapp\"\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n\n[dependencies]\nsdep = { path = \"../sdep\" }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        sapp.join("src/main.sn"),
        "use sdep::s_fn\npub fn run(x: U64) -> U64 ! {Io} { s_fn(x) }\n",
    )
    .map_err(|e| e.to_string())?;
    // Explicit legacy permissive opt-out succeeds; default strict_caps rejects unapproved effects.
    let _ = srx_sn::pkg::check_package_with_config(
        &sapp.join("sn.toml"),
        &srx_sn::CompileConfig::default().with_legacy_permissive_caps(),
    )
    .map_err(|e| format!("{e:?}"))?;
    assert!(
        srx_sn::pkg::check_package(&sapp.join("sn.toml")).is_err(),
        "expected default strict check_package failure"
    );
    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let legacy_out = Command::new(bin)
        .args(["pkg-check", "--legacy-permissive-caps"])
        .arg(sapp.join("sn.toml"))
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        legacy_out.status.code(),
        Some(0),
        "expected exit 0 with --legacy-permissive-caps"
    );
    let default_out = Command::new(bin)
        .args(["pkg-check"])
        .arg(sapp.join("sn.toml"))
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        default_out.status.code(),
        Some(1),
        "expected exit 1 with default strict pkg-check"
    );
    let out = Command::new(bin)
        .args(["pkg-check", "--strict-caps"])
        .arg(sapp.join("sn.toml"))
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit 1 with --strict-caps"
    );

    let _ = fs::remove_dir_all(&ws);
    let _ = fs::remove_dir_all(&outside);
    let _ = fs::remove_dir_all(&strict_ws);
    Ok(())
}

fn c_compiler_for_base(base_tc: &srx_sn::cc_driver::CcToolchain) -> String {
    let lower = base_tc.bin.to_ascii_lowercase();
    if base_tc.driver == srx_sn::cc_driver::CcDriver::GnuClang && lower.contains("++") {
        let paired = if lower.contains("clang++") {
            Some(base_tc.bin.replacen("clang++", "clang", 1))
        } else if lower.contains("g++") {
            Some(base_tc.bin.replacen("g++", "gcc", 1))
        } else {
            None
        };
        if let Some(cand) = paired
            && srx_sn::cc_driver::find_in_path(&cand).is_some()
        {
            return cand;
        }
        if lower.contains("clang") && srx_sn::cc_driver::find_in_path("clang").is_some() {
            return "clang".to_owned();
        }
        if lower.contains("g++") && srx_sn::cc_driver::find_in_path("gcc").is_some() {
            return "gcc".to_owned();
        }
        if srx_sn::cc_driver::find_in_path("cc").is_some() {
            return "cc".to_owned();
        }
    }
    base_tc.bin.clone()
}

#[test]
fn cuj1_c11_and_c23_keyword_collision_emits_and_compiles() -> Result<(), String> {
    let src = "\
struct KwStruct {
    bool: U32,
    nullptr: U32,
    constexpr: U32,
    typeof: U32,
    typeof_unqual: U32,
    alignas: U32,
    alignof: U32,
    static_assert: U32,
    thread_local: U32,
}

enum KwEnum {
    typeof_unqual(U32),
    constexpr(U32),
    Empty,
}

pub fn run_kw(x: U32) -> U32 ! {} {
    let bool: U32 = x + 1
    let nullptr: U32 = bool + 2
    let constexpr: U32 = nullptr + 3
    let typeof: U32 = constexpr + 4
    let typeof_unqual: U32 = typeof + 5
    let alignas: U32 = typeof_unqual + 6
    let alignof: U32 = alignas + 7
    let static_assert: U32 = alignof + 8
    let thread_local: U32 = static_assert + 9
    let s = KwStruct {
        bool: bool,
        nullptr: nullptr,
        constexpr: constexpr,
        typeof: typeof,
        typeof_unqual: typeof_unqual,
        alignas: alignas,
        alignof: alignof,
        static_assert: static_assert,
        thread_local: thread_local,
    }
    let e = KwEnum::typeof_unqual(s.typeof_unqual)
    let v = match e {
        KwEnum::typeof_unqual(n) => n,
        KwEnum::constexpr(n) => n,
        KwEnum::Empty => 0,
    }
    v + s.bool + s.nullptr + s.constexpr + s.typeof + s.alignas + s.alignof + s.static_assert + s.thread_local
}
";
    let module = check_source("kw_cuj1.sn", src).map_err(|e| format!("check: {e:?}"))?;
    let artifacts =
        srx_sn::c11::emit_c11(&module, "kw_cuj1").map_err(|e| format!("emit_c11: {e:?}"))?;
    let dir = temp_dir("cuj1-kw");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "kw_cuj1")?;
    let drv = out_dir.join("kw_cuj1_driver.c");
    fs::write(
        &drv,
        "#include \"kw_cuj1.h\"\nint main(void) { return sn_run_kw(0u) > 0u ? 0 : 1; }\n",
    )
    .map_err(|e| e.to_string())?;
    let base_tc = C11Toolchain::detect().inner;
    let c_cc_bin = c_compiler_for_base(&base_tc);
    let c_file = out_dir.join("kw_cuj1.c");

    // Always verify under C11.
    let tc11 =
        srx_sn::cc_driver::CcToolchain::from_parts(c_cc_bin.clone(), srx_sn::cc_driver::CStd::C11)?;
    let bin11 = out_dir.join(format!("kw11{}", tc11.exe_suffix()));
    let out11 = tc11
        .build_command(
            &[abi_dir.as_path()],
            &[c_file.as_path(), drv.as_path()],
            &bin11,
            &srx_sn::cc_driver::CompileOpts::default(),
        )?
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        out11.status.success(),
        "C11 kw compile failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out11.stdout),
        String::from_utf8_lossy(&out11.stderr)
    );
    assert!(
        Command::new(&bin11)
            .output()
            .map_err(|e| e.to_string())?
            .status
            .success()
    );

    // Verify under C23 when host compiler is not native MSVC cl.exe and accepts -std=c23.
    if base_tc.driver != srx_sn::cc_driver::CcDriver::MsvcCl {
        let probe_c = out_dir.join("probe23.c");
        let probe_o = out_dir.join(format!("probe23.{}", base_tc.obj_ext()));
        fs::write(&probe_c, "int sn_c23_probe(void) { return 0; }\n").map_err(|e| e.to_string())?;
        let tc23 = srx_sn::cc_driver::CcToolchain::from_parts(
            c_cc_bin.clone(),
            srx_sn::cc_driver::CStd::C23,
        )?;
        let probe_ok = tc23
            .build_command(
                &[],
                &[probe_c.as_path()],
                &probe_o,
                &srx_sn::cc_driver::CompileOpts {
                    compile_only: true,
                    ..srx_sn::cc_driver::CompileOpts::default()
                },
            )?
            .output()
            .is_ok_and(|o| o.status.success());
        if probe_ok {
            let bin23 = out_dir.join(format!("kw23{}", tc23.exe_suffix()));
            let out23 = tc23
                .build_command(
                    &[abi_dir.as_path()],
                    &[c_file.as_path(), drv.as_path()],
                    &bin23,
                    &srx_sn::cc_driver::CompileOpts::default(),
                )?
                .output()
                .map_err(|e| e.to_string())?;
            assert!(
                out23.status.success(),
                "C23 kw compile failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out23.stdout),
                String::from_utf8_lossy(&out23.stderr)
            );
            assert!(
                Command::new(&bin23)
                    .output()
                    .map_err(|e| e.to_string())?
                    .status
                    .success()
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cuj1_cpp23_polyglot_keyword_and_extern_c_linkage() -> Result<(), String> {
    // 1. Public ABI boundaries must reject ISO C++23 keywords with DIAG_C11_IDENT_KEYWORD.
    for (label, bad_src) in [
        ("extern_class", "extern fn class(x: U32) -> U32 ! {}\n"),
        (
            "pub_struct_template",
            "pub struct Bad { template: U32 }\npub fn f(b: Bad) -> U32 ! {} { b.template }\n",
        ),
        (
            "pub_enum_namespace",
            "pub enum Bad { namespace(U32), Empty }\npub fn f() -> U32 ! {} { 0 }\n",
        ),
    ] {
        let mod_ir = check_source("bad_cpp23.sn", bad_src)
            .map_err(|e| format!("check {label} should pass frontend: {e:?}"))?;
        let errs = srx_sn::c11::emit_c11(&mod_ir, "bad_cpp23")
            .err()
            .ok_or_else(|| format!("{label} unexpectedly passed emit_c11"))?;
        assert!(
            errs.iter()
                .any(|d| d.code == srx_sn::catalog::DIAG_C11_IDENT_KEYWORD),
            "{label} expected DIAG_C11_IDENT_KEYWORD, got: {errs:?}"
        );
    }

    // 2. Private structs/enums/locals named after C++23 keywords emit cleanly and link under C11, C23, and C++23.
    let src = "\
extern fn host_add_one(v: U32) -> U32 ! {}

struct CppKwStruct {
    class: U32,
    template: U32,
    requires: U32,
    new: U32,
    delete: U32,
    operator: U32,
    namespace: U32,
    this: U32,
}

enum CppKwEnum {
    class(U32),
    template(U32),
    Empty,
}

pub fn run_cpp_kw(x: U32) -> U32 ! {} {
    let class: U32 = host_add_one(x)
    let template: U32 = class + 1
    let requires: U32 = template + 1
    let new: U32 = requires + 1
    let delete: U32 = new + 1
    let operator: U32 = delete + 1
    let namespace: U32 = operator + 1
    let this: U32 = namespace + 1
    let s = CppKwStruct {
        class: class,
        template: template,
        requires: requires,
        new: new,
        delete: delete,
        operator: operator,
        namespace: namespace,
        this: this,
    }
    let e = CppKwEnum::class(s.class)
    let v = match e {
        CppKwEnum::class(n) => n,
        CppKwEnum::template(n) => n,
        CppKwEnum::Empty => 0,
    }
    v + s.template + s.requires + s.new + s.delete + s.operator + s.namespace + s.this
}
";
    let module = check_source("cpp_kw.sn", src).map_err(|e| format!("check: {e:?}"))?;
    let artifacts =
        srx_sn::c11::emit_c11(&module, "cpp_kw").map_err(|e| format!("emit_c11: {e:?}"))?;
    assert!(artifacts.header_source.contains("SRX_STATIC_ASSERT("));
    assert!(artifacts.header_source.contains("extern \"C\" {"));
    assert!(artifacts.c_source.contains("SRX_ZERO_INIT"));

    let dir = temp_dir("cuj1-cpp23");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "cpp_kw")?;
    let c_file = out_dir.join("cpp_kw.c");
    let drv = out_dir.join("cpp_kw_driver.c");
    fs::write(
        &drv,
        "\
#include \"cpp_kw.h\"
uint32_t host_add_one(uint32_t v) { return v + 1u; }
int main(void) { return sn_run_cpp_kw(0u) == 36u ? 0 : 1; }
",
    )
    .map_err(|e| e.to_string())?;

    let base_tc = C11Toolchain::detect().inner;
    let c_cc_bin = c_compiler_for_base(&base_tc);
    for (std_sel, cc_override) in [
        (srx_sn::cc_driver::CStd::C11, None),
        (srx_sn::cc_driver::CStd::C23, None),
        (
            srx_sn::cc_driver::CStd::Cpp23,
            if cfg!(windows) || base_tc.c_std == srx_sn::cc_driver::CStd::Cpp23 {
                Some(base_tc.bin.as_str())
            } else {
                srx_sn::cc_driver::find_in_path("clang++")
                    .map(|_| "clang++")
                    .or_else(|| srx_sn::cc_driver::find_in_path("g++").map(|_| "g++"))
            },
        ),
    ] {
        if base_tc.driver == srx_sn::cc_driver::CcDriver::MsvcCl
            && std_sel == srx_sn::cc_driver::CStd::C23
        {
            continue;
        }
        let cc_bin = if std_sel != srx_sn::cc_driver::CStd::Cpp23 {
            c_cc_bin.as_str()
        } else {
            cc_override.unwrap_or(base_tc.bin.as_str())
        };
        let tc = srx_sn::cc_driver::CcToolchain::from_parts(cc_bin.to_owned(), std_sel)?;
        if std_sel == srx_sn::cc_driver::CStd::C23 {
            let probe_c = out_dir.join("probe23_cpp.c");
            let probe_o = out_dir.join(format!("probe23_cpp.{}", tc.obj_ext()));
            fs::write(&probe_c, "int sn_c23_p(void) { return 0; }\n").map_err(|e| e.to_string())?;
            let probe_ok = tc
                .build_command(
                    &[],
                    &[probe_c.as_path()],
                    &probe_o,
                    &srx_sn::cc_driver::CompileOpts {
                        compile_only: true,
                        ..srx_sn::cc_driver::CompileOpts::default()
                    },
                )?
                .output()
                .is_ok_and(|o| o.status.success());
            if !probe_ok {
                continue;
            }
        }
        let bin = out_dir.join(format!(
            "cpp_kw_{}{}",
            std_sel.as_str().replace('+', "p"),
            tc.exe_suffix()
        ));
        let out = tc
            .build_command(
                &[abi_dir.as_path()],
                &[c_file.as_path(), drv.as_path()],
                &bin,
                &srx_sn::cc_driver::CompileOpts::default(),
            )?
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            out.status.success(),
            "{} kw compile failed:\nstdout: {}\nstderr: {}",
            std_sel.as_str(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            Command::new(&bin)
                .output()
                .map_err(|e| e.to_string())?
                .status
                .success(),
            "{} kw runtime failed",
            std_sel.as_str()
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn standalone_sn_base_math_emits_and_compiles_without_helper_collision() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let math_path = repo_root.join("stdlib/sn-base/src/math.sn");
    let src =
        fs::read_to_string(&math_path).map_err(|e| format!("read {}: {e}", math_path.display()))?;
    let module = check_source("math.sn", &src).map_err(|e| format!("check math.sn: {e:?}"))?;
    let artifacts = srx_sn::c11::emit_c11_with_options(
        &module,
        "math",
        srx_sn::c11::C11Options {
            trap_sink: srx_sn::c11::TrapSink::Inline,
            ..srx_sn::c11::C11Options::default()
        },
    )
    .map_err(|e| format!("emit_c11_with_options: {e:?}"))?;
    assert!(artifacts.header_source.contains("sn_wrap_add_u64("));
    assert!(
        !artifacts
            .c_source
            .contains("static inline uint64_t sn_wrap_add_u64(")
    );
    assert!(
        !artifacts
            .c_source
            .contains("static inline uint64_t sn_wrap_sub_u64(")
    );
    assert!(
        !artifacts
            .c_source
            .contains("static inline uint64_t sn_wrap_mul_u64(")
    );

    let dir = temp_dir("standalone-math-collision");
    let out_dir = dir.join("out");
    let abi_dir = dir.join("abi");
    write_artifacts(&artifacts, &out_dir, &abi_dir, "math")?;
    let drv = out_dir.join("driver.c");
    fs::write(
        &drv,
        r#"#include <stdint.h>
#include "math.h"
int main(void) {
    if (sn_wrap_add_u64(UINT64_MAX, 2ULL) != 1ULL) return 1;
    if (sn_wrap_sub_u64(0ULL, 1ULL) != UINT64_MAX) return 2;
    if (sn_wrap_mul_u64(6ULL, 7ULL) != 42ULL) return 3;
    srx_res_u64_TrapKind_t ov = sn_trap_add_u64(UINT64_MAX, 1ULL);
    if (ov.is_ok != 0u) return 4;
    return 0;
}
"#,
    )
    .map_err(|e| e.to_string())?;

    let tc = C11Toolchain::detect().inner;
    let c_file = out_dir.join("math.c");
    let bin = out_dir.join(format!("math_run{}", tc.exe_suffix()));
    let compile = tc
        .build_command(
            &[abi_dir.as_path()],
            &[c_file.as_path(), drv.as_path()],
            &bin,
            &srx_sn::cc_driver::CompileOpts::default(),
        )?
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        compile.status.success(),
        "standalone math.c compile failed:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&bin).output().map_err(|e| e.to_string())?;
    assert!(
        run.status.success(),
        "standalone math binary failed ({:?})",
        run.status.code()
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A method call on a value passes `&self` when the impl takes `self` by
/// reference (#402). The receiver can be a local, a field, a temporary, or an
/// interface value, whose dispatcher also passes `&self` to each impl.
#[test]
fn method_call_on_a_value_borrows_a_reference_self() -> Result<(), String> {
    let sn_src = "\
pub struct Cell {
    v: U32,
}

pub struct Wrapper {
    c: Cell,
}

pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
}

impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} {
        self.v
    }
}

fn make() -> Cell ! {} {
    Cell { v: 5 }
}

pub fn run() -> U32 ! {} {
    let c: Cell = Cell { v: 7 }
    let w: Wrapper = Wrapper { c: Cell { v: 11 } }
    let s: Slot = Slot::Cell(Cell { v: 13 })
    c.get() * 10000 + w.c.get() * 100 + s.get() + make().get()
}
";
    let driver_c = r#"
#include <stdio.h>
#include "value_receiver.h"

int main(void) {
    printf("%u\n", (unsigned)sn_run());
    return 0;
}
"#;
    let run = compile_link_and_run_c11("value_receiver", sn_src, driver_c)?;
    assert!(
        run.status.success(),
        "value_receiver failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "71118");

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let ir = check_source("value_receiver.sn", sn_src).map_err(|e| format!("{e:?}"))?;
        let w_art = srx_sn::wasm::emit_wasm(&ir, "value_receiver").map_err(|e| format!("{e:?}"))?;
        let dir = temp_dir("value_receiver_wasm");
        let wasm_path = dir.join("value_receiver.wasm");
        fs::write(&wasm_path, &w_art.wasm_bytes).map_err(|e| e.to_string())?;
        let js = format!(
            "const fs = require('fs');\n\
             const bytes = fs.readFileSync('{}');\n\
             const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));\n\
             const r = inst.exports.run();\n\
             if (r !== 71118) throw new Error('expected 71118, got ' + r);\n",
            wasm_path.to_string_lossy().replace('\\', "/")
        );
        let nr = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&dir);
        assert!(
            nr.status.success(),
            "WASM run failed: {}",
            String::from_utf8_lossy(&nr.stderr)
        );
    }
    Ok(())
}

/// A `&mut Self` interface dispatcher borrows the tagged-enum payload in place
/// so writes persist in both C11 and WASM (#405), including when the method is
/// never called.
#[test]
fn mut_self_interface_dispatcher_persists_writes_and_compiles_c11_and_wasm() -> Result<(), String> {
    let sn_src = "\
pub struct Cell {
    v: U32,
}

pub struct Pair {
    a: U32,
    b: U32,
}

pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
    fn set(self: &mut Self, v: U32) -> Unit ! {}
    fn swap(self: &mut Self, v: U32) -> U32 ! {}
    fn reset(self: &mut Self) -> Unit ! {}
}

impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} {
        self.v
    }
    fn set(self: &mut Cell, v: U32) -> Unit ! {} {
        self.v = v
    }
    fn swap(self: &mut Cell, v: U32) -> U32 ! {} {
        let old: U32 = self.v
        self.v = v
        old
    }
    fn reset(self: &mut Cell) -> Unit ! {} {
        self.v = 0
    }
}

impl Slot for Pair {
    fn get(self: &Pair) -> U32 ! {} {
        self.a + self.b
    }
    fn set(self: &mut Pair, v: U32) -> Unit ! {} {
        self.a = v
        self.b = 1
    }
    fn swap(self: &mut Pair, v: U32) -> U32 ! {} {
        let old: U32 = self.a + self.b
        self.a = v
        self.b = 2
        old
    }
    fn reset(self: &mut Pair) -> Unit ! {} {
        self.a = 0
        self.b = 0
    }
}

fn bump(s: &mut Slot, x: U32) -> Unit ! {} {
    s.set(x)
}

pub fn run() -> U32 ! {} {
    let s: Slot = Slot::Cell(Cell { v: 7 })
    s.set(9)
    let prev1: U32 = s.swap(15)
    let cur1: U32 = s.get()
    bump(&mut s, 21)
    let cur2: U32 = s.get()
    Slot::set(&mut s, 30)
    let cur3: U32 = s.get()

    let p: Slot = Slot::Pair(Pair { a: 3, b: 4 })
    p.set(10)
    let prev2: U32 = p.swap(20)
    let cur4: U32 = p.get()

    prev1 * 1000000 + cur1 * 100000 + cur2 * 10000 + cur3 * 1000 + prev2 * 100 + cur4 * 10 + 5
}
";
    // prev1=9, cur1=15, cur2=21, cur3=30, prev2=11, cur4=22, +5
    // 9*1_000_000 + 15*100_000 + 21*10_000 + 30*1_000 + 11*100 + 22*10 + 5 = 10_741_325
    let driver_c = r#"
#include <stdio.h>
#include "mut_self_iface.h"

int main(void) {
    printf("%u\n", (unsigned)sn_run());
    return 0;
}
"#;
    let run = compile_link_and_run_c11("mut_self_iface", sn_src, driver_c)?;
    assert!(
        run.status.success(),
        "mut_self_iface failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "10741325");

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let ir = check_source("mut_self_iface.sn", sn_src).map_err(|e| format!("{e:?}"))?;
        let w_art = srx_sn::wasm::emit_wasm(&ir, "mut_self_iface").map_err(|e| format!("{e:?}"))?;
        let dir = temp_dir("mut_self_iface_wasm");
        let wasm_path = dir.join("mut_self_iface.wasm");
        fs::write(&wasm_path, &w_art.wasm_bytes).map_err(|e| e.to_string())?;
        let js = format!(
            "const fs = require('fs');\n\
             const bytes = fs.readFileSync('{}');\n\
             const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));\n\
             const r = inst.exports.run();\n\
             if (r !== 10741325) throw new Error('expected 10741325, got ' + r);\n",
            wasm_path.to_string_lossy().replace('\\', "/")
        );
        let nr = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&dir);
        assert!(
            nr.status.success(),
            "WASM run failed: {}",
            String::from_utf8_lossy(&nr.stderr)
        );
    }
    Ok(())
}

/// Structs containing tagged enums/interfaces, forward-declared structs,
/// private tagged enums, and self-referential `Handle<Self>` fields must get
/// exact topological layouts in `ir.rs` and dependency-ordered C11 typedefs in
/// `c11.rs` (no fallback `(8, 8)` layout or `unknown type name` errors).
#[test]
fn struct_with_tagged_enum_and_forward_types_has_exact_layout_in_c11_and_wasm() -> Result<(), String>
{
    let sn_src = "\
pub struct Holder {
    slot: Slot,
    tail: U32,
}

pub struct Outer {
    inner: Inner,
    tag: U32,
}

pub struct Inner {
    x: U32,
    y: U32,
    z: U32,
}

pub struct Cell {
    v: U32,
}

pub struct Pair {
    a: U32,
    b: U32,
}

pub interface Slot {
    fn get(self: &Self) -> U32 ! {}
    fn set(self: &mut Self, v: U32) -> Unit ! {}
}

impl Slot for Cell {
    fn get(self: &Cell) -> U32 ! {} {
        self.v
    }
    fn set(self: &mut Cell, v: U32) -> Unit ! {} {
        self.v = v
    }
}

impl Slot for Pair {
    fn get(self: &Pair) -> U32 ! {} {
        self.a + self.b
    }
    fn set(self: &mut Pair, v: U32) -> Unit ! {} {
        self.a = v
        self.b = 1
    }
}

enum PrivMsg {
    Small(U32),
    Big(Inner),
}

struct Envelope {
    msg: PrivMsg,
    tail: U32,
}

pub struct Node {
    val: U32,
    next: Handle<Node>,
}

pub fn run() -> U32 ! {} {
    let h: Holder = Holder { slot: Slot::Pair(Pair { a: 3, b: 4 }), tail: 9 }
    h.slot.set(10)
    let o: Outer = Outer { inner: Inner { x: 1, y: 2, z: 3 }, tag: 7 }
    let e: Envelope = Envelope { msg: PrivMsg::Big(Inner { x: 4, y: 5, z: 6 }), tail: 8 }
    let ev: U32 = match e.msg {
        Big(ins) => ins.x + ins.y + ins.z,
        Small(v) => v,
    }
    let n: Node = Node { val: 2, next: Handle::<Node>::new(0, 0) }
    h.slot.get() * 100000 + h.tail * 10000 + (o.inner.x + o.inner.y + o.inner.z) * 1000 + o.tag * 100 + ev * 10 + e.tail + n.val
}
";
    let ir = check_source("topo_layout.sn", sn_src).map_err(|e| format!("{e:?}"))?;
    let slot = ir
        .enums
        .iter()
        .find(|e| e.name == "Slot")
        .ok_or_else(|| "missing Slot enum".to_owned())?;
    assert_eq!(slot.size, 12);
    assert_eq!(slot.align, 4);
    let holder = ir
        .structs
        .iter()
        .find(|s| s.name == "Holder")
        .ok_or_else(|| "missing Holder struct".to_owned())?;
    assert_eq!(holder.size, 16);
    assert_eq!(holder.fields[1].offset, 12);
    let outer = ir
        .structs
        .iter()
        .find(|s| s.name == "Outer")
        .ok_or_else(|| "missing Outer struct".to_owned())?;
    assert_eq!(outer.size, 16);
    assert_eq!(outer.fields[1].offset, 12);
    let env = ir
        .structs
        .iter()
        .find(|s| s.name == "Envelope")
        .ok_or_else(|| "missing Envelope struct".to_owned())?;
    assert_eq!(env.size, 20);
    assert_eq!(env.fields[1].offset, 16);
    let node = ir
        .structs
        .iter()
        .find(|s| s.name == "Node")
        .ok_or_else(|| "missing Node struct".to_owned())?;
    assert_eq!(node.size, 16);
    assert_eq!(node.fields[1].offset, 8);

    // h.slot.get()=11, h.tail=9, o.inner sum=6, o.tag=7, ev=15, e.tail=8, n.val=2
    // 11*100000 + 9*10000 + 6*1000 + 7*100 + 15*10 + 8 + 2 = 1196860
    let driver_c = r#"
#include <stdio.h>
#include "topo_layout.h"

int main(void) {
    printf("%u\n", (unsigned)sn_run());
    return 0;
}
"#;
    let run = compile_link_and_run_c11("topo_layout", sn_src, driver_c)?;
    assert!(
        run.status.success(),
        "topo_layout failed ({:?}): {}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "1196860");

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let w_art = srx_sn::wasm::emit_wasm(&ir, "topo_layout").map_err(|e| format!("{e:?}"))?;
        let dir = temp_dir("topo_layout_wasm");
        let wasm_path = dir.join("topo_layout.wasm");
        fs::write(&wasm_path, &w_art.wasm_bytes).map_err(|e| e.to_string())?;
        let js = format!(
            "const fs = require('fs');\n\
             const bytes = fs.readFileSync('{}');\n\
             const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes));\n\
             const r = inst.exports.run();\n\
             if (r !== 1196860) throw new Error('expected 1196860, got ' + r);\n",
            wasm_path.to_string_lossy().replace('\\', "/")
        );
        let nr = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&dir);
        assert!(
            nr.status.success(),
            "WASM run failed: {}",
            String::from_utf8_lossy(&nr.stderr)
        );
    }
    Ok(())
}

#[test]
fn compiler_assets_guide_and_grammars_match_oracle_byte_for_byte() -> Result<(), String> {
    let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../compiler/srx-sn/assets");
    let read_asset = |name: &str| -> Result<String, String> {
        fs::read_to_string(assets_dir.join(name))
            .map_err(|e| format!("failed reading asset '{name}': {e}"))
    };
    assert_eq!(
        read_asset("stdlib_index.yaml")?,
        srx_sn::guide::render_stdlib_index()
    );
    assert_eq!(
        read_asset("sn.lark")?,
        srx_sn::guide::render_llguidance_ebnf()
    );
    assert_eq!(read_asset("sn.gbnf")?, srx_sn::guide::render_llama_gbnf());
    for topic in srx_sn::guide::GUIDE_TOPICS {
        assert_eq!(
            read_asset(&format!("guide_{topic}.yaml"))?,
            srx_sn::guide::render_guide_card(topic)?,
            "guide asset drift for topic '{topic}'"
        );
    }
    Ok(())
}
