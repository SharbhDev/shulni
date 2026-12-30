//! Phase 3 host-mediated `WIT` isolation fixture for Shulni and pinned Blood-model `wasm32` guests.

use srx_sn::check_source;
use srx_sn::wasm::{self, HostPreset, WasmOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BLOOD_PIN_SHA: &str = "5b22354522fbf5e11ea254f064f26bdf06eeab5a";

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
            "shulni-wasm-blood-wit-{tag}-{}-{nanos}",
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

fn has_node() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn js_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn read_uleb128(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let Some(&b) = bytes.get(*pos) else {
            return Err("unexpected EOF while decoding uleb128".to_owned());
        };
        *pos += 1;
        result |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err("uleb128 overflow".to_owned());
        }
    }
}

fn parse_wasm_memory_limits(bytes: &[u8]) -> Result<(u8, u64, u64), String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4..8] != [1, 0, 0, 0] {
        return Err("invalid wasm header".to_owned());
    }
    let mut pos = 8usize;
    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        let sec_len = usize::try_from(read_uleb128(bytes, &mut pos)?)
            .map_err(|_| "section length overflow".to_owned())?;
        let sec_end = pos
            .checked_add(sec_len)
            .ok_or_else(|| "section end overflow".to_owned())?;
        if sec_end > bytes.len() {
            return Err("truncated wasm section".to_owned());
        }
        if sec_id == 5 {
            let count = read_uleb128(bytes, &mut pos)?;
            if count != 1 {
                return Err(format!("expected 1 memory entry, got {count}"));
            }
            let flags = *bytes
                .get(pos)
                .ok_or_else(|| "missing memory flags".to_owned())?;
            pos += 1;
            let min = read_uleb128(bytes, &mut pos)?;
            let max = if flags & 0x01 != 0 {
                read_uleb128(bytes, &mut pos)?
            } else {
                0
            };
            return Ok((flags, min, max));
        }
        pos = sec_end;
    }
    Err("wasm module missing Section 5 (Memory)".to_owned())
}

#[test]
fn phase3_wasm_host_preset_memory_caps_and_cli() -> Result<(), String> {
    let src = "pub fn ping(x: U32) -> U32 ! {} { x + 1 }\n";
    let ir = check_source("preset_probe.sn", src).map_err(|e| format!("{e:?}"))?;

    let sbc = wasm::emit_wasm_with_options(
        &ir,
        "preset_probe",
        WasmOptions {
            host_preset: HostPreset::SbcTight,
            ..WasmOptions::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let desk = wasm::emit_wasm_with_options(
        &ir,
        "preset_probe",
        WasmOptions {
            host_preset: HostPreset::DesktopCli,
            ..WasmOptions::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;

    assert_eq!(parse_wasm_memory_limits(&sbc.wasm_bytes)?, (1, 16, 128));
    assert_eq!(parse_wasm_memory_limits(&desk.wasm_bytes)?, (1, 16, 256));
    assert!(sbc.source_map_yaml.contains("host_preset: \"sbc-tight\""));
    assert!(sbc.source_map_yaml.contains("max_mem_pages: 128"));
    assert!(
        desk.source_map_yaml
            .contains("host_preset: \"desktop-cli\"")
    );
    assert!(desk.source_map_yaml.contains("max_mem_pages: 256"));

    assert_eq!(HostPreset::SbcTight.max_realloc_bytes(), 65_536);
    assert_eq!(HostPreset::SbcTight.chunk_stream_bytes(), 65_536);
    assert_eq!(HostPreset::SbcTight.fuel_budget(), 1_000_000);
    assert_eq!(HostPreset::SbcTight.pqc_rate_limit_per_sec(), 64);
    assert_eq!(HostPreset::DesktopCli.max_realloc_bytes(), 1_048_576);
    assert_eq!(HostPreset::DesktopCli.chunk_stream_bytes(), 262_144);
    assert_eq!(HostPreset::DesktopCli.fuel_budget(), 20_000_000);
    assert_eq!(HostPreset::DesktopCli.pqc_rate_limit_per_sec(), 512);

    let tmp = TempDir::new("cli")?;
    let probe = tmp.path.join("probe.sn");
    let out_dir = tmp.path.join("out");
    fs::write(&probe, src).map_err(|e| e.to_string())?;
    let bin = env!("CARGO_BIN_EXE_srx-sn");

    let ok = Command::new(bin)
        .args(["emit-wasm", "--preset", "sbc-tight", "--out-dir"])
        .arg(&out_dir)
        .arg(&probe)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let emitted = fs::read(out_dir.join("probe.wasm")).map_err(|e| e.to_string())?;
    assert_eq!(parse_wasm_memory_limits(&emitted)?, (1, 16, 128));

    let pkg_out = tmp.path.join("pkg_out");
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| "missing repo root".to_owned())?;
    let pkg_ok = Command::new(bin)
        .args([
            "pkg-emit-wasm",
            "--locked",
            "--preset=sbc-tight",
            "--out-dir",
        ])
        .arg(&pkg_out)
        .arg(repo_root.join("stdlib/sn-base/sn.toml"))
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        pkg_ok.status.success(),
        "{}",
        String::from_utf8_lossy(&pkg_ok.stderr)
    );
    let pkg_wasm = fs::read(pkg_out.join("sn_base.wasm")).map_err(|e| e.to_string())?;
    assert_eq!(parse_wasm_memory_limits(&pkg_wasm)?, (1, 16, 128));

    let bad = Command::new(bin)
        .args(["emit-wasm", "--preset", "invalid", "--out-dir"])
        .arg(&out_dir)
        .arg(&probe)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(bad.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("sbc-tight"));
    Ok(())
}

#[test]
fn phase3_wit_host_mediated_shulni_and_blood_guest_isolation() -> Result<(), String> {
    let shulni_src = "\
@allow_secret
extern fn pqc_seal_handle(h: Secret<Bytes>) -> U64 ! {PqcKem}
extern fn host_recv_chunk(chunk_idx: U32, len: U32) -> U64 ! {Io}
pub fn seal_msg(h: Secret<Bytes>) -> U64 ! {PqcKem} {
    pqc_seal_handle(h)
}
pub fn send_chunk(chunk_idx: U32, len: U32) -> U64 ! {Io} {
    host_recv_chunk(chunk_idx, len)
}
";
    // Models an untrusted guest pinned to anomalyco/blood commit 5b223545...
    let blood_src = "\
@allow_secret
extern fn pqc_seal_handle(h: Secret<Bytes>) -> U64 ! {PqcKem}
pub fn try_forge(forged: Secret<Bytes>) -> U64 ! {PqcKem} {
    pqc_seal_handle(forged)
}
pub fn blood_tag(x: U32) -> U32 ! {} {
    x ^ 0x5B223545
}
";

    let shulni_ir = check_source("shulni_guest.sn", shulni_src).map_err(|e| format!("{e:?}"))?;
    let blood_ir = check_source("blood_guest.sn", blood_src).map_err(|e| format!("{e:?}"))?;
    let shulni_art = wasm::emit_wasm_with_options(
        &shulni_ir,
        "shulni_guest",
        WasmOptions {
            host_preset: HostPreset::SbcTight,
            ..WasmOptions::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let blood_art = wasm::emit_wasm_with_options(
        &blood_ir,
        "blood_guest",
        WasmOptions {
            host_preset: HostPreset::DesktopCli,
            ..WasmOptions::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;

    assert!(shulni_art.wit_source.contains("srx:pqc-kem/ops@0.3.0"));
    assert!(shulni_art.wit_source.contains("wasi:io/streams@0.3.0"));
    assert!(!shulni_art.wit_source.contains("wasi:cli/environment"));
    assert!(blood_art.wit_source.contains("srx:pqc-kem/ops@0.3.0"));
    assert!(!blood_art.wit_source.contains("wasi:io/streams"));
    assert!(BLOOD_PIN_SHA.starts_with("5b223545"));

    if !has_node() {
        return Ok(());
    }

    let tmp = TempDir::new("wit")?;
    wasm::write_wasm_artifacts(&shulni_art, &tmp.path, "shulni_guest")?;
    wasm::write_wasm_artifacts(&blood_art, &tmp.path, "blood_guest")?;
    let shulni_wasm = tmp.path.join("shulni_guest.wasm");
    let blood_wasm = tmp.path.join("blood_guest.wasm");

    let js = format!(
        r#"const fs = require('fs');
const assert = require('assert');
const sbcMaxPages = {sbc_max_pages};
const sbcChunkBytes = {sbc_chunk_bytes};
const sbcRateLimit = {sbc_rate_limit};
const deskMaxPages = {desk_max_pages};

const shulniBytes = fs.readFileSync('{shulni_path}');
const bloodBytes = fs.readFileSync('{blood_path}');
assert(WebAssembly.validate(shulniBytes), 'shulni_guest.wasm invalid');
assert(WebAssembly.validate(bloodBytes), 'blood_guest.wasm invalid');

const secretPlaintext = Buffer.from('SHULNI_SECRET_KEY_MATERIAL_99999');
const shulniHandles = new Map();
const bloodHandles = new Map();
const SHULNI_OPAQUE_HANDLE = 0x1001n;
shulniHandles.set(SHULNI_OPAQUE_HANDLE, secretPlaintext);

const chunkLog = [];
let shulniPqcCalls = 0;

function makePqcImport(table, isSbc) {{
  return {{
    pqc_seal_handle(handleBig) {{
      if (isSbc) {{
        shulniPqcCalls += 1;
        if (shulniPqcCalls > sbcRateLimit) {{
          throw new Error('RATE_LIMITED');
        }}
      }}
      if (!table.has(handleBig)) {{
        throw new Error('FORGED_HANDLE');
      }}
      const buf = table.get(handleBig);
      let tag = 0xCBF29CE484222325n;
      for (const b of buf) {{
        tag = BigInt.asUintN(64, (tag ^ BigInt(b)) * 0x100000001B3n);
      }}
      return tag;
    }}
  }};
}}

const shulniInst = new WebAssembly.Instance(new WebAssembly.Module(shulniBytes), {{
  'srx:pqc-kem/ops@0.3.0': makePqcImport(shulniHandles, true),
  'wasi:io/streams@0.3.0': {{
    host_recv_chunk(chunkIdx, len) {{
      assert(len <= sbcChunkBytes, 'chunk exceeds cabi_realloc cap');
      chunkLog.push([chunkIdx, len]);
      return BigInt(len);
    }}
  }}
}});

const bloodInst = new WebAssembly.Instance(new WebAssembly.Module(bloodBytes), {{
  'srx:pqc-kem/ops@0.3.0': makePqcImport(bloodHandles, false)
}});

// (a) Separate linear memories: writes in blood memory are invisible in shulni memory.
const shulniMem = new Uint8Array(shulniInst.exports.memory.buffer);
const bloodMem = new Uint8Array(bloodInst.exports.memory.buffer);
assert.notStrictEqual(shulniInst.exports.memory.buffer, bloodInst.exports.memory.buffer);
const marker = Buffer.from('BLOOD_MARKER_DEADBEEF');
bloodMem.set(marker, 2048);
assert.strictEqual(Buffer.from(shulniMem).indexOf(marker), -1, 'shared memory leak');

// (b) Host-mediated chunked streaming for payload > 64 KiB realloc cap.
const payloadLen = 150000;
let copied = 0n;
for (let off = 0, idx = 0; off < payloadLen; off += sbcChunkBytes, idx += 1) {{
  const len = Math.min(sbcChunkBytes, payloadLen - off);
  copied += shulniInst.exports.send_chunk(idx, len);
}}
assert.strictEqual(copied, BigInt(payloadLen));
assert.strictEqual(chunkLog.length, 3);

// (c) Per-instance opaque PQC handles; zero plaintext secret bytes in either guest memory.
const tag = shulniInst.exports.seal_msg(SHULNI_OPAQUE_HANDLE);
assert.notStrictEqual(tag, 0n);
assert.throws(() => bloodInst.exports.try_forge(SHULNI_OPAQUE_HANDLE), /FORGED_HANDLE/);
assert.strictEqual(Buffer.from(shulniMem).indexOf(secretPlaintext), -1);
assert.strictEqual(Buffer.from(bloodMem).indexOf(secretPlaintext), -1);
assert.strictEqual(bloodInst.exports.blood_tag(0x5B223545) >>> 0, 0);

// (d) Host PQC rate limiting trips after SbcTight limit (64).
for (let i = 1; i < sbcRateLimit; i += 1) {{
  assert.strictEqual(shulniInst.exports.seal_msg(SHULNI_OPAQUE_HANDLE), tag);
}}
assert.throws(() => shulniInst.exports.seal_msg(SHULNI_OPAQUE_HANDLE), /RATE_LIMITED/);

// (e) Memory caps: sbc-tight caps at 128 pages; desktop-cli allows growing to 256 pages.
shulniInst.exports.memory.grow(sbcMaxPages - 16);
assert.throws(() => shulniInst.exports.memory.grow(1), RangeError);
bloodInst.exports.memory.grow(113); // 16 + 113 = 129 > sbc-tight max
bloodInst.exports.memory.grow(deskMaxPages - 129); // reaches 256
assert.throws(() => bloodInst.exports.memory.grow(1), RangeError);
"#,
        sbc_max_pages = HostPreset::SbcTight.max_mem_pages(),
        sbc_chunk_bytes = HostPreset::SbcTight.chunk_stream_bytes(),
        sbc_rate_limit = HostPreset::SbcTight.pqc_rate_limit_per_sec(),
        desk_max_pages = HostPreset::DesktopCli.max_mem_pages(),
        shulni_path = js_path(&shulni_wasm),
        blood_path = js_path(&blood_wasm),
    );

    let out = Command::new("node")
        .args(["-e", &js])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        out.status.success(),
        "node host-mediated WIT test failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}
