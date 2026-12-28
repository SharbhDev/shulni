//! End-to-end verification tests for `stdlib/prangri-core` (all 10 `Prangri` `pn-*` kernels).

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "sn-prangri-core-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn detect_c11_cc() -> Option<(String, bool)> {
    if let Ok(explicit) = std::env::var("SRX_SN_CC")
        && !explicit.trim().is_empty()
    {
        let bin = explicit.trim().to_owned();
        let lower = bin.to_ascii_lowercase();
        return Some((bin, lower == "cl" || lower.ends_with("cl.exe")));
    }
    if cfg!(target_env = "msvc") && Command::new("cl").output().is_ok() {
        return Some(("cl".to_owned(), true));
    }
    for cand in ["clang", "gcc", "cc"] {
        if Command::new(cand).arg("--version").output().is_ok() {
            return Some((cand.to_owned(), false));
        }
    }
    None
}

#[test]
fn prangri_core_ten_pn_kernels_verify_lock_mcu_c11_ubsan_and_wasm_tier2() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("failed locating repo root")?;
    let pkg_dir = repo_root.join("stdlib/prangri-core");
    let src_dir = pkg_dir.join("src");
    let srx_sn = common::srx_sn_bin(repo_root)?;

    // 1. Canonical formatting idempotence across all 11 .sn files.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let path_str = path.to_string_lossy();
        common::run_srx_sn(&srx_sn, &["fmt", "--check", &path_str])?;
        sn_count += 1;
    }
    assert_eq!(sn_count, 11, "expected 10 Prangri pn-* modules + lib.sn");

    // 2. McuStaticVault (G5) zero-Alloc check + 256 KiB SRAM bound + SHA-256 sn.lock verification.
    let manifest_path = pkg_dir.join("sn.toml");
    let manifest_str = manifest_path.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-check",
            "--profile",
            "rp2350",
            "--locked",
            &manifest_str,
        ],
    )?;
    let budget_json = common::run_srx_sn(
        &srx_sn,
        &[
            "budget",
            "--profile",
            "rp2350",
            "--max-sram-bytes",
            "262144",
            &manifest_str,
        ],
    )?;
    let total_struct_bytes = common::extract_json_usize(&budget_json, "total_struct_bytes")?;
    let max_frame_bytes = common::extract_json_usize(&budget_json, "max_fn_frame_bytes")?;
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "prangri_core exceeds 256 KiB static SRAM budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let no_trap_fns = common::extract_json_usize(&budget_json, "no_trap_fns")?;
    let requires_guard_fns = common::extract_json_usize(&budget_json, "requires_guard_fns")?;
    assert!(
        no_trap_fns >= 30,
        "expected >= 30 @no_trap fns in prangri-core, got {no_trap_fns}"
    );
    assert!(
        requires_guard_fns >= 20,
        "expected >= 20 requires-else guards in prangri-core, got {requires_guard_fns}"
    );

    let dir = temp_dir("tier12");

    // 3. Backend Tier 1: tracked G16 abi header + G7 platform trap-sink metadata + strict ISO C11 (+ UBSan).
    let out_dir = dir.join("c11");
    let abi_dir = out_dir.join("abi");
    let out_str = out_dir.to_string_lossy();
    let abi_str = abi_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-c11",
            "--profile",
            "rp2350",
            "--trap-sink",
            "inline",
            "--locked",
            "--out-dir",
            &out_str,
            "--abi-dir",
            &abi_str,
            &manifest_str,
        ],
    )?;
    let emitted_h = fs::read_to_string(abi_dir.join("prangri_core.h"))
        .map_err(|e| format!("read emitted prangri_core.h: {e}"))?;
    let tracked_h_path = pkg_dir.join("abi/prangri_core.h");
    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
    assert_eq!(
        emitted_h, tracked_h,
        "tracked stdlib/prangri-core/abi/prangri_core.h drifted from emit_c11"
    );

    let plat_out = dir.join("c11_platform");
    let plat_abi = plat_out.join("abi");
    let plat_out_str = plat_out.to_string_lossy();
    let plat_abi_str = plat_abi.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-c11",
            "--profile",
            "rp2350",
            "--contracts",
            "erase",
            "--trap-sink",
            "platform",
            "--locked",
            "--out-dir",
            &plat_out_str,
            "--abi-dir",
            &plat_abi_str,
            &manifest_str,
        ],
    )?;
    let map_yaml = fs::read_to_string(plat_out.join("prangri_core.map.yaml"))
        .map_err(|e| format!("read prangri_core.map.yaml: {e}"))?;
    common::validate_source_map_v2_yaml(&map_yaml, "rp2350", "platform", false)?;

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let driver = out_dir.join("driver.c");
        fs::write(
            &driver,
            "#include \"prangri_core.h\"\nint main(void) { return sn_prangri_core_parity_suite() == 0u ? 0 : 1; }\n",
        )
        .map_err(|e| e.to_string())?;
        let bin = out_dir.join(if cfg!(windows) { "run.exe" } else { "run" });
        let mut cmd = Command::new(&cc);
        cmd.current_dir(&out_dir);
        if is_msvc {
            cmd.args(["/nologo", "/std:c11", "/W4", "/WX", "/permissive-"])
                .arg(format!("/I{}", abi_dir.display()))
                .arg("prangri_core.c")
                .arg("driver.c")
                .arg(format!("/Fe:{}", bin.display()));
        } else {
            cmd.args([
                "-std=c11",
                "-pedantic-errors",
                "-Wall",
                "-Wextra",
                "-Werror",
            ]);
            if cfg!(unix) {
                cmd.arg("-fsanitize=undefined");
            }
            cmd.arg("-I")
                .arg(&abi_dir)
                .arg("prangri_core.c")
                .arg("driver.c")
                .arg("-o")
                .arg(&bin);
        }
        let build = cmd.output().map_err(|e| format!("spawn {cc}: {e}"))?;
        assert!(
            build.status.success(),
            "C11 compile failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .output()
            .map_err(|e| format!("run prangri_core c11: {e}"))?;
        assert!(
            run.status.success(),
            "C11 prangri_core_parity_suite failed ({:?}): {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
    }

    // 4. Backend Tier 2: wasm32 / WASI 0.3 binary emission, size budget, and Node.js V8 parity.
    let wasm_dir = dir.join("wasm");
    let wasm_dir_str = wasm_dir.to_string_lossy();
    common::run_srx_sn(
        &srx_sn,
        &[
            "pkg-emit-wasm",
            "--profile",
            "rp2350",
            "--locked",
            "--out-dir",
            &wasm_dir_str,
            &manifest_str,
        ],
    )?;
    let wasm_path = wasm_dir.join("prangri_core.wasm");
    let wasm_bytes = fs::read(&wasm_path).map_err(|e| format!("read prangri_core.wasm: {e}"))?;
    let wit_source = fs::read_to_string(wasm_dir.join("prangri_core.wit"))
        .map_err(|e| format!("read prangri_core.wit: {e}"))?;
    assert!(wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_bytes.len() <= 64 * 1024,
        "prangri_core.wasm exceeded 64 KiB budget: {} B",
        wasm_bytes.len()
    );
    assert!(!wit_source.is_empty());

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_json_path = wasm_path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let js = format!(
            "const fs=require('fs');const b=fs.readFileSync(\"{wasm_json_path}\");if(!WebAssembly.validate(b))process.exit(2);const i=new WebAssembly.Instance(new WebAssembly.Module(b),{{}});process.exit(i.exports.prangri_core_parity_suite()===0?0:1);"
        );
        let out = Command::new("node")
            .args(["-e", &js])
            .output()
            .map_err(|e| format!("spawn node: {e}"))?;
        assert!(
            out.status.success(),
            "WASM prangri_core_parity_suite failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
