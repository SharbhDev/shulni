//! Content-addressed filesystem registry (`index.yaml` + `blobs/sha256/<hex>.bundle`).

use crate::bundle::{self, BundleSummary};
use srx_sn::ir::TargetProfile;
use srx_sn::sha256::sha256_hex;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_INDEX_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_BUNDLE_BLOB_BYTES: usize = 64 * 1024 * 1024;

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

pub(crate) fn validate_sha256_hex(sha256: &str) -> Result<(), String> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!("Invalid SHA-256 digest '{sha256}'."));
    }
    Ok(())
}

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
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let base_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("registry");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(".{base_name}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
        }
        match opts.open(&tmp_path) {
            Ok(file) => {
                opened = Some((tmp_path, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Failed creating temp file '{}': {err}",
                    tmp_path.display()
                ));
            }
        }
    }
    let Some((tmp_path, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp file for '{}'.",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("Failed stating temp file '{}': {e}", tmp_path.display()))?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "Temp file '{}' is not a regular file.",
                tmp_path.display()
            ));
        }
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing '{}': {e}", tmp_path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing '{}': {e}", tmp_path.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = check_target_not_symlink(path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed committing '{}' -> '{}': {err}",
            tmp_path.display(),
            path.display()
        ));
    }
    Ok(())
}

/// One immutable release entry in `index.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryEntry {
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub manifest_sha256: String,
    pub lock_sha256: String,
    pub module_count: u32,
    pub mcu_ready: bool,
    pub yanked: bool,
}

/// Result of auditing every blob referenced in `index.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditReport {
    pub total_entries: usize,
    pub verified: usize,
    pub failures: Vec<String>,
}

/// Local `SHA-256` content-addressed Shulni package registry.
#[derive(Clone, Debug)]
pub struct RegistryStore {
    root: PathBuf,
}

impl RegistryStore {
    /// Opens (or initializes on first write) a registry rooted at `root`.
    pub fn open(root: PathBuf) -> Self {
        Self { root }
    }

    /// Returns the registry root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index.yaml")
    }

    fn blob_path(&self, sha256: &str) -> Result<PathBuf, String> {
        validate_sha256_hex(sha256)?;
        Ok(self
            .root
            .join("blobs")
            .join("sha256")
            .join(format!("{sha256}.bundle")))
    }

    /// Lists all published entries sorted deterministically by `(name, version)`.
    pub fn list(&self) -> Result<Vec<RegistryEntry>, String> {
        let path = self.index_path();
        match fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", path.display()));
            }
        }
        let bytes = read_regular_file_capped(&path, MAX_INDEX_YAML_BYTES)?;
        let raw = String::from_utf8(bytes)
            .map_err(|e| format!("Failed decoding UTF-8 in '{}': {e}", path.display()))?;
        parse_index_yaml(&raw)
    }

    fn save_index(&self, mut entries: Vec<RegistryEntry>) -> Result<(), String> {
        for e in &entries {
            validate_yaml_scalar("name", &e.name, false)?;
            validate_yaml_scalar("version", &e.version, false)?;
            validate_yaml_scalar("sha256", &e.sha256, false)?;
            validate_yaml_scalar("manifest_sha256", &e.manifest_sha256, true)?;
            validate_yaml_scalar("lock_sha256", &e.lock_sha256, true)?;
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.version.cmp(&b.version)));
        ensure_safe_dir_nofollow(&self.root)?;
        let rendered = render_index_yaml(&entries);
        let path = self.index_path();
        write_atomic_nofollow(&path, rendered.as_bytes())?;
        Ok(())
    }

    /// Packs, verifies, stores immutably, and indexes one `.sn` package release.
    pub fn publish(
        &self,
        manifest_path: &Path,
        profile: TargetProfile,
    ) -> Result<RegistryEntry, String> {
        let packed = bundle::pack_package(manifest_path, profile)?;
        let mut entries = self.list()?;
        if let Some(existing) = entries
            .iter()
            .find(|e| e.name == packed.name && e.version == packed.version)
        {
            if existing.sha256 == packed.bundle_sha256 {
                return Ok(existing.clone());
            }
            return Err(format!(
                "Immutable release conflict for {}@{}: existing {}, new {}.",
                packed.name, packed.version, existing.sha256, packed.bundle_sha256
            ));
        }

        let blob_path = self.blob_path(&packed.bundle_sha256)?;
        match fs::symlink_metadata(&blob_path) {
            Ok(_) => {
                let existing_bytes = read_regular_file_capped(&blob_path, MAX_BUNDLE_BLOB_BYTES)?;
                let actual = sha256_hex(&existing_bytes);
                if actual != packed.bundle_sha256 {
                    return Err(format!(
                        "Existing blob '{}' failed integrity check (got {actual}).",
                        blob_path.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                write_atomic_nofollow(&blob_path, &packed.bundle_bytes)?;
            }
            Err(err) => {
                return Err(format!(
                    "Failed inspecting '{}': {err}",
                    blob_path.display()
                ));
            }
        }

        let entry = RegistryEntry {
            name: packed.name,
            version: packed.version,
            sha256: packed.bundle_sha256,
            manifest_sha256: packed.manifest_sha256,
            lock_sha256: packed.lock_sha256,
            module_count: packed.module_count,
            mcu_ready: packed.mcu_ready,
            yanked: false,
        };
        entries.push(entry.clone());
        self.save_index(entries)?;
        Ok(entry)
    }

    /// Reads and verifies the raw bundle bytes for `name@version` without unpacking.
    pub fn read_bundle_bytes(
        &self,
        name: &str,
        version: &str,
        allow_yanked: bool,
    ) -> Result<(RegistryEntry, Vec<u8>), String> {
        let entries = self.list()?;
        let entry = entries
            .into_iter()
            .find(|e| e.name == name && e.version == version)
            .ok_or_else(|| format!("Package {name}@{version} not found in registry."))?;
        if entry.yanked && !allow_yanked {
            return Err(format!(
                "Package {name}@{version} is yanked (pass --allow-yanked to override)."
            ));
        }
        let blob_path = self.blob_path(&entry.sha256)?;
        let bytes = read_regular_file_capped(&blob_path, MAX_BUNDLE_BLOB_BYTES)?;
        Ok((entry, bytes))
    }

    /// Fetches, verifies `SHA-256` and index metadata, and unpacks `name@version` into `dest_dir`.
    pub fn fetch(
        &self,
        name: &str,
        version: &str,
        dest_dir: &Path,
        allow_yanked: bool,
    ) -> Result<BundleSummary, String> {
        let (entry, bytes) = self.read_bundle_bytes(name, version, allow_yanked)?;
        let (summary, _) = bundle::parse_and_verify_bundle(&bytes, &entry.sha256)?;
        verify_entry_matches_summary(&entry, &summary)?;
        bundle::verify_and_unpack_bundle(&bytes, &entry.sha256, dest_dir)
    }

    /// Marks `name@version` as yanked in `index.yaml` without deleting the immutable blob.
    pub fn yank(&self, name: &str, version: &str) -> Result<(), String> {
        let mut entries = self.list()?;
        let entry = entries
            .iter_mut()
            .find(|e| e.name == name && e.version == version)
            .ok_or_else(|| format!("Package {name}@{version} not found in registry."))?;
        entry.yanked = true;
        self.save_index(entries)
    }

    /// Verifies every indexed entry has an intact content-addressed blob and valid file hashes.
    pub fn audit_all(&self) -> Result<AuditReport, String> {
        let entries = self.list()?;
        let mut verified = 0usize;
        let mut failures = Vec::new();
        for entry in &entries {
            let blob_path = match self.blob_path(&entry.sha256) {
                Ok(p) => p,
                Err(err) => {
                    failures.push(format!("{}@{}: {err}", entry.name, entry.version));
                    continue;
                }
            };
            let bytes = match read_regular_file_capped(&blob_path, MAX_BUNDLE_BLOB_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    failures.push(format!(
                        "{}@{}: missing or unsafe blob ({e})",
                        entry.name, entry.version
                    ));
                    continue;
                }
            };
            match bundle::parse_and_verify_bundle(&bytes, &entry.sha256) {
                Ok((summary, _)) => match verify_entry_matches_summary(entry, &summary) {
                    Ok(()) => verified += 1,
                    Err(err) => failures.push(format!("{}@{}: {err}", entry.name, entry.version)),
                },
                Err(err) => {
                    failures.push(format!("{}@{}: {err}", entry.name, entry.version));
                }
            }
        }
        Ok(AuditReport {
            total_entries: entries.len(),
            verified,
            failures,
        })
    }
}

/// Verifies all indexed metadata fields match the authenticated bundle header.
pub(crate) fn verify_entry_matches_summary(
    entry: &RegistryEntry,
    summary: &BundleSummary,
) -> Result<(), String> {
    if summary.name != entry.name || summary.version != entry.version {
        return Err(format!(
            "metadata mismatch: expected {}@{}, bundle has {}@{}",
            entry.name, entry.version, summary.name, summary.version
        ));
    }
    if summary.manifest_sha256 != entry.manifest_sha256 {
        return Err(format!(
            "manifest_sha256 mismatch: expected {}, bundle has {}",
            entry.manifest_sha256, summary.manifest_sha256
        ));
    }
    if summary.lock_sha256 != entry.lock_sha256 {
        return Err(format!(
            "lock_sha256 mismatch: expected {}, bundle has {}",
            entry.lock_sha256, summary.lock_sha256
        ));
    }
    if summary.module_count != entry.module_count {
        return Err(format!(
            "module_count mismatch: expected {}, bundle has {}",
            entry.module_count, summary.module_count
        ));
    }
    if summary.mcu_ready != entry.mcu_ready {
        return Err(format!(
            "mcu_ready mismatch: expected {}, bundle has {}",
            entry.mcu_ready, summary.mcu_ready
        ));
    }
    Ok(())
}

fn validate_yaml_scalar(field: &str, value: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && value.is_empty() {
        return Err(format!("index.yaml field '{field}' must not be empty."));
    }
    if value.contains('\n') || value.contains('\r') || value.contains('\0') || value.contains('"') {
        return Err(format!(
            "Invalid character rejected in index.yaml field '{field}'."
        ));
    }
    Ok(())
}

fn unquote_yaml(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        inner.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn render_index_yaml(entries: &[RegistryEntry]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "schema_version: 1");
    let _ = writeln!(out, "entries:");
    for e in entries {
        let _ = writeln!(out, "  - name: \"{}\"", e.name);
        let _ = writeln!(out, "    version: \"{}\"", e.version);
        let _ = writeln!(out, "    sha256: \"{}\"", e.sha256);
        let _ = writeln!(out, "    manifest_sha256: \"{}\"", e.manifest_sha256);
        let _ = writeln!(out, "    lock_sha256: \"{}\"", e.lock_sha256);
        let _ = writeln!(out, "    module_count: {}", e.module_count);
        let _ = writeln!(out, "    mcu_ready: {}", e.mcu_ready);
        let _ = writeln!(out, "    yanked: {}", e.yanked);
    }
    out
}

fn parse_strict_yaml_bool(key: &str, raw: &str) -> Result<bool, String> {
    match raw.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "Invalid boolean for {key} in index.yaml: expected 'true' or 'false', got '{other}'."
        )),
    }
}

struct PartialRegistryEntry {
    name: String,
    version: Option<String>,
    sha256: Option<String>,
    manifest_sha256: Option<String>,
    lock_sha256: Option<String>,
    module_count: Option<u32>,
    mcu_ready: Option<bool>,
    yanked: Option<bool>,
}

impl PartialRegistryEntry {
    fn new(name: String) -> Result<Self, String> {
        validate_yaml_scalar("name", &name, false)?;
        Ok(Self {
            name,
            version: None,
            sha256: None,
            manifest_sha256: None,
            lock_sha256: None,
            module_count: None,
            mcu_ready: None,
            yanked: None,
        })
    }

    fn set_unique<T>(slot: &mut Option<T>, field: &str, value: T) -> Result<(), String> {
        if slot.is_some() {
            return Err(format!("Duplicate '{field}' key in index.yaml entry."));
        }
        *slot = Some(value);
        Ok(())
    }

    fn finalize(self) -> Result<RegistryEntry, String> {
        let version = self
            .version
            .ok_or_else(|| format!("Missing 'version' for index.yaml entry '{}'.", self.name))?;
        let sha256 = self
            .sha256
            .ok_or_else(|| format!("Missing 'sha256' for index.yaml entry '{}'.", self.name))?;
        let manifest_sha256 = self.manifest_sha256.ok_or_else(|| {
            format!(
                "Missing 'manifest_sha256' for index.yaml entry '{}'.",
                self.name
            )
        })?;
        let lock_sha256 = self.lock_sha256.ok_or_else(|| {
            format!(
                "Missing 'lock_sha256' for index.yaml entry '{}'.",
                self.name
            )
        })?;
        let module_count = self.module_count.ok_or_else(|| {
            format!(
                "Missing 'module_count' for index.yaml entry '{}'.",
                self.name
            )
        })?;
        let mcu_ready = self
            .mcu_ready
            .ok_or_else(|| format!("Missing 'mcu_ready' for index.yaml entry '{}'.", self.name))?;
        let yanked = self
            .yanked
            .ok_or_else(|| format!("Missing 'yanked' for index.yaml entry '{}'.", self.name))?;
        Ok(RegistryEntry {
            name: self.name,
            version,
            sha256,
            manifest_sha256,
            lock_sha256,
            module_count,
            mcu_ready,
            yanked,
        })
    }
}

fn parse_index_yaml(yaml: &str) -> Result<Vec<RegistryEntry>, String> {
    let mut entries = Vec::new();
    let mut seen_releases = BTreeSet::new();
    let mut cur: Option<PartialRegistryEntry> = None;
    let mut schema_version: Option<u32> = None;
    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "entries:" {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("schema_version:") {
            if cur.is_some() {
                return Err(
                    "index.yaml schema_version must appear at top level before entries.".to_owned(),
                );
            }
            if schema_version.is_some() {
                return Err("Duplicate schema_version in index.yaml.".to_owned());
            }
            let ver = rest.trim().parse::<u32>().map_err(|e| {
                format!(
                    "Malformed schema_version '{}' in index.yaml: {e}",
                    rest.trim()
                )
            })?;
            if ver != 1 {
                return Err(format!(
                    "Unsupported index.yaml schema_version: expected 1, got {ver}."
                ));
            }
            schema_version = Some(ver);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if let Some(prev) = cur.take() {
                let finalized = prev.finalize()?;
                if !seen_releases.insert((finalized.name.clone(), finalized.version.clone())) {
                    return Err(format!(
                        "Duplicate release entry '{}@{}' in index.yaml.",
                        finalized.name, finalized.version
                    ));
                }
                entries.push(finalized);
            }
            cur = Some(PartialRegistryEntry::new(unquote_yaml(rest))?);
            continue;
        }
        let Some(entry) = cur.as_mut() else {
            return Err(format!("Unexpected line in index.yaml: '{trimmed}'."));
        };
        if let Some(rest) = trimmed.strip_prefix("version:") {
            let val = unquote_yaml(rest);
            validate_yaml_scalar("version", &val, false)?;
            PartialRegistryEntry::set_unique(&mut entry.version, "version", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
            let val = unquote_yaml(rest);
            validate_yaml_scalar("sha256", &val, false)?;
            PartialRegistryEntry::set_unique(&mut entry.sha256, "sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("manifest_sha256:") {
            let val = unquote_yaml(rest);
            validate_yaml_scalar("manifest_sha256", &val, true)?;
            PartialRegistryEntry::set_unique(&mut entry.manifest_sha256, "manifest_sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("lock_sha256:") {
            let val = unquote_yaml(rest);
            validate_yaml_scalar("lock_sha256", &val, true)?;
            PartialRegistryEntry::set_unique(&mut entry.lock_sha256, "lock_sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("module_count:") {
            let val = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Bad module_count '{rest}': {e}"))?;
            PartialRegistryEntry::set_unique(&mut entry.module_count, "module_count", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
            let val = parse_strict_yaml_bool("mcu_ready", rest)?;
            PartialRegistryEntry::set_unique(&mut entry.mcu_ready, "mcu_ready", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("yanked:") {
            let val = parse_strict_yaml_bool("yanked", rest)?;
            PartialRegistryEntry::set_unique(&mut entry.yanked, "yanked", val)?;
        } else {
            return Err(format!("Unknown index.yaml key: '{trimmed}'."));
        }
    }
    if let Some(last) = cur.take() {
        let finalized = last.finalize()?;
        if !seen_releases.insert((finalized.name.clone(), finalized.version.clone())) {
            return Err(format!(
                "Duplicate release entry '{}@{}' in index.yaml.",
                finalized.name, finalized.version
            ));
        }
        entries.push(finalized);
    }
    if schema_version != Some(1) {
        return Err("Missing index.yaml schema_version: expected 1.".to_owned());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-reg-store-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn rejects_path_traversal_and_malformed_sha256_in_index() -> Result<(), String> {
        let root = unique_temp_dir("traversal");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let crafted = "\
schema_version: 1
entries:
  - name: \"evil\"
    version: \"0.1.0\"
    sha256: \"../../../../etc/passwd\"
    manifest_sha256: \"0\"
    lock_sha256: \"0\"
    module_count: 1
    mcu_ready: true
    yanked: false
";
        fs::write(root.join("index.yaml"), crafted).map_err(|e| e.to_string())?;
        let store = RegistryStore::open(root.clone());
        let read_err = store.read_bundle_bytes("evil", "0.1.0", true);
        assert!(read_err.is_err());
        let audit = store.audit_all()?;
        assert_eq!(audit.total_entries, 1);
        assert_eq!(audit.verified, 0);
        assert_eq!(audit.failures.len(), 1);
        assert!(validate_sha256_hex("A".repeat(64).as_str()).is_err());
        assert!(validate_sha256_hex("0".repeat(63).as_str()).is_err());
        assert!(validate_sha256_hex("0".repeat(64).as_str()).is_ok());
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_index_and_symlink_blob() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let root = unique_temp_dir("symlink");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let outside = root.join("outside.yaml");
        fs::write(&outside, "schema_version: 1\nentries:\n").map_err(|e| e.to_string())?;
        symlink(&outside, root.join("index.yaml")).map_err(|e| e.to_string())?;
        let store = RegistryStore::open(root.clone());
        assert!(store.list().is_err());
        assert!(store.save_index(Vec::new()).is_err());

        let _ = fs::remove_file(root.join("index.yaml"));
        let digest = "a".repeat(64);
        let index = format!(
            "schema_version: 1\nentries:\n  - name: \"sym\"\n    version: \"0.1.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        fs::write(root.join("index.yaml"), index).map_err(|e| e.to_string())?;
        let blobs_dir = root.join("blobs").join("sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
        symlink(&outside, blobs_dir.join(format!("{digest}.bundle"))).map_err(|e| e.to_string())?;
        assert!(store.read_bundle_bytes("sym", "0.1.0", true).is_err());
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn fetch_and_audit_reject_index_to_bundle_substitution_and_metadata_mismatch()
    -> Result<(), String> {
        let root = unique_temp_dir("substitution");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let payload = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
        let (bytes, sha) = bundle::encode_bundle(
            "good",
            "1.0.0",
            "mhash",
            "lhash",
            true,
            1,
            vec![bundle::BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: sha256_hex(&payload),
                bytes: payload,
            }],
        )?;
        let blobs_dir = root.join("blobs").join("sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
        fs::write(blobs_dir.join(format!("{sha}.bundle")), &bytes).map_err(|e| e.to_string())?;

        // Claim the valid blob belongs to evil@1.0.0.
        let substituted_index = format!(
            "schema_version: 1\nentries:\n  - name: \"evil\"\n    version: \"1.0.0\"\n    sha256: \"{sha}\"\n    manifest_sha256: \"mhash\"\n    lock_sha256: \"lhash\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        fs::write(root.join("index.yaml"), substituted_index).map_err(|e| e.to_string())?;
        let store = RegistryStore::open(root.clone());
        let dest = root.join("unpacked_evil");
        assert!(store.fetch("evil", "1.0.0", &dest, false).is_err());
        assert!(
            !dest.exists(),
            "fetch must fail before creating destination directory"
        );
        let audit = store.audit_all()?;
        assert_eq!(audit.verified, 0);
        assert_eq!(audit.failures.len(), 1);

        // Correct name/version, tampered mcu_ready/manifest_sha256/module_count.
        for (mhash, mod_cnt, mcu) in [("wrong", 1, true), ("mhash", 2, true), ("mhash", 1, false)] {
            let bad_meta = format!(
                "schema_version: 1\nentries:\n  - name: \"good\"\n    version: \"1.0.0\"\n    sha256: \"{sha}\"\n    manifest_sha256: \"{mhash}\"\n    lock_sha256: \"lhash\"\n    module_count: {mod_cnt}\n    mcu_ready: {mcu}\n    yanked: false\n"
            );
            fs::write(root.join("index.yaml"), bad_meta).map_err(|e| e.to_string())?;
            assert!(store.fetch("good", "1.0.0", &dest, false).is_err());
            assert!(!dest.exists());
            let rpt = store.audit_all()?;
            assert_eq!(rpt.verified, 0);
            assert_eq!(rpt.failures.len(), 1);
        }

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn parse_index_yaml_rejects_duplicates_and_missing_fields() {
        let digest = "a".repeat(64);
        let dup_release = format!(
            "schema_version: 1\nentries:\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&dup_release).is_err());

        let dup_key = format!(
            "schema_version: 1\nentries:\n  - name: \"a\"\n    version: \"1.0.0\"\n    version: \"2.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&dup_key).is_err());

        let missing_key = format!(
            "schema_version: 1\nentries:\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n"
        );
        assert!(parse_index_yaml(&missing_key).is_err());
    }
}
