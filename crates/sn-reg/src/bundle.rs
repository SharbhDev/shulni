//! Deterministic `SN-BUNDLE-V1` package bundler, `K-INV-12` scrubber, and verifier.

use crate::pkg_local;
use crate::profile::TargetProfile;
use crate::scrub;
use crate::sha256::sha256_hex;
use crate::srx_cli;
use crate::{
    check_existing_ancestors_not_symlink, check_target_not_symlink, ensure_safe_dir_nofollow,
    ensure_safe_dir_under, has_control_or_invisible, is_symlink_or_reparse,
    read_regular_file_capped, reject_symlink_dir, reject_symlink_rel_parents,
    write_atomic_nofollow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const BUNDLE_MAGIC: &str = "SN-BUNDLE-V1";
const MAX_BUNDLE_FILES: u32 = 16_384;
const MAX_PACKAGE_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const MAX_BUNDLE_PATH_BYTES: usize = 1_024;
const MAX_BUNDLE_PATH_DEPTH: usize = 64;
const MAX_BUNDLE_HEADER_LINE_BYTES: usize = 8_192;
const MAX_BUNDLE_HEADER_VALUE_BYTES: usize = 4_096;

/// One deterministic file stored inside an `SN-BUNDLE-V1` archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleFile {
    pub rel_path: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

/// Verified package bundle ready for content-addressed storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedBundle {
    pub name: String,
    pub version: String,
    pub manifest_sha256: String,
    pub lock_sha256: String,
    pub mcu_ready: bool,
    pub module_count: u32,
    pub bundle_sha256: String,
    pub bundle_bytes: Vec<u8>,
    pub files: Vec<BundleFile>,
}

/// Summary emitted after verifying and unpacking a bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSummary {
    pub name: String,
    pub version: String,
    pub manifest_sha256: String,
    pub lock_sha256: String,
    pub mcu_ready: bool,
    pub module_count: u32,
    pub file_count: u32,
    pub bundle_sha256: String,
}

pub(crate) fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Fail-closed check rejecting absolute, empty, traversal, reserved, or control/invisible paths.
pub fn validate_safe_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("Bundle path must not be empty.".to_owned());
    }
    if rel.len() > MAX_BUNDLE_PATH_BYTES {
        return Err(format!(
            "Bundle path exceeds {MAX_BUNDLE_PATH_BYTES} byte cap ({} bytes).",
            rel.len()
        ));
    }
    if rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains(':')
        || rel
            .bytes()
            .any(|b| matches!(b, b'<' | b'>' | b'"' | b'|' | b'?' | b'*'))
    {
        let safe = crate::sanitize_err_token(rel);
        return Err(format!("Unsafe bundle path rejected: '{safe}'."));
    }
    if has_control_or_invisible(rel) {
        return Err("Control or invisible character rejected in bundle path.".to_owned());
    }
    let mut depth = 0usize;
    for seg in rel.split('/') {
        depth += 1;
        if depth > MAX_BUNDLE_PATH_DEPTH {
            let safe = crate::sanitize_err_token(rel);
            return Err(format!(
                "Bundle path exceeds max depth {MAX_BUNDLE_PATH_DEPTH}: '{safe}'."
            ));
        }
        if seg.is_empty() || seg == "." || seg == ".." {
            let safe = crate::sanitize_err_token(rel);
            return Err(format!(
                "Path traversal or empty segment rejected: '{safe}'."
            ));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            let safe = crate::sanitize_err_token(rel);
            return Err(format!(
                "Trailing dot or space in bundle path segment rejected: '{safe}'."
            ));
        }
        if is_windows_reserved_device_name(seg) {
            let safe = crate::sanitize_err_token(rel);
            return Err(format!(
                "Reserved Windows device name in bundle path rejected: '{safe}'."
            ));
        }
    }
    Ok(())
}

fn validate_bundle_header_value(field: &str, value: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && value.is_empty() {
        return Err(format!("Bundle header field '{field}' must not be empty."));
    }
    if value.len() > MAX_BUNDLE_HEADER_VALUE_BYTES {
        return Err(format!(
            "Bundle header field '{field}' exceeds {MAX_BUNDLE_HEADER_VALUE_BYTES} byte cap."
        ));
    }
    if value != value.trim()
        || has_control_or_invisible(value)
        || value.contains('"')
        || value.contains('\\')
    {
        return Err(format!(
            "Invalid character rejected in bundle header field '{field}'."
        ));
    }
    if field == "name"
        && (value.starts_with('-')
            || value.contains('/')
            || value.contains(':')
            || value.contains("..")
            || is_windows_reserved_device_name(value))
    {
        return Err("Unsafe package name rejected in bundle header field 'name'.".to_owned());
    }
    Ok(())
}

fn parse_strict_bundle_bool(field: &str, raw: &str) -> Result<bool, String> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "Invalid boolean for bundle header field '{field}': expected 'true' or 'false', got '{}'.",
            crate::sanitize_err_token(other)
        )),
    }
}

fn set_unique_header<T>(slot: &mut Option<T>, field: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("Duplicate bundle header field '{field}'."));
    }
    *slot = Some(value);
    Ok(())
}

fn check_file_directory_collisions(files: &[BundleFile]) -> Result<(), String> {
    let mut dir_prefixes: BTreeSet<String> = BTreeSet::new();
    for f in files {
        let folded = f.rel_path.to_ascii_lowercase();
        let mut prefix = folded.as_str();
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            dir_prefixes.insert(parent.to_owned());
            prefix = parent;
        }
    }
    for f in files {
        let folded = f.rel_path.to_ascii_lowercase();
        if dir_prefixes.contains(&folded) {
            return Err(format!(
                "Bundle path '{}' collides with a directory prefix.",
                f.rel_path
            ));
        }
    }
    Ok(())
}

/// Serializes metadata and files into a canonical `SN-BUNDLE-V1` byte stream.
pub fn encode_bundle(
    name: &str,
    version: &str,
    manifest_sha256: &str,
    lock_sha256: &str,
    mcu_ready: bool,
    module_count: u32,
    mut files: Vec<BundleFile>,
) -> Result<(Vec<u8>, String), String> {
    validate_bundle_header_value("name", name, false)?;
    validate_bundle_header_value("version", version, false)?;
    validate_bundle_header_value("manifest_sha256", manifest_sha256, true)?;
    validate_bundle_header_value("lock_sha256", lock_sha256, true)?;
    if files.len() > MAX_BUNDLE_FILES as usize {
        return Err(format!(
            "Bundle file count {} exceeds cap {MAX_BUNDLE_FILES}.",
            files.len()
        ));
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let mut seen_folded = BTreeSet::new();
    for f in &files {
        validate_safe_rel_path(&f.rel_path)?;
        if f.bytes.len() > MAX_PACKAGE_FILE_BYTES {
            return Err(format!(
                "Bundle file '{}' exceeds {MAX_PACKAGE_FILE_BYTES} byte cap ({} bytes).",
                f.rel_path,
                f.bytes.len()
            ));
        }
        if !seen_folded.insert(f.rel_path.to_ascii_lowercase()) {
            return Err(format!(
                "Duplicate or case-colliding path '{}' while encoding bundle.",
                f.rel_path
            ));
        }
        let actual = sha256_hex(&f.bytes);
        if actual != f.sha256 {
            return Err(format!(
                "File SHA-256 mismatch while encoding '{}': expected {}, got {actual}.",
                f.rel_path, f.sha256
            ));
        }
    }
    check_file_directory_collisions(&files)?;
    let mut header = String::new();
    let _ = writeln!(header, "{BUNDLE_MAGIC}");
    let _ = writeln!(header, "name={name}");
    let _ = writeln!(header, "version={version}");
    let _ = writeln!(header, "manifest_sha256={manifest_sha256}");
    let _ = writeln!(header, "lock_sha256={lock_sha256}");
    let _ = writeln!(header, "mcu_ready={mcu_ready}");
    let _ = writeln!(header, "module_count={module_count}");
    let _ = writeln!(header, "file_count={}", files.len());
    let _ = writeln!(header, "---");

    let mut out = header.into_bytes();
    for f in &files {
        let mut rec = String::new();
        let _ = writeln!(rec, "path={}", f.rel_path);
        let _ = writeln!(rec, "len={}", f.bytes.len());
        let _ = writeln!(rec, "sha256={}", f.sha256);
        out.extend_from_slice(rec.as_bytes());
        out.extend_from_slice(&f.bytes);
        out.push(b'\n');
        if out.len() > MAX_BUNDLE_BYTES {
            return Err(format!(
                "Encoded bundle exceeds {MAX_BUNDLE_BYTES} byte cap."
            ));
        }
    }
    let digest = sha256_hex(&out);
    Ok((out, digest))
}

/// Loads, lock-verifies, compiles, `K-INV-12`-scrubs, and bundles a `.sn` package.
pub fn pack_package(manifest_path: &Path, profile: TargetProfile) -> Result<PackedBundle, String> {
    let root_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_dir(root_dir)?;
    let manifest_bytes = read_regular_file_capped(manifest_path, MAX_PACKAGE_FILE_BYTES)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|e| format!("sn.toml is not valid UTF-8: {e}"))?;
    let manifest = pkg_local::parse_manifest(manifest_text)?;
    let lock_path = root_dir.join("sn.lock");
    let lock_bytes = read_regular_file_capped(&lock_path, MAX_PACKAGE_FILE_BYTES)?;
    let lock_text =
        String::from_utf8(lock_bytes).map_err(|e| format!("sn.lock is not valid UTF-8: {e}"))?;
    let lock = pkg_local::parse_lockfile(&lock_text)?;

    if lock.package_name != manifest.name {
        return Err(format!(
            "sn.lock package_name '{}' does not match sn.toml name '{}'.",
            lock.package_name, manifest.name
        ));
    }
    if lock.package_version != manifest.version {
        return Err(format!(
            "sn.lock package_version '{}' does not match sn.toml version '{}'.",
            lock.package_version, manifest.version
        ));
    }
    let actual_manifest_sha256 = sha256_hex(&manifest_bytes);
    if actual_manifest_sha256 != lock.manifest_sha256 {
        return Err(format!(
            "sn.lock manifest_sha256 mismatch: expected {}, got {actual_manifest_sha256}.",
            lock.manifest_sha256
        ));
    }

    // Verify lockfile freshness and compile cleanly under the requested target profile.
    srx_cli::pkg_check(manifest_path, profile, true, None, false)?;
    let mcu_ready = match profile {
        TargetProfile::McuStaticVault => true,
        TargetProfile::HostOsSlab => srx_cli::pkg_check(
            manifest_path,
            TargetProfile::McuStaticVault,
            false,
            None,
            false,
        )
        .is_ok(),
    };

    scrub::check_no_secret_patterns(manifest_text)?;
    scrub::check_no_secret_patterns(&lock_text)?;

    let mut file_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    file_map.insert("sn.toml".to_owned(), manifest_bytes);
    file_map.insert("sn.lock".to_owned(), lock_text.into_bytes());

    let canonical_root = fs::canonicalize(root_dir)
        .map_err(|e| format!("Failed canonicalizing '{}': {e}", root_dir.display()))?;
    let mut seen_folded: BTreeSet<String> =
        BTreeSet::from(["sn.toml".to_owned(), "sn.lock".to_owned()]);
    let mut module_count = 0u32;
    for entry in &lock.modules {
        validate_safe_rel_path(&entry.path)?;
        if !seen_folded.insert(entry.path.to_ascii_lowercase()) {
            return Err(format!(
                "Invalid, duplicate, or case-colliding module path '{}' in sn.lock.",
                entry.path
            ));
        }
        crate::reject_symlink_rel_parents(root_dir, Path::new(&entry.path))?;
        let full = root_dir.join(&entry.path);
        match fs::symlink_metadata(&full) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                    return Err(format!(
                        "Refusing symlink or non-regular module '{}'.",
                        full.display()
                    ));
                }
                let canonical_file = fs::canonicalize(&full)
                    .map_err(|e| format!("Failed canonicalizing '{}': {e}", full.display()))?;
                if canonical_file.strip_prefix(&canonical_root).is_err() {
                    return Err(format!(
                        "Module '{}' escapes package root '{}'.",
                        full.display(),
                        root_dir.display()
                    ));
                }
                let bytes = read_regular_file_capped(&full, MAX_PACKAGE_FILE_BYTES)?;
                let actual = sha256_hex(&bytes);
                if actual != entry.sha256 {
                    return Err(format!(
                        "Module SHA-256 mismatch for '{}': expected {}, got {actual}.",
                        entry.path, entry.sha256
                    ));
                }
                let text = std::str::from_utf8(&bytes)
                    .map_err(|e| format!("Module '{}' is not valid UTF-8: {e}", entry.path))?;
                scrub::check_no_secret_patterns(text)?;
                file_map.insert(entry.path.clone(), bytes);
                module_count = module_count.saturating_add(1);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let is_external_dep = entry.name.contains("::")
                    || entry.path.split_once('/').is_some_and(|(first, _)| {
                        let first_norm = first.replace('-', "_");
                        first_norm == entry.name.replace('-', "_")
                            && first_norm != manifest.name.replace('-', "_")
                    });
                if is_external_dep {
                    // External dependency module belongs in its own package bundle.
                    continue;
                }
                return Err(format!("Failed reading module '{}': {e}", full.display()));
            }
            Err(e) => {
                return Err(format!("Failed reading module '{}': {e}", full.display()));
            }
        }
    }

    let files: Vec<BundleFile> = file_map
        .into_iter()
        .map(|(rel_path, bytes)| {
            let sha256 = sha256_hex(&bytes);
            BundleFile {
                rel_path,
                sha256,
                bytes,
            }
        })
        .collect();

    let manifest_sha256 = lock.manifest_sha256.clone();
    let lock_sha256 = files
        .iter()
        .find(|f| f.rel_path == "sn.lock")
        .map(|f| f.sha256.clone())
        .unwrap_or_default();
    let (bundle_bytes, bundle_sha256) = encode_bundle(
        &manifest.name,
        &manifest.version,
        &manifest_sha256,
        &lock_sha256,
        mcu_ready,
        module_count,
        files.clone(),
    )?;

    Ok(PackedBundle {
        name: manifest.name,
        version: manifest.version,
        manifest_sha256,
        lock_sha256,
        mcu_ready,
        module_count,
        bundle_sha256,
        bundle_bytes,
        files,
    })
}

fn read_line_utf8<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a str, String> {
    let rest = bytes
        .get(*pos..)
        .ok_or_else(|| "Unexpected EOF in bundle.".to_owned())?;
    let scan_len = rest.len().min(MAX_BUNDLE_HEADER_LINE_BYTES + 1);
    let rel_nl = rest[..scan_len]
        .iter()
        .position(|&b| b == b'\n')
        .ok_or_else(|| {
            if rest.len() > MAX_BUNDLE_HEADER_LINE_BYTES {
                format!("Bundle header line exceeds {MAX_BUNDLE_HEADER_LINE_BYTES} byte cap.")
            } else {
                "Missing newline in bundle header.".to_owned()
            }
        })?;
    let line = std::str::from_utf8(&rest[..rel_nl])
        .map_err(|e| format!("Invalid UTF-8 in bundle header: {e}"))?;
    *pos += rel_nl + 1;
    Ok(line)
}

/// Parses and verifies an `SN-BUNDLE-V1` byte stream against `expected_sha256` without writing to disk.
pub fn parse_and_verify_bundle(
    bytes: &[u8],
    expected_sha256: &str,
) -> Result<(BundleSummary, Vec<BundleFile>), String> {
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(format!(
            "Bundle size {} exceeds {MAX_BUNDLE_BYTES} byte cap.",
            bytes.len()
        ));
    }
    let actual_sha256 = sha256_hex(bytes);
    if actual_sha256 != expected_sha256 {
        return Err(format!(
            "Bundle SHA-256 mismatch: expected {}, got {actual_sha256}.",
            crate::sanitize_err_token(expected_sha256)
        ));
    }
    let mut pos = 0usize;
    let magic = read_line_utf8(bytes, &mut pos)?;
    if magic != BUNDLE_MAGIC {
        return Err(format!(
            "Invalid bundle magic '{}', expected '{BUNDLE_MAGIC}'.",
            crate::sanitize_err_token(magic)
        ));
    }
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut manifest_sha256: Option<String> = None;
    let mut lock_sha256: Option<String> = None;
    let mut mcu_ready: Option<bool> = None;
    let mut module_count: Option<u32> = None;
    let mut file_count: Option<u32> = None;
    loop {
        let line = read_line_utf8(bytes, &mut pos)?;
        if line == "---" {
            break;
        }
        if let Some(v) = line.strip_prefix("name=") {
            validate_bundle_header_value("name", v, false)?;
            set_unique_header(&mut name, "name", v.to_owned())?;
        } else if let Some(v) = line.strip_prefix("version=") {
            validate_bundle_header_value("version", v, false)?;
            set_unique_header(&mut version, "version", v.to_owned())?;
        } else if let Some(v) = line.strip_prefix("manifest_sha256=") {
            validate_bundle_header_value("manifest_sha256", v, true)?;
            set_unique_header(&mut manifest_sha256, "manifest_sha256", v.to_owned())?;
        } else if let Some(v) = line.strip_prefix("lock_sha256=") {
            validate_bundle_header_value("lock_sha256", v, true)?;
            set_unique_header(&mut lock_sha256, "lock_sha256", v.to_owned())?;
        } else if let Some(v) = line.strip_prefix("mcu_ready=") {
            let parsed = parse_strict_bundle_bool("mcu_ready", v)?;
            set_unique_header(&mut mcu_ready, "mcu_ready", parsed)?;
        } else if let Some(v) = line.strip_prefix("module_count=") {
            let parsed = crate::parse_strict_unsigned_u32("module_count", v)?;
            set_unique_header(&mut module_count, "module_count", parsed)?;
        } else if let Some(v) = line.strip_prefix("file_count=") {
            let parsed = crate::parse_strict_unsigned_u32("file_count", v)?;
            set_unique_header(&mut file_count, "file_count", parsed)?;
        } else {
            return Err(format!(
                "Unknown bundle header field '{}'.",
                crate::sanitize_err_token(line)
            ));
        }
    }

    let name = name.ok_or_else(|| "Missing required bundle header field 'name'.".to_owned())?;
    let version =
        version.ok_or_else(|| "Missing required bundle header field 'version'.".to_owned())?;
    let manifest_sha256 = manifest_sha256
        .ok_or_else(|| "Missing required bundle header field 'manifest_sha256'.".to_owned())?;
    let lock_sha256 = lock_sha256
        .ok_or_else(|| "Missing required bundle header field 'lock_sha256'.".to_owned())?;
    let mcu_ready =
        mcu_ready.ok_or_else(|| "Missing required bundle header field 'mcu_ready'.".to_owned())?;
    let module_count = module_count
        .ok_or_else(|| "Missing required bundle header field 'module_count'.".to_owned())?;
    let file_count = file_count
        .ok_or_else(|| "Missing required bundle header field 'file_count'.".to_owned())?;

    if file_count > MAX_BUNDLE_FILES {
        return Err(format!(
            "Bundle file_count {file_count} exceeds cap {MAX_BUNDLE_FILES}."
        ));
    }
    let mut files = Vec::with_capacity((file_count as usize).min(256));
    let mut seen_folded = BTreeSet::new();
    for _ in 0..file_count {
        let path_line = read_line_utf8(bytes, &mut pos)?;
        let rel_path = path_line
            .strip_prefix("path=")
            .ok_or_else(|| {
                format!(
                    "Expected 'path=' in bundle, got '{}'.",
                    crate::sanitize_err_token(path_line)
                )
            })?
            .to_owned();
        validate_safe_rel_path(&rel_path)?;
        if !seen_folded.insert(rel_path.to_ascii_lowercase()) {
            return Err(format!(
                "Duplicate or case-colliding path '{rel_path}' in bundle."
            ));
        }

        let len_line = read_line_utf8(bytes, &mut pos)?;
        let len_str = len_line.strip_prefix("len=").ok_or_else(|| {
            format!(
                "Expected 'len=' in bundle, got '{}'.",
                crate::sanitize_err_token(len_line)
            )
        })?;
        let data_len = crate::parse_strict_unsigned_usize("len", len_str)?;
        if data_len > MAX_PACKAGE_FILE_BYTES {
            return Err(format!(
                "Bundle file '{rel_path}' exceeds {MAX_PACKAGE_FILE_BYTES} byte cap ({data_len} bytes)."
            ));
        }

        let hash_line = read_line_utf8(bytes, &mut pos)?;
        let expected_file_hash = hash_line
            .strip_prefix("sha256=")
            .ok_or_else(|| {
                format!(
                    "Expected 'sha256=' in bundle, got '{}'.",
                    crate::sanitize_err_token(hash_line)
                )
            })?
            .to_owned();

        let end = pos
            .checked_add(data_len)
            .ok_or_else(|| "Bundle file length overflow.".to_owned())?;
        let payload = bytes
            .get(pos..end)
            .ok_or_else(|| format!("Truncated bundle payload for '{rel_path}'."))?;
        let actual_file_hash = sha256_hex(payload);
        if actual_file_hash != expected_file_hash {
            return Err(format!(
                "File SHA-256 mismatch for '{rel_path}': expected {}, got {actual_file_hash}.",
                crate::sanitize_err_token(&expected_file_hash)
            ));
        }
        let text = std::str::from_utf8(payload)
            .map_err(|e| format!("Non-UTF-8 file '{rel_path}' in bundle: {e}"))?;
        scrub::check_no_secret_patterns(text)?;

        pos = end;
        if bytes.get(pos) != Some(&b'\n') {
            return Err(format!("Missing record terminator after '{rel_path}'."));
        }
        pos += 1;
        files.push(BundleFile {
            rel_path,
            sha256: expected_file_hash,
            bytes: payload.to_vec(),
        });
    }
    if pos != bytes.len() {
        return Err(format!(
            "Trailing garbage after bundle EOF ({} extra byte(s)).",
            bytes.len().saturating_sub(pos)
        ));
    }
    check_file_directory_collisions(&files)?;
    Ok((
        BundleSummary {
            name,
            version,
            manifest_sha256,
            lock_sha256,
            mcu_ready,
            module_count,
            file_count,
            bundle_sha256: actual_sha256,
        },
        files,
    ))
}

pub(crate) fn preflight_unpack_targets(
    files: &[BundleFile],
    dest_dir: &Path,
) -> Result<(), String> {
    if !check_existing_ancestors_not_symlink(dest_dir)? {
        return Ok(());
    }
    for f in files {
        let rel = Path::new(&f.rel_path);
        reject_symlink_rel_parents(dest_dir, rel)?;
        check_target_not_symlink(&dest_dir.join(rel))?;
    }
    Ok(())
}

pub(crate) fn unpack_verified_files(files: &[BundleFile], dest_dir: &Path) -> Result<(), String> {
    preflight_unpack_targets(files, dest_dir)?;
    ensure_safe_dir_nofollow(dest_dir)?;
    for f in files {
        let rel = Path::new(&f.rel_path);
        if let Some(rel_parent) = rel.parent()
            && !rel_parent.as_os_str().is_empty()
        {
            ensure_safe_dir_under(dest_dir, rel_parent)?;
        }
        let target = dest_dir.join(rel);
        write_atomic_nofollow(&target, &f.bytes, "bundle")?;
    }
    Ok(())
}

/// Verifies `bytes` against `expected_sha256` before unpacking files under `dest_dir`.
pub fn verify_and_unpack_bundle(
    bytes: &[u8],
    expected_sha256: &str,
    dest_dir: &Path,
) -> Result<BundleSummary, String> {
    let (summary, files) = parse_and_verify_bundle(bytes, expected_sha256)?;
    unpack_verified_files(&files, dest_dir)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(tag: &str) -> std::path::PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = crate::next_temp_seq();
        std::env::temp_dir().join(format!(
            "sn-reg-bundle-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn rejects_excessive_file_count_without_oom_and_duplicate_paths() {
        let huge_header = format!(
            "{BUNDLE_MAGIC}\nname=evil\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=4294967295\n---\n"
        );
        let digest = sha256_hex(huge_header.as_bytes());
        let err = parse_and_verify_bundle(huge_header.as_bytes(), &digest);
        assert!(err.is_err());

        let payload = b"x";
        let p_hash = sha256_hex(payload);
        let dup_bundle = format!(
            "{BUNDLE_MAGIC}\nname=dup\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=2\n---\npath=src/a.sn\nlen=1\nsha256={p_hash}\nx\npath=src/a.sn\nlen=1\nsha256={p_hash}\nx\n"
        );
        let dup_digest = sha256_hex(dup_bundle.as_bytes());
        assert!(parse_and_verify_bundle(dup_bundle.as_bytes(), &dup_digest).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unpack_rejects_symlink_parent_and_target() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let outside = dir.join("outside");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        let dest = dir.join("dest");
        fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        symlink(&outside, dest.join("src")).map_err(|e| e.to_string())?;

        let content = b"pub fn f() -> U32 ! {} { 1 }\n".to_vec();
        let (bundle_bytes, digest) = encode_bundle(
            "sym",
            "0.1.0",
            "0",
            "0",
            true,
            1,
            vec![BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: sha256_hex(&content),
                bytes: content,
            }],
        )?;
        assert!(verify_and_unpack_bundle(&bundle_bytes, &digest, &dest).is_err());
        assert!(!outside.join("lib.sn").exists());

        let nested_via_symlink = dest.join("src").join("nested");
        assert!(verify_and_unpack_bundle(&bundle_bytes, &digest, &nested_via_symlink).is_err());
        assert!(!outside.join("nested").exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn encode_rejects_header_injection_and_duplicate_paths() {
        let payload = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
        let p_hash = sha256_hex(&payload);
        let one_file = || {
            vec![BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: p_hash.clone(),
                bytes: payload.clone(),
            }]
        };

        assert!(encode_bundle("bad\nname=evil", "0.1.0", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("bad", "0.1.0\r", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("bad", "0.1.0", "0\0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("", "0.1.0", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("bad", "", "0", "0", true, 1, one_file()).is_err());

        let dup_files = vec![
            BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: p_hash.clone(),
                bytes: payload.clone(),
            },
            BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: p_hash,
                bytes: payload,
            },
        ];
        assert!(encode_bundle("dup", "0.1.0", "0", "0", true, 1, dup_files).is_err());
    }

    #[test]
    fn parse_rejects_invalid_bool_missing_and_duplicate_headers() {
        let bad_bool = format!(
            "{BUNDLE_MAGIC}\nname=a\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=yes\nmodule_count=1\nfile_count=0\n---\n"
        );
        let h_bool = sha256_hex(bad_bool.as_bytes());
        assert!(parse_and_verify_bundle(bad_bool.as_bytes(), &h_bool).is_err());

        let missing_field = format!(
            "{BUNDLE_MAGIC}\nname=a\nversion=0.1.0\nmanifest_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=0\n---\n"
        );
        let h_missing = sha256_hex(missing_field.as_bytes());
        assert!(parse_and_verify_bundle(missing_field.as_bytes(), &h_missing).is_err());

        let dup_field = format!(
            "{BUNDLE_MAGIC}\nname=a\nname=b\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=0\n---\n"
        );
        let h_dup = sha256_hex(dup_field.as_bytes());
        assert!(parse_and_verify_bundle(dup_field.as_bytes(), &h_dup).is_err());
    }

    #[test]
    fn rejects_reserved_windows_names_invisible_chars_case_collisions_and_oversized_file() {
        for bad_path in [
            "CON",
            "src/nul.sn",
            "src/COM1.txt",
            "src/lpt9",
            "src/file.sn.",
            "src/file.sn ",
            "src/a\x1bb.sn",
            "src/a\u{202E}b.sn",
            "src/a\u{E0041}b.sn",
            "src/a\u{200B}b.sn",
        ] {
            assert!(
                validate_safe_rel_path(bad_path).is_err(),
                "path should be rejected: {bad_path:?}"
            );
        }
        let deep = vec!["a"; MAX_BUNDLE_PATH_DEPTH + 1].join("/");
        assert!(validate_safe_rel_path(&deep).is_err());
        let long = "a".repeat(MAX_BUNDLE_PATH_BYTES + 1);
        assert!(validate_safe_rel_path(&long).is_err());

        let payload = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
        let p_hash = sha256_hex(&payload);
        assert!(
            encode_bundle(
                "bad\u{202E}pkg",
                "0.1.0",
                "0",
                "0",
                true,
                1,
                vec![BundleFile {
                    rel_path: "src/lib.sn".to_owned(),
                    sha256: p_hash.clone(),
                    bytes: payload.clone(),
                }],
            )
            .is_err()
        );
        assert!(
            encode_bundle(
                "case",
                "0.1.0",
                "0",
                "0",
                true,
                2,
                vec![
                    BundleFile {
                        rel_path: "src/Lib.sn".to_owned(),
                        sha256: p_hash.clone(),
                        bytes: payload.clone(),
                    },
                    BundleFile {
                        rel_path: "src/lib.sn".to_owned(),
                        sha256: p_hash.clone(),
                        bytes: payload,
                    },
                ],
            )
            .is_err()
        );

        let x_hash = sha256_hex(b"x");
        let case_dup = format!(
            "{BUNDLE_MAGIC}\nname=dup\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=2\nfile_count=2\n---\npath=src/Lib.sn\nlen=1\nsha256={x_hash}\nx\npath=src/lib.sn\nlen=1\nsha256={x_hash}\nx\n"
        );
        let cd_hash = sha256_hex(case_dup.as_bytes());
        assert!(parse_and_verify_bundle(case_dup.as_bytes(), &cd_hash).is_err());

        let oversized_len = MAX_PACKAGE_FILE_BYTES + 1;
        let big_claim = format!(
            "{BUNDLE_MAGIC}\nname=big\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=1\n---\npath=src/lib.sn\nlen={oversized_len}\nsha256={x_hash}\n"
        );
        let bc_hash = sha256_hex(big_claim.as_bytes());
        assert!(parse_and_verify_bundle(big_claim.as_bytes(), &bc_hash).is_err());
    }

    #[test]
    fn pack_package_rejects_lockfile_manifest_mismatch() -> Result<(), String> {
        let dir = unique_temp_dir("lock_mismatch");
        fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let h = "0".repeat(64);
        let lock = format!(
            "schema_version = 1\npackage_name = \"other\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n"
        );
        fs::write(dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(dir.join("sn.lock"), lock).map_err(|e| e.to_string())?;
        let err = pack_package(&dir.join("sn.toml"), TargetProfile::HostOsSlab)
            .err()
            .ok_or_else(|| "expected mismatch error".to_owned())?;
        assert!(err.contains("package_name"), "unexpected error: {err}");

        let lock_bad_hash = format!(
            "schema_version = 1\npackage_name = \"pkg\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n"
        );
        fs::write(dir.join("sn.lock"), lock_bad_hash).map_err(|e| e.to_string())?;
        let err_h = pack_package(&dir.join("sn.toml"), TargetProfile::HostOsSlab)
            .err()
            .ok_or_else(|| "expected manifest hash error".to_owned())?;
        assert!(
            err_h.contains("manifest_sha256"),
            "unexpected error: {err_h}"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn rejects_windows_illegal_chars_padded_reserved_devices_and_file_dir_collisions() {
        for bad_path in [
            "src/CON .sn",
            "src/NUL .txt",
            "src/CONIN$",
            "src/conout$.sn",
            "src/a<b.sn",
            "src/a>b.sn",
            "src/a\"b.sn",
            "src/a|b.sn",
            "src/a?b.sn",
            "src/a*b.sn",
        ] {
            assert!(
                validate_safe_rel_path(bad_path).is_err(),
                "path should be rejected: {bad_path:?}"
            );
        }

        let payload = b"x".to_vec();
        let x_hash = sha256_hex(&payload);
        assert!(
            encode_bundle(
                "collide",
                "0.1.0",
                "0",
                "0",
                true,
                2,
                vec![
                    BundleFile {
                        rel_path: "SRC".to_owned(),
                        sha256: x_hash.clone(),
                        bytes: payload.clone(),
                    },
                    BundleFile {
                        rel_path: "src/lib.sn".to_owned(),
                        sha256: x_hash.clone(),
                        bytes: payload,
                    },
                ],
            )
            .is_err()
        );

        let raw_collide = format!(
            "{BUNDLE_MAGIC}\nname=collide\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=2\nfile_count=2\n---\npath=SRC\nlen=1\nsha256={x_hash}\nx\npath=src/lib.sn\nlen=1\nsha256={x_hash}\nx\n"
        );
        let raw_hash = sha256_hex(raw_collide.as_bytes());
        assert!(parse_and_verify_bundle(raw_collide.as_bytes(), &raw_hash).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn pack_package_rejects_symlinked_src_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("pack_symlink_src");
        let outside = dir.join("outside");
        let pkg = dir.join("pkg");
        fs::create_dir_all(&outside).map_err(|e| e.to_string())?;
        fs::create_dir_all(&pkg).map_err(|e| e.to_string())?;
        let lib = b"pub fn ok() -> U32 ! {} { 1 }\n";
        fs::write(outside.join("lib.sn"), lib).map_err(|e| e.to_string())?;
        symlink(&outside, pkg.join("src")).map_err(|e| e.to_string())?;

        let manifest = b"[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let m_hash = sha256_hex(manifest);
        let l_hash = sha256_hex(lib);
        let lock = format!(
            "schema_version = 1\npackage_name = \"pkg\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_hash}\"\n\n[[module]]\nname = \"pkg\"\npath = \"src/lib.sn\"\nsha256 = \"{l_hash}\"\n"
        );
        fs::write(pkg.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(pkg.join("sn.lock"), lock).map_err(|e| e.to_string())?;

        assert!(pack_package(&pkg.join("sn.toml"), TargetProfile::HostOsSlab).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn rejects_signed_numeric_fields_in_bundle() {
        let mod_plus = format!(
            "{BUNDLE_MAGIC}\nname=a\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=+1\nfile_count=0\n---\n"
        );
        let h_mod = sha256_hex(mod_plus.as_bytes());
        assert!(parse_and_verify_bundle(mod_plus.as_bytes(), &h_mod).is_err());

        let file_plus = format!(
            "{BUNDLE_MAGIC}\nname=a\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=+1\n---\n"
        );
        let h_file = sha256_hex(file_plus.as_bytes());
        assert!(parse_and_verify_bundle(file_plus.as_bytes(), &h_file).is_err());

        let p_hash = sha256_hex(b"x");
        let len_plus = format!(
            "{BUNDLE_MAGIC}\nname=a\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=1\nfile_count=1\n---\npath=src/a.sn\nlen=+1\nsha256={p_hash}\nx\n"
        );
        let h_len = sha256_hex(len_plus.as_bytes());
        assert!(parse_and_verify_bundle(len_plus.as_bytes(), &h_len).is_err());
    }

    #[test]
    fn rejects_oversized_header_line_bad_header_chars_and_sanitizes_path_error()
    -> Result<(), String> {
        let long_line = format!(
            "{BUNDLE_MAGIC}\nname={}\nversion=0.1.0\n",
            "a".repeat(MAX_BUNDLE_HEADER_LINE_BYTES)
        );
        let h_long = sha256_hex(long_line.as_bytes());
        assert!(parse_and_verify_bundle(long_line.as_bytes(), &h_long).is_err());

        let payload = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
        let p_hash = sha256_hex(&payload);
        let one_file = || {
            vec![BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: p_hash.clone(),
                bytes: payload.clone(),
            }]
        };
        let long_val = "v".repeat(MAX_BUNDLE_HEADER_VALUE_BYTES + 1);
        assert!(encode_bundle("a\"b", "0.1.0", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("a\\b", "0.1.0", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle(&long_val, "0.1.0", "0", "0", true, 1, one_file()).is_err());

        let path_err = validate_safe_rel_path("src/a\x1bb\u{202E}.sn")
            .err()
            .ok_or_else(|| "expected control/invisible path rejection".to_owned())?;
        assert!(!path_err.contains('\x1b'));
        assert!(!path_err.contains('\u{202E}'));
        Ok(())
    }

    #[test]
    fn validate_safe_rel_path_blocks_conin_conout_zero_ports_and_trailing_spaces() {
        for bad in [
            "src/CONIN$.sn",
            "src/conout$.sn",
            "src/COM0.sn",
            "src/lpt0.sn",
            "src/con .sn",
            "src/nul  .sn",
        ] {
            assert!(
                validate_safe_rel_path(bad).is_err(),
                "expected reserved rejection for {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn pack_package_rejects_symlinked_root_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("pack_symlink_root");
        let real_pkg = dir.join("real_pkg");
        fs::create_dir_all(real_pkg.join("src")).map_err(|e| e.to_string())?;
        let manifest = b"[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let lib = b"pub fn ok() -> U32 ! {} { 1 }\n";
        fs::write(real_pkg.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(real_pkg.join("src/lib.sn"), lib).map_err(|e| e.to_string())?;
        let sym_pkg = dir.join("sym_pkg");
        symlink(&real_pkg, &sym_pkg).map_err(|e| e.to_string())?;

        let err = pack_package(&sym_pkg.join("sn.toml"), TargetProfile::HostOsSlab);
        assert!(
            err.is_err_and(|e| e.contains("symlink")),
            "expected symlink root rejection from pack_package"
        );
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn unpack_preflights_all_targets_before_writing_any_file() -> Result<(), String> {
        let dir = unique_temp_dir("preflight-atomic");
        let dest = dir.join("dest");
        fs::create_dir_all(dest.join("src").join("lib.sn")).map_err(|e| e.to_string())?;

        let a_bytes = b"pub fn a() -> U32 ! {} { 1 }\n".to_vec();
        let b_bytes = b"pub fn b() -> U32 ! {} { 2 }\n".to_vec();
        let (bundle_bytes, digest) = encode_bundle(
            "preflight",
            "0.1.0",
            "0",
            "0",
            true,
            2,
            vec![
                BundleFile {
                    rel_path: "a.sn".to_owned(),
                    sha256: sha256_hex(&a_bytes),
                    bytes: a_bytes,
                },
                BundleFile {
                    rel_path: "src/lib.sn".to_owned(),
                    sha256: sha256_hex(&b_bytes),
                    bytes: b_bytes,
                },
            ],
        )?;
        assert!(verify_and_unpack_bundle(&bundle_bytes, &digest, &dest).is_err());
        assert!(
            !dest.join("a.sn").exists(),
            "preflight must reject colliding directory target before writing earlier files"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn bundle_header_rejects_untrimmed_values_and_unsafe_package_names() {
        let payload = b"pub fn x() -> U32 ! {} { 1 }\n".to_vec();
        let hash = sha256_hex(&payload);
        let one_file = || {
            vec![BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: hash.clone(),
                bytes: payload.clone(),
            }]
        };
        for bad_name in [
            " pkg",
            "pkg ",
            "-flag",
            "a/b",
            "../escape",
            "c:drive",
            "CON",
            "nul",
            "COM1",
        ] {
            assert!(
                encode_bundle(bad_name, "0.1.0", "0", "0", true, 1, one_file()).is_err(),
                "expected bundle name rejection for {bad_name:?}"
            );
            let crafted = format!(
                "{BUNDLE_MAGIC}\nname={bad_name}\nversion=0.1.0\nmanifest_sha256=0\nlock_sha256=0\nmcu_ready=true\nmodule_count=0\nfile_count=0\n---\n"
            );
            let sha = sha256_hex(crafted.as_bytes());
            assert!(
                parse_and_verify_bundle(crafted.as_bytes(), &sha).is_err(),
                "expected parse rejection for {bad_name:?}"
            );
        }
        assert!(encode_bundle("pkg", " 0.1.0", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("pkg", "0.1.0 ", "0", "0", true, 1, one_file()).is_err());
        assert!(encode_bundle("valid_pkg-1", "0.1.0", "0", "0", true, 1, one_file()).is_ok());
    }

    #[test]
    fn bundle_error_messages_scrub_secrets_and_escapes() {
        let rel_err = validate_safe_rel_path("bad/\x1b[31mSRX-PQC-SK1:rel_canary")
            .err()
            .unwrap_or_default();
        assert!(rel_err.contains("[REDACTED:K-INV-12]"), "err={rel_err:?}");
        assert!(!rel_err.contains("rel_canary"), "leaked: {rel_err:?}");
        assert!(!rel_err.contains('\x1b'), "escape leaked: {rel_err:?}");

        let bad_magic = b"\x1b[31mSRX-SECRET:magic_canary\n";
        let magic_err = parse_and_verify_bundle(bad_magic, &sha256_hex(bad_magic))
            .err()
            .unwrap_or_default();
        assert!(
            magic_err.contains("[REDACTED:K-INV-12]"),
            "err={magic_err:?}"
        );
        assert!(!magic_err.contains("magic_canary"), "leaked: {magic_err:?}");
        assert!(!magic_err.contains('\x1b'), "escape leaked: {magic_err:?}");

        let bad_hdr = b"SN-BUNDLE-V1\n\x1b[31mghp_hdr_canary=1\n---\n";
        let hdr_err = parse_and_verify_bundle(bad_hdr, &sha256_hex(bad_hdr))
            .err()
            .unwrap_or_default();
        assert!(hdr_err.contains("[REDACTED:K-INV-12]"), "err={hdr_err:?}");
        assert!(!hdr_err.contains("ghp_hdr_canary"), "leaked: {hdr_err:?}");
        assert!(!hdr_err.contains('\x1b'), "escape leaked: {hdr_err:?}");

        let bool_err = parse_strict_bundle_bool("mcu_ready", "\x1b[31mBearer bool_canary")
            .err()
            .unwrap_or_default();
        assert!(bool_err.contains("[REDACTED:K-INV-12]"), "err={bool_err:?}");
        assert!(!bool_err.contains("bool_canary"), "leaked: {bool_err:?}");
        assert!(!bool_err.contains('\x1b'), "escape leaked: {bool_err:?}");
    }
}
