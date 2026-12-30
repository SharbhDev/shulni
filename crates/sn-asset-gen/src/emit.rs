//! Orchestrates in-memory lowering, atomic writes, and `--check` drift/orphan detection.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::csv::{MAX_CSV_FILE_BYTES, lower_csv};
use crate::diagnostics::{DiagCode, Diagnostic};
use crate::manifest::{AssetKind, MAX_MANIFEST_BYTES, parse_manifest};
use crate::raw_bytes::lower_raw_bytes;
use crate::security::{
    check_safe_ancestors_nofollow, ensure_safe_dir_all, is_symlink_or_reparse,
    open_regular_confined, preflight_output_path, sanitize_stderr_text, scan_k_inv_12,
    scan_no_crypto_leaf, sha256_lower_hex, write_regular_atomic,
};

const MAX_GEN_WALK_DEPTH: usize = 16;
const MAX_GEN_WALK_ENTRIES: usize = 4_096;

struct GeneratedFile {
    rel_out: String,
    bytes: Vec<u8>,
}

fn collect_sn_files_under_gen(
    base_dir: &Path,
    rel_dir: &str,
    out: &mut Vec<String>,
) -> Result<(), Diagnostic> {
    let top_dir = base_dir.join(rel_dir);
    check_safe_ancestors_nofollow(&top_dir).map_err(|e| Diagnostic::path_unsafe(rel_dir, e))?;
    let mut seen = 0usize;
    collect_sn_files_under_gen_bounded(base_dir, rel_dir, 0, &mut seen, out)
}

fn collect_sn_files_under_gen_bounded(
    base_dir: &Path,
    rel_dir: &str,
    depth: usize,
    seen: &mut usize,
    out: &mut Vec<String>,
) -> Result<(), Diagnostic> {
    if depth > MAX_GEN_WALK_DEPTH {
        return Err(Diagnostic::path_unsafe(
            rel_dir,
            format!("src/gen directory nesting exceeds {MAX_GEN_WALK_DEPTH} levels."),
        ));
    }
    let dir = base_dir.join(rel_dir);
    let meta = match fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(Diagnostic::path_unsafe(
                rel_dir,
                format!("Failed inspecting output directory: {e}"),
            ));
        }
    };
    if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
        return Err(Diagnostic::path_unsafe(
            rel_dir,
            "src/gen must be a regular non-symlink directory.",
        ));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&dir)
        .map_err(|e| Diagnostic::path_unsafe(rel_dir, format!("Failed reading directory: {e}")))?
    {
        *seen = seen.saturating_add(1);
        if *seen > MAX_GEN_WALK_ENTRIES {
            return Err(Diagnostic::path_unsafe(
                rel_dir,
                format!("src/gen entry count exceeds {MAX_GEN_WALK_ENTRIES} limit."),
            ));
        }
        let entry = entry.map_err(|e| {
            Diagnostic::path_unsafe(rel_dir, format!("Failed iterating directory: {e}"))
        })?;
        entries.push(entry);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            return Err(Diagnostic::path_unsafe(
                rel_dir,
                "Non-UTF-8 filename rejected inside src/gen/.",
            ));
        };
        let rel_child = format!("{rel_dir}/{name_str}");
        let cmeta = fs::symlink_metadata(entry.path()).map_err(|e| {
            Diagnostic::path_unsafe(&rel_child, format!("Failed reading entry metadata: {e}"))
        })?;
        if is_symlink_or_reparse(&cmeta) {
            return Err(Diagnostic::path_unsafe(
                &rel_child,
                "Refusing symlink inside src/gen/.",
            ));
        }
        if cmeta.file_type().is_dir() {
            collect_sn_files_under_gen_bounded(base_dir, &rel_child, depth + 1, seen, out)?;
        } else if !cmeta.file_type().is_file() {
            return Err(Diagnostic::path_unsafe(
                &rel_child,
                "Refusing non-regular entry inside src/gen/.",
            ));
        } else if name_str.ends_with(".sn") {
            out.push(rel_child);
        }
    }
    Ok(())
}

/// Generates or drift-checks all assets declared in `manifest_path`.
pub fn run_manifest(manifest_path: &Path, check_only: bool) -> Result<(), Vec<Diagnostic>> {
    let manifest_label = sanitize_stderr_text(&manifest_path.display().to_string());
    let manifest_bytes =
        open_regular_confined(manifest_path, MAX_MANIFEST_BYTES).map_err(|d| vec![d])?;
    scan_k_inv_12(&manifest_bytes, &manifest_label).map_err(|d| vec![d])?;
    let manifest_str = std::str::from_utf8(&manifest_bytes).map_err(|_| {
        vec![Diagnostic::invalid_spec(
            &manifest_label,
            "sn.assets.toml must be valid UTF-8.",
        )]
    })?;
    let manifest = parse_manifest(manifest_str, &manifest_label).map_err(|d| vec![d])?;
    let base_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut generated = Vec::with_capacity(manifest.assets.len());
    let mut total_rodata = 0usize;
    let mut expected_outs = BTreeSet::new();

    for spec in &manifest.assets {
        let src_path = base_dir.join(&spec.src);
        let read_cap = match spec.kind {
            AssetKind::RawBytes => spec.max_rodata_bytes,
            AssetKind::Csv => MAX_CSV_FILE_BYTES,
        };
        let raw = open_regular_confined(&src_path, read_cap).map_err(|d| vec![d])?;
        scan_k_inv_12(&raw, &spec.src).map_err(|d| vec![d])?;
        let src_sha = sha256_lower_hex(&raw);
        let (body, rodata_bytes) = match spec.kind {
            AssetKind::RawBytes => lower_raw_bytes(spec, &raw).map_err(|d| vec![d])?,
            AssetKind::Csv => lower_csv(spec, &raw).map_err(|d| vec![d])?,
        };
        total_rodata = total_rodata.saturating_add(rodata_bytes);
        let full = format!(
            "// sn-asset-gen v1 | name={} | kind={} | src={} | src_sha256={} | rodata_bytes={}\n\n{body}",
            spec.name,
            spec.kind.as_str(),
            spec.src,
            src_sha,
            rodata_bytes
        );
        scan_no_crypto_leaf(&full, &spec.out).map_err(|d| vec![d])?;
        expected_outs.insert(spec.out.clone());
        generated.push(GeneratedFile {
            rel_out: spec.out.clone(),
            bytes: full.into_bytes(),
        });
    }

    if total_rodata > manifest.max_total_rodata_bytes {
        return Err(vec![Diagnostic::rodata_cap(
            &manifest_label,
            format!(
                "Cumulative rodata ({total_rodata} B) exceeds max_total_rodata_bytes ({} B).",
                manifest.max_total_rodata_bytes
            ),
        )]);
    }

    if check_only {
        let mut errs = Vec::new();
        for item in &generated {
            let out_path = base_dir.join(&item.rel_out);
            if let Err(e) = check_safe_ancestors_nofollow(&out_path) {
                errs.push(Diagnostic::path_unsafe(&item.rel_out, e));
                continue;
            }
            match fs::symlink_metadata(&out_path) {
                Ok(meta) if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() => {
                    errs.push(Diagnostic::path_unsafe(
                        &item.rel_out,
                        "Refusing symlink or non-regular file at generated output path.",
                    ));
                    continue;
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    errs.push(Diagnostic::stale_output(
                        &item.rel_out,
                        "Generated output is missing.",
                    ));
                    continue;
                }
                Err(e) => {
                    errs.push(Diagnostic::path_unsafe(
                        &item.rel_out,
                        format!("Failed inspecting generated output: {e}"),
                    ));
                    continue;
                }
            }
            match open_regular_confined(&out_path, item.bytes.len()) {
                Ok(on_disk) if on_disk == item.bytes => {}
                Ok(_) => errs.push(Diagnostic::stale_output(
                    &item.rel_out,
                    "Generated output differs from current source.",
                )),
                Err(d) if d.code == DiagCode::AssetRodataCap => {
                    errs.push(Diagnostic::stale_output(
                        &item.rel_out,
                        "Generated output differs from current source.",
                    ));
                }
                Err(d) => errs.push(d),
            }
        }
        let mut existing = Vec::new();
        if let Err(d) = collect_sn_files_under_gen(base_dir, "src/gen", &mut existing) {
            errs.push(d);
        } else {
            for rel in existing {
                if !expected_outs.contains(&rel) {
                    errs.push(Diagnostic::stale_output(
                        rel,
                        "Orphan .sn file in src/gen/ not declared in sn.assets.toml.",
                    ));
                }
            }
        }
        return if errs.is_empty() { Ok(()) } else { Err(errs) };
    }

    for item in &generated {
        preflight_output_path(base_dir, &item.rel_out).map_err(|d| vec![d])?;
    }
    for item in &generated {
        if let Some(parent_rel) = item.rel_out.rsplit_once('/').map(|(p, _)| p) {
            ensure_safe_dir_all(base_dir, parent_rel).map_err(|d| vec![d])?;
        }
        let out_path = base_dir.join(&item.rel_out);
        write_regular_atomic(&out_path, &item.bytes, "asset").map_err(|d| vec![d])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::collect_sn_files_under_gen;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn collect_sn_files_under_gen_rejects_symlink_src_ancestor_and_depth_limit()
    -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "sn-asset-gen-walk-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).map_err(|e| e.to_string())?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside_gen = base.join("outside/gen");
            fs::create_dir_all(&outside_gen).map_err(|e| e.to_string())?;
            fs::write(outside_gen.join("orphan.sn"), "pub const X: U32 = 1\n")
                .map_err(|e| e.to_string())?;
            let sym_root = base.join("sym_pkg");
            fs::create_dir_all(&sym_root).map_err(|e| e.to_string())?;
            symlink(base.join("outside"), sym_root.join("src")).map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            assert!(collect_sn_files_under_gen(&sym_root, "src/gen", &mut out).is_err());
        }

        let mut deep = base.join("deep/src/gen");
        for i in 0..18u32 {
            deep = deep.join(format!("d{i}"));
        }
        fs::create_dir_all(&deep).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        assert!(collect_sn_files_under_gen(&base.join("deep"), "src/gen", &mut out).is_err());

        let _ = fs::remove_dir_all(&base);
        Ok(())
    }
}
