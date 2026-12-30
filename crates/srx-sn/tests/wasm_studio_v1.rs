//! End-to-end tests for zero-import `studio_v1` linear-memory WASM emission (`ADR-0009`).

use srx_sn::wasm::WasmOptions;
use srx_sn::{check_source, dce, pkg, wasm};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const STUDIO_WASM_RAW_BUDGET_BYTES: usize = 262_144;

fn read_uleb128(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let b = *bytes.get(*pos).ok_or("truncated LEB128")?;
        *pos += 1;
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err("overlong LEB128".to_owned())
}

fn parse_exports_and_imports(bytes: &[u8]) -> Result<(usize, BTreeMap<String, u8>), String> {
    if bytes.len() < 8 || &bytes[..8] != b"\0asm\x01\0\0\0" {
        return Err("bad wasm magic".to_owned());
    }
    let mut pos = 8usize;
    let mut import_count = 0usize;
    let mut exports = BTreeMap::new();
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let len = read_uleb128(bytes, &mut pos)? as usize;
        let end = pos + len;
        if id == 2 {
            let mut sp = pos;
            import_count = read_uleb128(bytes, &mut sp)? as usize;
        } else if id == 7 {
            let mut sp = pos;
            let count = read_uleb128(bytes, &mut sp)? as usize;
            for _ in 0..count {
                let nlen = read_uleb128(bytes, &mut sp)? as usize;
                let name = std::str::from_utf8(&bytes[sp..sp + nlen])
                    .map_err(|e| e.to_string())?
                    .to_owned();
                sp += nlen;
                let kind = bytes[sp];
                sp += 1;
                let _idx = read_uleb128(bytes, &mut sp)?;
                exports.insert(name, kind);
            }
        }
        pos = end;
    }
    Ok((import_count, exports))
}

#[test]
fn studio_v1_rejects_invalid_headers_and_conflicting_eval_v1() -> Result<(), String> {
    let valid_min = r#"
pub struct Buf { bytes: [U8; 16], len: U32 }
pub fn studio_run_compile(a: &Buf, in_len: U32, out_mode: U32, b: &mut Buf, c: &mut Buf, d: &mut Buf, e: &mut Buf) -> U32 ! {} {
    0
}
"#;
    let ir_min = check_source("min.sn", valid_min).map_err(|e| format!("{e:?}"))?;
    let conflict_opts = WasmOptions {
        emit_eval_v1: true,
        emit_studio_v1: true,
        ..WasmOptions::default()
    };
    assert!(wasm::emit_wasm_with_options(&ir_min, "min", conflict_opts).is_err());

    let studio_opts = WasmOptions {
        emit_studio_v1: true,
        ..WasmOptions::default()
    };

    let missing_src = "pub fn other() -> U32 ! {} { 1 }\n";
    let ir_missing = check_source("missing.sn", missing_src).map_err(|e| format!("{e:?}"))?;
    assert!(wasm::emit_wasm_with_options(&ir_missing, "missing", studio_opts).is_err());

    let import_src = r#"
extern fn host_ping() -> U32 ! { Entropy }
pub struct Buf { bytes: [U8; 16], len: U32 }
pub fn studio_run_compile(a: &Buf, in_len: U32, out_mode: U32, b: &mut Buf, c: &mut Buf, d: &mut Buf, e: &mut Buf) -> U32 ! { Entropy } {
    host_ping()
}
"#;
    let ir_imp = check_source("imp.sn", import_src).map_err(|e| format!("{e:?}"))?;
    assert!(wasm::emit_wasm_with_options(&ir_imp, "imp", studio_opts).is_err());

    let bad_sig_src = "pub fn studio_run_compile(x: U32) -> U32 ! {} { x }\n";
    let ir_sig = check_source("sig.sn", bad_sig_src).map_err(|e| format!("{e:?}"))?;
    assert!(wasm::emit_wasm_with_options(&ir_sig, "sig", studio_opts).is_err());

    Ok(())
}

#[test]
fn studio_v1_compiles_all_studio_presets_modes_and_rejects_hostile_inputs() -> Result<(), String> {
    let manifest =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../compiler/studio-wasm/sn.toml");
    let (loaded, ir) =
        pkg::check_package_with_profile(&manifest, srx_sn::ir::TargetProfile::default())
            .map_err(|e| format!("pkg check failed: {e:?}"))?;
    let lock_path = loaded.root_dir.join("sn.lock");
    let lock_raw = fs::read_to_string(&lock_path).map_err(|e| e.to_string())?;
    pkg::verify_lockfile(&lock_raw, &loaded.lock)?;

    let pruned = dce::prune_unreachable_from_roots(&ir, &["studio_run_compile".to_owned()])
        .map_err(|e| format!("DCE failed: {e:?}"))?;
    let opts = WasmOptions {
        emit_studio_v1: true,
        ..WasmOptions::default()
    };
    let art = wasm::emit_wasm_with_options(&pruned, "sn_studio_wasm", opts)
        .map_err(|e| format!("emit studio_v1 failed: {e:?}"))?;

    assert!(
        art.wasm_bytes.len() <= STUDIO_WASM_RAW_BUDGET_BYTES,
        "studio_v1 wasm {} B exceeds {} B budget",
        art.wasm_bytes.len(),
        STUDIO_WASM_RAW_BUDGET_BYTES
    );
    wasm::validate_wasm_allowlist(&art.wasm_bytes).map_err(|e| format!("{e:?}"))?;

    let (import_count, exports) = parse_exports_and_imports(&art.wasm_bytes)?;
    assert_eq!(import_count, 0, "studio_v1 must have zero imports");
    assert_eq!(exports.len(), 9, "expected memory + 8 studio_* exports");
    assert_eq!(exports.get("memory").copied(), Some(0x02));
    for name in [
        "studio_init",
        "studio_in_ptr",
        "studio_in_cap",
        "studio_compile",
        "studio_out_ptr",
        "studio_out_len",
        "studio_status_ptr",
        "studio_status_len",
    ] {
        assert_eq!(
            exports.get(name).copied(),
            Some(0x00),
            "missing func export {name}"
        );
    }

    if Command::new("node").arg("--version").output().is_err() {
        return Ok(());
    }

    let tmp_dir = std::env::temp_dir().join(format!("srx-sn-studio-v1-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let wasm_path = tmp_dir.join("sn_studio_wasm.wasm");
    fs::write(&wasm_path, &art.wasm_bytes).map_err(|e| e.to_string())?;
    let wasm_json = wasm_path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");

    let js = format!(
        r#"
const fs = require('fs');
const assert = (cond, msg) => {{ if (!cond) {{ console.error('FAIL:', msg); process.exit(1); }} }};
const bytes = fs.readFileSync("{wasm_json}");
assert(WebAssembly.validate(bytes), 'WebAssembly.validate');
const mod = new WebAssembly.Module(bytes);
assert(WebAssembly.Module.imports(mod).length === 0, 'zero imports');
assert(WebAssembly.Module.exports(mod).length === 9, 'exact 9 exports');
const inst = new WebAssembly.Instance(mod, {{}});
const ex = inst.exports;
assert(ex.studio_init() === 1, 'studio_init');
const te = new TextEncoder(), td = new TextDecoder();
const runBytes = (raw, inLen, mode) => {{
  const ip = ex.studio_in_ptr(), cap = ex.studio_in_cap();
  assert(ip > 0 && cap >= 4096, 'in buffer');
  if (raw.length > 0) new Uint8Array(ex.memory.buffer, ip, cap).set(raw.subarray(0, cap), 0);
  const rc = ex.studio_compile(inLen, mode);
  const op = ex.studio_out_ptr(), ol = ex.studio_out_len();
  const sp = ex.studio_status_ptr(), sl = ex.studio_status_len();
  const out = td.decode(new Uint8Array(ex.memory.buffer, op, ol));
  const st = td.decode(new Uint8Array(ex.memory.buffer, sp, sl));
  return {{ rc, out, st }};
}};
const run = (src, mode) => {{
  const b = te.encode(src);
  return runBytes(b, b.length, mode);
}};
const presets = [
  "pub fn add_pair(a: I64, b: I64) -> I64 ! {{}} {{\n    a + b\n}}\n",
  "extern fn log_tick(v: I64) -> I64 ! {{ Io }};\n\npub fn step(v: I64) -> I64 ! {{ Io }} {{\n    log_tick(v)\n}}\n",
  "extern fn log_tick(v: I64) -> I64 ! {{ Io }};\n\npub fn leaky(v: I64) -> I64 ! {{}} {{\n    log_tick(v)\n}}\n",
  "@crypto_leaf\npub fn kem_step() -> U64 ! {{}} {{\n    0\n}}\n",
  "@no_trap\npub fn safe_div(n: U64, d: U64) -> U64 ! {{}} requires d > 0 else 0 {{\n    n / d\n}}\n",
  "@no_trap\npub fn raw_div(n: U64, d: U64) -> U64 ! {{}} {{\n    n / d\n}}\n",
  "@no_trap\npub fn safe_step(x: U64) -> U64 ! {{}} requires x < 10 else 0 ensures result > 0 {{\n    x + 1\n}}\n",
  "pub fn bump(x: U64) -> U64 ! {{}} {{\n    let mut y: U64 = x;\n    y\n}}\n",
];
for (const idx of [0, 1, 4, 6]) {{
  const r = run(presets[idx], 0);
  assert(r.rc === 1, 'preset ' + idx + ' rc=' + r.rc + ' st=' + r.st);
  assert(r.out.includes('#include <stdint.h>'), 'preset ' + idx + ' missing C11 header');
  assert(r.st.startsWith('OK - fns:'), 'preset ' + idx + ' bad status: ' + r.st);
}}
const p2 = run(presets[2], 0);
assert(p2.rc === 2 && p2.out.includes('EFF_LEAK') && p2.st.includes('EFF_LEAK'), 'p2: ' + JSON.stringify(p2));
const p3 = run(presets[3], 0);
assert(p3.rc === 2 && p3.out.includes('C11_NO_CRYPTO') && p3.st.includes('C11_NO_CRYPTO'), 'p3: ' + JSON.stringify(p3));
const p5 = run(presets[5], 0);
assert(p5.rc === 2 && p5.out.includes('SN_NO_TRAP_VIOLATION') && p5.st.includes('SN_NO_TRAP_VIOLATION'), 'p5: ' + JSON.stringify(p5));
const p7m0 = run(presets[7], 0);
assert(p7m0.rc === 2, 'p7 mode 0 rc=' + p7m0.rc);

const m1 = run(presets[0], 1);
assert(m1.rc === 1 && m1.out.includes('#ifndef SRX_STUDIO_ABI_H') && m1.out.includes('sn_add_pair'), 'm1: ' + JSON.stringify(m1));
const m2 = run(presets[0], 2);
assert(m2.rc === 1 && m2.out.includes('schema_version: 3') && m2.out.includes('c11_digest_m61:'), 'm2: ' + JSON.stringify(m2));
const m3 = run(presets[0], 3);
assert(m3.rc === 1 && m3.out.includes('"schema":"studio_v1"') && m3.out.includes('"digest_m61":'), 'm3: ' + JSON.stringify(m3));
const m4 = run(presets[7], 4);
assert(m4.rc === 1 && m4.out.includes('SN_MECH_LET_MUT') && m4.st.startsWith('FIX PLAN'), 'm4: ' + JSON.stringify(m4));
const m5 = run(presets[7], 5);
assert(m5.rc === 1 && m5.out.includes('let y: U64 = x;') && m5.st.startsWith('FIXED - applied:1'), 'm5: ' + JSON.stringify(m5));

assert(run(presets[0], 99).rc === 0, 'mode 99');
assert(runBytes(new Uint8Array([97]), ex.studio_in_cap() + 1, 0).rc === 0, 'in_len overflow');
assert(runBytes(new Uint8Array([0xFF, 0xFE]), 2, 0).rc === 0, 'invalid utf8');
for (const bad of ["\0", "\u202E", "\x1b", "\u200B"]) {{
  const r = run("pub fn f() -> U64 ! {{}} {{ /* " + bad + " */ 0 }}\n", 0);
  assert(r.rc === 0, 'hostile scalar ' + JSON.stringify(bad) + ' got ' + r.rc);
}}
console.log('PASS');
"#
    );

    let out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| format!("spawn node: {e}"))?;
    let _ = fs::remove_dir_all(&tmp_dir);
    assert!(
        out.status.success(),
        "Node studio_v1 failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}
