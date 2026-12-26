//! Deterministic `SN-BUNDLE-V1` package bundler, `K-INV-12` scrubber, and verifier.

use srx_sn::c11;
use srx_sn::ir::TargetProfile;
use srx_sn::pkg;
use srx_sn::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const BUNDLE_MAGIC: &str = "SN-BUNDLE-V1";
const MAX_BUNDLE_FILES: u32 = 16_384;
const MAX_PACKAGE_FILE_BYTES: usize = 16 * 1024 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const UNIX_O_NOFOLLOW: i32 = 0x1_0000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const UNIX_O_NOFOLLOW: i32 = 0x2_0000;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NOFOLLOW: i32 = 0x0100;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NOFOLLOW: i32 = 0;

#[cfg(target_os = "linux")]
const UNIX_O_NONBLOCK: i32 = 0x800;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const UNIX_O_NONBLOCK: i32 = 0x0004;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const UNIX_O_NONBLOCK: i32 = 0;

fn ensure_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|e| format!("Failed creating '{}': {e}", dir.display()))?;
    let meta = fs::symlink_metadata(dir)
        .map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(format!(
            "Refusing to use symlink or non-directory '{}'.",
            dir.display()
        ));
    }
    Ok(())
}

fn read_regular_file_capped(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if pre.file_type().is_symlink() || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            path.display()
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                path.display()
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeded {max_bytes} byte cap while reading.",
            path.display()
        ));
    }
    Ok(buf)
}

fn check_target_not_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "Refusing to overwrite symlink or non-regular path '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed inspecting '{}': {err}", path.display())),
    }
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_safe_dir_nofollow(parent)?;
    }
    check_target_not_symlink(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bundle");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{base}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Failed creating temp file '{}': {err}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp file for '{}'.",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("Failed stating temp file '{}': {e}", tmp.display()))?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "Temp file '{}' is not a regular file.",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing '{}': {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing '{}': {e}", tmp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_target_not_symlink(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Failed committing '{}' -> '{}': {err}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}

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

/// Fail-closed check rejecting absolute, empty, traversal, or control-character paths.
pub fn validate_safe_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("Bundle path must not be empty.".to_owned());
    }
    if rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') || rel.contains(':') {
        return Err(format!("Unsafe bundle path rejected: '{rel}'."));
    }
    if rel.contains('\n') || rel.contains('\r') {
        return Err(format!("Control character in bundle path: '{rel}'."));
    }
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!(
                "Path traversal or empty segment rejected: '{rel}'."
            ));
        }
    }
    Ok(())
}

fn validate_bundle_header_value(field: &str, value: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && value.is_empty() {
        return Err(format!("Bundle header field '{field}' must not be empty."));
    }
    if value.contains('\n') || value.contains('\r') || value.contains('\0') {
        return Err(format!(
            "Control character rejected in bundle header field '{field}'."
        ));
    }
    Ok(())
}

fn parse_strict_bundle_bool(field: &str, raw: &str) -> Result<bool, String> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "Invalid boolean for bundle header field '{field}': expected 'true' or 'false', got '{other}'."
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
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let mut seen_paths = BTreeSet::new();
    for f in &files {
        validate_safe_rel_path(&f.rel_path)?;
        if !seen_paths.insert(f.rel_path.as_str()) {
            return Err(format!(
                "Duplicate path '{}' while encoding bundle.",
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
    }
    let digest = sha256_hex(&out);
    Ok((out, digest))
}

/// Loads, lock-verifies, compiles, `K-INV-12`-scrubs, and bundles a `.sn` package.
pub fn pack_package(manifest_path: &Path, profile: TargetProfile) -> Result<PackedBundle, String> {
    let loaded = pkg::load_package(manifest_path).map_err(|errs| {
        errs.iter()
            .map(|d| format!("[{}] {}", d.code, d.message))
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let root_dir = &loaded.root_dir;
    let lock_path = root_dir.join("sn.lock");
    let lock_bytes = read_regular_file_capped(&lock_path, MAX_PACKAGE_FILE_BYTES)?;
    let lock_text =
        String::from_utf8(lock_bytes).map_err(|e| format!("sn.lock is not valid UTF-8: {e}"))?;
    pkg::verify_lockfile(&lock_text, &loaded.lock)?;

    // Ensure package compiles cleanly under the requested target profile.
    let _checked = pkg::check_package_with_profile(manifest_path, profile).map_err(|errs| {
        errs.iter()
            .map(|d| format!("[{}] {}", d.code, d.message))
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let mcu_ready = match profile {
        TargetProfile::McuStaticVault => true,
        TargetProfile::HostOsSlab => {
            pkg::check_package_with_profile(manifest_path, TargetProfile::McuStaticVault).is_ok()
        }
    };

    let manifest_bytes = read_regular_file_capped(manifest_path, MAX_PACKAGE_FILE_BYTES)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|e| format!("sn.toml is not valid UTF-8: {e}"))?;
    c11::scrub_source_map_for_diagnostics(manifest_text)?;
    c11::scrub_source_map_for_diagnostics(&lock_text)?;

    let mut file_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    file_map.insert("sn.toml".to_owned(), manifest_bytes);
    file_map.insert("sn.lock".to_owned(), lock_text.into_bytes());

    let canonical_root = fs::canonicalize(root_dir).unwrap_or_else(|_| root_dir.clone());
    let mut module_count = 0u32;
    for m in &loaded.modules {
        let canonical_file = fs::canonicalize(&m.file_path).unwrap_or_else(|_| m.file_path.clone());
        let Ok(rel) = canonical_file.strip_prefix(&canonical_root) else {
            continue; // External path dependency belongs in its own package bundle.
        };
        let rel_str = rel.display().to_string().replace('\\', "/");
        validate_safe_rel_path(&rel_str)?;
        c11::scrub_source_map_for_diagnostics(&m.raw_source)?;
        file_map.insert(rel_str, m.raw_source.clone().into_bytes());
        module_count = module_count.saturating_add(1);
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

    let manifest_sha256 = loaded.lock.manifest_sha256.clone();
    let lock_sha256 = files
        .iter()
        .find(|f| f.rel_path == "sn.lock")
        .map(|f| f.sha256.clone())
        .unwrap_or_default();
    let (bundle_bytes, bundle_sha256) = encode_bundle(
        &loaded.manifest.name,
        &loaded.manifest.version,
        &manifest_sha256,
        &lock_sha256,
        mcu_ready,
        module_count,
        files.clone(),
    )?;

    Ok(PackedBundle {
        name: loaded.manifest.name,
        version: loaded.manifest.version,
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
    let rel_nl = rest
        .iter()
        .position(|&b| b == b'\n')
        .ok_or_else(|| "Missing newline in bundle header.".to_owned())?;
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
    let actual_sha256 = sha256_hex(bytes);
    if actual_sha256 != expected_sha256 {
        return Err(format!(
            "Bundle SHA-256 mismatch: expected {expected_sha256}, got {actual_sha256}."
        ));
    }
    let mut pos = 0usize;
    let magic = read_line_utf8(bytes, &mut pos)?;
    if magic != BUNDLE_MAGIC {
        return Err(format!(
            "Invalid bundle magic '{magic}', expected '{BUNDLE_MAGIC}'."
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
            let parsed = v
                .parse::<u32>()
                .map_err(|e| format!("Bad module_count '{v}': {e}"))?;
            set_unique_header(&mut module_count, "module_count", parsed)?;
        } else if let Some(v) = line.strip_prefix("file_count=") {
            let parsed = v
                .parse::<u32>()
                .map_err(|e| format!("Bad file_count '{v}': {e}"))?;
            set_unique_header(&mut file_count, "file_count", parsed)?;
        } else {
            return Err(format!("Unknown bundle header field '{line}'."));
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
    let mut seen_paths = BTreeSet::new();
    for _ in 0..file_count {
        let path_line = read_line_utf8(bytes, &mut pos)?;
        let rel_path = path_line
            .strip_prefix("path=")
            .ok_or_else(|| format!("Expected 'path=' in bundle, got '{path_line}'."))?
            .to_owned();
        validate_safe_rel_path(&rel_path)?;
        if !seen_paths.insert(rel_path.clone()) {
            return Err(format!("Duplicate path '{rel_path}' in bundle."));
        }

        let len_line = read_line_utf8(bytes, &mut pos)?;
        let len_str = len_line
            .strip_prefix("len=")
            .ok_or_else(|| format!("Expected 'len=' in bundle, got '{len_line}'."))?;
        let data_len = len_str
            .parse::<usize>()
            .map_err(|e| format!("Bad file len '{len_str}': {e}"))?;

        let hash_line = read_line_utf8(bytes, &mut pos)?;
        let expected_file_hash = hash_line
            .strip_prefix("sha256=")
            .ok_or_else(|| format!("Expected 'sha256=' in bundle, got '{hash_line}'."))?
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
                "File SHA-256 mismatch for '{rel_path}': expected {expected_file_hash}, got {actual_file_hash}."
            ));
        }
        let text = std::str::from_utf8(payload)
            .map_err(|e| format!("Non-UTF-8 file '{rel_path}' in bundle: {e}"))?;
        c11::scrub_source_map_for_diagnostics(text)?;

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

/// Verifies `bytes` against `expected_sha256` before unpacking files under `dest_dir`.
pub fn verify_and_unpack_bundle(
    bytes: &[u8],
    expected_sha256: &str,
    dest_dir: &Path,
) -> Result<BundleSummary, String> {
    let (summary, files) = parse_and_verify_bundle(bytes, expected_sha256)?;
    ensure_safe_dir_nofollow(dest_dir)?;
    for f in files {
        let mut cur = dest_dir.to_path_buf();
        let parts: Vec<&str> = f.rel_path.split('/').collect();
        if let Some((_file_name, dirs)) = parts.split_last() {
            for seg in dirs {
                cur.push(seg);
                ensure_safe_dir_nofollow(&cur)?;
            }
        }
        let target = dest_dir.join(&f.rel_path);
        write_atomic_nofollow(&target, &f.bytes)?;
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn unique_temp_dir(tag: &str) -> std::path::PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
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
}
