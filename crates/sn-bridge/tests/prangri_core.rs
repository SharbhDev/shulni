//! End-to-end verification tests for `stdlib/prangri-core` (all 10 `Prangri` `pn-*` kernels).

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

    // 1. Canonical formatting idempotence across all 11 .sn files.
    let entries = fs::read_dir(&src_dir).map_err(|e| format!("read {src_dir:?}: {e}"))?;
    let mut sn_count = 0usize;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sn") {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {path:?}: {e}"))?;
        let ast = srx_sn::frontend::parse_module(&path.display().to_string(), &raw)
            .map_err(|e| format!("parse {path:?}: {e:?}"))?;
        let formatted = srx_sn::frontend::format_module(&ast);
        assert_eq!(raw, formatted, "non-canonical formatting in {path:?}");
        sn_count += 1;
    }
    assert_eq!(sn_count, 11, "expected 10 Prangri pn-* modules + lib.sn");

    // 2. McuStaticVault (G5) zero-Alloc check + 256 KiB SRAM bound + SHA-256 sn.lock verification.
    let manifest_path = pkg_dir.join("sn.toml");
    let (loaded, ir_mod) = srx_sn::pkg::check_package_with_profile(
        &manifest_path,
        srx_sn::ir::TargetProfile::McuStaticVault,
    )
    .map_err(|e| format!("check prangri_core mcu: {e:?}"))?;
    for f in &ir_mod.functions {
        assert!(
            !f.inferred_effects.contains(srx_sn::frontend::Effect::Alloc),
            "prangri_core::{} unexpectedly requires Alloc",
            f.name
        );
    }
    let total_struct_bytes = ir_mod.structs.iter().map(|s| s.size).sum::<usize>();
    let max_frame_bytes = ir_mod
        .functions
        .iter()
        .map(|f| f.frame_layout.frame_bytes)
        .max()
        .unwrap_or(0);
    assert!(
        total_struct_bytes.saturating_add(max_frame_bytes) < 256 * 1024,
        "prangri_core exceeds 256 KiB static SRAM budget: structs={total_struct_bytes} frame={max_frame_bytes}"
    );
    let lock_text =
        fs::read_to_string(pkg_dir.join("sn.lock")).map_err(|e| format!("read sn.lock: {e}"))?;
    srx_sn::pkg::verify_lockfile(&lock_text, &loaded.lock)?;
    assert!(
        ir_mod.no_trap_fns >= 30,
        "expected >= 30 @no_trap fns in prangri-core, got {}",
        ir_mod.no_trap_fns
    );
    assert!(
        ir_mod.requires_guard_fns >= 20,
        "expected >= 20 requires-else guards in prangri-core, got {}",
        ir_mod.requires_guard_fns
    );

    let dir = temp_dir("tier12");

    // 3. Backend Tier 1: tracked G16 abi header + G7 platform trap-sink metadata + strict ISO C11 (+ UBSan).
    let c11_art = srx_sn::c11::emit_c11(&ir_mod, "prangri_core")
        .map_err(|e| format!("emit_c11 prangri_core: {e:?}"))?;
    let tracked_h_path = pkg_dir.join("abi/prangri_core.h");
    let tracked_h = fs::read_to_string(&tracked_h_path)
        .map_err(|e| format!("read {}: {e}", tracked_h_path.display()))?;
    assert_eq!(
        c11_art.header_source, tracked_h,
        "tracked stdlib/prangri-core/abi/prangri_core.h drifted from emit_c11"
    );

    let platform_art = srx_sn::c11::emit_c11_with_options(
        &ir_mod,
        "prangri_core",
        srx_sn::c11::C11Options {
            contract_mode: srx_sn::c11::ContractMode::Erase,
            target_profile: srx_sn::ir::TargetProfile::McuStaticVault,
            emit_line_directives: false,
            emit_dwarf: false,
            trap_sink: srx_sn::c11::TrapSink::Platform,
            emit_trap_shim: false,
        },
    )
    .map_err(|e| format!("emit_c11 platform prangri_core: {e:?}"))?;
    let parsed_map = srx_sn::c11::parse_source_map_v2_yaml(&platform_art.source_map_yaml)?;
    assert_eq!(parsed_map.schema_version, 2);
    assert_eq!(parsed_map.profile, "rp2350");
    assert_eq!(parsed_map.trap_sink, "platform");
    let mut seen_site_ids = std::collections::BTreeSet::<u32>::new();
    for site in &parsed_map.trap_sites {
        assert_ne!(site.mod_tag_24, 0, "mod_tag_24 must be non-zero");
        assert_ne!(site.fn_tag_24, 0, "fn_tag_24 must be non-zero");
        assert!(site.local_idx >= 1, "local_idx must be >= 1");
        assert!(site.fault_kind <= 11, "fault_kind out of range");
        assert!(!site.fn_name.is_empty(), "trap site fn_name missing");
        assert!(!site.body_hash.is_empty(), "trap site body_hash missing");
        assert!(
            seen_site_ids.insert(site.site_id),
            "duplicate site_id 0x{:08x} in prangri-core .map.yaml",
            site.site_id
        );
    }

    if let Some((cc, is_msvc)) = detect_c11_cc() {
        let out_dir = dir.join("c11");
        let abi_dir = out_dir.join("abi");
        srx_sn::c11::write_artifacts(&c11_art, &out_dir, &abi_dir, "prangri_core")?;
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
    let wasm_art = srx_sn::wasm::emit_wasm(&ir_mod, "prangri_core")
        .map_err(|e| format!("emit_wasm prangri_core: {e:?}"))?;
    assert!(wasm_art.wasm_bytes.starts_with(b"\0asm\x01\0\0\0"));
    assert!(
        wasm_art.wasm_bytes.len() <= 64 * 1024,
        "prangri_core.wasm exceeded 64 KiB budget: {} B",
        wasm_art.wasm_bytes.len()
    );
    assert!(!wasm_art.wit_source.is_empty());

    if Command::new("node").arg("--version").output().is_ok() {
        let wasm_path = dir.join("prangri_core.wasm");
        fs::write(&wasm_path, &wasm_art.wasm_bytes).map_err(|e| e.to_string())?;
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
