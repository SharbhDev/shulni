//! Content-addressed filesystem registry (`index.yaml` + `blobs/sha256/<hex>.bundle`).

use crate::bundle::{self, BundleSummary};
use crate::profile::TargetProfile;
use crate::sha256::sha256_hex;
use crate::{
    ensure_safe_dir_nofollow, ensure_safe_dir_under, has_control_or_invisible,
    read_regular_file_capped, reject_symlink_dir, verify_existing_dir_chain, write_atomic_nofollow,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_INDEX_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_INDEX_ENTRIES: usize = 16_384;
const MAX_INDEX_SCALAR_BYTES: usize = 4_096;
const MAX_BUNDLE_BLOB_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn validate_sha256_hex(sha256: &str) -> Result<(), String> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!(
            "Invalid SHA-256 digest '{}'.",
            crate::sanitize_err_token(sha256)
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
        match fs::symlink_metadata(&self.root) {
            Ok(_) => reject_symlink_dir(&self.root)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(format!(
                    "Failed inspecting '{}': {err}",
                    self.root.display()
                ));
            }
        }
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
        if entries.len() > MAX_INDEX_ENTRIES {
            return Err(format!(
                "index.yaml exceeds maximum entry count ({MAX_INDEX_ENTRIES})."
            ));
        }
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
        write_atomic_nofollow(&path, rendered.as_bytes(), "registry")?;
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
                if existing.manifest_sha256 != packed.manifest_sha256
                    || existing.lock_sha256 != packed.lock_sha256
                    || existing.module_count != packed.module_count
                    || existing.mcu_ready != packed.mcu_ready
                {
                    return Err(format!(
                        "Indexed metadata drift for {}@{}: index does not match packed bundle.",
                        packed.name, packed.version
                    ));
                }
                verify_existing_dir_chain(&self.root, Path::new("blobs/sha256"))?;
                let blob_path = self.blob_path(&existing.sha256)?;
                let existing_bytes = read_regular_file_capped(&blob_path, MAX_BUNDLE_BLOB_BYTES)?;
                let actual = sha256_hex(&existing_bytes);
                if actual != existing.sha256 {
                    return Err(format!(
                        "Existing blob '{}' failed integrity check (got {actual}).",
                        blob_path.display()
                    ));
                }
                return Ok(existing.clone());
            }
            return Err(format!(
                "Immutable release conflict for {}@{}: existing {}, new {}.",
                packed.name, packed.version, existing.sha256, packed.bundle_sha256
            ));
        }

        if entries.len() >= MAX_INDEX_ENTRIES {
            return Err(format!(
                "index.yaml exceeds maximum entry count ({MAX_INDEX_ENTRIES})."
            ));
        }

        ensure_safe_dir_under(&self.root, Path::new("blobs/sha256"))?;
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
                write_atomic_nofollow(&blob_path, &packed.bundle_bytes, "registry")?;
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
        verify_existing_dir_chain(&self.root, Path::new("blobs/sha256"))?;
        let blob_path = self.blob_path(&entry.sha256)?;
        let bytes = read_regular_file_capped(&blob_path, MAX_BUNDLE_BLOB_BYTES)?;
        let actual = sha256_hex(&bytes);
        if actual != entry.sha256 {
            return Err(format!(
                "Blob SHA-256 mismatch for {name}@{version}: expected {}, got {actual}.",
                entry.sha256
            ));
        }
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
        let (summary, files) = bundle::parse_and_verify_bundle(&bytes, &entry.sha256)?;
        verify_entry_matches_summary(&entry, &summary)?;
        bundle::unpack_verified_files(&files, dest_dir)?;
        Ok(summary)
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
            if let Err(err) = verify_existing_dir_chain(&self.root, Path::new("blobs/sha256")) {
                failures.push(format!("{}@{}: {err}", entry.name, entry.version));
                continue;
            }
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
    if !allow_empty && value.trim().is_empty() {
        return Err(format!("index.yaml field '{field}' must not be empty."));
    }
    if value.len() > MAX_INDEX_SCALAR_BYTES {
        return Err(format!(
            "index.yaml field '{field}' exceeds {MAX_INDEX_SCALAR_BYTES} byte cap."
        ));
    }
    if value != value.trim()
        || has_control_or_invisible(value)
        || value.contains('"')
        || value.contains('\\')
    {
        return Err(format!(
            "Invalid character rejected in index.yaml field '{field}'."
        ));
    }
    Ok(())
}

fn unquote_yaml(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') || trimmed.ends_with('"') {
        if trimmed.len() >= 2
            && let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
            && !inner.contains('"')
        {
            return Ok(inner.to_owned());
        }
        return Err(format!(
            "Unbalanced or malformed quotes in index.yaml value '{}'.",
            crate::sanitize_err_token(trimmed)
        ));
    }
    if trimmed.starts_with('\'') || trimmed.ends_with('\'') {
        if trimmed.len() >= 2
            && let Some(inner) = trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
            && !inner.contains('\'')
        {
            return Ok(inner.to_owned());
        }
        return Err(format!(
            "Unbalanced or malformed single quotes in index.yaml value '{}'.",
            crate::sanitize_err_token(trimmed)
        ));
    }
    Ok(trimmed.to_owned())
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
            "Invalid boolean for {key} in index.yaml: expected 'true' or 'false', got '{}'.",
            crate::sanitize_err_token(other)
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
    if crate::has_disallowed_doc_char(yaml) {
        return Err("index.yaml contains disallowed control or invisible characters.".to_owned());
    }
    let mut entries = Vec::new();
    let mut seen_releases = BTreeSet::new();
    let mut cur: Option<PartialRegistryEntry> = None;
    let mut schema_version: Option<u32> = None;
    let mut seen_entries_header = false;
    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "entries:" {
            if seen_entries_header || cur.is_some() {
                return Err("Duplicate or misplaced 'entries:' header in index.yaml.".to_owned());
            }
            seen_entries_header = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("schema_version:") {
            if cur.is_some() || seen_entries_header {
                return Err(
                    "index.yaml schema_version must appear at top level before entries.".to_owned(),
                );
            }
            if schema_version.is_some() {
                return Err("Duplicate schema_version in index.yaml.".to_owned());
            }
            let ver = crate::parse_strict_unsigned_u32("schema_version", rest)?;
            if ver != 1 {
                return Err(format!(
                    "Unsupported index.yaml schema_version: expected 1, got {ver}."
                ));
            }
            schema_version = Some(ver);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if !seen_entries_header {
                return Err("index.yaml entry appears before 'entries:' header.".to_owned());
            }
            if let Some(prev) = cur.take() {
                let finalized = prev.finalize()?;
                if entries.len() >= MAX_INDEX_ENTRIES {
                    return Err(format!(
                        "index.yaml entry count exceeds cap {MAX_INDEX_ENTRIES}."
                    ));
                }
                if !seen_releases.insert((finalized.name.clone(), finalized.version.clone())) {
                    return Err(format!(
                        "Duplicate release entry '{}@{}' in index.yaml.",
                        finalized.name, finalized.version
                    ));
                }
                entries.push(finalized);
            }
            cur = Some(PartialRegistryEntry::new(unquote_yaml(rest)?)?);
            continue;
        }
        let Some(entry) = cur.as_mut() else {
            return Err(format!(
                "Unexpected line in index.yaml: '{}'.",
                crate::sanitize_err_token(trimmed)
            ));
        };
        if let Some(rest) = trimmed.strip_prefix("version:") {
            let val = unquote_yaml(rest)?;
            validate_yaml_scalar("version", &val, false)?;
            PartialRegistryEntry::set_unique(&mut entry.version, "version", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
            let val = unquote_yaml(rest)?;
            validate_yaml_scalar("sha256", &val, false)?;
            PartialRegistryEntry::set_unique(&mut entry.sha256, "sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("manifest_sha256:") {
            let val = unquote_yaml(rest)?;
            validate_yaml_scalar("manifest_sha256", &val, true)?;
            PartialRegistryEntry::set_unique(&mut entry.manifest_sha256, "manifest_sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("lock_sha256:") {
            let val = unquote_yaml(rest)?;
            validate_yaml_scalar("lock_sha256", &val, true)?;
            PartialRegistryEntry::set_unique(&mut entry.lock_sha256, "lock_sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("module_count:") {
            let val = crate::parse_strict_unsigned_u32("module_count", rest)?;
            PartialRegistryEntry::set_unique(&mut entry.module_count, "module_count", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
            let val = parse_strict_yaml_bool("mcu_ready", rest)?;
            PartialRegistryEntry::set_unique(&mut entry.mcu_ready, "mcu_ready", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("yanked:") {
            let val = parse_strict_yaml_bool("yanked", rest)?;
            PartialRegistryEntry::set_unique(&mut entry.yanked, "yanked", val)?;
        } else {
            return Err(format!(
                "Unknown index.yaml key: '{}'.",
                crate::sanitize_err_token(trimmed)
            ));
        }
    }
    if let Some(last) = cur.take() {
        let finalized = last.finalize()?;
        if entries.len() >= MAX_INDEX_ENTRIES {
            return Err(format!(
                "index.yaml entry count exceeds cap {MAX_INDEX_ENTRIES}."
            ));
        }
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
    if !seen_entries_header {
        return Err("Missing 'entries:' header in index.yaml.".to_owned());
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
        let seq = crate::next_temp_seq();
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

        // Symlinked intermediate `blobs` directory must also be rejected.
        let _ = fs::remove_dir_all(root.join("blobs"));
        let ext_blobs = root.join("ext_blobs");
        fs::create_dir_all(ext_blobs.join("sha256")).map_err(|e| e.to_string())?;
        fs::write(
            ext_blobs.join("sha256").join(format!("{digest}.bundle")),
            b"x",
        )
        .map_err(|e| e.to_string())?;
        symlink(&ext_blobs, root.join("blobs")).map_err(|e| e.to_string())?;
        assert!(store.read_bundle_bytes("sym", "0.1.0", true).is_err());
        let audit = store.audit_all()?;
        assert_eq!(audit.verified, 0);
        assert_eq!(audit.failures.len(), 1);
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

        let bidi_name = format!(
            "schema_version: 1\nentries:\n  - name: \"a\u{202E}b\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&bidi_name).is_err());

        let unbalanced_quote = format!(
            "schema_version: 1\nentries:\n  - name: \"a\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&unbalanced_quote).is_err());

        // Strict section ordering and untrimmed/backslash scalars.
        let dup_entries = "schema_version: 1\nentries:\nentries:\n";
        assert!(parse_index_yaml(dup_entries).is_err());

        let schema_after_entries = "entries:\nschema_version: 1\n";
        assert!(parse_index_yaml(schema_after_entries).is_err());

        let entry_before_header = format!(
            "schema_version: 1\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&entry_before_header).is_err());

        let missing_entries_header = "schema_version: 1\n";
        assert!(parse_index_yaml(missing_entries_header).is_err());

        let untrimmed_name = format!(
            "schema_version: 1\nentries:\n  - name: \" a \"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&untrimmed_name).is_err());

        let backslash_name = format!(
            "schema_version: 1\nentries:\n  - name: \"a\\\\b\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&backslash_name).is_err());
    }

    #[test]
    fn idempotent_republish_rejects_missing_blob_and_index_metadata_drift() -> Result<(), String> {
        let root = unique_temp_dir("republish-integrity");
        let pkg_dir = root.join("tiny");
        let src_dir = pkg_dir.join("src");
        fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
        fs::write(
            pkg_dir.join("sn.toml"),
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(src_dir.join("lib.sn"), "pub fn ok() -> U32 ! {} { 1 }\n")
            .map_err(|e| e.to_string())?;
        crate::srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;

        let reg_dir = root.join("reg");
        let store = RegistryStore::open(reg_dir.clone());
        let entry = store.publish(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;
        assert_eq!(
            store.publish(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)?,
            entry
        );

        // Tamper index metadata (flip mcu_ready) while keeping sha256 identical.
        let idx_path = reg_dir.join("index.yaml");
        let orig_idx = fs::read_to_string(&idx_path).map_err(|e| e.to_string())?;
        let drifted_idx = orig_idx.replace("mcu_ready: true", "mcu_ready: false");
        fs::write(&idx_path, drifted_idx).map_err(|e| e.to_string())?;
        assert!(
            store
                .publish(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)
                .is_err()
        );

        // Restore index metadata, then delete blob on disk -> republish must fail closed.
        fs::write(&idx_path, orig_idx).map_err(|e| e.to_string())?;
        let blob_path = reg_dir
            .join("blobs")
            .join("sha256")
            .join(format!("{}.bundle", entry.sha256));
        fs::remove_file(&blob_path).map_err(|e| e.to_string())?;
        assert!(
            store
                .publish(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)
                .is_err()
        );

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn parse_index_yaml_rejects_unbalanced_single_quotes_and_oversized_scalars() {
        let digest = "a".repeat(64);
        let bad_single = format!(
            "schema_version: 1\nentries:\n  - name: 'app\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&bad_single).is_err());

        let huge_name = "n".repeat(MAX_INDEX_SCALAR_BYTES + 1);
        let over_scalar = format!(
            "schema_version: 1\nentries:\n  - name: \"{huge_name}\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&over_scalar).is_err());
    }

    #[test]
    fn parse_index_yaml_rejects_signed_ints_header_abuse_and_comment_controls() {
        let digest = "a".repeat(64);
        for bad in [
            "schema_version: +1\nentries:\n".to_owned(),
            format!(
                "schema_version: 1\nentries:\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: +1\n    mcu_ready: true\n    yanked: false\n"
            ),
            "schema_version: 1\nentries:\nentries:\n".to_owned(),
            format!(
                "schema_version: 1\nentries:\n  - name: \"a\"\n    entries:\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
            ),
            format!(
                "schema_version: 1\n  - name: \"a\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
            ),
            "schema_version: 1\nentries:\n# \u{202E}bidi\n".to_owned(),
            "schema_version: 1\nentries:\n# \0nul\n".to_owned(),
        ] {
            assert!(
                parse_index_yaml(&bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn parse_index_yaml_rejects_backslash_and_missing_entries_header() {
        let digest = "a".repeat(64);
        assert!(validate_yaml_scalar("name", "foo\\", false).is_err());
        assert!(parse_index_yaml("schema_version: 1\n").is_err());
        let bad_name = format!(
            "schema_version: 1\nentries:\n  - name: \"foo\\\"\n    version: \"1.0.0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&bad_name).is_err());
        let bad_ver = format!(
            "schema_version: 1\nentries:\n  - name: \"foo\"\n    version: \"1.0\\0\"\n    sha256: \"{digest}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        assert!(parse_index_yaml(&bad_ver).is_err());
    }

    #[test]
    fn read_bundle_bytes_verifies_blob_sha256_integrity() -> Result<(), String> {
        let root = unique_temp_dir("read-bundle-verify");
        let blobs_dir = root.join("blobs").join("sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
        let payload = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
        let (bytes, sha) = bundle::encode_bundle(
            "verified",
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
        let blob_path = blobs_dir.join(format!("{sha}.bundle"));
        fs::write(&blob_path, &bytes).map_err(|e| e.to_string())?;
        let idx = format!(
            "schema_version: 1\nentries:\n  - name: \"verified\"\n    version: \"1.0.0\"\n    sha256: \"{sha}\"\n    manifest_sha256: \"mhash\"\n    lock_sha256: \"lhash\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        fs::write(root.join("index.yaml"), idx).map_err(|e| e.to_string())?;

        let store = RegistryStore::open(root.clone());
        let (entry, read_bytes) = store.read_bundle_bytes("verified", "1.0.0", false)?;
        assert_eq!(entry.sha256, sha);
        assert_eq!(read_bytes, bytes);

        let mut tampered = bytes;
        if let Some(last) = tampered.last_mut() {
            *last ^= 0xFF;
        }
        fs::write(&blob_path, &tampered).map_err(|e| e.to_string())?;
        let err = store
            .read_bundle_bytes("verified", "1.0.0", false)
            .err()
            .ok_or_else(|| "expected SHA-256 mismatch error".to_owned())?;
        assert!(err.contains("SHA-256 mismatch"), "unexpected error: {err}");

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn store_parser_errors_scrub_secrets_and_escapes() {
        let sha_err = validate_sha256_hex("\x1b[31mSRX-PQC-SK1:sha_canary")
            .err()
            .unwrap_or_default();
        assert!(sha_err.contains("[REDACTED:K-INV-12]"), "err={sha_err:?}");
        assert!(!sha_err.contains("sha_canary"), "leaked: {sha_err:?}");
        assert!(!sha_err.contains('\x1b'), "escape leaked: {sha_err:?}");

        for (yaml, canary) in [
            (
                "schema_version: 1\nentries:\n  - name: \"pkg\"\n    mcu_ready: Bearer idx_bool_canary\n",
                "idx_bool_canary",
            ),
            (
                "schema_version: 1\nentries:\n  - name: \"pkg\"\n    unknown_key: ghp_idx_key_canary\n",
                "idx_key_canary",
            ),
            (
                "schema_version: 1\nentries:\n  - name: \"unterminated SRX-SECRET:idx_quote_canary\n",
                "idx_quote_canary",
            ),
        ] {
            let err = parse_index_yaml(yaml).err().unwrap_or_default();
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "missing redaction for {canary}: {err:?}"
            );
            assert!(!err.contains(canary), "leaked {canary}: {err:?}");
            assert!(!err.contains('\x1b'), "escape leaked: {err:?}");
        }
    }
}
