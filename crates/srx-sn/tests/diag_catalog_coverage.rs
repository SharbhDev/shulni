//! Coverage gate: every diagnostic code that `srx-sn` source emits must have a
//! `DIAG_CODES` catalog entry, so `.srx/reference-facts.yaml` can see it (`G15`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Upper-case string literals in these families that are not diagnostic codes.
const NON_DIAG_LITERALS: &[&str] = &[
    "MCU_CRYPTO_ARENA_MAX_BYTES",
    "PQC_ENVELOPE_HEADER_BYTES",
    "PQC_ENVELOPE_VERSION_V1",
    "PQC_ENVELOPE_VERSION_V2",
];

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        let ft = entry.file_type().map_err(|e| format!("file type: {e}"))?;
        if ft.is_dir() {
            collect_rs_files(&path, out)?;
        } else if ft.is_file() && path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// Drops the trailing `#[cfg(test)] mod ...` block, which holds fixture codes only.
fn strip_test_module(src: &str) -> &str {
    let mut search = 0usize;
    while let Some(rel) = src[search..].find("#[cfg(test)]") {
        let at = search + rel;
        let rest = src[at + "#[cfg(test)]".len()..].trim_start();
        if rest.starts_with("mod ") {
            return &src[..at];
        }
        search = at + 1;
    }
    src
}

fn is_code_shape(lit: &str) -> bool {
    let mut parts = lit.split('_');
    let Some(head) = parts.next() else {
        return false;
    };
    !head.is_empty()
        && head.starts_with(|c: char| c.is_ascii_uppercase())
        && lit.contains('_')
        && lit
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && parts.all(|p| !p.is_empty())
}

fn string_literals(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            if j <= bytes.len() && start <= j.min(bytes.len()) {
                out.push(&src[start..j.min(bytes.len())]);
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn every_emitted_diagnostic_code_is_cataloged() -> Result<(), String> {
    let catalog: BTreeSet<&str> = srx_sn::catalog::DIAG_CODES.iter().map(|d| d.code).collect();
    let families: BTreeSet<&str> = catalog.iter().filter_map(|c| c.split('_').next()).collect();
    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files)?;
    files.sort();

    let mut missing = BTreeSet::new();
    for path in &files {
        let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let body = strip_test_module(&raw);
        for lit in string_literals(body) {
            if !is_code_shape(lit) || NON_DIAG_LITERALS.contains(&lit) {
                continue;
            }
            let Some(head) = lit.split('_').next() else {
                continue;
            };
            if families.contains(head) && !catalog.contains(lit) {
                missing.insert(format!("{lit} ({})", path.display()));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "diagnostic codes missing from DIAG_CODES: {}",
            missing.into_iter().collect::<Vec<_>>().join(", ")
        ))
    }
}
