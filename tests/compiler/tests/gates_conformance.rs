//! CLI-driven conformance tests for gates `G1`, `G3`, `G7`, `G10`, `G17.3`, and `G17.6`.

#![forbid(unsafe_code)]

use sn_compiler_tests::{
    compile_and_link_c11, detect_c11_cc, extract_json_usize, repo_root, run_srx_sn, run_srx_sn_raw,
    srx_sn_bin, temp_dir,
};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

fn check_node_available() -> bool {
    Command::new("node").arg("--version").output().is_ok()
}

fn validate_wasm_with_node(wasm_path: &Path) -> Result<(), String> {
    let escaped = wasm_path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let js = format!(
        "const fs=require('fs');const b=fs.readFileSync(\"{escaped}\");if(!WebAssembly.validate(b))process.exit(2);"
    );
    let out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| format!("spawn node: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "WebAssembly.validate failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

#[test]
fn g1_ten_thousand_loc_check_runs_without_smt() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("g1-10k")?;

    let mut plain = String::with_capacity(200_000);
    for i in 0..2_500usize {
        plain.push_str(&format!(
            "fn f{i}(x: U32) -> U32 ! {{}} {{\n    let y = x + 1\n    y\n}}\n"
        ));
    }
    assert_eq!(plain.lines().count(), 10_000);
    let plain_path = dir.join("bench10k.sn");
    fs::write(&plain_path, &plain).map_err(|e| e.to_string())?;
    let plain_str = plain_path.to_string_lossy();

    // Warm-up run + best of 3.
    run_srx_sn(&bin, &["check", &plain_str])?;
    let mut best_ms = u128::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        run_srx_sn(&bin, &["check", &plain_str])?;
        best_ms = best_ms.min(start.elapsed().as_millis());
    }
    let budget_ms: u128 = if cfg!(debug_assertions) { 5_000 } else { 100 };
    assert!(
        best_ms <= budget_ms,
        "G1 10k LOC check best of 3 took {best_ms} ms (budget {budget_ms} ms)"
    );

    let mut notrap = String::with_capacity(280_000);
    for i in 0..2_000usize {
        notrap.push_str(&format!(
            "@no_trap\nfn nt{i}(x: U32) -> U32 ! {{}} requires x > 0 && x < 4294967295 else 1 {{\n    let y: U32 = x + 1\n    y\n}}\n"
        ));
    }
    assert_eq!(notrap.lines().count(), 10_000);
    let nt_path = dir.join("bench10k_notrap.sn");
    fs::write(&nt_path, &notrap).map_err(|e| e.to_string())?;
    let nt_str = nt_path.to_string_lossy();

    let budget_json = run_srx_sn(&bin, &["budget", &nt_str])?;
    assert_eq!(extract_json_usize(&budget_json, "no_trap_fns")?, 2_000);
    assert_eq!(
        extract_json_usize(&budget_json, "requires_guard_fns")?,
        2_000
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g3_srx_lint_wave1_c11_and_wasm_parity() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let rules_path = root.join("wave1/lint/rules.sn");
    let tracked_h_path = root.join("wave1/lint/abi/rules.h");
    let runtime_c = root.join("wave1/lint/runtime.c");
    let rules_str = rules_path.to_string_lossy();

    run_srx_sn(&bin, &["fmt", "--check", &rules_str])?;
    run_srx_sn(&bin, &["check", &rules_str])?;
    let budget_json = run_srx_sn(&bin, &["budget", &rules_str])?;
    assert_eq!(extract_json_usize(&budget_json, "no_trap_fns")?, 10);

    let dir = temp_dir("g3-lint")?;
    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "emit-c11",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &rules_str,
        ],
    )?;

    let emitted_h = fs::read_to_string(abi_dir.join("rules.h")).map_err(|e| e.to_string())?;
    let tracked_h = fs::read_to_string(&tracked_h_path).map_err(|e| e.to_string())?;
    assert_eq!(emitted_h, tracked_h, "wave1/lint/abi/rules.h drifted");

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let exe = out_dir.join(format!("srx-lint-sn{}", std::env::consts::EXE_SUFFIX));
        let rules_c = out_dir.join("rules.c");
        compile_and_link_c11(
            &cc,
            is_msvc,
            &out_dir,
            &abi_dir,
            &[&rules_c, &runtime_c],
            &exe,
            true,
        )?;
        let ver = Command::new(&exe)
            .arg("--version")
            .output()
            .map_err(|e| format!("run srx-lint-sn: {e}"))?;
        assert!(
            ver.status.success(),
            "srx-lint-sn --version failed: {}",
            String::from_utf8_lossy(&ver.stderr)
        );
    }

    let wasm_dir = dir.join("wasm");
    let wasm_dir_str = wasm_dir.to_string_lossy();
    run_srx_sn(&bin, &["emit-wasm", "--out-dir", &wasm_dir_str, &rules_str])?;
    let wasm_path = wasm_dir.join("rules.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| e.to_string())?;
    let wit_text = fs::read_to_string(wasm_dir.join("rules.wit")).map_err(|e| e.to_string())?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(!wit_text.is_empty());
    if check_node_available() {
        validate_wasm_with_node(&wasm_path)?;
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g7_source_map_resolves_c_trap_and_scrubs_secrets() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("g7-trap")?;

    let src = "\
pub fn div_or_trap(a: U64, b: U64) -> U64 ! {} {
    a / b
}

pub fn ok_add(a: U64, b: U64) -> U64 ! {} {
    a + b
}
";
    let sn_path = dir.join("trap_mod.sn");
    fs::write(&sn_path, src).map_err(|e| e.to_string())?;
    let sn_str = sn_path.to_string_lossy();
    let out_dir = dir.join("out");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "emit-c11",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &sn_str,
        ],
    )?;

    let map_path = out_dir.join("trap_mod.map.yaml");
    let map_str = map_path.to_string_lossy();
    let sym_out = run_srx_sn(
        &bin,
        &["map-trap", "--map", &map_str, "--symbol", "sn_div_or_trap"],
    )?;
    assert!(sym_out.contains("trap_mod.sn"), "missing file: {sym_out}");
    assert!(
        sym_out.contains("div_or_trap"),
        "missing fn_path: {sym_out}"
    );
    let prefixed_out = run_srx_sn(
        &bin,
        &["map-trap", "--map", &map_str, "--symbol", "_sn_div_or_trap"],
    )?;
    assert!(
        prefixed_out.contains("div_or_trap"),
        "missing fn_path for prefixed symbol: {prefixed_out}"
    );

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let driver_path = out_dir.join("driver.c");
        fs::write(
            &driver_path,
            "#include \"trap_mod.h\"\nint main(void) { return (int)sn_div_or_trap(10u, 0u); }\n",
        )
        .map_err(|e| e.to_string())?;
        let trap_c = out_dir.join("trap_mod.c");
        let trap_bin = out_dir.join(format!("trap_bin{}", std::env::consts::EXE_SUFFIX));
        compile_and_link_c11(
            &cc,
            is_msvc,
            &out_dir,
            &abi_dir,
            &[&trap_c, &driver_path],
            &trap_bin,
            false,
        )?;
        let trap_run = Command::new(&trap_bin)
            .output()
            .map_err(|e| format!("run trap_bin: {e}"))?;
        assert!(
            !trap_run.status.success(),
            "expected non-zero exit when dividing by zero"
        );
    }

    // K-INV-12 source-map redaction check via map-trap CLI.
    for (idx, (leaked, canary)) in [
        ("file: \"SRX-PQC-SK1:canary\"\n", "canary"),
        ("fn_path: \"SRX-PQC-WRAP1:canary\"\n", "canary"),
        ("body_hash: \"ghp_123456\"\n", "ghp_123456"),
    ]
    .iter()
    .enumerate()
    {
        let tainted_map = dir.join(format!("tainted_{idx}.map.yaml"));
        fs::write(&tainted_map, leaked).map_err(|e| e.to_string())?;
        let tainted_str = tainted_map.to_string_lossy();
        let (code, stdout, stderr) = run_srx_sn_raw(
            &bin,
            &["map-trap", "--map", &tainted_str, "--symbol", "sn_bad"],
        )?;
        assert_eq!(
            code,
            Some(1),
            "expected K-INV-12 scrub error for tainted_{idx}.map.yaml"
        );
        assert!(
            !stdout.contains(canary) && !stderr.contains(canary),
            "K-INV-12 secret canary leaked for tainted_{idx}.map.yaml:\nstdout: {stdout}\nstderr: {stderr}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g10_c11_vs_wasm_differential_parity() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("g10-parity")?;

    for (sn_rel, abi_rel, harness_rel, stem) in [
        (
            "wave1/proto/proto.sn",
            "wave1/proto/abi/proto.h",
            "wave1/proto/parity_runner.c",
            "proto",
        ),
        (
            "wave3/runtime/runtime.sn",
            "wave3/runtime/abi/runtime.h",
            "wave3/runtime/runtime_harness.c",
            "runtime",
        ),
    ] {
        let sn_path = root.join(sn_rel);
        let sn_str = sn_path.to_string_lossy();
        run_srx_sn(&bin, &["fmt", "--check", &sn_str])?;

        let out_dir = dir.join(format!("{stem}_c11"));
        let abi_dir = out_dir.join("abi");
        let out_str = out_dir.to_string_lossy();
        let abi_str = abi_dir.to_string_lossy();
        run_srx_sn(
            &bin,
            &[
                "emit-c11",
                "--out-dir",
                &out_str,
                "--abi-dir",
                &abi_str,
                &sn_str,
            ],
        )?;
        let emitted_h =
            fs::read_to_string(abi_dir.join(format!("{stem}.h"))).map_err(|e| e.to_string())?;
        let tracked_h = fs::read_to_string(root.join(abi_rel)).map_err(|e| e.to_string())?;
        assert_eq!(emitted_h, tracked_h, "{abi_rel} drifted");

        if let Some((cc, is_msvc)) = detect_c11_cc() {
            let exe = out_dir.join(format!("{stem}_run{}", std::env::consts::EXE_SUFFIX));
            let gen_c = out_dir.join(format!("{stem}.c"));
            let harness_c = root.join(harness_rel);
            compile_and_link_c11(
                &cc,
                is_msvc,
                &out_dir,
                &abi_dir,
                &[&gen_c, &harness_c],
                &exe,
                true,
            )?;
            let run = Command::new(&exe)
                .output()
                .map_err(|e| format!("run {stem}: {e}"))?;
            assert!(
                run.status.success(),
                "{stem} C11 harness failed ({:?}): {}",
                run.status.code(),
                String::from_utf8_lossy(&run.stderr)
            );
        }

        let wasm_dir = dir.join(format!("{stem}_wasm"));
        let wasm_dir_str = wasm_dir.to_string_lossy();
        run_srx_sn(&bin, &["emit-wasm", "--out-dir", &wasm_dir_str, &sn_str])?;
        let wasm_path = wasm_dir.join(format!("{stem}.wasm"));
        let wasm_bytes = fs::read(&wasm_path).map_err(|e| e.to_string())?;
        assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
        if check_node_available() {
            validate_wasm_with_node(&wasm_path)?;
        }
    }

    // Pure-arithmetic differential check across C11 and WASM V8.
    let arith_sn = dir.join("arith.sn");
    fs::write(
        &arith_sn,
        "pub fn compute(a: U32, b: U32) -> U32 ! {} {\n    let c: U32 = (a * 3) + (b / 2)\n    c ^ 0x5A\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let arith_str = arith_sn.to_string_lossy();
    let arith_c11 = dir.join("arith_c11");
    let arith_abi = arith_c11.join("abi");
    let arith_c11_str = arith_c11.to_string_lossy();
    let arith_abi_str = arith_abi.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "emit-c11",
            "--out-dir",
            &arith_c11_str,
            "--abi-dir",
            &arith_abi_str,
            &arith_str,
        ],
    )?;
    let arith_wasm_dir = dir.join("arith_wasm");
    let arith_wasm_dir_str = arith_wasm_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &["emit-wasm", "--out-dir", &arith_wasm_dir_str, &arith_str],
    )?;
    let expected = ((17u32 * 3) + (42u32 / 2)) ^ 0x5A;

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let driver = arith_c11.join("driver.c");
        fs::write(
            &driver,
            format!(
                "#include <stdint.h>\n#include \"arith.h\"\nint main(void) {{ return sn_compute(17u, 42u) == {expected}u ? 0 : 1; }}\n"
            ),
        )
        .map_err(|e| e.to_string())?;
        let exe = arith_c11.join(format!("arith_run{}", std::env::consts::EXE_SUFFIX));
        let gen_c = arith_c11.join("arith.c");
        compile_and_link_c11(
            &cc,
            is_msvc,
            &arith_c11,
            &arith_abi,
            &[&gen_c, &driver],
            &exe,
            true,
        )?;
        let run = Command::new(&exe)
            .output()
            .map_err(|e| format!("run arith c11: {e}"))?;
        assert!(run.status.success(), "C11 arith parity mismatch");
    }

    if check_node_available() {
        let wasm_path = arith_wasm_dir.join("arith.wasm");
        let escaped = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{escaped}\");if(!WebAssembly.validate(b))process.exit(2);const i=new WebAssembly.Instance(new WebAssembly.Module(b),{{}});process.exit(i.exports.compute(17,42)==={expected}?0:1);"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "WASM arith parity mismatch ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g17_3_crypto_leaf_rejected_by_stage1_c11() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("g17-3-crypto")?;
    let sn_path = dir.join("crypto.sn");
    fs::write(&sn_path, "@crypto_leaf\npub fn kem() -> U64 ! {} { 0 }\n")
        .map_err(|e| e.to_string())?;
    let sn_str = sn_path.to_string_lossy();
    run_srx_sn(&bin, &["check", &sn_str])?;

    let out_dir = dir.join("out");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    let (code, _stdout, stderr) = run_srx_sn_raw(
        &bin,
        &[
            "emit-c11",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &sn_str,
        ],
    )?;
    assert_eq!(code, Some(1), "expected exit 1 for @crypto_leaf in C11");
    assert!(
        stderr.contains("C11_NO_CRYPTO"),
        "expected C11_NO_CRYPTO in stderr: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn g17_6_secret_opacity_enforced_sn_inv_01() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("g17-6-secret")?;

    let bad_path = dir.join("sec_bad.sn");
    fs::write(
        &bad_path,
        "pub fn leak(k: Secret<Bytes>) -> Bool ! {} {\n    k.clone()\n    k == k\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let bad_str = bad_path.to_string_lossy();
    let (code, _stdout, stderr) = run_srx_sn_raw(&bin, &["check", &bad_str])?;
    assert_eq!(code, Some(1), "expected compile error for Secret violation");
    let count = stderr.matches("SN_INV_01").count();
    assert!(
        count >= 2,
        "expected >= 2 SN_INV_01 diagnostics, got {count}:\n{stderr}"
    );

    let ok_path = dir.join("sec_ok.sn");
    fs::write(
        &ok_path,
        "pub fn verify_tag(a: Secret<Bytes>, b: Secret<Bytes>) -> Bool ! {} {\n    ct_eq(a, b)\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let ok_str = ok_path.to_string_lossy();
    run_srx_sn(&bin, &["check", &ok_str])?;

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn fuzz_c11_six_compiler_harnesses_compile_and_smoke_under_ubsan() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let dir = temp_dir("fuzz-c11-smoke")?;
    let c11_dir = dir.join("c11");
    let abi_dir = c11_dir.join("abi");
    let c11_str = c11_dir.to_string_lossy().into_owned();
    let abi_str = abi_dir.to_string_lossy().into_owned();

    let stage2_cases = [
        ("lexer", "wave4/stage2/lexer.sn", "fuzz_lexer.c"),
        ("parser", "wave4/stage2/parser.sn", "fuzz_parser.c"),
        ("checker", "wave4/stage2/checker.sn", "fuzz_ir_check.c"),
        ("cas", "wave4/stage2/cas.sn", "fuzz_cas_patch.c"),
        ("emitter", "wave4/stage2/emitter.sn", "fuzz_c11_emit.c"),
    ];
    for (_, sn_rel, _) in stage2_cases {
        let sn_path = root.join(sn_rel);
        let sn_str = sn_path.to_string_lossy().into_owned();
        run_srx_sn(
            &bin,
            &[
                "emit-c11",
                "--profile",
                "host",
                "--trap-sink",
                "inline",
                "--out-dir",
                &c11_str,
                "--abi-dir",
                &abi_str,
                &sn_str,
            ],
        )?;
    }

    let compiler_manifest = root.join("compiler/srx-sn/sn.toml");
    let compiler_manifest_str = compiler_manifest.to_string_lossy().into_owned();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &c11_str,
            "--abi-dir",
            &abi_str,
            &compiler_manifest_str,
        ],
    )?;

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let smoke_main = root.join("fuzz/c11/smoke_main.c");
        let mut all_cases = Vec::with_capacity(6);
        for (stem, _, harness) in stage2_cases {
            all_cases.push((stem, harness));
        }
        all_cases.push(("srx_sn_compiler", "fuzz_wasm_emit.c"));

        for (stem, harness) in all_cases {
            let emitted_c = c11_dir.join(format!("{stem}.c"));
            let harness_c = root.join("fuzz/c11").join(harness);
            let out_bin = c11_dir.join(if cfg!(windows) {
                format!("{harness}.exe")
            } else {
                format!("{harness}.bin")
            });
            compile_and_link_c11(
                &cc,
                is_msvc,
                &c11_dir,
                &abi_dir,
                &[
                    emitted_c.as_path(),
                    harness_c.as_path(),
                    smoke_main.as_path(),
                ],
                &out_bin,
                true,
            )?;
            let out = Command::new(&out_bin)
                .output()
                .map_err(|e| format!("run fuzz smoke {harness}: {e}"))?;
            assert!(
                out.status.success(),
                "fuzz smoke {harness} failed ({:?}): stdout='{}' stderr='{}'",
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn tools_sn_cli_checks_emits_and_runs_on_host() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let pkg_dir = root.join("tools/sn-cli");
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();
    let main_sn = pkg_dir.join("src/main.sn");
    let main_sn_str = main_sn.to_string_lossy().into_owned();

    run_srx_sn(&bin, &["fmt", "--check", &main_sn_str])?;
    run_srx_sn(&bin, &["pkg-lock", "--check", &manifest_str])?;
    run_srx_sn(
        &bin,
        &["pkg-check", "--profile", "host", "--locked", &manifest_str],
    )?;

    let dir = temp_dir("tools-sn-cli")?;
    let c11_dir = dir.join("c11");
    let abi_dir = c11_dir.join("abi");
    let c11_str = c11_dir.to_string_lossy().into_owned();
    let abi_str = abi_dir.to_string_lossy().into_owned();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &c11_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;

    let emitted_h = fs::read_to_string(abi_dir.join("sn_cli.h"))
        .map_err(|e| format!("read emitted header: {e}"))?;
    let tracked_h = fs::read_to_string(pkg_dir.join("abi/sn_cli.h"))
        .map_err(|e| format!("read tracked header: {e}"))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked tools/sn-cli/abi/sn_cli.h drifted from pkg-emit-c11"
    );

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let host_c = pkg_dir.join("host/main.c");
        let c11_src = c11_dir.join("sn_cli.c");
        let out_bin = c11_dir.join(if cfg!(windows) {
            "sn-cli.exe"
        } else {
            "sn-cli"
        });
        compile_and_link_c11(
            &cc,
            is_msvc,
            &c11_dir,
            &abi_dir,
            &[c11_src.as_path(), host_c.as_path()],
            &out_bin,
            true,
        )?;

        let run_case = |args: &[&str], want_code: i32, want_out: &str, want_err: &str| {
            let out = Command::new(&out_bin)
                .args(args)
                .output()
                .map_err(|e| format!("run sn-cli {args:?}: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(want_code),
                "sn-cli {args:?} exit mismatch: stdout='{stdout}' stderr='{stderr}'"
            );
            if !want_out.is_empty() {
                assert!(
                    stdout.contains(want_out),
                    "sn-cli {args:?} stdout missing '{want_out}': '{stdout}'"
                );
            }
            if !want_err.is_empty() {
                assert!(
                    stderr.contains(want_err),
                    "sn-cli {args:?} stderr missing '{want_err}': '{stderr}'"
                );
            }
            Ok::<(), String>(())
        };

        run_case(&["--version"], 0, "abi=1", "")?;
        run_case(&["--help"], 0, "self-check", "")?;
        run_case(&["self-check"], 0, "abi_version=1", "")?;
        run_case(&["self-check"], 0, "status=ok", "")?;
        run_case(&["arena-probe", "64", "42"], 0, "arena_remaining=192", "")?;
        run_case(&["arena-probe", "64", "42"], 0, "status=ok", "")?;
        run_case(&["arena-probe", "300", "42"], 2, "", "rc=2")?;
        run_case(&["pqc-check", "1", "host"], 0, "status=ok", "")?;
        run_case(&["pqc-check", "6", "rp2350"], 3, "", "rc=3")?;
        run_case(&["ring-bench", "128", "7"], 0, "ring_rounds=128", "")?;
        run_case(&["ring-bench", "128", "7"], 0, "status=ok", "")?;
        run_case(&["unknown-subcmd"], 64, "", "Usage: sn-cli")?;
    }

    let wasm_dir = dir.join("wasm");
    let wasm_str = wasm_dir.to_string_lossy().into_owned();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
            &wasm_str,
            &manifest_str,
        ],
    )?;
    let wasm_path = wasm_dir.join("sn_cli.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read wasm: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() > 64 && wasm_bytes.len() <= 204_800,
        "wasm size out of budget: {}",
        wasm_bytes.len()
    );
    if check_node_available() {
        validate_wasm_with_node(&wasm_path)?;
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn compiler_srx_sn_package_cli_c11_and_wasm_budget() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let pkg_dir = root.join("compiler/srx-sn");
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();

    for name in ["guide.sn", "stage0_entry.sn", "studio_wasm.sn", "main.sn"] {
        let path = pkg_dir.join("src").join(name);
        let path_str = path.to_string_lossy();
        run_srx_sn(&bin, &["fmt", "--check", &path_str])?;
    }

    run_srx_sn(
        &bin,
        &["pkg-check", "--profile", "host", "--locked", &manifest_str],
    )?;

    let dir = temp_dir("compiler-srx-sn")?;
    let c11_dir = dir.join("c11");
    let abi_dir = c11_dir.join("abi");
    let c11_str = c11_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &c11_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;

    let emitted_h = fs::read_to_string(abi_dir.join("srx_sn_compiler.h"))
        .map_err(|e| format!("read emitted header: {e}"))?;
    let tracked_h = fs::read_to_string(pkg_dir.join("abi/srx_sn_compiler.h"))
        .map_err(|e| format!("read tracked header: {e}"))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked compiler/srx-sn/abi/srx_sn_compiler.h drifted from pkg-emit-c11"
    );

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let driver = c11_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"srx_sn_compiler.h\"\n\
int main(void) {\n\
    if (sn_srx_sn_compiler_self_check() != 0u) return 1;\n\
    if (sn_srx_sn_compiler_abi_version() != SRX_ABI_VERSION) return 2;\n\
    return 0;\n\
}\n",
        )
        .map_err(|e| e.to_string())?;
        let out_bin = c11_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let c11_src = c11_dir.join("srx_sn_compiler.c");
        compile_and_link_c11(
            &cc,
            is_msvc,
            &c11_dir,
            &abi_dir,
            &[c11_src.as_path(), driver.as_path()],
            &out_bin,
            true,
        )?;
        let run = Command::new(&out_bin)
            .output()
            .map_err(|e| format!("run C11 driver: {e}"))?;
        assert!(
            run.status.success(),
            "C11 driver failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    let wasm_dir = dir.join("wasm");
    let wasm_str = wasm_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
            &wasm_str,
            &manifest_str,
        ],
    )?;
    let wasm_path = wasm_dir.join("srx_sn_compiler.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read wasm: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() > 64 && wasm_bytes.len() <= 204_800,
        "wasm size out of budget: {}",
        wasm_bytes.len()
    );
    if check_node_available() {
        validate_wasm_with_node(&wasm_path)?;
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn compiler_srx_sn_dce_export_roots_prunes_wasm_and_c11() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let pkg_dir = root.join("compiler/srx-sn");
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();
    let dir = temp_dir("compiler-srx-sn-dce")?;

    // 1. Compare full WASM vs DCE-pruned WASM exporting only 2 studio_wasm roots.
    let full_wasm_dir = dir.join("wasm_full");
    let pruned_wasm_dir = dir.join("wasm_pruned");
    let full_str = full_wasm_dir.to_string_lossy();
    let pruned_str = pruned_wasm_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--out-dir",
            &full_str,
            &manifest_str,
        ],
    )?;
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--export-roots",
            "studio_wasm__studio_validate_request,studio_wasm__studio_is_disallowed_scalar",
            "--out-dir",
            &pruned_str,
            &manifest_str,
        ],
    )?;
    let full_bytes =
        fs::read(full_wasm_dir.join("srx_sn_compiler.wasm")).map_err(|e| e.to_string())?;
    let pruned_wasm_path = pruned_wasm_dir.join("srx_sn_compiler.wasm");
    let pruned_bytes = fs::read(&pruned_wasm_path).map_err(|e| e.to_string())?;
    assert!(pruned_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        pruned_bytes.len() < full_bytes.len() && pruned_bytes.len() <= 204_800,
        "expected pruned ({}) < full ({}) and <= 204800",
        pruned_bytes.len(),
        full_bytes.len()
    );
    if check_node_available() {
        let escaped = pruned_wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{escaped}\");\
if(!WebAssembly.validate(b))process.exit(2);\
WebAssembly.instantiate(b,{{}}).then(({{instance}})=>{{\
const ex=instance.exports;\
const keys=Object.keys(ex).sort().join(',');\
if(keys!=='memory,studio_wasm__studio_is_disallowed_scalar,studio_wasm__studio_validate_request')process.exit(3);\
if(ex.studio_wasm__studio_validate_request(16384,5)!==1)process.exit(4);\
if(ex.studio_wasm__studio_validate_request(16385,0)!==0)process.exit(5);\
if(ex.studio_wasm__studio_is_disallowed_scalar(0x202E)!==1)process.exit(6);\
if(ex.studio_wasm__studio_is_disallowed_scalar(97)!==0)process.exit(7);\
}}).catch(()=>process.exit(8));"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "node pruned WASM check failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 2. Pruned C11 exports only requested stage0_entry symbols.
    let c11_dir = dir.join("c11_pruned");
    let abi_dir = c11_dir.join("abi");
    let c11_str = c11_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    run_srx_sn(
        &bin,
        &[
            "pkg-emit-c11",
            "--profile",
            "host",
            "--trap-sink",
            "inline",
            "--locked",
            "--export-roots",
            "stage0_entry__stage0_includes_subsystem,stage0_entry__stage0_backend_exit_code,stage0_entry__stage0_resolve_backend",
            "--out-dir",
            &c11_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;
    let pruned_h =
        fs::read_to_string(abi_dir.join("srx_sn_compiler.h")).map_err(|e| e.to_string())?;
    assert!(pruned_h.contains("sn_stage0_entry__stage0_includes_subsystem"));
    assert!(!pruned_h.contains("sn_guide__"));
    assert!(!pruned_h.contains("sn_studio_wasm__"));
    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let driver = c11_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"srx_sn_compiler.h\"\n\
int main(void) {\n\
    if (!sn_stage0_entry__stage0_includes_subsystem(SRX_STAGE0_ENTRY__STAGE0SUBSYSTEM_STAGE0_ENTRY__SUBEMITC23)) return 1;\n\
    if (sn_stage0_entry__stage0_backend_exit_code(sn_stage0_entry__stage0_resolve_backend(1, 1)) != 4u) return 2;\n\
    return 0;\n\
}\n",
        )
        .map_err(|e| e.to_string())?;
        let out_bin = c11_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let c11_src = c11_dir.join("srx_sn_compiler.c");
        compile_and_link_c11(
            &cc,
            is_msvc,
            &c11_dir,
            &abi_dir,
            &[c11_src.as_path(), driver.as_path()],
            &out_bin,
            true,
        )?;
        let run = Command::new(&out_bin)
            .output()
            .map_err(|e| format!("run pruned C11 driver: {e}"))?;
        assert!(
            run.status.success(),
            "pruned C11 driver failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 3. Unknown root fails closed with SN_DCE_UNKNOWN_ROOT.
    let bad_dir = dir.join("wasm_bad");
    let bad_str = bad_dir.to_string_lossy();
    let (code, _stdout, stderr) = run_srx_sn_raw(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--export-roots",
            "nonexistent_root_fn",
            "--out-dir",
            &bad_str,
            &manifest_str,
        ],
    )?;
    assert_eq!(code, Some(1), "expected exit 1 for unknown root");
    assert!(
        stderr.contains("SN_DCE_UNKNOWN_ROOT"),
        "expected SN_DCE_UNKNOWN_ROOT in stderr: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn compiler_srx_sn_studio_wasm_emits_eight_flat_exports_within_budget() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;
    let manifest_path = root.join("compiler/srx-sn/sn.toml");
    let manifest_str = manifest_path.to_string_lossy().into_owned();
    let dir = temp_dir("compiler-srx-sn-studio-wasm")?;
    let out_str = dir.to_string_lossy();

    run_srx_sn(
        &bin,
        &[
            "pkg-emit-wasm",
            "--profile",
            "host",
            "--locked",
            "--export-roots",
            "studio_wasm__studio_init,studio_wasm__studio_in_ptr,studio_wasm__studio_in_cap,studio_wasm__studio_compile,studio_wasm__studio_out_ptr,studio_wasm__studio_out_len,studio_wasm__studio_status_ptr,studio_wasm__studio_status_len",
            "--strip-export-prefix",
            "studio_wasm__",
            "--out-dir",
            &out_str,
            &manifest_str,
        ],
    )?;

    let wasm_path = dir.join("srx_sn_compiler.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| e.to_string())?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        !wasm_bytes.is_empty() && wasm_bytes.len() <= 204_800,
        "studio_wasm exceeded 204800 B budget: {} B",
        wasm_bytes.len()
    );

    let wit = fs::read_to_string(dir.join("srx_sn_compiler.wit")).map_err(|e| e.to_string())?;
    assert!(wit.contains("export studio-init: func() -> u32;"), "{wit}");
    assert!(!wit.contains("studio-wasm--"), "{wit}");

    let map =
        fs::read_to_string(dir.join("srx_sn_compiler.wasm.map.yaml")).map_err(|e| e.to_string())?;
    assert!(map.contains("wasm_export: \"studio_init\""), "{map}");

    if check_node_available() {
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
const keys=Object.keys(ex).sort().join(',');\
const want='memory,studio_compile,studio_in_cap,studio_in_ptr,studio_init,studio_out_len,studio_out_ptr,studio_status_len,studio_status_ptr';\
if(keys!==want)process.exit(3);\
if(ex.studio_init()!==1)process.exit(4);\
if(ex.studio_in_cap()!==16384)process.exit(5);\
if(ex.studio_in_ptr()!==786432)process.exit(6);\
if(ex.studio_compile(16384,5)!==1)process.exit(7);\
if(ex.studio_compile(16385,0)!==0)process.exit(8);\
if(ex.studio_compile(1,6)!==0)process.exit(9);\
if(ex.studio_out_ptr()!==802816)process.exit(10);\
if(ex.studio_out_len()!==0)process.exit(11);\
if(ex.studio_status_ptr()!==868352)process.exit(12);\
if(ex.studio_status_len()!==0)process.exit(13);\
}}).catch(()=>process.exit(14));"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "node studio_wasm check failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn srx_sn_backend_env_validation_and_deprecation_warning() -> Result<(), String> {
    let root = repo_root()?;
    let bin = srx_sn_bin(&root)?;

    let out_rust = Command::new(&bin)
        .args(["guide", "--json"])
        .env("SRX_SN_BACKEND", "rust")
        .output()
        .map_err(|e| format!("spawn srx-sn guide (rust): {e}"))?;
    assert_eq!(out_rust.status.code(), Some(0));
    let stdout_rust = String::from_utf8_lossy(&out_rust.stdout);
    let stderr_rust = String::from_utf8_lossy(&out_rust.stderr);
    assert!(
        stdout_rust.trim_start().starts_with('{') && !stdout_rust.contains("warning:"),
        "stdout must remain clean JSON: {stdout_rust}"
    );
    assert!(
        stderr_rust.contains("SRX_SN_BACKEND=rust is deprecated"),
        "expected deprecation warning on stderr: {stderr_rust}"
    );

    let out_sn = Command::new(&bin)
        .args(["guide", "--json"])
        .env("SRX_SN_BACKEND", "sn")
        .output()
        .map_err(|e| format!("spawn srx-sn guide (sn): {e}"))?;
    assert_eq!(out_sn.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out_sn.stderr).contains("ADR-0009"));

    let out_bad = Command::new(&bin)
        .args(["guide", "--json"])
        .env("SRX_SN_BACKEND", "bogus")
        .output()
        .map_err(|e| format!("spawn srx-sn guide (bogus): {e}"))?;
    assert_eq!(out_bad.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out_bad.stderr).contains("Invalid SRX_SN_BACKEND"));

    Ok(())
}
