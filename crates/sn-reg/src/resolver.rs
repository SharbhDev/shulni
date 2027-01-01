//! Transitive dependency resolution and air-gapped `sn.depot.yaml` verification (`ADR-0006`).

use crate::bundle::{self, BundleFile};
use crate::pkg_local;
use crate::profile::TargetProfile;
use crate::srx_cli;
use crate::store::{RegistryEntry, RegistryStore};
use crate::{
    check_existing_ancestors_not_symlink, check_target_not_symlink, ensure_safe_dir_nofollow,
    has_control_or_invisible, is_symlink_or_reparse, read_regular_file_capped, reject_symlink_dir,
    write_atomic_nofollow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const DEPOT_FILENAME: &str = "sn.depot.yaml";
const MAX_DEPOT_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPOT_SCALAR_BYTES: usize = 4_096;
const MAX_CLOSURE_DEPTH: usize = 128;
const MAX_CLOSURE_PACKAGES: usize = 1_024;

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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PreId {
    Numeric(u64),
    Alpha(String),
}

fn semver_key(ver: &str) -> (u64, u64, u64, bool, Vec<PreId>) {
    let without_build = ver.split_once('+').map_or(ver, |(base, _)| base);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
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
    let pre_ids: Vec<PreId> = match pre {
        Some(p) => p
            .split('.')
            .map(|id| {
                if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
                    id.parse::<u64>()
                        .map(PreId::Numeric)
                        .unwrap_or_else(|_| PreId::Alpha(id.to_owned()))
                } else {
                    PreId::Alpha(id.to_owned())
                }
            })
            .collect(),
        None => Vec::new(),
    };
    // Stable releases sort strictly higher than prereleases of the same core version.
    (major, minor, patch, pre.is_none(), pre_ids)
}

fn validate_safe_depot_dir_name(raw: &str) -> Result<(), String> {
    bundle::validate_safe_rel_path(raw)?;
    if raw.contains('/')
        || raw.starts_with('-')
        || raw.starts_with('.')
        || raw.starts_with(' ')
        || raw.eq_ignore_ascii_case(DEPOT_FILENAME)
    {
        return Err(format!(
            "Unsafe depot dir_name '{}'.",
            crate::sanitize_err_token(raw)
        ));
    }
    Ok(())
}

fn dep_dir_name(dep_name: &str, rel_path: &str) -> Result<String, String> {
    if !rel_path.is_empty()
        && (rel_path.starts_with('/')
            || rel_path.contains('\\')
            || rel_path.contains(':')
            || has_control_or_invisible(rel_path))
    {
        return Err(format!(
            "Unsafe dependency path '{}' for '{}'.",
            crate::sanitize_err_token(rel_path),
            crate::sanitize_err_token(dep_name)
        ));
    }
    let base = rel_path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && *s != "." && *s != "..");
    let chosen = base
        .map(str::to_owned)
        .unwrap_or_else(|| dep_name.replace('_', "-"));
    validate_safe_depot_dir_name(&chosen)?;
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
        .max_by(|a, b| {
            semver_key(&a.version)
                .cmp(&semver_key(&b.version))
                .then_with(|| a.version.cmp(&b.version))
        })
        .ok_or_else(|| format!("Dependency '{dep_name}' not found in registry."))
}

struct ResolvedNode {
    entry: RegistryEntry,
    dir_name: String,
    files: Vec<BundleFile>,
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
        if self.active_stack.len() >= MAX_CLOSURE_DEPTH {
            return Err(format!(
                "Dependency closure depth exceeds cap {MAX_CLOSURE_DEPTH}."
            ));
        }
        if let Some(existing) = self.resolved.get(pkg_name) {
            if existing.entry.version != pkg_version || existing.dir_name != dir_name {
                return Err(format!(
                    "Dependency conflict for '{pkg_name}': resolved {}@{} in '{}', requested {}@{} in '{}'.",
                    existing.entry.name,
                    existing.entry.version,
                    existing.dir_name,
                    pkg_name,
                    pkg_version,
                    dir_name
                ));
            }
            return Ok(());
        }
        if self.resolved.len() >= MAX_CLOSURE_PACKAGES {
            return Err(format!(
                "Dependency closure exceeds {MAX_CLOSURE_PACKAGES} package cap."
            ));
        }

        let (entry, bundle_bytes) =
            self.store
                .read_bundle_bytes(pkg_name, pkg_version, self.allow_yanked)?;
        let (summary, files) = bundle::parse_and_verify_bundle(&bundle_bytes, &entry.sha256)?;
        crate::store::verify_entry_matches_summary(&entry, &summary)?;
        let manifest_bytes = files
            .iter()
            .find(|f| f.rel_path == "sn.toml")
            .ok_or_else(|| format!("Package {pkg_name}@{pkg_version} missing sn.toml."))?;
        if manifest_bytes.sha256 != entry.manifest_sha256 {
            return Err(format!(
                "Embedded sn.toml SHA-256 mismatch for {pkg_name}@{pkg_version}: expected {}, got {}.",
                entry.manifest_sha256, manifest_bytes.sha256
            ));
        }
        let manifest_text = std::str::from_utf8(&manifest_bytes.bytes)
            .map_err(|e| format!("sn.toml for {pkg_name}@{pkg_version} is invalid UTF-8: {e}"))?;
        let manifest = pkg_local::parse_manifest(manifest_text)
            .map_err(|e| format!("Invalid sn.toml for {pkg_name}@{pkg_version}: {e}"))?;
        if manifest.name != pkg_name || manifest.version != pkg_version {
            return Err(format!(
                "Embedded sn.toml identity mismatch: expected {pkg_name}@{pkg_version}, found {}@{}.",
                manifest.name, manifest.version
            ));
        }
        let lock_bytes = files
            .iter()
            .find(|f| f.rel_path == "sn.lock")
            .ok_or_else(|| format!("Package {pkg_name}@{pkg_version} missing sn.lock."))?;
        if lock_bytes.sha256 != entry.lock_sha256 {
            return Err(format!(
                "Embedded sn.lock SHA-256 mismatch for {pkg_name}@{pkg_version}: expected {}, got {}.",
                entry.lock_sha256, lock_bytes.sha256
            ));
        }
        let lock_text = std::str::from_utf8(&lock_bytes.bytes)
            .map_err(|e| format!("sn.lock for {pkg_name}@{pkg_version} is invalid UTF-8: {e}"))?;
        let lock = pkg_local::parse_lockfile(lock_text)
            .map_err(|e| format!("Invalid sn.lock for {pkg_name}@{pkg_version}: {e}"))?;
        if lock.package_name != pkg_name
            || lock.package_version != pkg_version
            || lock.manifest_sha256 != entry.manifest_sha256
        {
            return Err(format!(
                "Embedded sn.lock identity mismatch for {pkg_name}@{pkg_version}."
            ));
        }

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
                files,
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

    // Ensure no two packages map to the same output directory name (case-insensitively).
    let mut seen_dirs = BTreeSet::new();
    for node in resolved.values() {
        if !seen_dirs.insert(node.dir_name.to_ascii_lowercase()) {
            return Err(format!("Depot directory collision on '{}'.", node.dir_name));
        }
    }

    let depot_path = dest_dir.join(DEPOT_FILENAME);
    if check_existing_ancestors_not_symlink(dest_dir)? {
        check_target_not_symlink(&depot_path)?;
        for pkg_name in &topo_order {
            if let Some(node) = resolved.get(pkg_name) {
                let pkg_out = dest_dir.join(&node.dir_name);
                bundle::preflight_unpack_targets(&node.files, &pkg_out)?;
            }
        }
    }

    ensure_safe_dir_nofollow(dest_dir)?;

    let mut packages = Vec::with_capacity(topo_order.len());
    for pkg_name in &topo_order {
        if let Some(node) = resolved.get(pkg_name) {
            let pkg_out = dest_dir.join(&node.dir_name);
            bundle::unpack_verified_files(&node.files, &pkg_out)?;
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
    validate_depot_scalar("root_name", &depot.root_name)?;
    validate_depot_scalar("root_version", &depot.root_version)?;
    for p in &depot.packages {
        validate_depot_scalar("name", &p.name)?;
        validate_depot_scalar("version", &p.version)?;
        validate_depot_scalar("dir_name", &p.dir_name)?;
        validate_depot_scalar("sha256", &p.sha256)?;
    }
    let rendered = render_depot_yaml(&depot);
    write_atomic_nofollow(&depot_path, rendered.as_bytes(), "depot")?;
    Ok(depot)
}

/// Verifies every materialized package in `depot_dir` against `sn.depot.yaml` and `sn.lock`
/// with strict root-anchored capability caps enforced by default.
pub fn verify_depot(depot_dir: &Path) -> Result<DepotManifest, String> {
    verify_depot_with_strict_caps(depot_dir, true)
}

/// Verifies every materialized package in `depot_dir` with strict root-anchored capability caps.
pub fn verify_depot_strict(depot_dir: &Path) -> Result<DepotManifest, String> {
    verify_depot_with_strict_caps(depot_dir, true)
}

/// Verifies every materialized package in `depot_dir` and checks root-anchored capability ceilings.
pub fn verify_depot_with_strict_caps(
    depot_dir: &Path,
    strict_caps: bool,
) -> Result<DepotManifest, String> {
    reject_symlink_dir(depot_dir)?;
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
    if depot.packages.len() > MAX_CLOSURE_PACKAGES {
        return Err(format!(
            "sn.depot.yaml package count {} exceeds cap {MAX_CLOSURE_PACKAGES}.",
            depot.packages.len()
        ));
    }

    let allowed_dirs: BTreeSet<String> = depot
        .packages
        .iter()
        .map(|e| e.dir_name.to_ascii_lowercase())
        .collect();
    let dir_entries = fs::read_dir(depot_dir)
        .map_err(|e| format!("Failed listing '{}': {e}", depot_dir.display()))?;
    for item in dir_entries {
        let item =
            item.map_err(|e| format!("Failed reading entry in '{}': {e}", depot_dir.display()))?;
        let name_os = item.file_name();
        let Some(name_str) = name_os.to_str() else {
            return Err(format!(
                "Non-UTF-8 entry inside depot '{}'.",
                depot_dir.display()
            ));
        };
        let meta = fs::symlink_metadata(item.path())
            .map_err(|e| format!("Failed inspecting '{}': {e}", item.path().display()))?;
        if is_symlink_or_reparse(&meta) {
            return Err(format!(
                "Refusing symlink entry '{}' inside depot.",
                item.path().display()
            ));
        }
        if name_str == DEPOT_FILENAME {
            continue;
        }
        if !meta.file_type().is_dir() || !allowed_dirs.contains(&name_str.to_ascii_lowercase()) {
            return Err(format!(
                "Unexpected untracked entry '{name_str}' inside depot '{}'.",
                depot_dir.display()
            ));
        }
    }

    for entry in &depot.packages {
        crate::store::validate_sha256_hex(&entry.sha256)?;
        validate_safe_depot_dir_name(&entry.dir_name)?;
        let pkg_dir = depot_dir.join(&entry.dir_name);
        let pkg_meta = fs::symlink_metadata(&pkg_dir)
            .map_err(|e| format!("Failed inspecting '{}': {e}", pkg_dir.display()))?;
        if is_symlink_or_reparse(&pkg_meta) || !pkg_meta.file_type().is_dir() {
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
        if is_symlink_or_reparse(&manifest_meta) || !manifest_meta.file_type().is_file() {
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
        if packed.mcu_ready != entry.mcu_ready {
            return Err(format!(
                "mcu_ready mismatch for materialized {}@{}: expected {}, found {}.",
                entry.name, entry.version, entry.mcu_ready, packed.mcu_ready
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
    srx_cli::pkg_check(
        &root_manifest,
        TargetProfile::HostOsSlab,
        false,
        Some(depot_dir),
        strict_caps,
    )
    .map_err(|msg| {
        format!(
            "Depot capability/check failed for {}@{}: {msg}",
            depot.root_name, depot.root_version
        )
    })?;
    Ok(depot)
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
            "Unbalanced or malformed quotes in sn.depot.yaml value '{}'.",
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
            "Unbalanced or malformed single quotes in sn.depot.yaml value '{}'.",
            crate::sanitize_err_token(trimmed)
        ));
    }
    Ok(trimmed.to_owned())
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

fn parse_strict_depot_bool(key: &str, raw: &str) -> Result<bool, String> {
    match raw.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "Invalid boolean for {key} in sn.depot.yaml: expected 'true' or 'false', got '{}'.",
            crate::sanitize_err_token(other)
        )),
    }
}

fn validate_depot_scalar(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("sn.depot.yaml field '{field}' must not be empty."));
    }
    if value.len() > MAX_DEPOT_SCALAR_BYTES {
        return Err(format!(
            "sn.depot.yaml field '{field}' exceeds {MAX_DEPOT_SCALAR_BYTES} byte cap."
        ));
    }
    if value != value.trim()
        || has_control_or_invisible(value)
        || value.contains('"')
        || value.contains('\\')
    {
        return Err(format!(
            "Invalid character rejected in sn.depot.yaml field '{field}'."
        ));
    }
    Ok(())
}

struct PartialDepotEntry {
    name: String,
    version: Option<String>,
    dir_name: Option<String>,
    sha256: Option<String>,
    mcu_ready: Option<bool>,
}

impl PartialDepotEntry {
    fn new(name: String) -> Result<Self, String> {
        validate_depot_scalar("name", &name)?;
        Ok(Self {
            name,
            version: None,
            dir_name: None,
            sha256: None,
            mcu_ready: None,
        })
    }

    fn set_unique<T>(slot: &mut Option<T>, field: &str, value: T) -> Result<(), String> {
        if slot.is_some() {
            return Err(format!("Duplicate '{field}' key in sn.depot.yaml entry."));
        }
        *slot = Some(value);
        Ok(())
    }

    fn finalize(self) -> Result<DepotEntry, String> {
        let version = self
            .version
            .ok_or_else(|| format!("Missing 'version' for depot entry '{}'.", self.name))?;
        let dir_name = self
            .dir_name
            .ok_or_else(|| format!("Missing 'dir_name' for depot entry '{}'.", self.name))?;
        let sha256 = self
            .sha256
            .ok_or_else(|| format!("Missing 'sha256' for depot entry '{}'.", self.name))?;
        let mcu_ready = self
            .mcu_ready
            .ok_or_else(|| format!("Missing 'mcu_ready' for depot entry '{}'.", self.name))?;
        Ok(DepotEntry {
            name: self.name,
            version,
            dir_name,
            sha256,
            mcu_ready,
        })
    }
}

fn push_unique_depot_entry(
    packages: &mut Vec<DepotEntry>,
    seen_names: &mut BTreeSet<String>,
    seen_releases: &mut BTreeSet<(String, String)>,
    seen_dirs: &mut BTreeSet<String>,
    entry: DepotEntry,
) -> Result<(), String> {
    if packages.len() >= MAX_CLOSURE_PACKAGES {
        return Err(format!(
            "sn.depot.yaml package count exceeds cap {MAX_CLOSURE_PACKAGES}."
        ));
    }
    if !seen_names.insert(entry.name.clone()) {
        return Err(format!(
            "Duplicate package name '{}' in sn.depot.yaml.",
            entry.name
        ));
    }
    if !seen_releases.insert((entry.name.clone(), entry.version.clone())) {
        return Err(format!(
            "Duplicate package '{}@{}' in sn.depot.yaml.",
            entry.name, entry.version
        ));
    }
    if !seen_dirs.insert(entry.dir_name.to_ascii_lowercase()) {
        return Err(format!(
            "Duplicate or case-colliding depot dir_name '{}' in sn.depot.yaml.",
            entry.dir_name
        ));
    }
    packages.push(entry);
    Ok(())
}

fn parse_depot_yaml(yaml: &str) -> Result<DepotManifest, String> {
    if crate::has_disallowed_doc_char(yaml) {
        return Err(
            "sn.depot.yaml contains disallowed control or invisible characters.".to_owned(),
        );
    }
    let mut schema_version: Option<u32> = None;
    let mut root_name: Option<String> = None;
    let mut root_version: Option<String> = None;
    let mut packages = Vec::new();
    let mut seen_names = BTreeSet::new();
    let mut seen_releases = BTreeSet::new();
    let mut seen_dirs = BTreeSet::new();
    let mut cur: Option<PartialDepotEntry> = None;
    let mut seen_packages_header = false;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "packages:" {
            if seen_packages_header || cur.is_some() {
                return Err(
                    "Duplicate or misplaced 'packages:' header in sn.depot.yaml.".to_owned(),
                );
            }
            seen_packages_header = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("schema_version:")
            && cur.is_none()
            && !seen_packages_header
        {
            if schema_version.is_some() {
                return Err("Duplicate schema_version in sn.depot.yaml.".to_owned());
            }
            let ver = crate::parse_strict_unsigned_u32("schema_version", rest)?;
            if ver != 1 {
                return Err(format!("Unsupported sn.depot.yaml schema_version {ver}."));
            }
            schema_version = Some(ver);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_name:")
            && cur.is_none()
            && !seen_packages_header
        {
            if root_name.is_some() {
                return Err("Duplicate root_name in sn.depot.yaml.".to_owned());
            }
            let val = unquote_yaml(rest)?;
            validate_depot_scalar("root_name", &val)?;
            root_name = Some(val);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_version:")
            && cur.is_none()
            && !seen_packages_header
        {
            if root_version.is_some() {
                return Err("Duplicate root_version in sn.depot.yaml.".to_owned());
            }
            let val = unquote_yaml(rest)?;
            validate_depot_scalar("root_version", &val)?;
            root_version = Some(val);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if !seen_packages_header {
                return Err("sn.depot.yaml entry appears before 'packages:' header.".to_owned());
            }
            if let Some(prev) = cur.take() {
                push_unique_depot_entry(
                    &mut packages,
                    &mut seen_names,
                    &mut seen_releases,
                    &mut seen_dirs,
                    prev.finalize()?,
                )?;
            }
            cur = Some(PartialDepotEntry::new(unquote_yaml(rest)?)?);
            continue;
        }
        let Some(entry) = cur.as_mut() else {
            return Err(format!(
                "Unexpected line in sn.depot.yaml: '{}'.",
                crate::sanitize_err_token(trimmed)
            ));
        };
        if let Some(rest) = trimmed.strip_prefix("version:") {
            let val = unquote_yaml(rest)?;
            validate_depot_scalar("version", &val)?;
            PartialDepotEntry::set_unique(&mut entry.version, "version", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("dir_name:") {
            let val = unquote_yaml(rest)?;
            validate_depot_scalar("dir_name", &val)?;
            validate_safe_depot_dir_name(&val)?;
            PartialDepotEntry::set_unique(&mut entry.dir_name, "dir_name", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
            let val = unquote_yaml(rest)?;
            validate_depot_scalar("sha256", &val)?;
            crate::store::validate_sha256_hex(&val)?;
            PartialDepotEntry::set_unique(&mut entry.sha256, "sha256", val)?;
        } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
            let val = parse_strict_depot_bool("mcu_ready", rest)?;
            PartialDepotEntry::set_unique(&mut entry.mcu_ready, "mcu_ready", val)?;
        } else {
            return Err(format!(
                "Unknown sn.depot.yaml key: '{}'.",
                crate::sanitize_err_token(trimmed)
            ));
        }
    }
    if let Some(last) = cur.take() {
        push_unique_depot_entry(
            &mut packages,
            &mut seen_names,
            &mut seen_releases,
            &mut seen_dirs,
            last.finalize()?,
        )?;
    }
    let schema_version =
        schema_version.ok_or_else(|| "Missing schema_version in sn.depot.yaml.".to_owned())?;
    let root_name = root_name.ok_or_else(|| "Missing root_name in sn.depot.yaml.".to_owned())?;
    let root_version =
        root_version.ok_or_else(|| "Missing root_version in sn.depot.yaml.".to_owned())?;
    if !seen_packages_header {
        return Err("Missing 'packages:' header in sn.depot.yaml.".to_owned());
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
        let seq = crate::next_temp_seq();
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

    #[test]
    fn parse_depot_yaml_rejects_malformed_booleans_duplicates_and_missing_fields() {
        let sha = "a".repeat(64);
        let bad_bool = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: yes\n"
        );
        assert!(parse_depot_yaml(&bad_bool).is_err());

        let dup_top = format!(
            "schema_version: 1\nschema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&dup_top).is_err());

        let dup_entry_key = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    version: \"0.2.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&dup_entry_key).is_err());

        let missing_entry_key = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n"
        );
        assert!(parse_depot_yaml(&missing_entry_key).is_err());

        let dup_dir = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"same\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n  - name: \"b\"\n    version: \"0.1.0\"\n    dir_name: \"same\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&dup_dir).is_err());

        let dup_name = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a1\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a2\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&dup_name).is_err());
    }

    #[test]
    fn verify_depot_rejects_flipped_mcu_ready_and_duplicate_entry() -> Result<(), String> {
        let dir = unique_temp_dir("mcu-tamper");
        let pkg_dir = dir.join("tiny");
        let src_dir = pkg_dir.join("src");
        fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
        let manifest = "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n";
        let lib = "pub fn answer() -> U32 ! {} { 42 }\n";
        fs::write(pkg_dir.join("sn.toml"), manifest).map_err(|e| e.to_string())?;
        fs::write(src_dir.join("lib.sn"), lib).map_err(|e| e.to_string())?;
        srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;
        let packed = bundle::pack_package(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;
        assert!(packed.mcu_ready);

        let good_yaml = format!(
            "schema_version: 1\nroot_name: \"tiny\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"tiny\"\n    version: \"0.1.0\"\n    dir_name: \"tiny\"\n    sha256: \"{}\"\n    mcu_ready: true\n",
            packed.bundle_sha256
        );
        fs::write(dir.join(DEPOT_FILENAME), good_yaml).map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_ok());

        let flipped_yaml = format!(
            "schema_version: 1\nroot_name: \"tiny\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"tiny\"\n    version: \"0.1.0\"\n    dir_name: \"tiny\"\n    sha256: \"{}\"\n    mcu_ready: false\n",
            packed.bundle_sha256
        );
        fs::write(dir.join(DEPOT_FILENAME), flipped_yaml).map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_err());

        let dup_yaml = format!(
            "schema_version: 1\nroot_name: \"tiny\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"tiny\"\n    version: \"0.1.0\"\n    dir_name: \"tiny\"\n    sha256: \"{}\"\n    mcu_ready: true\n  - name: \"tiny\"\n    version: \"0.1.0\"\n    dir_name: \"tiny2\"\n    sha256: \"{}\"\n    mcu_ready: true\n",
            packed.bundle_sha256, packed.bundle_sha256
        );
        fs::write(dir.join(DEPOT_FILENAME), dup_yaml).map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn semver_key_honors_build_metadata_and_numeric_prerelease_precedence() {
        assert!(semver_key("1.2.3+build.1") > semver_key("1.2.1"));
        assert_eq!(semver_key("1.2.3+build.1"), semver_key("1.2.3+build.99"));
        assert!(semver_key("1.0.0-rc.10") > semver_key("1.0.0-rc.2"));
        assert!(semver_key("1.0.0-alpha.1") < semver_key("1.0.0-alpha.beta"));
        assert!(semver_key("1.0.0-alpha.beta") < semver_key("1.0.0-beta"));
        assert!(semver_key("1.0.0-rc.10") < semver_key("1.0.0"));
        assert_eq!(
            semver_key("1.0.0-alpha.1+meta.1"),
            semver_key("1.0.0-alpha.1")
        );
    }

    #[test]
    fn parse_depot_yaml_rejects_case_colliding_dirs_bidi_and_unbalanced_quotes() {
        let sha = "a".repeat(64);
        let case_dir = format!(
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"Pkg\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n  - name: \"b\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&case_dir).is_err());

        let bidi_root = format!(
            "schema_version: 1\nroot_name: \"a\u{202E}b\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&bidi_root).is_err());

        let unbalanced = format!(
            "schema_version: 1\nroot_name: \"a\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&unbalanced).is_err());

        // Strict section ordering, untrimmed/backslash scalars, and unsafe dep_dir_name.
        assert!(
            parse_depot_yaml(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\npackages:\n"
            )
            .is_err()
        );
        assert!(
            parse_depot_yaml(
                "schema_version: 1\npackages:\nroot_name: \"a\"\nroot_version: \"0.1.0\"\n"
            )
            .is_err()
        );
        assert!(
            parse_depot_yaml(&format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ))
            .is_err()
        );
        assert!(
            parse_depot_yaml(
                "schema_version: 1\nroot_name: \" a \"\nroot_version: \"0.1.0\"\npackages:\n"
            )
            .is_err()
        );
        assert!(
            parse_depot_yaml(
                "schema_version: 1\nroot_name: \"a\\\\b\"\nroot_version: \"0.1.0\"\npackages:\n"
            )
            .is_err()
        );

        assert!(dep_dir_name("dep", "/etc/passwd").is_err());
        assert!(dep_dir_name("dep", "..\\evil").is_err());
        assert!(dep_dir_name("dep", "C:evil").is_err());
        assert!(dep_dir_name("dep", "../ok\u{202E}").is_err());
        assert_eq!(
            dep_dir_name("sn_base", "../sn-base"),
            Ok("sn-base".to_owned())
        );
    }

    #[test]
    fn pick_latest_version_tie_breaks_deterministically_and_verify_depot_rejects_rogue_dir()
    -> Result<(), String> {
        let e1 = RegistryEntry {
            name: "p".to_owned(),
            version: "1.0.0+build.1".to_owned(),
            sha256: "a".repeat(64),
            manifest_sha256: "0".to_owned(),
            lock_sha256: "0".to_owned(),
            module_count: 1,
            mcu_ready: true,
            yanked: false,
        };
        let e2 = RegistryEntry {
            version: "1.0.0+build.2".to_owned(),
            ..e1.clone()
        };
        let fwd = [e1.clone(), e2.clone()];
        let rev = [e2, e1];
        let picked_fwd = pick_latest_version(&fwd, "p", false)?;
        let picked_rev = pick_latest_version(&rev, "p", false)?;
        assert_eq!(picked_fwd.version, "1.0.0+build.2");
        assert_eq!(picked_rev.version, "1.0.0+build.2");

        let dir = unique_temp_dir("rogue-dir");
        let pkg_dir = dir.join("tiny");
        let src_dir = pkg_dir.join("src");
        fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
        fs::write(
            pkg_dir.join("sn.toml"),
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            src_dir.join("lib.sn"),
            "pub fn answer() -> U32 ! {} { 42 }\n",
        )
        .map_err(|e| e.to_string())?;
        srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;
        let packed = bundle::pack_package(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;
        let yaml = format!(
            "schema_version: 1\nroot_name: \"tiny\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"tiny\"\n    version: \"0.1.0\"\n    dir_name: \"tiny\"\n    sha256: \"{}\"\n    mcu_ready: true\n",
            packed.bundle_sha256
        );
        fs::write(dir.join(DEPOT_FILENAME), yaml).map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_ok());

        // Adding an untracked sibling directory inside depot_dir must fail closed.
        fs::create_dir_all(dir.join("rogue_pkg")).map_err(|e| e.to_string())?;
        assert!(verify_depot(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn resolve_closure_rejects_manifest_identity_mismatch() -> Result<(), String> {
        let dir = unique_temp_dir("manifest-mismatch");
        let reg_dir = dir.join("reg");
        let store = RegistryStore::open(reg_dir.clone());
        let manifest =
            "[package]\nname = \"impostor\"\nversion = \"9.9.9\"\nentry = \"src/lib.sn\"\n";
        let lib = "pub fn f() -> U32 ! {} { 1 }\n";
        let files = vec![
            bundle::BundleFile {
                rel_path: "sn.toml".to_owned(),
                sha256: crate::sha256::sha256_hex(manifest.as_bytes()),
                bytes: manifest.as_bytes().to_vec(),
            },
            bundle::BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: crate::sha256::sha256_hex(lib.as_bytes()),
                bytes: lib.as_bytes().to_vec(),
            },
        ];
        let (bytes, sha) = bundle::encode_bundle("legit", "0.1.0", "0", "0", true, 1, files)?;
        let blobs_dir = reg_dir.join("blobs").join("sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
        fs::write(blobs_dir.join(format!("{sha}.bundle")), &bytes).map_err(|e| e.to_string())?;
        let idx = format!(
            "schema_version: 1\nentries:\n  - name: \"legit\"\n    version: \"0.1.0\"\n    sha256: \"{sha}\"\n    manifest_sha256: \"0\"\n    lock_sha256: \"0\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        fs::write(reg_dir.join("index.yaml"), idx).map_err(|e| e.to_string())?;

        assert!(resolve_closure(&store, "legit", "0.1.0", &dir.join("out"), false).is_err());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn parse_depot_yaml_enforces_package_cap_scalar_bounds_and_single_quotes() {
        let sha = "a".repeat(64);
        let bad_single = format!(
            "schema_version: 1\nroot_name: 'app\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&bad_single).is_err());

        let huge_root = "r".repeat(MAX_DEPOT_SCALAR_BYTES + 1);
        let over_scalar = format!(
            "schema_version: 1\nroot_name: \"{huge_root}\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&over_scalar).is_err());

        let mut many = String::from(
            "schema_version: 1\nroot_name: \"root\"\nroot_version: \"0.1.0\"\npackages:\n",
        );
        for i in 0..=MAX_CLOSURE_PACKAGES {
            let _ = write!(
                many,
                "  - name: \"p{i}\"\n    version: \"0.1.0\"\n    dir_name: \"p{i}\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            );
        }
        assert!(parse_depot_yaml(&many).is_err());
    }

    #[test]
    fn parse_depot_yaml_rejects_signed_schema_header_abuse_and_comment_controls() {
        let sha = "a".repeat(64);
        for bad in [
            "schema_version: +1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n".to_owned(),
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\npackages:\n"
                .to_owned(),
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    packages:\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            "schema_version: 1\nroot_name: \"a\"\npackages:\nroot_version: \"0.1.0\"\n".to_owned(),
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n# \u{202E}bidi\n"
                .to_owned(),
            "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n# \0nul\n"
                .to_owned(),
        ] {
            assert!(
                parse_depot_yaml(&bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn sn_assure_01_03_variation_selector_and_verify_depot_strict() -> Result<(), String> {
        let sha = "a".repeat(64);
        let vs_yaml = format!(
            "schema_version: 1\nroot_name: \"a\u{FE00}b\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&vs_yaml).is_err());

        let vs_ext_yaml = format!(
            "schema_version: 1\nroot_name: \"a\u{E0100}b\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_yaml(&vs_ext_yaml).is_err());

        let dir = unique_temp_dir("strict-depot");
        let pkg_dir = dir.join("app");
        let dep_dir = dir.join("dep");
        fs::create_dir_all(pkg_dir.join("src")).map_err(|e| e.to_string())?;
        fs::create_dir_all(dep_dir.join("src")).map_err(|e| e.to_string())?;
        fs::write(
            dep_dir.join("sn.toml"),
            "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            dep_dir.join("src/lib.sn"),
            "pub fn ping() -> U32 ! { Io } { 1 }\n",
        )
        .map_err(|e| e.to_string())?;
        srx_cli::pkg_lock(&dep_dir.join("sn.toml"))?;
        let dep_packed = bundle::pack_package(&dep_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;

        fs::write(
            pkg_dir.join("sn.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n\n[dependencies]\ndep = \"../dep\"\n",
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            pkg_dir.join("src/lib.sn"),
            "use dep::ping\npub fn main() -> U32 ! { Io } { ping() }\n",
        )
        .map_err(|e| e.to_string())?;
        srx_cli::pkg_lock(&pkg_dir.join("sn.toml"))?;
        let app_packed = bundle::pack_package(&pkg_dir.join("sn.toml"), TargetProfile::HostOsSlab)?;

        let depot_yaml = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"app\"\n    version: \"0.1.0\"\n    dir_name: \"app\"\n    sha256: \"{}\"\n    mcu_ready: {}\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{}\"\n    mcu_ready: {}\n",
            app_packed.bundle_sha256,
            app_packed.mcu_ready,
            dep_packed.bundle_sha256,
            dep_packed.mcu_ready,
        );
        fs::write(dir.join(DEPOT_FILENAME), depot_yaml).map_err(|e| e.to_string())?;
        assert!(verify_depot_with_strict_caps(&dir, false).is_ok());
        assert!(verify_depot(&dir).is_err());
        assert!(verify_depot_strict(&dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn parse_depot_yaml_rejects_backslash_and_missing_packages_header() {
        let sha = "a".repeat(64);
        assert!(validate_depot_scalar("root_name", "a\\b").is_err());
        assert!(
            parse_depot_yaml("schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\n")
                .is_err()
        );
        for bad in [
            format!(
                "schema_version: 1\nroot_name: \"a\\b\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\\b\"\n    version: \"0.1.0\"\n    dir_name: \"a\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"a\\b\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
        ] {
            assert!(
                parse_depot_yaml(&bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn dep_dir_name_rejects_depot_manifest_collision() {
        assert!(dep_dir_name("a", "../sn.depot.yaml").is_err());
        assert!(dep_dir_name("a", "../SN.DEPOT.YAML").is_err());
        assert_eq!(dep_dir_name("a", "../pkg_a").as_deref(), Ok("pkg_a"));
    }

    #[test]
    fn parse_depot_yaml_and_dep_dir_name_reject_unsafe_dir_names_and_bad_sha256() {
        let sha = "a".repeat(64);
        assert_eq!(dep_dir_name("a", "a/b").as_deref(), Ok("b"));
        for bad_dir in ["-evil", ".hidden", " leading", "sn.depot.yaml", "a/b"] {
            assert!(
                validate_safe_depot_dir_name(bad_dir).is_err(),
                "expected validate_safe_depot_dir_name rejection for {bad_dir:?}"
            );
            if !bad_dir.contains('/') {
                assert!(
                    dep_dir_name("a", bad_dir).is_err(),
                    "expected dep_dir_name rejection for {bad_dir:?}"
                );
            }
            let yaml = format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"{bad_dir}\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_yaml(&yaml).is_err(),
                "expected parse_depot_yaml rejection for dir_name={bad_dir:?}"
            );
        }
        let upper_sha = "A".repeat(64);
        for bad_sha in ["abc", &upper_sha] {
            let yaml = format!(
                "schema_version: 1\nroot_name: \"a\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"a\"\n    version: \"0.1.0\"\n    dir_name: \"pkg\"\n    sha256: \"{bad_sha}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_yaml(&yaml).is_err(),
                "expected parse_depot_yaml rejection for sha256={bad_sha:?}"
            );
        }
    }

    #[test]
    fn resolve_closure_rejects_mismatched_embedded_manifest_or_lockfile() -> Result<(), String> {
        use crate::sha256::sha256_hex;

        let dir = unique_temp_dir("identity-bind");
        let reg_dir = dir.join("reg");
        let blobs_dir = reg_dir.join("blobs/sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;

        let write_pkg_case = |manifest_bytes: &[u8],
                              lock_bytes: Option<&[u8]>,
                              hdr_manifest_sha: &str,
                              hdr_lock_sha: &str|
         -> Result<String, String> {
            let mut files = vec![bundle::BundleFile {
                rel_path: "sn.toml".to_owned(),
                sha256: sha256_hex(manifest_bytes),
                bytes: manifest_bytes.to_vec(),
            }];
            if let Some(lb) = lock_bytes {
                files.push(bundle::BundleFile {
                    rel_path: "sn.lock".to_owned(),
                    sha256: sha256_hex(lb),
                    bytes: lb.to_vec(),
                });
            }
            let (raw, b_sha) = bundle::encode_bundle(
                "spoof",
                "0.1.0",
                hdr_manifest_sha,
                hdr_lock_sha,
                true,
                1,
                files,
            )?;
            fs::write(blobs_dir.join(format!("{b_sha}.bundle")), raw).map_err(|e| e.to_string())?;
            let index = format!(
                "schema_version: 1\nentries:\n  - name: \"spoof\"\n    version: \"0.1.0\"\n    sha256: \"{b_sha}\"\n    manifest_sha256: \"{hdr_manifest_sha}\"\n    lock_sha256: \"{hdr_lock_sha}\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
            );
            fs::write(reg_dir.join("index.yaml"), index).map_err(|e| e.to_string())?;
            Ok(b_sha)
        };

        let store = RegistryStore::open(reg_dir.clone());
        let valid_manifest =
            b"[package]\nname = \"spoof\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let valid_m_sha = sha256_hex(valid_manifest);
        let valid_lock = format!(
            "schema_version = 1\npackage_name = \"spoof\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{valid_m_sha}\"\n"
        );
        let valid_l_sha = sha256_hex(valid_lock.as_bytes());
        let wrong_manifest =
            b"[package]\nname = \"other\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let wrong_m_sha = sha256_hex(wrong_manifest);
        let wrong_lock = format!(
            "schema_version = 1\npackage_name = \"other\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{valid_m_sha}\"\n"
        );
        let wrong_l_sha = sha256_hex(wrong_lock.as_bytes());

        // 1. Header manifest_sha256 disagrees with embedded sn.toml hash.
        let dest = dir.join("dest1");
        write_pkg_case(
            valid_manifest,
            Some(valid_lock.as_bytes()),
            &"0".repeat(64),
            &valid_l_sha,
        )?;
        assert!(resolve_closure(&store, "spoof", "0.1.0", &dest, false).is_err());
        assert!(!dest.exists());

        // 2. Embedded sn.toml declares a different package name.
        let dest2 = dir.join("dest2");
        write_pkg_case(
            wrong_manifest,
            Some(valid_lock.as_bytes()),
            &wrong_m_sha,
            &valid_l_sha,
        )?;
        assert!(resolve_closure(&store, "spoof", "0.1.0", &dest2, false).is_err());
        assert!(!dest2.exists());

        // 3. Embedded sn.lock is missing.
        let dest3 = dir.join("dest3");
        write_pkg_case(valid_manifest, None, &valid_m_sha, &valid_l_sha)?;
        assert!(resolve_closure(&store, "spoof", "0.1.0", &dest3, false).is_err());
        assert!(!dest3.exists());

        // 4. Embedded sn.lock declares a different package name.
        let dest4 = dir.join("dest4");
        write_pkg_case(
            valid_manifest,
            Some(wrong_lock.as_bytes()),
            &valid_m_sha,
            &wrong_l_sha,
        )?;
        assert!(resolve_closure(&store, "spoof", "0.1.0", &dest4, false).is_err());
        assert!(!dest4.exists());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn resolve_closure_preflights_depot_manifest_target_before_unpacking() -> Result<(), String> {
        use crate::sha256::sha256_hex;

        let dir = unique_temp_dir("resolve-preflight");
        let reg_dir = dir.join("reg");
        let blobs_dir = reg_dir.join("blobs/sha256");
        fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;

        let manifest =
            b"[package]\nname = \"clean\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n";
        let lib = b"pub fn ok() -> U32 ! {} { 1 }\n";
        let m_sha = sha256_hex(manifest);
        let lock = format!(
            "schema_version = 1\npackage_name = \"clean\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{m_sha}\"\n"
        );
        let l_sha = sha256_hex(lock.as_bytes());
        let files = vec![
            BundleFile {
                rel_path: "sn.toml".to_owned(),
                sha256: m_sha.clone(),
                bytes: manifest.to_vec(),
            },
            BundleFile {
                rel_path: "sn.lock".to_owned(),
                sha256: l_sha.clone(),
                bytes: lock.as_bytes().to_vec(),
            },
            BundleFile {
                rel_path: "src/lib.sn".to_owned(),
                sha256: sha256_hex(lib),
                bytes: lib.to_vec(),
            },
        ];
        let (raw, b_sha) = bundle::encode_bundle("clean", "0.1.0", &m_sha, &l_sha, true, 1, files)?;
        fs::write(blobs_dir.join(format!("{b_sha}.bundle")), raw).map_err(|e| e.to_string())?;
        let index = format!(
            "schema_version: 1\nentries:\n  - name: \"clean\"\n    version: \"0.1.0\"\n    sha256: \"{b_sha}\"\n    manifest_sha256: \"{m_sha}\"\n    lock_sha256: \"{l_sha}\"\n    module_count: 1\n    mcu_ready: true\n    yanked: false\n"
        );
        fs::write(reg_dir.join("index.yaml"), index).map_err(|e| e.to_string())?;

        // Pre-create sn.depot.yaml as a directory so writing it must fail before unpacking `clean/`.
        let out_dir = dir.join("out");
        fs::create_dir_all(out_dir.join(DEPOT_FILENAME)).map_err(|e| e.to_string())?;
        let store = RegistryStore::open(reg_dir);
        assert!(resolve_closure(&store, "clean", "0.1.0", &out_dir, false).is_err());
        assert!(
            !out_dir.join("clean").exists(),
            "resolve_closure must preflight sn.depot.yaml before unpacking any package"
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn resolver_parser_errors_scrub_secrets_and_escapes() {
        let dir_err = validate_safe_depot_dir_name("-SRX-PQC-SK1:dir_canary")
            .err()
            .unwrap_or_default();
        assert!(dir_err.contains("[REDACTED:K-INV-12]"), "err={dir_err:?}");
        assert!(!dir_err.contains("dir_canary"), "leaked: {dir_err:?}");

        for (yaml, canary) in [
            (
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    mcu_ready: Bearer depot_bool_canary\n",
                "depot_bool_canary",
            ),
            (
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    bogus: ghp_depot_key_canary\n",
                "depot_key_canary",
            ),
            (
                "schema_version: 1\nroot_name: \"unterminated SRX-SECRET:depot_quote_canary\n",
                "depot_quote_canary",
            ),
        ] {
            let err = parse_depot_yaml(yaml).err().unwrap_or_default();
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "missing redaction for {canary}: {err:?}"
            );
            assert!(!err.contains(canary), "leaked {canary}: {err:?}");
            assert!(!err.contains('\x1b'), "escape leaked: {err:?}");
        }
    }
}
