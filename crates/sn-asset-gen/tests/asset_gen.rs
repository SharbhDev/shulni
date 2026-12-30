//! End-to-end integration tests for `sn-asset-gen` covering CUJ 1–4.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use sn_asset_gen::diagnostics::{EXIT_CLI, EXIT_ERROR, EXIT_OK, EXIT_STALE};
use sn_asset_gen::run_cli;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("sn-asset-gen-it-{prefix}-{pid}-{id}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all failed: {e}"))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create parent failed: {e}"))?;
    }
    fs::write(path, bytes).map_err(|e| format!("write failed for {}: {e}", path.display()))
}

fn os_args(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

fn run_bin(args: &[&str]) -> Result<std::process::Output, String> {
    let bin = env!("CARGO_BIN_EXE_sn-asset-gen");
    Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("failed invoking {bin}: {e}"))
}

fn locate_srx_sn() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("SRX_SN_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "../../target/release/srx-sn",
        "../../target/debug/srx-sn",
        "../../target/release/srx-sn.exe",
        "../../target/debug/srx-sn.exe",
    ] {
        let candidate = manifest_dir.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn tool_available(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn cli_flags_and_help_exit_codes() {
    assert_eq!(run_cli(&os_args(&["--help"])), EXIT_OK);
    assert_eq!(run_cli(&os_args(&["-h"])), EXIT_OK);
    assert_eq!(run_cli(&os_args(&[])), EXIT_CLI);
    assert_eq!(
        run_cli(&os_args(&["--unknown", "sn.assets.toml"])),
        EXIT_CLI
    );
    assert_eq!(
        run_cli(&os_args(&["--check", "--check", "sn.assets.toml"])),
        EXIT_CLI
    );
    assert_eq!(run_cli(&os_args(&["a.toml", "b.toml"])), EXIT_CLI);
    assert_eq!(run_cli(&os_args(&["--help", "--check"])), EXIT_CLI);
    assert_eq!(run_cli(&os_args(&["--help", "sn.assets.toml"])), EXIT_CLI);
    assert_eq!(run_cli(&os_args(&["assets/CON.toml"])), EXIT_CLI);
    assert_eq!(run_cli(&os_args(&[" sn.assets.toml"])), EXIT_CLI);
}

#[test]
fn cuj1_generate_check_drift_and_orphan_detection() -> Result<(), String> {
    let tmp = TempDir::new("cuj1")?;
    let manifest = tmp.path().join("sn.assets.toml");
    let raw_src = tmp.path().join("assets/boot_lut.bin");
    let csv_src = tmp.path().join("assets/routes.csv");

    write_file(&raw_src, &[0x00, 0x11, 0x22, 0x33, 0xfe, 0xff])?;
    write_file(
        &csv_src,
        b"id:U32,delta:I64,active:Bool,tag:[U8; 4]\n1,-42,true,ab\n2,-9223372036854775808,false,\"x\"\n",
    )?;
    write_file(
        &manifest,
        br#"[limits]
profile = "host-os-slab"
max_total_rodata_bytes = 65536

[[asset]]
name = "boot_lut"
kind = "raw_bytes"
src = "assets/boot_lut.bin"
out = "src/gen/boot_lut.sn"
max_rodata_bytes = 4096

[[asset]]
name = "routes"
kind = "csv"
src = "assets/routes.csv"
out = "src/gen/routes.sn"
max_rodata_bytes = 4096
"#,
    )?;

    let m_str = manifest.to_string_lossy().into_owned();
    let gen_out = run_bin(&[&m_str])?;
    assert_eq!(
        gen_out.status.code(),
        Some(i32::from(EXIT_OK)),
        "stderr: {}",
        String::from_utf8_lossy(&gen_out.stderr)
    );

    let chk_ok = run_bin(&["--check", &m_str])?;
    assert_eq!(
        chk_ok.status.code(),
        Some(i32::from(EXIT_OK)),
        "stderr: {}",
        String::from_utf8_lossy(&chk_ok.stderr)
    );

    let lut_sn = fs::read_to_string(tmp.path().join("src/gen/boot_lut.sn"))
        .map_err(|e| format!("read boot_lut.sn failed: {e}"))?;
    assert!(lut_sn.starts_with("// sn-asset-gen v1 | name=boot_lut | kind=raw_bytes | src=assets/boot_lut.bin | src_sha256="));
    let routes_sn = fs::read_to_string(tmp.path().join("src/gen/routes.sn"))
        .map_err(|e| format!("read routes.sn failed: {e}"))?;
    assert!(routes_sn.contains("-9223372036854775807 - 1"));

    // Mutate source file -> exit 1 naming stale file.
    write_file(&raw_src, &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])?;
    let chk_stale = run_bin(&["--check", &m_str])?;
    assert_eq!(chk_stale.status.code(), Some(i32::from(EXIT_STALE)));
    let stale_err = String::from_utf8_lossy(&chk_stale.stderr);
    assert!(
        stale_err.contains("ASSET_STALE_OUTPUT") && stale_err.contains("src/gen/boot_lut.sn"),
        "unexpected stale stderr: {stale_err}"
    );

    // Regenerate -> clean again.
    let regen = run_bin(&[&m_str])?;
    assert_eq!(regen.status.code(), Some(i32::from(EXIT_OK)));

    // Add orphan file under src/gen/ -> exit 1 naming orphan.
    write_file(
        &tmp.path().join("src/gen/orphan.sn"),
        b"pub const X: U32 = 1\n",
    )?;
    let chk_orphan = run_bin(&["--check", &m_str])?;
    assert_eq!(chk_orphan.status.code(), Some(i32::from(EXIT_STALE)));
    let orphan_err = String::from_utf8_lossy(&chk_orphan.stderr);
    assert!(
        orphan_err.contains("src/gen/orphan.sn"),
        "unexpected orphan stderr: {orphan_err}"
    );

    Ok(())
}

#[test]
fn cuj2_mcu_static_vault_passes_srx_sn_check() -> Result<(), String> {
    let Some(srx_sn) = locate_srx_sn() else {
        eprintln!("skipping cuj2_mcu_static_vault_passes_srx_sn_check: srx-sn binary not found");
        return Ok(());
    };
    let tmp = TempDir::new("cuj2")?;
    let manifest = tmp.path().join("sn.assets.toml");
    write_file(
        &tmp.path().join("assets/cal.bin"),
        &[1, 2, 3, 4, 5, 6, 7, 8],
    )?;
    write_file(
        &tmp.path().join("assets/pins.csv"),
        b"pin:U32,offset:I64,pullup:Bool,label:[U8; 4]\n0,0,true,TX0\n1,-128,false,RX0\n",
    )?;
    write_file(
        &manifest,
        br#"[limits]
profile = "mcu-static-vault"
max_total_rodata_bytes = 65536

[[asset]]
name = "cal"
kind = "raw_bytes"
src = "assets/cal.bin"
out = "src/gen/cal.sn"
max_rodata_bytes = 4096

[[asset]]
name = "pins"
kind = "csv"
src = "assets/pins.csv"
out = "src/gen/pins.sn"
max_rodata_bytes = 4096
"#,
    )?;

    let m_str = manifest.to_string_lossy().into_owned();
    let gen_out = run_bin(&[&m_str])?;
    assert_eq!(
        gen_out.status.code(),
        Some(i32::from(EXIT_OK)),
        "stderr: {}",
        String::from_utf8_lossy(&gen_out.stderr)
    );

    for rel in ["src/gen/cal.sn", "src/gen/pins.sn"] {
        let sn_file = tmp.path().join(rel);
        let text = fs::read_to_string(&sn_file).map_err(|e| format!("read {rel} failed: {e}"))?;
        assert!(text.contains("@no_trap"));
        assert!(!text.contains("! {Alloc}"));
        let out = Command::new(&srx_sn)
            .args(["check", &sn_file.to_string_lossy()])
            .output()
            .map_err(|e| format!("srx-sn check failed: {e}"))?;
        assert!(
            out.status.success(),
            "srx-sn check failed on {rel}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn cuj3_c11_c23_cpp23_and_wasm_parity() -> Result<(), String> {
    let Some(srx_sn) = locate_srx_sn() else {
        eprintln!("skipping cuj3_c11_c23_cpp23_and_wasm_parity: srx-sn binary not found");
        return Ok(());
    };
    let tmp = TempDir::new("cuj3")?;
    let manifest = tmp.path().join("sn.assets.toml");
    // 4,096 non-crypto deterministic bytes avoiding accidental AKIA/ASIA prefixes.
    let raw_bytes: Vec<u8> = (0usize..4096)
        .map(|i| ((i * 37 + 13) & 0xff) as u8)
        .collect();
    write_file(&tmp.path().join("assets/lut4k.bin"), &raw_bytes)?;
    write_file(
        &tmp.path().join("assets/tbl.csv"),
        b"id:U32,delta:I64,active:Bool,tag:[U8; 8]\n7,-42,true,alpha\n9,-9223372036854775808,false,\"omega\"\n",
    )?;
    write_file(
        &manifest,
        br#"[limits]
profile = "host-os-slab"
max_total_rodata_bytes = 65536

[[asset]]
name = "lut4k"
kind = "raw_bytes"
src = "assets/lut4k.bin"
out = "src/gen/lut4k.sn"
max_rodata_bytes = 4096

[[asset]]
name = "tbl"
kind = "csv"
src = "assets/tbl.csv"
out = "src/gen/tbl.sn"
max_rodata_bytes = 4096
"#,
    )?;

    let m_str = manifest.to_string_lossy().into_owned();
    let gen_out = run_bin(&[&m_str])?;
    assert_eq!(
        gen_out.status.code(),
        Some(i32::from(EXIT_OK)),
        "stderr: {}",
        String::from_utf8_lossy(&gen_out.stderr)
    );

    let lut_sn = fs::read_to_string(tmp.path().join("src/gen/lut4k.sn"))
        .map_err(|e| format!("read lut4k.sn failed: {e}"))?;
    let tbl_sn = fs::read_to_string(tmp.path().join("src/gen/tbl.sn"))
        .map_err(|e| format!("read tbl.sn failed: {e}"))?;
    let combined_path = tmp.path().join("asset_mod.sn");
    write_file(&combined_path, format!("{lut_sn}\n{tbl_sn}\n").as_bytes())?;

    let out_dir = tmp.path().join("out");
    let abi_dir = tmp.path().join("abi");
    fs::create_dir_all(&out_dir).map_err(|e| format!("mkdir out failed: {e}"))?;
    fs::create_dir_all(&abi_dir).map_err(|e| format!("mkdir abi failed: {e}"))?;

    let emit_c = Command::new(&srx_sn)
        .current_dir(tmp.path())
        .args([
            "emit-c11",
            "--out-dir",
            "out",
            "--abi-dir",
            "abi",
            "--contracts",
            "trap",
            "asset_mod.sn",
        ])
        .output()
        .map_err(|e| format!("emit-c11 failed: {e}"))?;
    assert!(
        emit_c.status.success(),
        "emit-c11 failed: {}",
        String::from_utf8_lossy(&emit_c.stderr)
    );

    let emit_w = Command::new(&srx_sn)
        .current_dir(tmp.path())
        .args([
            "emit-wasm",
            "--out-dir",
            "out",
            "--contracts",
            "trap",
            "asset_mod.sn",
        ])
        .output()
        .map_err(|e| format!("emit-wasm failed: {e}"))?;
    assert!(
        emit_w.status.success(),
        "emit-wasm failed: {}",
        String::from_utf8_lossy(&emit_w.stderr)
    );
    assert!(out_dir.join("asset_mod.wasm").is_file());

    if !tool_available("clang") || !tool_available("clang++") {
        eprintln!("skipping clang/clang++ link checks: compiler not found");
        return Ok(());
    }

    let driver_c = tmp.path().join("driver.c");
    write_file(
        &driver_c,
        br#"#include <stdint.h>
#include <stdio.h>
#include "asset_mod.h"

int main(void) {
    uint8_t b0 = sn_lut4k_byte(0u);
    uint8_t b4095 = sn_lut4k_byte(4095u);
    uint8_t boob = sn_lut4k_byte(4096u);
    srx_TblRow_t r0 = sn_tbl_row(0u);
    srx_TblRow_t r1 = sn_tbl_row(1u);
    srx_TblRow_t roob = sn_tbl_row(99u);
    if (b0 != 13u || b4095 != (uint8_t)((4095u * 37u + 13u) & 0xffu) || boob != 0u) return 11;
    if (r0.id != 7u || r0.delta != -42ll || r0.active != 1u || r0.tag.data[0] != 'a') return 12;
    if (r1.id != 9u || r1.delta != (-9223372036854775807ll - 1ll) || r1.active != 0u || r1.tag.data[0] != 'o') return 13;
    if (roob.id != r0.id || roob.delta != r0.delta) return 14;
    printf("%u:%u:%u:%u:%lld:%u:%lld\n", b0, b4095, boob, r0.id, (long long)r0.delta, r1.id, (long long)r1.delta);
    return 0;
}
"#,
    )?;

    let mut expected_stdout: Option<String> = None;
    for (label, cc, std_flag, obj_name, bin_name) in [
        ("c11", "clang", "-std=c11", "asset_c11.o", "drv_c11"),
        ("c23", "clang", "-std=c23", "asset_c23.o", "drv_c23"),
        (
            "cpp23",
            "clang++",
            "-std=c++23",
            "asset_cpp23.o",
            "drv_cpp23",
        ),
    ] {
        let mut comp = Command::new(cc);
        comp.current_dir(tmp.path());
        if cc == "clang++" {
            comp.args(["-x", "c++"]);
        }
        let comp_out = comp
            .args([
                std_flag,
                "-Iabi",
                "-c",
                "out/asset_mod.c",
                "-o",
                &format!("out/{obj_name}"),
            ])
            .output()
            .map_err(|e| format!("{cc} {std_flag} compile failed: {e}"))?;
        assert!(
            comp_out.status.success(),
            "{label} compile failed: {}",
            String::from_utf8_lossy(&comp_out.stderr)
        );

        let bin_file = format!("{bin_name}{}", std::env::consts::EXE_SUFFIX);
        let link_out = Command::new("clang")
            .current_dir(tmp.path())
            .args([
                "-std=c11",
                "-Iabi",
                "driver.c",
                &format!("out/{obj_name}"),
                "-o",
                &format!("out/{bin_file}"),
            ])
            .output()
            .map_err(|e| format!("{label} link failed: {e}"))?;
        assert!(
            link_out.status.success(),
            "{label} link failed: {}",
            String::from_utf8_lossy(&link_out.stderr)
        );

        let run_out = Command::new(out_dir.join(&bin_file))
            .output()
            .map_err(|e| format!("{label} exec failed: {e}"))?;
        assert!(
            run_out.status.success(),
            "{label} exited {:?}: {}",
            run_out.status.code(),
            String::from_utf8_lossy(&run_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&run_out.stdout).into_owned();
        if let Some(prev) = &expected_stdout {
            assert_eq!(&stdout, prev, "{label} stdout diverged from c11");
        } else {
            assert_eq!(stdout.trim(), "13:232:0:7:-42:9:-9223372036854775808");
            expected_stdout = Some(stdout);
        }
    }
    Ok(())
}

fn assert_rejected_no_gen(
    tmp: &TempDir,
    manifest_bytes: &[u8],
    expected_code: &str,
) -> Result<(), String> {
    let manifest = tmp.path().join("sn.assets.toml");
    write_file(&manifest, manifest_bytes)?;
    let out = run_bin(&[&manifest.to_string_lossy()])?;
    assert_eq!(
        out.status.code(),
        Some(i32::from(EXIT_ERROR)),
        "expected exit 3, got {:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(expected_code),
        "expected '{expected_code}' in stderr, got: {stderr}"
    );
    let gen_dir = tmp.path().join("src/gen");
    if gen_dir.exists() {
        let mut entries = fs::read_dir(&gen_dir).map_err(|e| format!("read_dir failed: {e}"))?;
        assert!(entries.next().is_none(), "expected zero files in src/gen/");
    }
    Ok(())
}

#[test]
fn cuj4_rejects_unsafe_paths_secrets_invalid_kinds_and_caps() -> Result<(), String> {
    // 1. Traversal '..'
    {
        let tmp = TempDir::new("cuj4-trav")?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "bad"
kind = "raw_bytes"
src = "../escape.bin"
out = "src/gen/bad.sn"
max_rodata_bytes = 64
"#,
            "ASSET_PATH_UNSAFE",
        )?;
    }

    // 2. Windows reserved name (assets/CON.bin)
    {
        let tmp = TempDir::new("cuj4-win")?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "con_asset"
kind = "raw_bytes"
src = "assets/CON.bin"
out = "src/gen/con_asset.sn"
max_rodata_bytes = 64
"#,
            "ASSET_PATH_UNSAFE",
        )?;
    }

    // 3. Symlink src (Unix)
    #[cfg(unix)]
    {
        let tmp = TempDir::new("cuj4-sym")?;
        let real = tmp.path().join("assets/real.bin");
        let link = tmp.path().join("assets/link.bin");
        write_file(&real, &[1, 2, 3, 4])?;
        std::os::unix::fs::symlink(&real, &link).map_err(|e| format!("symlink failed: {e}"))?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "sym_asset"
kind = "raw_bytes"
src = "assets/link.bin"
out = "src/gen/sym_asset.sn"
max_rodata_bytes = 64
"#,
            "ASSET_PATH_UNSAFE",
        )?;
    }

    // 4. Empty raw_bytes
    {
        let tmp = TempDir::new("cuj4-empty")?;
        write_file(&tmp.path().join("assets/empty.bin"), b"")?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "empty_lut"
kind = "raw_bytes"
src = "assets/empty.bin"
out = "src/gen/empty_lut.sn"
max_rodata_bytes = 64
"#,
            "ASSET_INVALID_SPEC",
        )?;
    }

    // 5. Secret<T> CSV column
    {
        let tmp = TempDir::new("cuj4-secret-col")?;
        write_file(&tmp.path().join("assets/keys.csv"), b"tok:Secret<U32>\n1\n")?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "keys_tbl"
kind = "csv"
src = "assets/keys.csv"
out = "src/gen/keys_tbl.sn"
max_rodata_bytes = 64
"#,
            "ASSET_SECRET_LEAK",
        )?;
    }

    // 6. K-INV-12 secret prefix -> exit 3 AND stderr omits secret payload
    {
        let tmp = TempDir::new("cuj4-kinv12")?;
        let canary = "ghp_CANARY_PAYLOAD_DO_NOT_LEAK_987654";
        write_file(
            &tmp.path().join("assets/leak.bin"),
            format!("token={canary}").as_bytes(),
        )?;
        let manifest = tmp.path().join("sn.assets.toml");
        write_file(
            &manifest,
            br#"[[asset]]
name = "leak_lut"
kind = "raw_bytes"
src = "assets/leak.bin"
out = "src/gen/leak_lut.sn"
max_rodata_bytes = 128
"#,
        )?;
        let out = run_bin(&[&manifest.to_string_lossy()])?;
        assert_eq!(out.status.code(), Some(i32::from(EXIT_ERROR)));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("ASSET_SECRET_LEAK"), "stderr: {stderr}");
        assert!(
            !stderr.contains(canary),
            "secret payload leaked in stderr: {stderr}"
        );
        assert!(!tmp.path().join("src/gen/leak_lut.sn").exists());
    }

    // 7. Unknown kind ("dfa")
    {
        let tmp = TempDir::new("cuj4-kind")?;
        write_file(&tmp.path().join("assets/a.dfa"), b"abc")?;
        assert_rejected_no_gen(
            &tmp,
            br#"[[asset]]
name = "dfa_tbl"
kind = "dfa"
src = "assets/a.dfa"
out = "src/gen/dfa_tbl.sn"
max_rodata_bytes = 64
"#,
            "ASSET_UNSUPPORTED_KIND",
        )?;
    }

    // 8. Cumulative .rodata overflow
    {
        let tmp = TempDir::new("cuj4-cap")?;
        write_file(&tmp.path().join("assets/a.bin"), &[0u8; 40])?;
        write_file(&tmp.path().join("assets/b.bin"), &[1u8; 40])?;
        assert_rejected_no_gen(
            &tmp,
            br#"[limits]
profile = "mcu-static-vault"
max_total_rodata_bytes = 64

[[asset]]
name = "part_a"
kind = "raw_bytes"
src = "assets/a.bin"
out = "src/gen/part_a.sn"
max_rodata_bytes = 64

[[asset]]
name = "part_b"
kind = "raw_bytes"
src = "assets/b.bin"
out = "src/gen/part_b.sn"
max_rodata_bytes = 64
"#,
            "ASSET_RODATA_CAP",
        )?;
    }

    Ok(())
}

#[test]
fn check_reports_missing_as_stale_and_symlink_output_as_path_unsafe() -> Result<(), String> {
    let tmp = TempDir::new("check-modes")?;
    let manifest = tmp.path().join("sn.assets.toml");
    write_file(&tmp.path().join("assets/lut.bin"), &[1, 2, 3, 4])?;
    write_file(
        &manifest,
        br#"[[asset]]
name = "lut"
kind = "raw_bytes"
src = "assets/lut.bin"
out = "src/gen/lut.sn"
max_rodata_bytes = 64
"#,
    )?;
    let m_str = manifest.to_string_lossy().into_owned();

    // Missing output must report EXIT_STALE with "Generated output is missing." on all OSes.
    let missing = run_bin(&["--check", &m_str])?;
    assert_eq!(missing.status.code(), Some(i32::from(EXIT_STALE)));
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_err.contains("ASSET_STALE_OUTPUT")
            && missing_err.contains("Generated output is missing."),
        "unexpected missing stderr: {missing_err}"
    );

    #[cfg(unix)]
    {
        let gen_dir = tmp.path().join("src/gen");
        fs::create_dir_all(&gen_dir).map_err(|e| format!("mkdir failed: {e}"))?;
        let outside = tmp.path().join("outside.sn");
        write_file(&outside, b"pub const X: U32 = 1\n")?;
        std::os::unix::fs::symlink(&outside, gen_dir.join("lut.sn"))
            .map_err(|e| format!("symlink failed: {e}"))?;
        let sym_chk = run_bin(&["--check", &m_str])?;
        assert_eq!(
            sym_chk.status.code(),
            Some(i32::from(EXIT_ERROR)),
            "symlink output must exit 3, stderr={}",
            String::from_utf8_lossy(&sym_chk.stderr)
        );
        let sym_err = String::from_utf8_lossy(&sym_chk.stderr);
        assert!(
            sym_err.contains("ASSET_PATH_UNSAFE"),
            "unexpected symlink stderr: {sym_err}"
        );
    }
    Ok(())
}

#[test]
fn multi_asset_preflight_is_atomic_and_oversized_check_is_stale() -> Result<(), String> {
    let tmp = TempDir::new("preflight-atomic")?;
    let manifest = tmp.path().join("sn.assets.toml");
    write_file(&tmp.path().join("assets/a.bin"), &[1, 2, 3, 4])?;
    write_file(&tmp.path().join("assets/b.bin"), &[5, 6, 7, 8])?;
    write_file(
        &manifest,
        br#"[[asset]]
name = "alpha"
kind = "raw_bytes"
src = "assets/a.bin"
out = "src/gen/alpha.sn"
max_rodata_bytes = 64

[[asset]]
name = "beta"
kind = "raw_bytes"
src = "assets/b.bin"
out = "src/gen/beta.sn"
max_rodata_bytes = 64
"#,
    )?;

    // Place a directory at the second asset's output path; first asset must NOT be written.
    let beta_dir = tmp.path().join("src/gen/beta.sn");
    fs::create_dir_all(&beta_dir).map_err(|e| format!("mkdir failed: {e}"))?;
    let m_str = manifest.to_string_lossy().into_owned();
    let bad = run_bin(&[&m_str])?;
    assert_eq!(bad.status.code(), Some(i32::from(EXIT_ERROR)));
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("ASSET_PATH_UNSAFE"),
        "stderr: {}",
        String::from_utf8_lossy(&bad.stderr)
    );
    assert!(
        !tmp.path().join("src/gen/alpha.sn").exists(),
        "earlier asset must not be written when a later output target is unsafe"
    );

    // Clean directory, generate normally, then bloat output beyond expected bytes -> EXIT_STALE.
    fs::remove_dir(&beta_dir).map_err(|e| format!("rmdir failed: {e}"))?;
    let ok = run_bin(&[&m_str])?;
    assert_eq!(ok.status.code(), Some(i32::from(EXIT_OK)));

    let bloated = "x".repeat(2 * 1024 * 1024);
    write_file(&tmp.path().join("src/gen/alpha.sn"), bloated.as_bytes())?;
    let stale = run_bin(&["--check", &m_str])?;
    assert_eq!(stale.status.code(), Some(i32::from(EXIT_STALE)));
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("ASSET_STALE_OUTPUT"),
        "stderr: {}",
        String::from_utf8_lossy(&stale.stderr)
    );
    Ok(())
}
