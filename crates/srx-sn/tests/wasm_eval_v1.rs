//! Contract tests for zero-import `srx_eval_v1` MVP WebAssembly emission (`ADR-0040`).

use srx_sn::catalog::DIAG_WASM_EVAL_V1;
use srx_sn::check_source;
use srx_sn::wasm::{self, WasmOptions};
use std::collections::BTreeMap;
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
            "shulni-wasm-eval-v1-{tag}-{}-{nanos}",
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
    }
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    let len = usize::try_from(read_uleb128(bytes, pos)?).map_err(|e| e.to_string())?;
    let end = pos.checked_add(len).ok_or("string length overflow")?;
    let slice = bytes.get(*pos..end).ok_or("truncated string")?;
    *pos = end;
    String::from_utf8(slice.to_vec()).map_err(|e| e.to_string())
}

type WasmSummary = (
    Vec<(Vec<u8>, Vec<u8>)>,
    usize,
    u32,
    BTreeMap<String, (u8, u32)>,
);

fn inspect_wasm(bytes: &[u8]) -> Result<WasmSummary, String> {
    if bytes.len() < 8 || bytes[..8] != [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00] {
        return Err("bad wasm magic/version".to_owned());
    }
    let mut pos = 8usize;
    let mut types = Vec::new();
    let mut import_count = 0usize;
    let mut func_types = Vec::new();
    let mut global_count = 0u32;
    let mut exports = BTreeMap::new();

    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        let sec_len = usize::try_from(read_uleb128(bytes, &mut pos)?).map_err(|e| e.to_string())?;
        let sec_end = pos.checked_add(sec_len).ok_or("section overflow")?;
        let mut s = pos;
        match sec_id {
            1 => {
                let n = read_uleb128(bytes, &mut s)?;
                for _ in 0..n {
                    if bytes[s] != 0x60 {
                        return Err("non-func type".to_owned());
                    }
                    s += 1;
                    let np =
                        usize::try_from(read_uleb128(bytes, &mut s)?).map_err(|e| e.to_string())?;
                    let params = bytes[s..s + np].to_vec();
                    s += np;
                    let nr =
                        usize::try_from(read_uleb128(bytes, &mut s)?).map_err(|e| e.to_string())?;
                    let results = bytes[s..s + nr].to_vec();
                    s += nr;
                    types.push((params, results));
                }
            }
            2 => {
                import_count =
                    usize::try_from(read_uleb128(bytes, &mut s)?).map_err(|e| e.to_string())?;
            }
            3 => {
                let n = read_uleb128(bytes, &mut s)?;
                for _ in 0..n {
                    func_types.push(read_uleb128(bytes, &mut s)? as usize);
                }
            }
            6 => {
                global_count =
                    u32::try_from(read_uleb128(bytes, &mut s)?).map_err(|e| e.to_string())?;
            }
            7 => {
                let n = read_uleb128(bytes, &mut s)?;
                for _ in 0..n {
                    let name = read_str(bytes, &mut s)?;
                    let kind = bytes[s];
                    s += 1;
                    let idx =
                        u32::try_from(read_uleb128(bytes, &mut s)?).map_err(|e| e.to_string())?;
                    exports.insert(name, (kind, idx));
                }
            }
            _ => {}
        }
        pos = sec_end;
    }

    let resolved_types = func_types.into_iter().map(|ti| types[ti].clone()).collect();
    Ok((resolved_types, import_count, global_count, exports))
}

#[test]
fn emit_wasm_eval_v1_produces_zero_import_mvp_with_cabi_realloc() -> Result<(), String> {
    let src = "\
pub fn eval_check(ptr: I32, len: I32) -> I32 ! {} {
    if len == 0 {
        return 1;
    }
    if ptr < 0 {
        return 2;
    }
    return 0;
}
";
    let ir = check_source("eval_ok.sn", src).map_err(|e| format!("{e:?}"))?;
    let art = wasm::emit_wasm_eval_v1(&ir, "eval_ok", WasmOptions::default())
        .map_err(|e| format!("{e:?}"))?;

    let (fn_sigs, imports, globals, exports) = inspect_wasm(&art.wasm_bytes)?;
    assert_eq!(imports, 0, "srx_eval_v1 must have zero imports");
    assert_eq!(globals, 3, "srx_eval_v1 must emit 3 mutable i32 globals");
    assert_eq!(exports.get("memory"), Some(&(0x02, 0)));

    let &(eval_kind, eval_idx) = exports.get("eval_check").ok_or("missing eval_check")?;
    assert_eq!(eval_kind, 0x00);
    assert_eq!(fn_sigs[eval_idx as usize], (vec![0x7F, 0x7F], vec![0x7F]));

    let &(realloc_kind, realloc_idx) = exports.get("cabi_realloc").ok_or("missing cabi_realloc")?;
    assert_eq!(realloc_kind, 0x00);
    assert_eq!(
        fn_sigs[realloc_idx as usize],
        (vec![0x7F, 0x7F, 0x7F, 0x7F], vec![0x7F])
    );
    Ok(())
}

#[test]
fn emit_wasm_eval_v1_rejects_imports_missing_and_wrong_sig() -> Result<(), String> {
    let with_import = "\
extern fn host_ping(x: I32) -> I32 ! {Io}
pub fn eval_check(ptr: I32, len: I32) -> I32 ! {Io} {
    return host_ping(ptr + len);
}
";
    let ir_imp = check_source("imp.sn", with_import).map_err(|e| format!("{e:?}"))?;
    let Err(errs_imp) = wasm::emit_wasm_eval_v1(&ir_imp, "imp", WasmOptions::default()) else {
        return Err("expected import rejection".to_owned());
    };
    assert!(errs_imp.iter().any(|d| d.code == DIAG_WASM_EVAL_V1));

    let missing = "\
pub fn helper(ptr: I32, len: I32) -> I32 ! {} {
    return ptr + len;
}
";
    let ir_miss = check_source("miss.sn", missing).map_err(|e| format!("{e:?}"))?;
    let Err(errs_miss) = wasm::emit_wasm_eval_v1(&ir_miss, "miss", WasmOptions::default()) else {
        return Err("expected missing eval_check rejection".to_owned());
    };
    assert!(errs_miss.iter().any(|d| d.code == DIAG_WASM_EVAL_V1));

    let wrong_sig = "\
pub fn eval_check(x: I64) -> I64 ! {} {
    return x;
}
";
    let ir_sig = check_source("sig.sn", wrong_sig).map_err(|e| format!("{e:?}"))?;
    let Err(errs_sig) = wasm::emit_wasm_eval_v1(&ir_sig, "sig", WasmOptions::default()) else {
        return Err("expected signature mismatch rejection".to_owned());
    };
    assert!(errs_sig.iter().any(|d| d.code == DIAG_WASM_EVAL_V1));
    Ok(())
}

#[test]
fn cli_emit_wasm_eval_v1_writes_wasm_artifact() -> Result<(), String> {
    let tmp = TempDir::new("cli")?;
    let sn_path = tmp.path.join("cli_eval.sn");
    let out_dir = tmp.path.join("out");
    fs::write(
        &sn_path,
        "pub fn eval_check(ptr: I32, len: I32) -> I32 ! {} {\n    if len == 0 { return 1; }\n    return 0;\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let bin = env!("CARGO_BIN_EXE_srx-sn");
    let status = Command::new(bin)
        .args([
            "emit-wasm",
            "--eval-v1",
            "--out-dir",
            &out_dir.to_string_lossy(),
            &sn_path.to_string_lossy(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        status.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&status.stderr)
    );
    let wasm_path = out_dir.join("cli_eval.wasm");
    let bytes = fs::read(&wasm_path).map_err(|e| e.to_string())?;
    let (_, imports, globals, exports) = inspect_wasm(&bytes)?;
    assert_eq!(imports, 0);
    assert_eq!(globals, 3);
    assert!(exports.contains_key("cabi_realloc"));
    assert!(exports.contains_key("eval_check"));
    Ok(())
}

#[test]
fn emit_wasm_eval_v1_supports_strip_export_prefix_and_rejects_stripped_cabi_realloc()
-> Result<(), String> {
    let ok_src = "\
pub fn main__eval_check(ptr: I32, len: I32) -> I32 ! {} {
    return ptr + len;
}
";
    let ir_ok = check_source("prefixed_eval.sn", ok_src).map_err(|e| format!("{e:?}"))?;
    let opts = WasmOptions {
        emit_eval_v1: true,
        ..WasmOptions::default()
    };
    let art = wasm::emit_wasm_with_export_prefix(&ir_ok, "prefixed_eval", opts, Some("main__"))
        .map_err(|e| format!("{e:?}"))?;
    wasm::validate_wasm_allowlist(&art.wasm_bytes).map_err(|e| format!("{e:?}"))?;
    let (fn_sigs, imports, globals, exports) = inspect_wasm(&art.wasm_bytes)?;
    assert_eq!(imports, 0);
    assert_eq!(globals, 3);
    let &(eval_kind, eval_idx) = exports.get("eval_check").ok_or("missing eval_check")?;
    assert_eq!(eval_kind, 0x00);
    assert_eq!(fn_sigs[eval_idx as usize], (vec![0x7F, 0x7F], vec![0x7F]));
    assert!(exports.contains_key("cabi_realloc"));

    let collide_src = "\
pub fn main__eval_check(ptr: I32, len: I32) -> I32 ! {} {
    return ptr + len;
}
pub fn main__cabi_realloc(a: I32, b: I32, c: I32, d: I32) -> I32 ! {} {
    return a + b + c + d;
}
";
    let ir_col = check_source("prefixed_col.sn", collide_src).map_err(|e| format!("{e:?}"))?;
    let Err(errs_col) =
        wasm::emit_wasm_with_export_prefix(&ir_col, "prefixed_col", opts, Some("main__"))
    else {
        return Err("expected stripped cabi_realloc rejection".to_owned());
    };
    assert!(errs_col.iter().any(|d| d.code == DIAG_WASM_EVAL_V1));
    Ok(())
}
