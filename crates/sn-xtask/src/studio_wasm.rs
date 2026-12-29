//! Pure-`std` WebAssembly export inspector and budget gate for DCE-pruned `studio_wasm` (`ADR-0009`).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Maximum raw WASM artifact size allowed for `studio_wasm` (`204,800 B`).
pub const DEFAULT_STUDIO_WASM_BUDGET_BYTES: usize = 204_800;

const WASM_MAGIC: &[u8; 8] = b"\0asm\x01\0\0\0";
const MAX_WASM_EXPORTS: usize = 4_096;
const MAX_EXPORT_NAME_BYTES: usize = 256;
const WASM_SECTION_EXPORT: u8 = 7;
const WASM_KIND_FUNC: u8 = 0x00;
const WASM_KIND_MEMORY: u8 = 0x02;

const STUDIO_WASM_EXPORT_PREFIX: &str = "studio_wasm__";
const STUDIO_WASM_FLAT_EXPORTS: &[&str] = &[
    "studio_init",
    "studio_in_ptr",
    "studio_in_cap",
    "studio_compile",
    "studio_out_ptr",
    "studio_out_len",
    "studio_status_ptr",
    "studio_status_len",
];

fn read_uleb128_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let mut result: u32 = 0;
    let mut shift: u32 = 0;
    for _ in 0..5 {
        let Some(&b) = bytes.get(*pos) else {
            return Err("Truncated LEB128 integer in WASM binary.".to_owned());
        };
        *pos += 1;
        let low = u32::from(b & 0x7F);
        if shift == 28 && (b & 0x70) != 0 {
            return Err("LEB128 u32 overflow in WASM binary.".to_owned());
        }
        result |= low << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err("Overlong LEB128 integer in WASM binary.".to_owned())
}

/// Parses Section 7 (Export) from a WebAssembly binary module.
pub fn parse_wasm_exports(bytes: &[u8]) -> Result<Vec<(String, u8)>, String> {
    if bytes.len() < WASM_MAGIC.len() || &bytes[..WASM_MAGIC.len()] != WASM_MAGIC {
        return Err("Invalid WASM header magic or version.".to_owned());
    }
    let mut pos = WASM_MAGIC.len();
    let mut exports = Vec::new();
    let mut seen_export_section = false;
    let mut seen_names: BTreeSet<String> = BTreeSet::new();

    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        let sec_len = usize::try_from(read_uleb128_u32(bytes, &mut pos)?)
            .map_err(|_| "WASM section length overflows usize.".to_owned())?;
        let sec_end = pos
            .checked_add(sec_len)
            .filter(|&end| end <= bytes.len())
            .ok_or("Truncated WASM section payload.".to_owned())?;

        if sec_id == WASM_SECTION_EXPORT {
            if seen_export_section {
                return Err("Duplicate WASM export section.".to_owned());
            }
            seen_export_section = true;
            let mut sp = pos;
            let count = usize::try_from(read_uleb128_u32(bytes, &mut sp)?)
                .map_err(|_| "WASM export count overflows usize.".to_owned())?;
            if count > MAX_WASM_EXPORTS {
                return Err(format!(
                    "WASM export count {count} exceeds maximum {MAX_WASM_EXPORTS}."
                ));
            }
            for _ in 0..count {
                let name_len = usize::try_from(read_uleb128_u32(bytes, &mut sp)?)
                    .map_err(|_| "WASM export name length overflows usize.".to_owned())?;
                if name_len > MAX_EXPORT_NAME_BYTES {
                    return Err("WASM export name exceeds maximum length.".to_owned());
                }
                let name_end = sp
                    .checked_add(name_len)
                    .filter(|&end| end <= sec_end)
                    .ok_or("Truncated WASM export name.".to_owned())?;
                let name = std::str::from_utf8(&bytes[sp..name_end])
                    .map_err(|_| "WASM export name is not valid UTF-8.".to_owned())?;
                if name.chars().any(crate::is_control_or_invisible) {
                    return Err("WASM export name contains control or invisible chars.".to_owned());
                }
                sp = name_end;
                if sp >= sec_end {
                    return Err("Truncated WASM export descriptor kind.".to_owned());
                }
                let kind = bytes[sp];
                if kind > 0x03 {
                    return Err(format!("Invalid WASM export descriptor kind 0x{kind:02x}."));
                }
                sp += 1;
                let _idx = read_uleb128_u32(bytes, &mut sp)?;
                if sp > sec_end {
                    return Err("WASM export entry extends past section end.".to_owned());
                }
                if !seen_names.insert(name.to_owned()) {
                    return Err(format!("Duplicate WASM export name '{name}'."));
                }
                exports.push((name.to_owned(), kind));
            }
            if sp != sec_end {
                return Err("Trailing bytes inside WASM export section.".to_owned());
            }
        }
        pos = sec_end;
    }

    Ok(exports)
}

/// Emits DCE-pruned `compiler/srx-sn` `studio_wasm` WASM and verifies exact exports and budget.
pub fn run_studio_wasm(
    repo_root: &Path,
    out_dir: &Path,
    budget_bytes: usize,
) -> Result<(), String> {
    if budget_bytes == 0 {
        return Err("--budget-bytes must be greater than zero.".to_owned());
    }
    let out_abs = if out_dir.is_absolute() {
        out_dir.to_path_buf()
    } else {
        repo_root.join(out_dir)
    };
    crate::compiler::reject_symlink_ancestors(&out_abs)?;
    let island_wasm = out_abs.join("sn_island.wasm");
    crate::compiler::reject_symlink_output_target(&island_wasm)?;
    fs::create_dir_all(&out_abs)
        .map_err(|e| format!("Failed creating '{}': {e}", out_abs.display()))?;

    let manifest = repo_root.join("compiler/srx-sn/sn.toml");
    if let Some(parent) = manifest.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::compiler::reject_symlink_ancestors(parent)?;
    }
    if !crate::compiler::is_regular_non_symlink(&manifest) {
        return Err(format!(
            "Missing or non-regular compiler/srx-sn/sn.toml at '{}'.",
            manifest.display()
        ));
    }
    let wasm_path = out_abs.join("srx_sn_compiler.wasm");
    crate::compiler::reject_symlink_output_target(&wasm_path)?;

    let srx_sn = crate::verify::resolve_srx_sn_for_probe(repo_root)?;
    let roots_csv = STUDIO_WASM_FLAT_EXPORTS
        .iter()
        .map(|name| format!("{STUDIO_WASM_EXPORT_PREFIX}{name}"))
        .collect::<Vec<_>>()
        .join(",");
    crate::compiler::run_checked_cmd(
        Command::new(&srx_sn)
            .args([
                "pkg-emit-wasm",
                "--profile",
                "host",
                "--locked",
                "--export-roots",
                &roots_csv,
                "--strip-export-prefix",
                STUDIO_WASM_EXPORT_PREFIX,
                "--out-dir",
            ])
            .arg(&out_abs)
            .arg(&manifest),
        "srx-sn pkg-emit-wasm studio_wasm",
    )?;

    let bytes =
        crate::read_regular_bytes_capped(&wasm_path, crate::compiler::MAX_DDC_ARTIFACT_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", wasm_path.display()))?;
    if bytes.is_empty() {
        return Err("Emitted studio_wasm artifact is empty.".to_owned());
    }
    if bytes.len() > budget_bytes {
        return Err(format!(
            "studio_wasm size {} B exceeds budget {} B.",
            bytes.len(),
            budget_bytes
        ));
    }

    let exports = parse_wasm_exports(&bytes)?;
    let has_memory = exports
        .iter()
        .any(|(name, kind)| name == "memory" && *kind == WASM_KIND_MEMORY);
    if !has_memory {
        return Err("studio_wasm is missing required 'memory' export.".to_owned());
    }
    let expected: BTreeSet<&str> = STUDIO_WASM_FLAT_EXPORTS.iter().copied().collect();
    let mut actual: BTreeSet<&str> = BTreeSet::new();
    for (name, kind) in &exports {
        if name == "memory" && *kind == WASM_KIND_MEMORY {
            continue;
        }
        if *kind != WASM_KIND_FUNC {
            return Err(format!(
                "studio_wasm contains unexpected non-function export '{name}' (kind={kind})."
            ));
        }
        actual.insert(name.as_str());
    }
    if actual != expected {
        return Err(format!(
            "studio_wasm export set mismatch: actual={actual:?} expected={expected:?}"
        ));
    }

    crate::bench::write_atomic_nofollow(&island_wasm, &bytes)?;
    let sha256 = crate::sha256::sha256_hex(&bytes);
    println!("studio_wasm_bytes={}", bytes.len());
    println!("budget_bytes={budget_bytes}");
    println!("export_count={}", exports.len());
    println!("sha256={sha256}");
    println!("status=PASS");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{parse_wasm_exports, run_studio_wasm};

    fn push_str(out: &mut Vec<u8>, s: &str) {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    }

    fn minimal_wasm_with_exports(names: &[(&str, u8, u8)]) -> Vec<u8> {
        let mut sec = vec![names.len() as u8];
        for &(name, kind, idx) in names {
            push_str(&mut sec, name);
            sec.push(kind);
            sec.push(idx);
        }
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        wasm.push(7);
        wasm.push(sec.len() as u8);
        wasm.extend_from_slice(&sec);
        wasm
    }

    #[test]
    fn parse_wasm_exports_accepts_valid_export_section_and_rejects_malformed() {
        let valid =
            minimal_wasm_with_exports(&[("memory", 0x02, 0), ("fn_a", 0x00, 0), ("fn_b", 0x00, 1)]);
        assert_eq!(
            parse_wasm_exports(&valid),
            Ok(vec![
                ("memory".to_owned(), 0x02),
                ("fn_a".to_owned(), 0x00),
                ("fn_b".to_owned(), 0x00),
            ])
        );

        assert!(parse_wasm_exports(b"bad\0\x01\0\0\0").is_err());
        assert!(parse_wasm_exports(b"\0asm\x01\0\0\0\x07\x80").is_err());
        assert!(parse_wasm_exports(b"\0asm\x01\0\0\0\x07\x10\x01").is_err());
        let bad_utf8 = vec![
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x07, 0x06, 0x01, 0x02, 0xFF, 0xFE,
            0x00, 0x00,
        ];
        assert!(parse_wasm_exports(&bad_utf8).is_err());
        let bad_kind = minimal_wasm_with_exports(&[("bad_k", 0x04, 0)]);
        assert!(parse_wasm_exports(&bad_kind).is_err());
        let bad_kind_ff = minimal_wasm_with_exports(&[("bad_ff", 0xFF, 0)]);
        assert!(parse_wasm_exports(&bad_kind_ff).is_err());
        let dup_name = minimal_wasm_with_exports(&[("dup", 0x00, 0), ("dup", 0x00, 1)]);
        assert!(parse_wasm_exports(&dup_name).is_err());
        let bad_bidi = minimal_wasm_with_exports(&[("fn\u{202E}", 0x00, 0)]);
        assert!(parse_wasm_exports(&bad_bidi).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn studio_wasm_rejects_symlink_out_dir_and_zero_budget() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("sn-xtask-studio-wasm-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let real_out = dir.join("real_out");
        let link_out = dir.join("link_out");
        fs::create_dir_all(&real_out).map_err(|e| e.to_string())?;
        symlink(&real_out, &link_out).map_err(|e| e.to_string())?;

        assert!(run_studio_wasm(&dir, &real_out, 0).is_err());
        assert!(run_studio_wasm(&dir, &link_out, 204_800).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn studio_wasm_rejects_symlink_manifest_and_wasm_target() -> Result<(), String> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-studio-wasm-target-sym-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let manifest_dir = dir.join("compiler/srx-sn");
        let out_dir = dir.join("out");
        let dummy = dir.join("dummy");
        fs::create_dir_all(&manifest_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        fs::write(&dummy, b"x").map_err(|e| e.to_string())?;

        let manifest = manifest_dir.join("sn.toml");
        symlink(&dummy, &manifest).map_err(|e| e.to_string())?;
        assert!(run_studio_wasm(&dir, &out_dir, 204_800).is_err());

        fs::remove_file(&manifest).map_err(|e| e.to_string())?;
        fs::write(&manifest, b"").map_err(|e| e.to_string())?;
        symlink(&dummy, out_dir.join("srx_sn_compiler.wasm")).map_err(|e| e.to_string())?;
        assert!(run_studio_wasm(&dir, &out_dir, 204_800).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
