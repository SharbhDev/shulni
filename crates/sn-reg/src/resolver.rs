//! Transitive dependency resolution and air-gapped `sn.depot.yaml` verification (`ADR-0006`).

use crate::bundle;
use crate::store::{RegistryEntry, RegistryStore};
use srx_sn::ir::TargetProfile;
use srx_sn::pkg;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const DEPOT_FILENAME: &str = "sn.depot.yaml";
const MAX_DEPOT_YAML_BYTES: usize = 16 * 1024 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "linux")]
const UNIX_O_NOFOLLOW: i32 = 0x20000;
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
    let base = path.file_name().and_then(|s| s.to_str()).unwrap_or("depot");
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

/// One pinned package materialized inside an air-gapped offline depot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotEntry {
    pub name: String,
    pub version: String,
    pub dir_name: String,
    pub sha256: String,
    pub mcu_ready: bool,
}

/// Complete offline dependency closure persisted in `sn.depot.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotManifest {
    pub schema_version: u32,
    pub root_name: String,
    pub root_version: String,
    pub packages: Vec<DepotEntry>,
}

fn semver_key(ver: &str) -> (u64, u64, u64, bool, String) {
    let (core, pre) = match ver.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (ver, None),
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    // Stable releases sort strictly higher than prereleases of the same core version.
    (
        major,
        minor,
        patch,
        pre.is_none(),
        pre.unwrap_or("").to_owned(),
    )
}

fn dep_dir_name(dep_name: &str, rel_path: &str) -> Result<String, String> {
    let base = rel_path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && *s != "." && *s != "..");
    let chosen = base
        .map(str::to_owned)
        .unwrap_or_else(|| dep_name.replace('_', "-"));
    bundle::validate_safe_rel_path(&chosen)?;
    if chosen.contains('/') {
        return Err(format!(
            "Depot dir_name must be single segment: '{chosen}'."
        ));
    }
    Ok(chosen)
}

fn pick_latest_version<'a>(
    entries: &'a [RegistryEntry],
    dep_name: &str,
    allow_yanked: bool,
) -> Result<&'a RegistryEntry, String> {
    entries
        .iter()
        .filter(|e| e.name == dep_name && (allow_yanked || !e.yanked))
        .max_by(|a, b| semver_key(&a.version).cmp(&semver_key(&b.version)))
        .ok_or_else(|| format!("Dependency '{dep_name}' not found in registry."))
}

struct ResolvedNode {
    entry: RegistryEntry,
    dir_name: String,
    bundle_bytes: Vec<u8>,
}

struct ResolveCtx<'a> {
    store: &'a RegistryStore,
    all_entries: &'a [RegistryEntry],
    allow_yanked: bool,
    active_stack: Vec<String>,
    resolved: BTreeMap<String, ResolvedNode>,
    topo_order: Vec<String>,
}

impl ResolveCtx<'_> {
    fn visit(&mut self, pkg_name: &str, pkg_version: &str, dir_name: String) -> Result<(), String> {
        if self.active_stack.iter().any(|n| n == pkg_name) {
            let mut chain = self.active_stack.clone();
            chain.push(pkg_name.to_owned());
            return Err(format!("Dependency cycle detected: {}", chain.join(" -> ")));
        }
        if self.resolved.contains_key(pkg_name) {
            return Ok(());
        }

        let (entry, bundle_bytes) =
            self.store
                .read_bundle_bytes(pkg_name, pkg_version, self.allow_yanked)?;
        let (_, files) = bundle::parse_and_verify_bundle(&bundle_bytes, &entry.sha256)?;
        let manifest_bytes = files
            .iter()
            .find(|f| f.rel_path == "sn.toml")
            .ok_or_else(|| format!("Package {pkg_name}@{pkg_version} missing sn.toml."))?;
        let manifest_text = std::str::from_utf8(&manifest_bytes.bytes)
            .map_err(|e| format!("sn.toml for {pkg_name}@{pkg_version} is invalid UTF-8: {e}"))?;
        let manifest = pkg::parse_manifest(manifest_text)
            .map_err(|e| format!("Invalid sn.toml for {pkg_name}@{pkg_version}: {e}"))?;

        self.active_stack.push(pkg_name.to_owned());
        for (dep_key, dep_spec) in &manifest.dependencies {
            let dep_entry = pick_latest_version(self.all_entries, dep_key, self.allow_yanked)?;
            let child_dir = dep_dir_name(dep_key, &dep_spec.path)?;
            self.visit(&dep_entry.name, &dep_entry.version, child_dir)?;
        }
        self.active_stack.pop();

        self.resolved.insert(
            pkg_name.to_owned(),
            ResolvedNode {
                entry,
                dir_name,
                bundle_bytes,
            },
        );
        self.topo_order.push(pkg_name.to_owned());
        Ok(())
    }
}

/// Resolves the transitive dependency closure for `root_name@root_version`, unpacks every
/// verified package into `dest_dir/<dir_name>`, and writes `dest_dir/sn.depot.yaml`.
pub fn resolve_closure(
    store: &RegistryStore,
    root_name: &str,
    root_version: &str,
    dest_dir: &Path,
    allow_yanked: bool,
) -> Result<DepotManifest, String> {
    let all_entries = store.list()?;
    let root_dir_name = dep_dir_name(root_name, "")?;
    let mut ctx = ResolveCtx {
        store,
        all_entries: &all_entries,
        allow_yanked,
        active_stack: Vec::new(),
        resolved: BTreeMap::new(),
        topo_order: Vec::new(),
    };
    ctx.visit(root_name, root_version, root_dir_name)?;
    let ResolveCtx {
        resolved,
        topo_order,
        ..
    } = ctx;

    // Ensure no two packages map to the same output directory name.
    let mut seen_dirs = BTreeSet::new();
    for node in resolved.values() {
        if !seen_dirs.insert(node.dir_name.clone()) {
            return Err(format!("Depot directory collision on '{}'.", node.dir_name));
        }
    }

    ensure_safe_dir_nofollow(dest_dir)?;

    let mut packages = Vec::with_capacity(topo_order.len());
    for pkg_name in &topo_order {
        if let Some(node) = resolved.get(pkg_name) {
            let pkg_out = dest_dir.join(&node.dir_name);
            bundle::verify_and_unpack_bundle(&node.bundle_bytes, &node.entry.sha256, &pkg_out)?;
            packages.push(DepotEntry {
                name: node.entry.name.clone(),
                version: node.entry.version.clone(),
                dir_name: node.dir_name.clone(),
                sha256: node.entry.sha256.clone(),
                mcu_ready: node.entry.mcu_ready,
            });
        }
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.version.cmp(&b.version)));

    let depot = DepotManifest {
        schema_version: 1,
        root_name: root_name.to_owned(),
        root_version: root_version.to_owned(),
        packages,
    };
    let rendered = render_depot_yaml(&depot);
    let depot_path = dest_dir.join(DEPOT_FILENAME);
    write_atomic_nofollow(&depot_path, rendered.as_bytes())?;
    Ok(depot)
}

/// Verifies every materialized package in `depot_dir` against `sn.depot.yaml` and `sn.lock`.
pub fn verify_depot(depot_dir: &Path) -> Result<DepotManifest, String> {
    verify_depot_with_strict_caps(depot_dir, false)
}

/// Verifies every materialized package in `depot_dir` and checks root-anchored capability ceilings.
pub fn verify_depot_with_strict_caps(
    depot_dir: &Path,
    strict_caps: bool,
) -> Result<DepotManifest, String> {
    let dir_meta = fs::symlink_metadata(depot_dir)
        .map_err(|e| format!("Failed inspecting '{}': {e}", depot_dir.display()))?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Err(format!(
            "Refusing to verify symlink or non-directory depot '{}'.",
            depot_dir.display()
        ));
    }
    let depot_path = depot_dir.join(DEPOT_FILENAME);
    let raw_bytes = read_regular_file_capped(&depot_path, MAX_DEPOT_YAML_BYTES)?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|e| format!("Invalid UTF-8 in '{}': {e}", depot_path.display()))?;
    let depot = parse_depot_yaml(&raw)?;
    if depot.schema_version != 1 {
        return Err(format!(
            "Unsupported sn.depot.yaml schema_version {}.",
            depot.schema_version
        ));
    }
    if depot.packages.is_empty() {
        return Err("sn.depot.yaml contains zero packages.".to_owned());
    }

    for entry in &depot.packages {
        bundle::validate_safe_rel_path(&entry.dir_name)?;
        if entry.dir_name.contains('/') {
            return Err(format!("Unsafe depot dir_name '{}'.", entry.dir_name));
        }
        let pkg_dir = depot_dir.join(&entry.dir_name);
        let pkg_meta = fs::symlink_metadata(&pkg_dir)
            .map_err(|e| format!("Failed inspecting '{}': {e}", pkg_dir.display()))?;
        if pkg_meta.file_type().is_symlink() || !pkg_meta.file_type().is_dir() {
            return Err(format!(
                "Refusing symlink or non-directory package dir '{}'.",
                pkg_dir.display()
            ));
        }
        let manifest_path = pkg_dir.join("sn.toml");
        let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|_| {
            format!(
                "Missing materialized manifest '{}' for {}@{}.",
                manifest_path.display(),
                entry.name,
                entry.version
            )
        })?;
        if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
            return Err(format!(
                "Refusing symlink or non-regular manifest '{}' for {}@{}.",
                manifest_path.display(),
                entry.name,
                entry.version
            ));
        }
        let packed =
            bundle::pack_package(&manifest_path, TargetProfile::HostOsSlab).map_err(|e| {
                format!(
                    "Integrity check failed for {}@{}: {e}",
                    entry.name, entry.version
                )
            })?;
        if packed.bundle_sha256 != entry.sha256 {
            return Err(format!(
                "SHA-256 mismatch for materialized {}@{}: expected {}, got {}.",
                entry.name, entry.version, entry.sha256, packed.bundle_sha256
            ));
        }
        if packed.name != entry.name || packed.version != entry.version {
            return Err(format!(
                "Metadata mismatch in '{}': expected {}@{}, found {}@{}.",
                entry.dir_name, entry.name, entry.version, packed.name, packed.version
            ));
        }
    }

    let root_entry = depot
        .packages
        .iter()
        .find(|e| e.name == depot.root_name && e.version == depot.root_version)
        .ok_or_else(|| {
            format!(
                "Root package '{}@{}' missing from sn.depot.yaml.",
                depot.root_name, depot.root_version
            )
        })?;
    let root_manifest = depot_dir.join(&root_entry.dir_name).join("sn.toml");
    let config = srx_sn::CompileConfig {
        depot_dir: Some(depot_dir.to_path_buf()),
        strict_caps,
        ..srx_sn::CompileConfig::default()
    };
    srx_sn::pkg::check_package_with_config(&root_manifest, &config).map_err(|errs| {
        let msgs: Vec<String> = errs
            .iter()
            .map(|d| format!("[{}] {}: {}", d.code, d.file, d.message))
            .collect();
        format!(
            "Depot capability/check failed for {}@{}: {}",
            depot.root_name,
            depot.root_version,
            msgs.join("; ")
        )
    })?;
    Ok(depot)
}

fn unquote_yaml(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        inner.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn render_depot_yaml(depot: &DepotManifest) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "schema_version: {}", depot.schema_version);
    let _ = writeln!(out, "root_name: \"{}\"", depot.root_name);
    let _ = writeln!(out, "root_version: \"{}\"", depot.root_version);
    let _ = writeln!(out, "packages:");
    for p in &depot.packages {
        let _ = writeln!(out, "  - name: \"{}\"", p.name);
        let _ = writeln!(out, "    version: \"{}\"", p.version);
        let _ = writeln!(out, "    dir_name: \"{}\"", p.dir_name);
        let _ = writeln!(out, "    sha256: \"{}\"", p.sha256);
        let _ = writeln!(out, "    mcu_ready: {}", p.mcu_ready);
    }
    out
}

fn parse_depot_yaml(yaml: &str) -> Result<DepotManifest, String> {
    let mut schema_version = 0u32;
    let mut root_name = String::new();
    let mut root_version = String::new();
    let mut packages = Vec::new();
    let mut cur: Option<DepotEntry> = None;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "packages:" {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("schema_version:")
            && cur.is_none()
        {
            schema_version = rest
                .trim()
                .parse::<u32>()
                .map_err(|e| format!("Bad schema_version '{rest}': {e}"))?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_name:")
            && cur.is_none()
        {
            root_name = unquote_yaml(rest);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_version:")
            && cur.is_none()
        {
            root_version = unquote_yaml(rest);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if let Some(prev) = cur.take() {
                packages.push(prev);
            }
            cur = Some(DepotEntry {
                name: unquote_yaml(rest),
                version: String::new(),
                dir_name: String::new(),
                sha256: String::new(),
                mcu_ready: false,
            });
            continue;
        }
        let Some(entry) = cur.as_mut() else {
            return Err(format!("Unexpected line in sn.depot.yaml: '{trimmed}'."));
        };
        if let Some(rest) = trimmed.strip_prefix("version:") {
            entry.version = unquote_yaml(rest);
        } else if let Some(rest) = trimmed.strip_prefix("dir_name:") {
            entry.dir_name = unquote_yaml(rest);
        } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
            entry.sha256 = unquote_yaml(rest);
        } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
            entry.mcu_ready = rest.trim() == "true";
        } else {
            return Err(format!("Unknown sn.depot.yaml key: '{trimmed}'."));
        }
    }
    if let Some(last) = cur.take() {
        packages.push(last);
    }
    Ok(DepotManifest {
        schema_version,
        root_name,
        root_version,
        packages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-reg-resolver-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn verify_depot_rejects_missing_or_empty_depot() -> Result<(), String> {
        let dir = unique_temp_dir("empty");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(
            dir.join(DEPOT_FILENAME),
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n",
        )
        .map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn verify_depot_rejects_symlink_depot_and_manifest() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("symlink");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let real_depot = dir.join("real");
        fs::create_dir_all(&real_depot).map_err(|e| e.to_string())?;
        let sym_depot = dir.join("sym_depot");
        symlink(&real_depot, &sym_depot).map_err(|e| e.to_string())?;
        assert!(verify_depot(&sym_depot).is_err());

        let outside = dir.join("outside.yaml");
        fs::write(&outside, "schema_version: 1\n").map_err(|e| e.to_string())?;
        symlink(&outside, real_depot.join(DEPOT_FILENAME)).map_err(|e| e.to_string())?;
        assert!(verify_depot(&real_depot).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
