//! `sn.toml` package manifest parser, deterministic multi-file module loader,
//! visibility checker, hygienic module merger, and `SHA-256` `sn.lock` lockfile.

use crate::frontend::{self, Diagnostic, Effect, Expr, FixKind, Module, Span, Stmt, Ty};
use crate::ir::{self, EffectSet, ModuleIr};
use crate::sha256::sha256_hex;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_MANIFEST_DEPS: usize = 512;
const MAX_TOML_STR_BYTES: usize = 4_096;
const MAX_MODULE_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LOCKFILE_BYTES: u64 = 4 * 1024 * 1024;

fn read_regular_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    crate::depot::check_safe_ancestors_nofollow(path)?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if crate::backend_common::is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if crate::backend_common::is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(format!(
                "file '{}' changed identity while opening",
                path.display()
            ));
        }
    }
    if fmeta.len() > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    Ok(buf)
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_regular_capped(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8: {e}"))
}

/// Dependency entry inside `[dependencies]` of `sn.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepSpec {
    pub name: String,
    pub path: String,
    pub allowed_effects: Option<EffectSet>,
    pub allow_extern: Option<bool>,
}

/// Parsed `sn.toml` package manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub license: Option<String>,
    pub allowed_effects: Option<EffectSet>,
    pub allow_extern: Option<bool>,
    pub dependencies: BTreeMap<String, DepSpec>,
}

/// Loaded `.sn` module with source hash and resolved dependency edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedModule {
    pub module_path: String,
    pub file_path: PathBuf,
    pub rel_path: String,
    pub source_hash: String,
    pub ast: Module,
    pub raw_source: String,
    pub imports: Vec<String>,
}

/// One deterministic module record inside `sn.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    pub module_path: String,
    pub rel_path: String,
    pub sha256: String,
    pub imports: Vec<String>,
}

/// Deterministic `SHA-256` lockfile (`sn.lock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLock {
    pub schema_version: u32,
    pub package_name: String,
    pub package_version: String,
    pub manifest_sha256: String,
    pub modules: Vec<LockEntry>,
}

/// Per-package ceiling metadata captured during loading for post-IR validation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PkgCeilingMeta {
    pub manifest_path: PathBuf,
    pub is_root: bool,
    pub allowed_effects: Option<EffectSet>,
    pub allow_extern: Option<bool>,
}

/// One resolved dependency edge (`importer -> dep`) with importer-declared ceilings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepEdge {
    pub importer_pkg: String,
    pub dep_pkg: String,
    pub importer_manifest_path: PathBuf,
    pub allowed_effects: Option<EffectSet>,
    pub allow_extern: Option<bool>,
}

/// Package capability graph captured before `extern fn` deduplication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageCapMeta {
    pub pkg_meta: BTreeMap<String, PkgCeilingMeta>,
    pub dep_edges: Vec<DepEdge>,
    pub mod_pkg_key: BTreeMap<String, String>,
    pub mod_file_path: BTreeMap<String, String>,
    /// Per-package declared externs: `(file_str, extern_name, span, normalized_effects)`.
    pub pkg_declared_externs: BTreeMap<String, Vec<(String, String, Span, EffectSet)>>,
}

/// Fully resolved, visibility-checked, and hygienically merged package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedPackage {
    pub manifest: PackageManifest,
    pub root_dir: PathBuf,
    pub modules: Vec<LoadedModule>,
    pub module_order: Vec<String>,
    pub merged_module: Module,
    pub merged_source: String,
    pub lock: PackageLock,
    pub cap_meta: PackageCapMeta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemKind {
    Struct,
    Enum,
    Interface,
    Const,
    Fn,
}

#[derive(Clone, Debug)]
struct ExportEntry {
    is_pub: bool,
    kind: ItemKind,
    mangled: String,
    variants: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
struct ModuleExports {
    items: BTreeMap<String, ExportEntry>,
}

#[derive(Clone, Debug)]
struct PackageInfo {
    manifest: PackageManifest,
    manifest_path: PathBuf,
    root_dir: PathBuf,
    is_root: bool,
}

fn pkg_diag(code: &str, file: &str, span: Span, msg: String, fix_kind: FixKind) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        file: file.to_owned(),
        span,
        fn_name: String::new(),
        message: msg,
        fix_kind,
        delta: String::new(),
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quote = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quote = false;
            }
        } else if ch == '"' {
            in_quote = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn parse_toml_unicode4(chars: &mut std::str::Chars<'_>) -> Result<char, String> {
    let mut hex = String::with_capacity(4);
    for _ in 0..4 {
        let ch = chars
            .next()
            .ok_or_else(|| "Truncated \\u escape in TOML string.".to_owned())?;
        hex.push(ch);
    }
    let val = u32::from_str_radix(&hex, 16)
        .map_err(|e| format!("Invalid \\u escape '\\u{hex}' in TOML string: {e}"))?;
    if (0xD800..=0xDFFF).contains(&val) {
        return Err(format!(
            "Surrogate code point '\\u{val:04x}' is not allowed in TOML string."
        ));
    }
    char::from_u32(val)
        .ok_or_else(|| format!("Invalid Unicode scalar '\\u{val:04x}' in TOML string."))
}

fn unquote_toml_str(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('"') {
        return Err(format!("Expected quoted string value, found '{trimmed}'."));
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut chars = trimmed[1..].chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                closed = true;
                break;
            }
            '\\' => match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{0008}'),
                Some('f') => out.push('\u{000C}'),
                Some('u') => {
                    let ch = parse_toml_unicode4(&mut chars)?;
                    if ch.is_control() || crate::backend_common::is_bidi_or_invisible(ch) {
                        return Err(
                            "Disallowed control or invisible \\u escape in TOML string.".to_owned()
                        );
                    }
                    out.push(ch);
                }
                Some(other) => return Err(format!("Unsupported escape '\\{other}' in TOML.")),
                None => return Err("Trailing backslash in TOML string.".to_owned()),
            },
            ch if ch.is_control() || crate::backend_common::is_bidi_or_invisible(ch) => {
                return Err("Disallowed control or invisible character in TOML string.".to_owned());
            }
            ch => out.push(ch),
        }
    }
    if !closed {
        return Err(format!("Unterminated TOML string '{trimmed}'."));
    }
    if !chars.as_str().trim().is_empty() {
        return Err(format!(
            "Unexpected trailing characters after TOML string '{trimmed}'."
        ));
    }
    if out.len() > MAX_TOML_STR_BYTES {
        return Err(format!(
            "TOML string exceeds {MAX_TOML_STR_BYTES} byte cap."
        ));
    }
    Ok(out)
}

fn is_windows_reserved_stem(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "CONIN$"
            | "CONOUT$"
            | "PRN"
            | "AUX"
            | "NUL"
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

fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('-')
        && !is_windows_reserved_stem(name)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_valid_pkg_version(version: &str) -> bool {
    let bytes = version.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes[0].is_ascii_digit()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

fn is_safe_rel_path(raw: &str) -> bool {
    crate::depot::validate_safe_rel_path(raw).is_ok() && !raw.contains('"')
}

fn parse_toml_bool(key: &str, val: &str, line_no: usize) -> Result<bool, String> {
    match val.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "Invalid boolean '{other}' for '{key}' at line {line_no} (expected true or false)."
        )),
    }
}

fn split_top_level_commas(input: &str) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    let mut in_quote = false;
    let mut escaped = false;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        if in_quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quote = false;
            }
            continue;
        }
        match ch {
            '"' => in_quote = true,
            '[' => bracket_depth += 1,
            ']' => {
                if bracket_depth == 0 {
                    return Err("Unmatched ']' in TOML value.".to_owned());
                }
                bracket_depth -= 1;
            }
            '{' => brace_depth += 1,
            '}' => {
                if brace_depth == 0 {
                    return Err("Unmatched '}' in TOML value.".to_owned());
                }
                brace_depth -= 1;
            }
            ',' if bracket_depth == 0 && brace_depth == 0 => {
                parts.push(&input[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if in_quote {
        return Err("Unterminated string in TOML value.".to_owned());
    }
    if bracket_depth != 0 {
        return Err("Unclosed '[' in TOML value.".to_owned());
    }
    if brace_depth != 0 {
        return Err("Unclosed '{' in TOML value.".to_owned());
    }
    parts.push(&input[start..]);
    Ok(parts)
}

fn parse_allowed_effects(val: &str, line_no: usize) -> Result<EffectSet, String> {
    let trimmed = val.trim();
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err(format!(
            "Expected single-line array for 'allowed_effects' at line {line_no}."
        ));
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Ok(EffectSet(0));
    }
    let mut effects = EffectSet(0);
    let parts = split_top_level_commas(inner)?;
    for (idx, raw_item) in parts.iter().enumerate() {
        let item = raw_item.trim();
        if item.is_empty() {
            if idx + 1 == parts.len() {
                continue;
            }
            return Err(format!(
                "Empty element in 'allowed_effects' array at line {line_no}."
            ));
        }
        let name = unquote_toml_str(item)?;
        let Some(eff) = Effect::parse(&name) else {
            return Err(format!(
                "Unknown effect '{name}' in 'allowed_effects' at line {line_no}."
            ));
        };
        if effects.contains(eff) {
            return Err(format!(
                "Duplicate effect '{name}' in 'allowed_effects' at line {line_no}."
            ));
        }
        effects.insert(eff);
    }
    Ok(effects)
}

/// Parses a `sn.toml` package manifest.
pub fn parse_manifest(src: &str) -> Result<PackageManifest, String> {
    if src.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!(
            "Manifest exceeds maximum size ({MAX_MANIFEST_BYTES} bytes)."
        ));
    }
    if let Some(bad) = src.chars().find(|&c| {
        (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || crate::backend_common::is_bidi_or_invisible(c)
    }) {
        return Err(format!(
            "Manifest contains forbidden control or invisible Unicode character U+{:04X}.",
            bad as u32
        ));
    }
    let mut section = String::new();
    let mut seen_sections: BTreeSet<String> = BTreeSet::new();
    let mut seen_pkg_keys: BTreeSet<String> = BTreeSet::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut entry: Option<String> = None;
    let mut license: Option<String> = None;
    let mut allowed_effects: Option<EffectSet> = None;
    let mut allow_extern: Option<bool> = None;
    let mut dependencies = BTreeMap::new();

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let sec_name = sec.trim();
            if sec_name != "package" && sec_name != "dependencies" {
                return Err(format!("Unknown section '[{sec_name}]' at line {line_no}."));
            }
            if !seen_sections.insert(sec_name.to_owned()) {
                return Err(format!(
                    "Duplicate section '[{sec_name}]' at line {line_no}."
                ));
            }
            section = sec_name.to_owned();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("Expected 'key = value' at line {line_no}."));
        };
        let key = k.trim();
        let val = v.trim();
        match section.as_str() {
            "package" => {
                if !seen_pkg_keys.insert(key.to_owned()) {
                    return Err(format!(
                        "Duplicate [package] key '{key}' at line {line_no}."
                    ));
                }
                match key {
                    "name" => name = Some(unquote_toml_str(val)?),
                    "version" => version = Some(unquote_toml_str(val)?),
                    "entry" => entry = Some(unquote_toml_str(val)?),
                    "license" => license = Some(unquote_toml_str(val)?),
                    "allowed_effects" => {
                        allowed_effects = Some(parse_allowed_effects(val, line_no)?)
                    }
                    "allow_extern" => allow_extern = Some(parse_toml_bool(key, val, line_no)?),
                    other => {
                        return Err(format!(
                            "Unknown [package] key '{other}' at line {line_no}."
                        ));
                    }
                }
            }
            "dependencies" => {
                if !is_valid_pkg_name(key) {
                    return Err(format!(
                        "Invalid dependency name '{key}' at line {line_no}."
                    ));
                }
                if dependencies.contains_key(key) {
                    return Err(format!("Duplicate dependency '{key}' at line {line_no}."));
                }
                if dependencies.len() >= MAX_MANIFEST_DEPS {
                    return Err(format!(
                        "Manifest exceeds maximum dependency count ({MAX_MANIFEST_DEPS})."
                    ));
                }
                let mut dep_path: Option<String> = None;
                let mut dep_allowed_effects: Option<EffectSet> = None;
                let mut dep_allow_extern: Option<bool> = None;
                if let Some(inner) = val.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    let mut seen_inline: BTreeSet<String> = BTreeSet::new();
                    let parts = split_top_level_commas(inner.trim())?;
                    for (pidx, part) in parts.iter().enumerate() {
                        let entry_str = part.trim();
                        if entry_str.is_empty() {
                            if pidx + 1 == parts.len() && !seen_inline.is_empty() {
                                continue;
                            }
                            return Err(format!(
                                "Empty entry in inline table for dependency '{key}' at line {line_no}."
                            ));
                        }
                        let Some((ik, iv)) = entry_str.split_once('=') else {
                            return Err(format!(
                                "Invalid inline table for dependency '{key}' at line {line_no}."
                            ));
                        };
                        let ikey = ik.trim();
                        if !seen_inline.insert(ikey.to_owned()) {
                            return Err(format!(
                                "Duplicate key '{ikey}' for dependency '{key}' at line {line_no}."
                            ));
                        }
                        match ikey {
                            "path" => dep_path = Some(unquote_toml_str(iv)?),
                            "allowed_effects" => {
                                dep_allowed_effects = Some(parse_allowed_effects(iv, line_no)?)
                            }
                            "allow_extern" => {
                                dep_allow_extern = Some(parse_toml_bool(ikey, iv, line_no)?)
                            }
                            other => {
                                return Err(format!(
                                    "Unsupported dependency key '{other}' for '{key}' at line {line_no}."
                                ));
                            }
                        }
                    }
                } else {
                    dep_path = Some(unquote_toml_str(val)?);
                }
                let Some(dep_path) = dep_path else {
                    return Err(format!(
                        "Dependency '{key}' missing required 'path' key at line {line_no}."
                    ));
                };
                crate::depot::validate_manifest_dep_path_syntax(&dep_path).map_err(|e| {
                    format!("Invalid path for dependency '{key}' at line {line_no}: {e}")
                })?;
                dependencies.insert(
                    key.to_owned(),
                    DepSpec {
                        name: key.to_owned(),
                        path: dep_path,
                        allowed_effects: dep_allowed_effects,
                        allow_extern: dep_allow_extern,
                    },
                );
            }
            _ => {
                return Err(format!(
                    "Key '{key}' appears outside [package] or [dependencies] at line {line_no}."
                ));
            }
        }
    }

    let pkg_name = name.ok_or_else(|| "Manifest missing [package].name.".to_owned())?;
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!("Invalid package name '{pkg_name}'."));
    }
    let pkg_version = version.ok_or_else(|| "Manifest missing [package].version.".to_owned())?;
    if !is_valid_pkg_version(&pkg_version) {
        return Err(format!(
            "Invalid manifest [package].version '{pkg_version}'."
        ));
    }
    let pkg_entry = entry.unwrap_or_else(|| "src/lib.sn".to_owned());
    if !is_safe_rel_path(&pkg_entry) {
        return Err(format!("Unsafe manifest entry path '{pkg_entry}'."));
    }
    if let Some(ref lic) = license
        && (lic.trim().is_empty()
            || crate::depot::has_control_or_invisible(lic)
            || lic.contains('"')
            || lic.contains('\\'))
    {
        return Err(
            "Manifest [package].license contains empty or forbidden characters.".to_owned(),
        );
    }

    Ok(PackageManifest {
        name: pkg_name,
        version: pkg_version,
        entry: pkg_entry,
        license,
        allowed_effects,
        allow_extern,
        dependencies,
    })
}

fn normalize_rel_path(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

fn mangle_segment(s: &str) -> String {
    s.replace('-', "_").replace("::", "__")
}

fn module_mangle_prefix(mod_path: &str, root_pkg_name: &str) -> String {
    if mod_path == root_pkg_name {
        String::new()
    } else {
        format!("{}__", mangle_segment(mod_path))
    }
}

fn resolve_module_file_in_pkg(pkg: &PackageInfo, segs: &[String]) -> Option<PathBuf> {
    if segs.is_empty() {
        let entry = pkg.root_dir.join(&pkg.manifest.entry);
        return entry.is_file().then_some(entry);
    }
    let mut base = pkg.root_dir.join("src");
    for seg in segs {
        base.push(seg);
    }
    let file_cand = base.with_extension("sn");
    if file_cand.is_file() {
        return Some(file_cand);
    }
    let mod_cand = base.join("mod.sn");
    if mod_cand.is_file() {
        return Some(mod_cand);
    }
    None
}

struct DepotLoadCtx<'a> {
    depot_dir: &'a Path,
    index: crate::depot::DepotIndex,
    require_mcu_ready: bool,
}

enum ContainmentPolicy {
    Depot(PathBuf),
    WorkspaceRoot(PathBuf),
    LocalDefault { allowed_roots: Vec<PathBuf> },
}

#[allow(clippy::result_large_err)]
fn load_dep_package(
    parent_pkg: &PackageInfo,
    dep_name: &str,
    packages: &mut BTreeMap<String, PackageInfo>,
    depot: Option<&DepotLoadCtx<'_>>,
    containment: &mut ContainmentPolicy,
    span: Span,
    caller_file: &str,
) -> Result<String, Diagnostic> {
    let Some(dep_spec) = parent_pkg.manifest.dependencies.get(dep_name) else {
        return Err(pkg_diag(
            crate::catalog::DIAG_MOD_NOT_FOUND,
            caller_file,
            span,
            format!("Dependency '{dep_name}' is not declared in sn.toml."),
            FixKind::Mechanical,
        ));
    };
    if packages.contains_key(dep_name) {
        return Ok(dep_name.to_owned());
    }
    let dep_root = if let Some(ctx) = depot {
        let Some(entry) = ctx.index.packages.get(dep_name) else {
            return Err(pkg_diag(
                crate::catalog::DIAG_DEPOT_MISSING_DEP,
                caller_file,
                span,
                format!("Dependency '{dep_name}' is absent from sn.depot.yaml."),
                FixKind::Mechanical,
            ));
        };
        if ctx.require_mcu_ready && !entry.mcu_ready {
            return Err(pkg_diag(
                crate::catalog::DIAG_DEPOT_NOT_MCU_READY,
                caller_file,
                span,
                format!(
                    "Depot package '{}@{}' is not marked mcu_ready for RP2350.",
                    entry.name, entry.version
                ),
                FixKind::Mechanical,
            ));
        }
        ctx.depot_dir.join(&entry.dir_name)
    } else {
        match containment {
            ContainmentPolicy::WorkspaceRoot(_)
                if dep_spec.path.starts_with('/') || dep_spec.path.contains(':') =>
            {
                return Err(pkg_diag(
                    crate::catalog::DIAG_MOD_PATH_TRAVERSAL,
                    caller_file,
                    span,
                    format!(
                        "Dependency '{dep_name}' path '{}' must be relative inside workspace root.",
                        dep_spec.path
                    ),
                    FixKind::CapabilityChange,
                ));
            }
            ContainmentPolicy::LocalDefault { .. }
                if !parent_pkg.is_root
                    && (dep_spec.path.starts_with('/') || dep_spec.path.contains(':')) =>
            {
                return Err(pkg_diag(
                    crate::catalog::DIAG_MOD_PATH_TRAVERSAL,
                    caller_file,
                    span,
                    format!(
                        "Non-root dependency '{dep_name}' path '{}' must be relative.",
                        dep_spec.path
                    ),
                    FixKind::CapabilityChange,
                ));
            }
            _ => {}
        }
        parent_pkg.root_dir.join(&dep_spec.path)
    };
    let canonical_root = fs::canonicalize(&dep_root).map_err(|e| {
        pkg_diag(
            crate::catalog::DIAG_MOD_NOT_FOUND,
            caller_file,
            span,
            format!(
                "Failed reading dependency directory '{}': {e}",
                dep_root.display()
            ),
            FixKind::Mechanical,
        )
    })?;
    match containment {
        ContainmentPolicy::Depot(depot_root) => {
            if !canonical_root.starts_with(depot_root.as_path()) {
                return Err(pkg_diag(
                    crate::catalog::DIAG_DEPOT_TAMPER,
                    caller_file,
                    span,
                    format!(
                        "Dependency '{dep_name}' path '{}' escapes allowed root '{}'.",
                        canonical_root.display(),
                        depot_root.display()
                    ),
                    FixKind::CapabilityChange,
                ));
            }
        }
        ContainmentPolicy::WorkspaceRoot(ws_root) => {
            if !canonical_root.starts_with(ws_root.as_path()) {
                return Err(pkg_diag(
                    crate::catalog::DIAG_MOD_PATH_TRAVERSAL,
                    caller_file,
                    span,
                    format!(
                        "Dependency '{dep_name}' path '{}' escapes allowed root '{}'.",
                        canonical_root.display(),
                        ws_root.display()
                    ),
                    FixKind::CapabilityChange,
                ));
            }
        }
        ContainmentPolicy::LocalDefault { allowed_roots } => {
            if parent_pkg.is_root {
                let dep_parent = canonical_root
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| canonical_root.clone());
                if !allowed_roots.iter().any(|r| r == &dep_parent) {
                    allowed_roots.push(dep_parent);
                }
            } else if !allowed_roots.iter().any(|r| canonical_root.starts_with(r)) {
                return Err(pkg_diag(
                    crate::catalog::DIAG_MOD_PATH_TRAVERSAL,
                    caller_file,
                    span,
                    format!(
                        "Dependency '{dep_name}' path '{}' escapes allowed roots.",
                        canonical_root.display()
                    ),
                    FixKind::CapabilityChange,
                ));
            }
        }
    }
    let dep_manifest_path = canonical_root.join("sn.toml");
    let raw = read_regular_utf8_capped(&dep_manifest_path, MAX_MANIFEST_BYTES).map_err(|e| {
        pkg_diag(
            crate::catalog::DIAG_MOD_NOT_FOUND,
            caller_file,
            span,
            format!(
                "Failed reading dependency manifest '{}': {e}",
                dep_manifest_path.display()
            ),
            FixKind::Mechanical,
        )
    })?;
    let manifest = parse_manifest(&raw).map_err(|e| {
        pkg_diag(
            crate::catalog::DIAG_MOD_MANIFEST,
            &dep_manifest_path.display().to_string(),
            Span::single(1, 1),
            e,
            FixKind::Mechanical,
        )
    })?;
    if let Some(ctx) = depot
        && let Some(entry) = ctx.index.packages.get(dep_name)
    {
        if manifest.name != entry.name || manifest.version != entry.version {
            return Err(pkg_diag(
                crate::catalog::DIAG_DEPOT_MISMATCH,
                &dep_manifest_path.display().to_string(),
                Span::single(1, 1),
                format!(
                    "Depot manifest mismatch: expected {}@{}, found {}@{}.",
                    entry.name, entry.version, manifest.name, manifest.version
                ),
                FixKind::Mechanical,
            ));
        }
        if let Err(msg) =
            crate::depot::verify_materialized_depot_package(ctx.depot_dir, entry, &manifest.entry)
        {
            return Err(pkg_diag(
                crate::catalog::DIAG_DEPOT_TAMPER,
                &dep_manifest_path.display().to_string(),
                Span::single(1, 1),
                msg,
                FixKind::Mechanical,
            ));
        }
    }
    packages.insert(
        dep_name.to_owned(),
        PackageInfo {
            manifest,
            manifest_path: dep_manifest_path,
            root_dir: canonical_root,
            is_root: false,
        },
    );
    Ok(dep_name.to_owned())
}

fn collect_qualified_paths_in_ty(ty: &Ty, out: &mut Vec<(Vec<String>, Span)>, span: Span) {
    match ty {
        Ty::Named(n) if n.contains("::") => {
            out.push((n.split("::").map(str::to_owned).collect(), span));
        }
        Ty::Generic(n, args) => {
            if n.contains("::") {
                out.push((n.split("::").map(str::to_owned).collect(), span));
            }
            for a in args {
                collect_qualified_paths_in_ty(a, out, span);
            }
        }
        Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
            collect_qualified_paths_in_ty(inner, out, span)
        }
        Ty::ConstInt(_) => {}
        _ => {}
    }
}

fn collect_qualified_paths_in_expr(expr: &Expr, out: &mut Vec<(Vec<String>, Span)>) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
        Expr::Ident(n, s) if n.contains("::") => {
            out.push((n.split("::").map(str::to_owned).collect(), *s));
        }
        Expr::Ident(_, _) => {}
        Expr::Call {
            callee,
            type_args,
            args,
            span,
        } => {
            if callee.contains("::") {
                out.push((callee.split("::").map(str::to_owned).collect(), *span));
            }
            for ta in type_args {
                collect_qualified_paths_in_ty(ta, out, *span);
            }
            for a in args {
                collect_qualified_paths_in_expr(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_qualified_paths_in_expr(receiver, out);
            for a in args {
                collect_qualified_paths_in_expr(a, out);
            }
        }
        Expr::Field { target, .. } => collect_qualified_paths_in_expr(target, out),
        Expr::Index { target, index, .. } => {
            collect_qualified_paths_in_expr(target, out);
            collect_qualified_paths_in_expr(index, out);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_qualified_paths_in_expr(e, out);
            }
        }
        Expr::ArrayRepeat { value, .. } => collect_qualified_paths_in_expr(value, out),
        Expr::StructLit {
            name,
            type_args,
            fields,
            span,
        } => {
            if name.contains("::") {
                out.push((name.split("::").map(str::to_owned).collect(), *span));
            }
            for ta in type_args {
                collect_qualified_paths_in_ty(ta, out, *span);
            }
            for (_, v) in fields {
                collect_qualified_paths_in_expr(v, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_qualified_paths_in_expr(lhs, out);
            collect_qualified_paths_in_expr(rhs, out);
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            collect_qualified_paths_in_expr(expr, out)
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_qualified_paths_in_expr(cond, out);
            collect_qualified_paths_in_stmts(then_body, out);
            collect_qualified_paths_in_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_qualified_paths_in_stmts(body, out),
        Expr::Match {
            scrutinee,
            arms,
            span,
        } => {
            collect_qualified_paths_in_expr(scrutinee, out);
            for arm in arms {
                if arm.pat.contains("::") {
                    out.push((arm.pat.split("::").map(str::to_owned).collect(), *span));
                }
                collect_qualified_paths_in_expr(&arm.expr, out);
            }
        }
    }
}

fn collect_qualified_paths_in_stmts(stmts: &[Stmt], out: &mut Vec<(Vec<String>, Span)>) {
    for st in stmts {
        match st {
            Stmt::Let {
                ty, value, span, ..
            } => {
                if let Some(t) = ty {
                    collect_qualified_paths_in_ty(t, out, *span);
                }
                collect_qualified_paths_in_expr(value, out);
            }
            Stmt::Assign { value, .. } => collect_qualified_paths_in_expr(value, out),
            Stmt::IndexAssign { index, value, .. } => {
                collect_qualified_paths_in_expr(index, out);
                collect_qualified_paths_in_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_qualified_paths_in_expr(cond, out);
                collect_qualified_paths_in_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_qualified_paths_in_expr(start, out);
                collect_qualified_paths_in_expr(end, out);
                collect_qualified_paths_in_stmts(body, out);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_qualified_paths_in_expr(v, out);
                }
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::Expr(e) => collect_qualified_paths_in_expr(e, out),
        }
    }
}

fn collect_module_refs(ast: &Module) -> Vec<(Vec<String>, Span)> {
    let mut out = Vec::new();
    for s in &ast.structs {
        for f in &s.fields {
            collect_qualified_paths_in_ty(&f.ty, &mut out, s.span);
        }
    }
    for en in &ast.enums {
        for v in &en.variants {
            if let Some(p) = &v.payload {
                collect_qualified_paths_in_ty(p, &mut out, en.span);
            }
        }
    }
    for iface in &ast.interfaces {
        for m in &iface.methods {
            for p in &m.params {
                collect_qualified_paths_in_ty(&p.ty, &mut out, m.span);
            }
            collect_qualified_paths_in_ty(&m.ret_ty, &mut out, m.span);
        }
    }
    for imp in &ast.impls {
        if imp.interface_name.contains("::") {
            out.push((
                imp.interface_name.split("::").map(str::to_owned).collect(),
                imp.span,
            ));
        }
        collect_qualified_paths_in_ty(&imp.target_ty, &mut out, imp.span);
        for m in &imp.methods {
            for p in &m.params {
                collect_qualified_paths_in_ty(&p.ty, &mut out, m.span);
            }
            collect_qualified_paths_in_ty(&m.ret_ty, &mut out, m.span);
            for c in &m.contracts {
                collect_qualified_paths_in_expr(&c.expr, &mut out);
                if let Some(ref fb) = c.fallback {
                    collect_qualified_paths_in_expr(fb, &mut out);
                }
            }
            collect_qualified_paths_in_stmts(&m.body, &mut out);
        }
    }
    for c in &ast.consts {
        collect_qualified_paths_in_ty(&c.ty, &mut out, c.span);
        collect_qualified_paths_in_expr(&c.value, &mut out);
    }
    for ex in &ast.externs {
        for p in &ex.params {
            collect_qualified_paths_in_ty(&p.ty, &mut out, ex.span);
        }
        collect_qualified_paths_in_ty(&ex.ret_ty, &mut out, ex.span);
    }
    for f in &ast.functions {
        for p in &f.params {
            collect_qualified_paths_in_ty(&p.ty, &mut out, f.span);
        }
        collect_qualified_paths_in_ty(&f.ret_ty, &mut out, f.span);
        for c in &f.contracts {
            collect_qualified_paths_in_expr(&c.expr, &mut out);
            if let Some(ref fb) = c.fallback {
                collect_qualified_paths_in_expr(fb, &mut out);
            }
        }
        collect_qualified_paths_in_stmts(&f.body, &mut out);
    }
    out
}

fn known_enum_names(ast: &Module) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for en in &ast.enums {
        set.insert(en.name.clone());
    }
    for u in &ast.uses {
        if let Some(name) = u.alias.as_ref().or_else(|| u.path.last()) {
            set.insert(name.clone());
        }
    }
    set
}

type ResolvedTarget = (String, String, PathBuf, Vec<String>);

#[allow(clippy::result_large_err)]
fn resolve_target_module(
    segs: &[String],
    owner_pkg_key: &str,
    packages: &mut BTreeMap<String, PackageInfo>,
    depot: Option<&DepotLoadCtx<'_>>,
    containment: &mut ContainmentPolicy,
    span: Span,
    caller_file: &str,
) -> Result<Option<ResolvedTarget>, Diagnostic> {
    if segs.len() < 2 {
        return Ok(None);
    }
    let Some(owner_pkg) = packages.get(owner_pkg_key).cloned() else {
        return Ok(None);
    };
    let (target_pkg_key, rel_segs) = if owner_pkg.manifest.dependencies.contains_key(&segs[0]) {
        let dep_key = load_dep_package(
            &owner_pkg,
            &segs[0],
            packages,
            depot,
            containment,
            span,
            caller_file,
        )?;
        (dep_key, &segs[1..])
    } else {
        (owner_pkg_key.to_owned(), segs)
    };
    let Some(target_pkg) = packages.get(&target_pkg_key).cloned() else {
        return Ok(None);
    };

    let min_mod_len = if target_pkg.is_root { 1 } else { 0 };
    if rel_segs.len() > min_mod_len {
        for mod_len in (min_mod_len..rel_segs.len()).rev() {
            let mod_segs = &rel_segs[..mod_len];
            let item_segs = &rel_segs[mod_len..];
            if item_segs.is_empty() || item_segs.len() > 2 {
                continue;
            }
            if let Some(file_path) = resolve_module_file_in_pkg(&target_pkg, mod_segs) {
                let mod_path = if mod_segs.is_empty() {
                    target_pkg_key.clone()
                } else if target_pkg.is_root {
                    mod_segs.join("::")
                } else {
                    format!("{target_pkg_key}::{}", mod_segs.join("::"))
                };
                return Ok(Some((
                    target_pkg_key,
                    mod_path,
                    file_path,
                    item_segs.to_vec(),
                )));
            }
        }
    }

    let joined = segs.join("::");
    let msg = if let Some(hint) = crate::guide::suggest_stdlib_module_hint(&joined) {
        format!("Cannot resolve module for path '{joined}'. {hint}")
    } else if let Some(hint) = crate::guide::suggest_unknown_fn_hint(&joined) {
        format!("Cannot resolve module for path '{joined}'. {hint}")
    } else {
        format!("Cannot resolve module for path '{joined}'.")
    };
    Err(pkg_diag(
        crate::catalog::DIAG_MOD_NOT_FOUND,
        caller_file,
        span,
        msg,
        FixKind::Mechanical,
    ))
}

fn format_module_rel_path(pkg: &PackageInfo, file_path: &Path) -> String {
    let rel = normalize_rel_path(file_path, &pkg.root_dir);
    if pkg.is_root {
        rel
    } else {
        format!("{}/{rel}", pkg.manifest.name)
    }
}

/// Loads `sn.toml`, discovers all reachable `.sn` modules, detects cycles, checks visibility,
/// merges modules hygienically, and builds the deterministic `SHA-256` `PackageLock`.
pub fn load_package(manifest_path: &Path) -> Result<LoadedPackage, Vec<Diagnostic>> {
    load_package_with_depot(manifest_path, None, false)
}

/// Loads a package while resolving every `[dependencies]` entry strictly from an air-gapped
/// offline depot (`sn.depot.yaml`) when `depot_dir` is `Some`.
pub fn load_package_with_depot(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
    require_mcu_ready: bool,
) -> Result<LoadedPackage, Vec<Diagnostic>> {
    load_package_with_overlays(
        manifest_path,
        depot_dir,
        require_mcu_ready,
        &BTreeMap::new(),
    )
}

/// Loads a package using in-memory source `overlays` before falling back to disk reads.
///
/// Keys in `overlays` match canonicalized file paths first, then raw resolved file paths.
pub fn load_package_with_overlays(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
    require_mcu_ready: bool,
    overlays: &BTreeMap<PathBuf, String>,
) -> Result<LoadedPackage, Vec<Diagnostic>> {
    load_package_with_overlays_and_root(manifest_path, depot_dir, require_mcu_ready, overlays, None)
}

fn load_package_with_overlays_and_root(
    manifest_path: &Path,
    depot_dir: Option<&Path>,
    require_mcu_ready: bool,
    overlays: &BTreeMap<PathBuf, String>,
    workspace_root: Option<&Path>,
) -> Result<LoadedPackage, Vec<Diagnostic>> {
    let depot_ctx = match depot_dir {
        Some(dir) => {
            let index = crate::depot::load_depot_index(dir).map_err(|e| {
                vec![pkg_diag(
                    crate::catalog::DIAG_DEPOT_INVALID,
                    &dir.join("sn.depot.yaml").display().to_string(),
                    Span::single(1, 1),
                    e,
                    FixKind::Mechanical,
                )]
            })?;
            Some(DepotLoadCtx {
                depot_dir: dir,
                index,
                require_mcu_ready,
            })
        }
        None => None,
    };
    let depot_ref = depot_ctx.as_ref();
    let manifest_file_str = manifest_path.display().to_string();
    let manifest_raw =
        read_regular_utf8_capped(manifest_path, MAX_MANIFEST_BYTES).map_err(|e| {
            vec![pkg_diag(
                crate::catalog::DIAG_MOD_MANIFEST,
                &manifest_file_str,
                Span::single(1, 1),
                format!("Failed reading manifest '{}': {e}", manifest_path.display()),
                FixKind::Mechanical,
            )]
        })?;
    let manifest_sha256 = sha256_hex(manifest_raw.as_bytes());
    let manifest = parse_manifest(&manifest_raw).map_err(|e| {
        vec![pkg_diag(
            crate::catalog::DIAG_MOD_MANIFEST,
            &manifest_file_str,
            Span::single(1, 1),
            e,
            FixKind::Mechanical,
        )]
    })?;

    let raw_root_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root_dir = fs::canonicalize(raw_root_dir).unwrap_or_else(|_| raw_root_dir.to_path_buf());
    let mut containment = if let Some(dir) = depot_dir {
        ContainmentPolicy::Depot(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()))
    } else if let Some(ws) = workspace_root {
        ContainmentPolicy::WorkspaceRoot(fs::canonicalize(ws).unwrap_or_else(|_| ws.to_path_buf()))
    } else {
        let seed = root_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root_dir.clone());
        ContainmentPolicy::LocalDefault {
            allowed_roots: vec![seed],
        }
    };
    let root_pkg_name = manifest.name.clone();
    let entry_path = root_dir.join(&manifest.entry);
    let canonical_manifest_path =
        fs::canonicalize(manifest_path).unwrap_or_else(|_| manifest_path.to_path_buf());

    let mut packages = BTreeMap::new();
    packages.insert(
        root_pkg_name.clone(),
        PackageInfo {
            manifest: manifest.clone(),
            manifest_path: canonical_manifest_path,
            root_dir: root_dir.clone(),
            is_root: true,
        },
    );

    let mut loaded_map: BTreeMap<String, LoadedModule> = BTreeMap::new();
    let mut mod_pkg_key: BTreeMap<String, String> = BTreeMap::new();
    let mut mod_file_path: BTreeMap<String, String> = BTreeMap::new();
    let mut queue: Vec<(String, String, PathBuf)> =
        vec![(root_pkg_name.clone(), root_pkg_name.clone(), entry_path)];
    let mut errs = Vec::new();

    while let Some((owner_pkg_key, mod_path, file_path)) = queue.pop() {
        if loaded_map.contains_key(&mod_path) {
            continue;
        }
        let file_str = file_path.display().to_string();
        let canonical_file_opt = fs::canonicalize(&file_path).ok();
        if let Some(pkg) = packages.get(&owner_pkg_key) {
            let canonical_file = canonical_file_opt.as_deref().unwrap_or(file_path.as_path());
            if !canonical_file.starts_with(&pkg.root_dir) {
                errs.push(pkg_diag(
                    if depot_ref.is_some() {
                        crate::catalog::DIAG_DEPOT_TAMPER
                    } else {
                        crate::catalog::DIAG_MOD_PATH_TRAVERSAL
                    },
                    &file_str,
                    Span::single(1, 1),
                    format!(
                        "Module file '{}' escapes package root '{}'.",
                        canonical_file.display(),
                        pkg.root_dir.display()
                    ),
                    FixKind::CapabilityChange,
                ));
                continue;
            }
        }
        let overlay_source = canonical_file_opt
            .as_ref()
            .and_then(|p| overlays.get(p))
            .or_else(|| overlays.get(&file_path));
        let raw_source = match overlay_source {
            Some(s) => s.clone(),
            None => match read_regular_utf8_capped(&file_path, MAX_MODULE_SOURCE_BYTES) {
                Ok(s) => s,
                Err(e) => {
                    errs.push(pkg_diag(
                        crate::catalog::DIAG_MOD_NOT_FOUND,
                        &file_str,
                        Span::single(1, 1),
                        format!("Failed reading module '{}': {e}", file_path.display()),
                        FixKind::Mechanical,
                    ));
                    continue;
                }
            },
        };
        let source_hash = sha256_hex(raw_source.as_bytes());
        let ast = match frontend::parse_module(&file_str, &raw_source) {
            Ok(m) => m,
            Err(parse_errs) => {
                errs.extend(parse_errs);
                continue;
            }
        };

        let mut imports_set = BTreeSet::new();
        let local_or_imported = known_enum_names(&ast);
        for u in &ast.uses {
            match resolve_target_module(
                &u.path,
                &owner_pkg_key,
                &mut packages,
                depot_ref,
                &mut containment,
                u.span,
                &file_str,
            ) {
                Ok(Some((dep_pkg_key, target_mod, target_file, _))) => {
                    if target_mod != mod_path {
                        imports_set.insert(target_mod.clone());
                    }
                    if !loaded_map.contains_key(&target_mod) {
                        queue.push((dep_pkg_key, target_mod, target_file));
                    }
                }
                Ok(None) => {}
                Err(d) => errs.push(d),
            }
        }
        for (segs, span) in collect_module_refs(&ast) {
            if segs.len() == 2 && segs[0] == "Handle" && segs[1] == "new" {
                continue;
            }
            if segs.len() == 2 && local_or_imported.contains(&segs[0]) {
                continue;
            }
            match resolve_target_module(
                &segs,
                &owner_pkg_key,
                &mut packages,
                depot_ref,
                &mut containment,
                span,
                &file_str,
            ) {
                Ok(Some((dep_pkg_key, target_mod, target_file, _))) => {
                    if target_mod != mod_path {
                        imports_set.insert(target_mod.clone());
                    }
                    if !loaded_map.contains_key(&target_mod) {
                        queue.push((dep_pkg_key, target_mod, target_file));
                    }
                }
                Ok(None) => {}
                Err(d) => errs.push(d),
            }
        }

        let rel_path = packages
            .get(&owner_pkg_key)
            .map(|p| format_module_rel_path(p, &file_path))
            .unwrap_or_else(|| normalize_rel_path(&file_path, &root_dir));
        let imports: Vec<String> = imports_set.into_iter().collect();
        mod_file_path.insert(mod_path.clone(), file_str);
        mod_pkg_key.insert(mod_path.clone(), owner_pkg_key);
        loaded_map.insert(
            mod_path.clone(),
            LoadedModule {
                module_path: mod_path,
                file_path,
                rel_path,
                source_hash,
                ast,
                raw_source,
                imports,
            },
        );
    }

    if !errs.is_empty() {
        return Err(errs);
    }

    // Cycle detection and deterministic topological ordering (dependencies before importers).
    let module_order = topo_sort_modules(&loaded_map, &root_pkg_name, &mut errs);
    if !errs.is_empty() {
        return Err(errs);
    }

    let all_extern_names: BTreeSet<String> = loaded_map
        .values()
        .flat_map(|lm| lm.ast.externs.iter().map(|e| e.name.clone()))
        .collect();

    // Build per-module exports and hygienically rewrite ASTs in topological order.
    let mut exports_map: BTreeMap<String, ModuleExports> = BTreeMap::new();
    let mut merged = Module {
        file: format!("{}.sn", manifest.name),
        ..Module::default()
    };
    let mut seen_externs: BTreeMap<String, (String, frontend::ExternDecl)> = BTreeMap::new();
    let mut pkg_declared_externs: BTreeMap<String, Vec<(String, String, Span, EffectSet)>> =
        BTreeMap::new();

    for mod_path in &module_order {
        let Some(lm) = loaded_map.get(mod_path) else {
            continue;
        };
        let Some(owner_pkg_key) = mod_pkg_key.get(mod_path) else {
            continue;
        };
        let prefix = module_mangle_prefix(mod_path, &root_pkg_name);
        let mut exports = ModuleExports::default();
        let mut rewriter = AstRewriter {
            type_map: BTreeMap::new(),
            value_map: BTreeMap::new(),
            call_map: BTreeMap::new(),
            variant_map: BTreeMap::new(),
            local_scopes: vec![BTreeSet::new()],
        };

        // 1. Register this module's own items.
        for s in &lm.ast.structs {
            let mangled = format!("{prefix}{}", s.name);
            rewriter.type_map.insert(s.name.clone(), mangled.clone());
            exports.items.insert(
                s.name.clone(),
                ExportEntry {
                    is_pub: s.is_pub,
                    kind: ItemKind::Struct,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for en in &lm.ast.enums {
            let mangled = format!("{prefix}{}", en.name);
            let mut variants = BTreeMap::new();
            for v in &en.variants {
                let vm = format!("{prefix}{}", v.name);
                variants.insert(v.name.clone(), vm.clone());
                rewriter.variant_map.insert(v.name.clone(), vm.clone());
                rewriter
                    .variant_map
                    .insert(format!("{}::{}", en.name, v.name), vm);
            }
            rewriter.type_map.insert(en.name.clone(), mangled.clone());
            exports.items.insert(
                en.name.clone(),
                ExportEntry {
                    is_pub: en.is_pub,
                    kind: ItemKind::Enum,
                    mangled,
                    variants,
                },
            );
        }
        for iface in &lm.ast.interfaces {
            let mangled = format!("{prefix}{}", iface.name);
            rewriter
                .type_map
                .insert(iface.name.clone(), mangled.clone());
            exports.items.insert(
                iface.name.clone(),
                ExportEntry {
                    is_pub: iface.is_pub,
                    kind: ItemKind::Interface,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for c in &lm.ast.consts {
            let mangled = format!("{prefix}{}", c.name);
            rewriter.value_map.insert(c.name.clone(), mangled.clone());
            exports.items.insert(
                c.name.clone(),
                ExportEntry {
                    is_pub: c.is_pub,
                    kind: ItemKind::Const,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }
        for f in &lm.ast.functions {
            let mangled = format!("{prefix}{}", f.name);
            rewriter.call_map.insert(f.name.clone(), mangled.clone());
            exports.items.insert(
                f.name.clone(),
                ExportEntry {
                    is_pub: f.is_pub,
                    kind: ItemKind::Fn,
                    mangled,
                    variants: BTreeMap::new(),
                },
            );
        }

        // 2. Resolve `use` declarations against topological dependencies.
        for u in &lm.ast.uses {
            let file_str = lm.file_path.display().to_string();
            let resolved = resolve_target_module(
                &u.path,
                owner_pkg_key,
                &mut packages,
                depot_ref,
                &mut containment,
                u.span,
                &file_str,
            );
            let Ok(Some((_, target_mod, _, item_segs))) = resolved else {
                continue;
            };
            let Some(target_exports) = exports_map.get(&target_mod) else {
                errs.push(pkg_diag(
                    crate::catalog::DIAG_MOD_UNRESOLVED,
                    &file_str,
                    u.span,
                    format!("Target module '{target_mod}' exports not available."),
                    FixKind::Mechanical,
                ));
                continue;
            };
            let Some(entry) = lookup_export(
                target_exports,
                &item_segs,
                &target_mod,
                &file_str,
                u.span,
                &mut errs,
            ) else {
                continue;
            };
            let local_name = u
                .alias
                .clone()
                .unwrap_or_else(|| u.path.last().cloned().unwrap_or_default());
            if item_segs.len() == 2 {
                if let Some(vm) = entry.variants.get(&item_segs[1]) {
                    rewriter.variant_map.insert(local_name.clone(), vm.clone());
                }
            } else {
                register_import_binding(&mut rewriter, &local_name, entry);
            }
            if u.is_pub {
                exports.items.insert(
                    local_name,
                    ExportEntry {
                        is_pub: true,
                        kind: entry.kind,
                        mangled: entry.mangled.clone(),
                        variants: entry.variants.clone(),
                    },
                );
            }
        }

        // 3. Resolve all direct `::` qualified paths used in this module.
        let file_str = lm.file_path.display().to_string();
        let local_or_imported = known_enum_names(&lm.ast);
        for (segs, span) in collect_module_refs(&lm.ast) {
            let full = segs.join("::");
            if segs.len() == 2 && segs[0] == "Handle" && segs[1] == "new" {
                continue;
            }
            if segs.len() == 2 && local_or_imported.contains(&segs[0]) {
                if let Some(vm) = rewriter.variant_map.get(&full).cloned() {
                    rewriter.variant_map.insert(full, vm);
                }
                continue;
            }
            let resolved = resolve_target_module(
                &segs,
                owner_pkg_key,
                &mut packages,
                depot_ref,
                &mut containment,
                span,
                &file_str,
            );
            let Ok(Some((_, target_mod, _, item_segs))) = resolved else {
                continue;
            };
            let Some(target_exports) = exports_map.get(&target_mod) else {
                continue;
            };
            let Some(entry) = lookup_export(
                target_exports,
                &item_segs,
                &target_mod,
                &file_str,
                span,
                &mut errs,
            ) else {
                continue;
            };
            if item_segs.len() == 2 {
                if let Some(vm) = entry.variants.get(&item_segs[1]) {
                    rewriter.variant_map.insert(full, vm.clone());
                }
            } else {
                match entry.kind {
                    ItemKind::Struct | ItemKind::Enum | ItemKind::Interface => {
                        rewriter
                            .type_map
                            .insert(full.clone(), entry.mangled.clone());
                        if entry.kind == ItemKind::Enum {
                            for (vn, vm) in &entry.variants {
                                rewriter
                                    .variant_map
                                    .insert(format!("{full}::{vn}"), vm.clone());
                            }
                        }
                    }
                    ItemKind::Const => {
                        rewriter.value_map.insert(full, entry.mangled.clone());
                    }
                    ItemKind::Fn => {
                        rewriter.call_map.insert(full, entry.mangled.clone());
                    }
                }
            }
        }

        // 4. Rewrite AST and append to merged module.
        for s in &lm.ast.structs {
            let mut s2 = s.clone();
            s2.name = format!("{prefix}{}", s.name);
            for f in &mut s2.fields {
                rewriter.rewrite_ty(&mut f.ty);
            }
            merged.structs.push(s2);
        }
        for en in &lm.ast.enums {
            let mut en2 = en.clone();
            en2.name = format!("{prefix}{}", en.name);
            for v in &mut en2.variants {
                v.name = format!("{prefix}{}", v.name);
                if let Some(p) = &mut v.payload {
                    rewriter.rewrite_ty(p);
                }
            }
            merged.enums.push(en2);
        }
        for iface in &lm.ast.interfaces {
            let mut i2 = iface.clone();
            i2.name = format!("{prefix}{}", iface.name);
            for m in &mut i2.methods {
                for p in &mut m.params {
                    rewriter.rewrite_ty(&mut p.ty);
                }
                rewriter.rewrite_ty(&mut m.ret_ty);
            }
            merged.interfaces.push(i2);
        }
        for c in &lm.ast.consts {
            let mut c2 = c.clone();
            c2.name = format!("{prefix}{}", c.name);
            rewriter.rewrite_ty(&mut c2.ty);
            rewriter.rewrite_expr(&mut c2.value);
            merged.consts.push(c2);
        }
        let mod_declared_externs: BTreeSet<String> =
            lm.ast.externs.iter().map(|e| e.name.clone()).collect();
        let mod_local_fns: BTreeSet<String> =
            lm.ast.functions.iter().map(|f| f.name.clone()).collect();
        for ex in &lm.ast.externs {
            let ex_effects = EffectSet::from_slice(&ex.effects);
            pkg_declared_externs
                .entry(owner_pkg_key.clone())
                .or_default()
                .push((file_str.clone(), ex.name.clone(), ex.span, ex_effects));
            let mut ex2 = ex.clone();
            for p in &mut ex2.params {
                rewriter.rewrite_ty(&mut p.ty);
            }
            rewriter.rewrite_ty(&mut ex2.ret_ty);
            if let Some((prev_mod, prev_ex)) = seen_externs.get(&ex.name) {
                let prev_effects = EffectSet::from_slice(&prev_ex.effects);
                let prev_params: Vec<&Ty> = prev_ex.params.iter().map(|p| &p.ty).collect();
                let cur_params: Vec<&Ty> = ex2.params.iter().map(|p| &p.ty).collect();
                let mismatch = if prev_ex.attrs != ex2.attrs {
                    Some((crate::catalog::DIAG_SYN_ATTR, "attributes"))
                } else if prev_effects != ex_effects {
                    Some((crate::catalog::DIAG_EXTERN_CONFLICT, "effects"))
                } else if prev_params != cur_params {
                    Some((crate::catalog::DIAG_EXTERN_CONFLICT, "parameter types"))
                } else if prev_ex.ret_ty != ex2.ret_ty {
                    Some((crate::catalog::DIAG_EXTERN_CONFLICT, "return type"))
                } else {
                    None
                };
                if let Some((code, field)) = mismatch {
                    errs.push(pkg_diag(
                        code,
                        &file_str,
                        ex.span,
                        format!(
                            "Conflicting {field} on extern fn '{}' between modules '{prev_mod}' and '{}'.",
                            ex.name, lm.module_path
                        ),
                        FixKind::CapabilityChange,
                    ));
                }
            } else {
                seen_externs.insert(ex.name.clone(), (lm.module_path.clone(), ex2.clone()));
                merged.externs.push(ex2);
            }
        }
        for f in &lm.ast.functions {
            let mut f2 = f.clone();
            f2.origin_module = lm.module_path.clone();
            f2.name = format!("{prefix}{}", f.name);
            let mut bare_calls = Vec::new();
            collect_bare_calls_in_stmts(&f.body, &mut bare_calls);
            for ct in &f.contracts {
                collect_bare_calls_in_expr(&ct.expr, &mut bare_calls);
                if let Some(ref fb) = ct.fallback {
                    collect_bare_calls_in_expr(fb, &mut bare_calls);
                }
            }
            for (callee, cspan) in bare_calls {
                if all_extern_names.contains(&callee)
                    && !mod_declared_externs.contains(&callee)
                    && !mod_local_fns.contains(&callee)
                    && !rewriter.call_map.contains_key(&callee)
                {
                    let mut d = pkg_diag(
                        crate::catalog::DIAG_EXTERN_FORBIDDEN,
                        &file_str,
                        cspan,
                        format!(
                            "Module '{}' calls extern fn '{callee}' without declaring it.",
                            lm.module_path
                        ),
                        FixKind::CapabilityChange,
                    );
                    d.fn_name = f2.name.clone();
                    errs.push(d);
                }
            }
            rewriter.local_scopes.push(BTreeSet::new());
            for tp in &f2.type_params {
                if let Some(sc) = rewriter.local_scopes.last_mut() {
                    sc.insert(tp.name.clone());
                }
            }
            for p in &mut f2.params {
                rewriter.rewrite_ty(&mut p.ty);
                if let Some(sc) = rewriter.local_scopes.last_mut() {
                    sc.insert(p.name.clone());
                }
            }
            rewriter.rewrite_ty(&mut f2.ret_ty);
            for ct in &mut f2.contracts {
                if ct.is_ensures {
                    let mut c_scope = BTreeSet::new();
                    c_scope.insert("result".to_owned());
                    rewriter.local_scopes.push(c_scope);
                    rewriter.rewrite_expr(&mut ct.expr);
                    rewriter.local_scopes.pop();
                } else {
                    rewriter.rewrite_expr(&mut ct.expr);
                    if let Some(ref mut fb) = ct.fallback {
                        rewriter.rewrite_expr(fb);
                    }
                }
            }
            rewriter.rewrite_stmts(&mut f2.body);
            rewriter.local_scopes.pop();
            merged.functions.push(f2);
        }
        for imp in &lm.ast.impls {
            let mut imp2 = imp.clone();
            if let Some(mapped) = rewriter.type_map.get(&imp2.interface_name) {
                imp2.interface_name = mapped.clone();
            }
            rewriter.rewrite_ty(&mut imp2.target_ty);
            for m in &mut imp2.methods {
                m.origin_module = lm.module_path.clone();
                let mut bare_calls = Vec::new();
                collect_bare_calls_in_stmts(&m.body, &mut bare_calls);
                for ct in &m.contracts {
                    collect_bare_calls_in_expr(&ct.expr, &mut bare_calls);
                    if let Some(ref fb) = ct.fallback {
                        collect_bare_calls_in_expr(fb, &mut bare_calls);
                    }
                }
                for (callee, cspan) in bare_calls {
                    if all_extern_names.contains(&callee)
                        && !mod_declared_externs.contains(&callee)
                        && !mod_local_fns.contains(&callee)
                        && !rewriter.call_map.contains_key(&callee)
                    {
                        let mut d = pkg_diag(
                            crate::catalog::DIAG_EXTERN_FORBIDDEN,
                            &file_str,
                            cspan,
                            format!(
                                "Module '{}' calls extern fn '{callee}' without declaring it.",
                                lm.module_path
                            ),
                            FixKind::CapabilityChange,
                        );
                        d.fn_name = m.name.clone();
                        errs.push(d);
                    }
                }
                rewriter.local_scopes.push(BTreeSet::new());
                for p in &mut m.params {
                    rewriter.rewrite_ty(&mut p.ty);
                    if let Some(sc) = rewriter.local_scopes.last_mut() {
                        sc.insert(p.name.clone());
                    }
                }
                rewriter.rewrite_ty(&mut m.ret_ty);
                for ct in &mut m.contracts {
                    if ct.is_ensures {
                        let mut c_scope = BTreeSet::new();
                        c_scope.insert("result".to_owned());
                        rewriter.local_scopes.push(c_scope);
                        rewriter.rewrite_expr(&mut ct.expr);
                        rewriter.local_scopes.pop();
                    } else {
                        rewriter.rewrite_expr(&mut ct.expr);
                        if let Some(ref mut fb) = ct.fallback {
                            rewriter.rewrite_expr(fb);
                        }
                    }
                }
                rewriter.rewrite_stmts(&mut m.body);
                rewriter.local_scopes.pop();
            }
            merged.impls.push(imp2);
        }

        exports_map.insert(mod_path.clone(), exports);
    }

    if !errs.is_empty() {
        return Err(errs);
    }

    let merged_source = frontend::format_module(&merged);
    let mut modules: Vec<LoadedModule> = Vec::with_capacity(loaded_map.len());
    let mut lock_modules: Vec<LockEntry> = Vec::with_capacity(loaded_map.len());
    for m in loaded_map.into_values() {
        lock_modules.push(LockEntry {
            module_path: m.module_path.clone(),
            rel_path: m.rel_path.clone(),
            sha256: m.source_hash.clone(),
            imports: m.imports.clone(),
        });
        modules.push(m);
    }
    lock_modules.sort_by(|a, b| a.module_path.cmp(&b.module_path));

    let lock = PackageLock {
        schema_version: 1,
        package_name: manifest.name.clone(),
        package_version: manifest.version.clone(),
        manifest_sha256,
        modules: lock_modules,
    };

    let mut pkg_meta = BTreeMap::new();
    let mut dep_edges = Vec::new();
    for (pkg_key, pinfo) in &packages {
        pkg_meta.insert(
            pkg_key.clone(),
            PkgCeilingMeta {
                manifest_path: pinfo.manifest_path.clone(),
                is_root: pinfo.is_root,
                allowed_effects: pinfo.manifest.allowed_effects,
                allow_extern: pinfo.manifest.allow_extern,
            },
        );
        for (dep_name, dep_spec) in &pinfo.manifest.dependencies {
            if packages.contains_key(dep_name) {
                dep_edges.push(DepEdge {
                    importer_pkg: pkg_key.clone(),
                    dep_pkg: dep_name.clone(),
                    importer_manifest_path: pinfo.manifest_path.clone(),
                    allowed_effects: dep_spec.allowed_effects,
                    allow_extern: dep_spec.allow_extern,
                });
            }
        }
    }
    let cap_meta = PackageCapMeta {
        pkg_meta,
        dep_edges,
        mod_pkg_key,
        mod_file_path,
        pkg_declared_externs,
    };

    Ok(LoadedPackage {
        manifest,
        root_dir,
        modules,
        module_order,
        merged_module: merged,
        merged_source,
        lock,
        cap_meta,
    })
}

fn lookup_export<'a>(
    target_exports: &'a ModuleExports,
    item_segs: &[String],
    target_mod: &str,
    file_str: &str,
    span: Span,
    errs: &mut Vec<Diagnostic>,
) -> Option<&'a ExportEntry> {
    let item_name = item_segs.first()?;
    let Some(entry) = target_exports.items.get(item_name) else {
        let joined = format!("{target_mod}::{item_name}");
        let msg = if let Some(hint) = crate::guide::suggest_stdlib_module_hint(&joined) {
            format!("Module '{target_mod}' has no item '{item_name}'. {hint}")
        } else if crate::guide::is_builtin_symbol(item_name) {
            format!(
                "Module '{target_mod}' has no item '{item_name}'. Hint: '{item_name}' is a language builtin; remove this 'use' import."
            )
        } else if crate::guide::is_effect_symbol(item_name) {
            format!(
                "Module '{target_mod}' has no item '{item_name}'. Hint: '{item_name}' is an effect name used in '! {{{item_name}}}', not an importable item; remove this 'use' import."
            )
        } else if let Some(hint) = crate::guide::suggest_rust_only_stdlib_hint(item_name) {
            format!("Module '{target_mod}' has no item '{item_name}'. {hint}")
        } else if let Some(hint) = crate::guide::suggest_unknown_fn_hint(item_name)
            && matches!(
                item_name.as_str(),
                "keygen"
                    | "kem_encap"
                    | "kem_decap"
                    | "sign"
                    | "verify"
                    | "seal"
                    | "open"
                    | "wrap"
                    | "unwrap"
            )
        {
            format!("Module '{target_mod}' has no item '{item_name}'. {hint}")
        } else if let Some(path) = crate::guide::suggest_stdlib_import(item_name) {
            format!(
                "Module '{target_mod}' has no item '{item_name}'. Hint: import it from '{path}'."
            )
        } else if let Some(hint) = crate::guide::suggest_stdlib_variant_hint(item_name) {
            format!("Module '{target_mod}' has no item '{item_name}'. {hint}")
        } else if let Some(hint) =
            crate::guide::suggest_stdlib_item_typo_hint(target_mod, item_name)
        {
            format!("Module '{target_mod}' has no item '{item_name}'. {hint}")
        } else {
            let mut avail: Vec<&str> = target_exports
                .items
                .iter()
                .filter(|(_, e)| e.is_pub)
                .map(|(k, _)| k.as_str())
                .collect();
            avail.sort_unstable();
            if avail.is_empty() {
                format!("Module '{target_mod}' has no item '{item_name}'.")
            } else if avail.len() > 12 {
                format!(
                    "Module '{target_mod}' has no item '{item_name}'. Available exports: {}, ...",
                    avail[..12].join(", ")
                )
            } else {
                format!(
                    "Module '{target_mod}' has no item '{item_name}'. Available exports: {}.",
                    avail.join(", ")
                )
            }
        };
        errs.push(pkg_diag(
            crate::catalog::DIAG_MOD_UNRESOLVED,
            file_str,
            span,
            msg,
            FixKind::Mechanical,
        ));
        return None;
    };
    if !entry.is_pub {
        errs.push(pkg_diag(
            crate::catalog::DIAG_MOD_PRIVATE,
            file_str,
            span,
            format!("Item '{target_mod}::{item_name}' is private."),
            FixKind::SignatureWidening,
        ));
        return None;
    }
    if item_segs.len() == 2 {
        let var_name = &item_segs[1];
        if !entry.variants.contains_key(var_name) {
            let mut avail: Vec<&str> = entry.variants.keys().map(String::as_str).collect();
            avail.sort_unstable();
            let suffix = if avail.is_empty() {
                String::new()
            } else if avail.len() > 12 {
                format!(" Available variants: {}, ...", avail[..12].join(", "))
            } else {
                format!(" Available variants: {}.", avail.join(", "))
            };
            errs.push(pkg_diag(
                crate::catalog::DIAG_MOD_UNRESOLVED,
                file_str,
                span,
                format!("Enum '{target_mod}::{item_name}' has no variant '{var_name}'.{suffix}"),
                FixKind::Mechanical,
            ));
            return None;
        }
    }
    Some(entry)
}

fn register_import_binding(rewriter: &mut AstRewriter, local_name: &str, entry: &ExportEntry) {
    match entry.kind {
        ItemKind::Struct | ItemKind::Enum | ItemKind::Interface => {
            rewriter
                .type_map
                .insert(local_name.to_owned(), entry.mangled.clone());
            if entry.kind == ItemKind::Enum {
                for (vn, vm) in &entry.variants {
                    rewriter
                        .variant_map
                        .insert(format!("{local_name}::{vn}"), vm.clone());
                }
            }
        }
        ItemKind::Const => {
            rewriter
                .value_map
                .insert(local_name.to_owned(), entry.mangled.clone());
        }
        ItemKind::Fn => {
            rewriter
                .call_map
                .insert(local_name.to_owned(), entry.mangled.clone());
        }
    }
}

fn topo_sort_modules(
    loaded: &BTreeMap<String, LoadedModule>,
    root_name: &str,
    errs: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let mut color: BTreeMap<String, u8> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();
    let mut order: Vec<String> = Vec::new();

    fn dfs(
        node: &str,
        loaded: &BTreeMap<String, LoadedModule>,
        color: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
        order: &mut Vec<String>,
        errs: &mut Vec<Diagnostic>,
    ) {
        color.insert(node.to_owned(), 1);
        stack.push(node.to_owned());
        if let Some(lm) = loaded.get(node) {
            for dep in &lm.imports {
                if !loaded.contains_key(dep) {
                    continue;
                }
                match color.get(dep).copied().unwrap_or(0) {
                    0 => dfs(dep, loaded, color, stack, order, errs),
                    1 => {
                        let start = stack.iter().position(|s| s == dep).unwrap_or(0);
                        let mut cycle = stack[start..].to_vec();
                        cycle.push(dep.clone());
                        errs.push(pkg_diag(
                            crate::catalog::DIAG_MOD_CYCLE,
                            &lm.file_path.display().to_string(),
                            Span::single(1, 1),
                            format!("Cyclic module dependency: {}", cycle.join(" -> ")),
                            FixKind::SplitRequired,
                        ));
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        color.insert(node.to_owned(), 2);
        order.push(node.to_owned());
    }

    if loaded.contains_key(root_name) {
        dfs(root_name, loaded, &mut color, &mut stack, &mut order, errs);
    }
    for name in loaded.keys() {
        if color.get(name).copied().unwrap_or(0) == 0 {
            dfs(name, loaded, &mut color, &mut stack, &mut order, errs);
        }
    }
    order
}

struct AstRewriter {
    type_map: BTreeMap<String, String>,
    value_map: BTreeMap<String, String>,
    call_map: BTreeMap<String, String>,
    variant_map: BTreeMap<String, String>,
    local_scopes: Vec<BTreeSet<String>>,
}

impl AstRewriter {
    fn is_local(&self, name: &str) -> bool {
        self.local_scopes.iter().rev().any(|s| s.contains(name))
    }

    fn rewrite_ty(&self, ty: &mut Ty) {
        match ty {
            Ty::Named(n) => {
                if let Some(mapped) = self.type_map.get(n) {
                    *n = mapped.clone();
                }
            }
            Ty::Generic(n, args) => {
                if let Some(mapped) = self.type_map.get(n) {
                    *n = mapped.clone();
                }
                for a in args {
                    self.rewrite_ty(a);
                }
            }
            Ty::Array(inner, _) | Ty::ArrayParam(inner, _) | Ty::Ref { inner, .. } => {
                self.rewrite_ty(inner)
            }
            Ty::ConstInt(_) => {}
        }
    }

    fn rewrite_stmts(&mut self, stmts: &mut [Stmt]) {
        for st in stmts {
            match st {
                Stmt::Let {
                    name, ty, value, ..
                } => {
                    if let Some(t) = ty {
                        self.rewrite_ty(t);
                    }
                    self.rewrite_expr(value);
                    if let Some(sc) = self.local_scopes.last_mut() {
                        sc.insert(name.clone());
                    }
                }
                Stmt::Assign { value, .. } => {
                    self.rewrite_expr(value);
                }
                Stmt::IndexAssign { index, value, .. } => {
                    self.rewrite_expr(index);
                    self.rewrite_expr(value);
                }
                Stmt::While { cond, body, .. } => {
                    self.rewrite_expr(cond);
                    self.local_scopes.push(BTreeSet::new());
                    self.rewrite_stmts(body);
                    self.local_scopes.pop();
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    self.rewrite_expr(start);
                    self.rewrite_expr(end);
                    let mut sc = BTreeSet::new();
                    sc.insert(var.clone());
                    self.local_scopes.push(sc);
                    self.rewrite_stmts(body);
                    self.local_scopes.pop();
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.rewrite_expr(v);
                    }
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
                Stmt::Expr(e) => self.rewrite_expr(e),
            }
        }
    }

    fn rewrite_expr(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
            Expr::Ident(n, _) => {
                if !self.is_local(n) {
                    if let Some(mapped) = self.variant_map.get(n) {
                        *n = mapped.clone();
                    } else if let Some(mapped) = self.value_map.get(n) {
                        *n = mapped.clone();
                    }
                }
            }
            Expr::Call {
                callee,
                type_args,
                args,
                ..
            } => {
                for ta in type_args {
                    self.rewrite_ty(ta);
                }
                for a in args {
                    self.rewrite_expr(a);
                }
                if let Some(mapped) = self.call_map.get(callee) {
                    *callee = mapped.clone();
                } else if let Some(mapped) = self.variant_map.get(callee) {
                    *callee = mapped.clone();
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                self.rewrite_expr(receiver);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            Expr::Field { target, .. } => self.rewrite_expr(target),
            Expr::Index { target, index, .. } => {
                self.rewrite_expr(target);
                self.rewrite_expr(index);
            }
            Expr::ArrayLit(elems, _) => {
                for e in elems {
                    self.rewrite_expr(e);
                }
            }
            Expr::ArrayRepeat { value, .. } => self.rewrite_expr(value),
            Expr::StructLit {
                name,
                type_args,
                fields,
                ..
            } => {
                for ta in type_args {
                    self.rewrite_ty(ta);
                }
                if let Some(mapped) = self.type_map.get(name) {
                    *name = mapped.clone();
                }
                for (_, v) in fields {
                    self.rewrite_expr(v);
                }
            }
            Expr::Bin { lhs, rhs, .. } => {
                self.rewrite_expr(lhs);
                self.rewrite_expr(rhs);
            }
            Expr::Unary { expr: inner, .. }
            | Expr::Borrow { target: inner, .. }
            | Expr::Try(inner, _) => self.rewrite_expr(inner),
            Expr::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.rewrite_expr(cond);
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(then_body);
                self.local_scopes.pop();
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(else_body);
                self.local_scopes.pop();
            }
            Expr::Loop { body, .. } => {
                self.local_scopes.push(BTreeSet::new());
                self.rewrite_stmts(body);
                self.local_scopes.pop();
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.rewrite_expr(scrutinee);
                for arm in arms {
                    if let Some(mapped) = self.variant_map.get(&arm.pat) {
                        arm.pat = mapped.clone();
                    }
                    let mut sc = BTreeSet::new();
                    if let Some(b) = &arm.binding {
                        sc.insert(b.clone());
                    }
                    self.local_scopes.push(sc);
                    self.rewrite_expr(&mut arm.expr);
                    self.local_scopes.pop();
                }
            }
        }
    }
}

/// Loads, checks visibility/cycles, merges modules, and runs full IR validation.
pub fn check_package(manifest_path: &Path) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    check_package_with_config(manifest_path, &crate::CompileConfig::default())
}

/// Loads, checks visibility/cycles, merges modules, and validates IR under an explicit [`ir::TargetProfile`].
pub fn check_package_with_profile(
    manifest_path: &Path,
    profile: ir::TargetProfile,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    let config = crate::CompileConfig {
        target_profile: profile,
        ..crate::CompileConfig::default()
    };
    check_package_with_config(manifest_path, &config)
}

fn collect_bare_calls_in_expr(expr: &Expr, out: &mut Vec<(String, Span)>) {
    match expr {
        Expr::Int(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) | Expr::Ident(_, _) => {}
        Expr::Call {
            callee, args, span, ..
        } => {
            if !callee.contains("::") {
                out.push((callee.clone(), *span));
            }
            for a in args {
                collect_bare_calls_in_expr(a, out);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            collect_bare_calls_in_expr(receiver, out);
            for a in args {
                collect_bare_calls_in_expr(a, out);
            }
        }
        Expr::Field { target, .. } => collect_bare_calls_in_expr(target, out),
        Expr::Index { target, index, .. } => {
            collect_bare_calls_in_expr(target, out);
            collect_bare_calls_in_expr(index, out);
        }
        Expr::ArrayLit(elems, _) => {
            for e in elems {
                collect_bare_calls_in_expr(e, out);
            }
        }
        Expr::ArrayRepeat { value, .. } => collect_bare_calls_in_expr(value, out),
        Expr::StructLit { fields, .. } => {
            for (_, v) in fields {
                collect_bare_calls_in_expr(v, out);
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_bare_calls_in_expr(lhs, out);
            collect_bare_calls_in_expr(rhs, out);
        }
        Expr::Unary { expr, .. } | Expr::Borrow { target: expr, .. } | Expr::Try(expr, _) => {
            collect_bare_calls_in_expr(expr, out);
        }
        Expr::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            collect_bare_calls_in_expr(cond, out);
            collect_bare_calls_in_stmts(then_body, out);
            collect_bare_calls_in_stmts(else_body, out);
        }
        Expr::Loop { body, .. } => collect_bare_calls_in_stmts(body, out),
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_bare_calls_in_expr(scrutinee, out);
            for arm in arms {
                collect_bare_calls_in_expr(&arm.expr, out);
            }
        }
    }
}

fn collect_bare_calls_in_stmts(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
    for st in stmts {
        match st {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                collect_bare_calls_in_expr(value, out);
            }
            Stmt::IndexAssign { index, value, .. } => {
                collect_bare_calls_in_expr(index, out);
                collect_bare_calls_in_expr(value, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_bare_calls_in_expr(cond, out);
                collect_bare_calls_in_stmts(body, out);
            }
            Stmt::ForRange {
                start, end, body, ..
            } => {
                collect_bare_calls_in_expr(start, out);
                collect_bare_calls_in_expr(end, out);
                collect_bare_calls_in_stmts(body, out);
            }
            Stmt::Return { value: Some(e), .. } | Stmt::Expr(e) => {
                collect_bare_calls_in_expr(e, out);
            }
            Stmt::Return { value: None, .. } | Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }
}

fn format_effects(eff: EffectSet) -> String {
    let names: Vec<&str> = eff.to_vec().into_iter().map(Effect::as_str).collect();
    if names.is_empty() {
        "{}".to_owned()
    } else {
        format!("{{{}}}", names.join(", "))
    }
}

struct CeilingCheckCtx<'a> {
    cap_meta: &'a PackageCapMeta,
    ir: &'a ModuleIr,
    fn_by_name: BTreeMap<&'a str, &'a ir::FnIr>,
    extern_names: BTreeSet<&'a str>,
}

fn check_ceiling_for_pkg(
    ctx: &CeilingCheckCtx<'_>,
    pkg_key: &str,
    enforcing_manifest: &Path,
    allowed_effects: Option<EffectSet>,
    allow_extern: Option<bool>,
    check_transitive_externs: bool,
    errs: &mut Vec<Diagnostic>,
) {
    let cap_meta = ctx.cap_meta;
    let ir = ctx.ir;
    let manifest_disp = enforcing_manifest.display();
    let declared_externs = cap_meta.pkg_declared_externs.get(pkg_key);

    if let Some(allowed) = allowed_effects {
        for f in &ir.functions {
            let Some(owner) = cap_meta.mod_pkg_key.get(&f.origin_module) else {
                continue;
            };
            if owner != pkg_key {
                continue;
            }
            let mut actual = f.declared_effects;
            actual.union_with(f.inferred_effects);
            let excess = EffectSet(actual.0 & !allowed.0);
            if !excess.is_empty() {
                let file = cap_meta
                    .mod_file_path
                    .get(&f.origin_module)
                    .cloned()
                    .unwrap_or_else(|| ir.module_path.clone());
                let mut d = pkg_diag(
                    crate::catalog::DIAG_EFF_CEILING_EXCEEDED,
                    &file,
                    f.span,
                    format!(
                        "Function '{}' in package '{pkg_key}' uses forbidden effect(s) {} (ceiling in '{manifest_disp}': {}).",
                        f.name,
                        format_effects(excess),
                        format_effects(allowed)
                    ),
                    FixKind::CapabilityChange,
                );
                d.fn_name = f.name.clone();
                errs.push(d);
            }
        }
        if let Some(exts) = declared_externs {
            for (file_str, ex_name, span, ex_eff) in exts {
                let excess = EffectSet(ex_eff.0 & !allowed.0);
                if !excess.is_empty() {
                    errs.push(pkg_diag(
                        crate::catalog::DIAG_EFF_CEILING_EXCEEDED,
                        file_str,
                        *span,
                        format!(
                            "extern fn '{ex_name}' in package '{pkg_key}' declares forbidden effect(s) {} (ceiling in '{manifest_disp}': {}).",
                            format_effects(excess),
                            format_effects(allowed)
                        ),
                        FixKind::CapabilityChange,
                    ));
                }
            }
        }
    }

    if allow_extern == Some(false) {
        if let Some(exts) = declared_externs {
            for (file_str, ex_name, span, _) in exts {
                errs.push(pkg_diag(
                    crate::catalog::DIAG_EXTERN_FORBIDDEN,
                    file_str,
                    *span,
                    format!(
                        "extern fn '{ex_name}' in package '{pkg_key}' is forbidden by allow_extern = false in '{manifest_disp}'."
                    ),
                    FixKind::CapabilityChange,
                ));
            }
        }
        if check_transitive_externs {
            for f in &ir.functions {
                let Some(owner) = cap_meta.mod_pkg_key.get(&f.origin_module) else {
                    continue;
                };
                if owner != pkg_key {
                    continue;
                }
                let mut queue: VecDeque<&str> = VecDeque::new();
                let mut visited: BTreeSet<&str> = BTreeSet::new();
                for callee in &f.body_callees {
                    queue.push_back(callee.as_str());
                }
                let mut hit_extern: Option<&str> = None;
                while let Some(callee) = queue.pop_front() {
                    if !visited.insert(callee) {
                        continue;
                    }
                    if ctx.extern_names.contains(callee) {
                        hit_extern = Some(callee);
                        break;
                    }
                    if let Some(target_fn) = ctx.fn_by_name.get(callee) {
                        for next in &target_fn.body_callees {
                            queue.push_back(next.as_str());
                        }
                    }
                }
                if let Some(ex_name) = hit_extern {
                    let file = cap_meta
                        .mod_file_path
                        .get(&f.origin_module)
                        .cloned()
                        .unwrap_or_else(|| ir.module_path.clone());
                    let mut d = pkg_diag(
                        crate::catalog::DIAG_EXTERN_FORBIDDEN,
                        &file,
                        f.span,
                        format!(
                            "Function '{}' in package '{pkg_key}' reaches extern fn '{ex_name}', forbidden by allow_extern = false in '{manifest_disp}'.",
                            f.name
                        ),
                        FixKind::CapabilityChange,
                    );
                    d.fn_name = f.name.clone();
                    errs.push(d);
                }
            }
        }
    }
}

fn check_package_capabilities(
    loaded: &LoadedPackage,
    ir: &ModuleIr,
    strict_caps: bool,
) -> Result<(), Vec<Diagnostic>> {
    let ctx = CeilingCheckCtx {
        cap_meta: &loaded.cap_meta,
        ir,
        fn_by_name: ir.functions.iter().map(|f| (f.name.as_str(), f)).collect(),
        extern_names: ir.externs.iter().map(|e| e.name.as_str()).collect(),
    };
    let mut errs = Vec::new();

    for (pkg_key, meta) in &loaded.cap_meta.pkg_meta {
        if meta.allowed_effects.is_some() || meta.allow_extern.is_some() {
            check_ceiling_for_pkg(
                &ctx,
                pkg_key,
                &meta.manifest_path,
                meta.allowed_effects,
                meta.allow_extern,
                false,
                &mut errs,
            );
        }
    }

    for edge in &loaded.cap_meta.dep_edges {
        let edge_effects = edge.allowed_effects.or(if strict_caps {
            Some(EffectSet(0))
        } else {
            None
        });
        let edge_extern = edge
            .allow_extern
            .or(if strict_caps { Some(false) } else { None });
        if edge_effects.is_some() || edge_extern.is_some() {
            let before = errs.len();
            check_ceiling_for_pkg(
                &ctx,
                &edge.dep_pkg,
                &edge.importer_manifest_path,
                edge_effects,
                edge_extern,
                true,
                &mut errs,
            );
            if strict_caps && (edge.allowed_effects.is_none() || edge.allow_extern.is_none()) {
                let hint = format!(
                    "Declare explicit allowed_effects and allow_extern for dependency '{}' in '{}'.",
                    edge.dep_pkg,
                    edge.importer_manifest_path.display()
                );
                for diag in &mut errs[before..] {
                    if diag.delta.is_empty() {
                        diag.delta = hint.clone();
                    }
                }
            }
        }
    }

    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// Loads, checks visibility/cycles, merges modules, and validates IR under [`crate::CompileConfig`].
pub fn check_package_with_config(
    manifest_path: &Path,
    config: &crate::CompileConfig,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    check_package_with_overlays(manifest_path, config, &BTreeMap::new())
}

/// Loads, checks visibility/cycles, merges modules with in-memory `overlays`, and validates IR.
pub fn check_package_with_overlays(
    manifest_path: &Path,
    config: &crate::CompileConfig,
    overlays: &BTreeMap<PathBuf, String>,
) -> Result<(LoadedPackage, ModuleIr), Vec<Diagnostic>> {
    let require_mcu = matches!(config.target_profile, ir::TargetProfile::McuStaticVault);
    let loaded = load_package_with_overlays_and_root(
        manifest_path,
        config.depot_dir.as_deref(),
        require_mcu,
        overlays,
        config.workspace_root.as_deref(),
    )?;
    let ir = ir::lower_and_check_with_config(&loaded.merged_module, &loaded.merged_source, config)?;
    check_package_capabilities(&loaded, &ir, config.strict_caps)?;
    Ok((loaded, ir))
}

/// Returns the `SHA-256` hex digest of `sn.lock` under `root_dir`, or `"none"` if absent.
pub fn lockfile_digest_or_none(root_dir: &Path) -> String {
    let lock_path = root_dir.join("sn.lock");
    match read_regular_capped(&lock_path, MAX_LOCKFILE_BYTES) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => "none".to_owned(),
    }
}

/// Best-effort map from merged function name to `@fn:k` handle for error reporting.
pub fn fn_handles_for_package(manifest_path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(loaded) = load_package(manifest_path) {
        for (idx, f) in loaded.merged_module.functions.iter().enumerate() {
            map.insert(f.name.clone(), format!("@fn:{idx}"));
        }
    }
    map
}

fn escape_toml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// Renders a deterministic `SHA-256` `sn.lock` TOML document.
pub fn render_lockfile(lock: &PackageLock) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "schema_version = {}", lock.schema_version);
    let _ = writeln!(
        out,
        "package_name = \"{}\"",
        escape_toml_str(&lock.package_name)
    );
    let _ = writeln!(
        out,
        "package_version = \"{}\"",
        escape_toml_str(&lock.package_version)
    );
    let _ = writeln!(
        out,
        "manifest_sha256 = \"{}\"",
        escape_toml_str(&lock.manifest_sha256)
    );
    for m in &lock.modules {
        let _ = writeln!(out);
        let _ = writeln!(out, "[[module]]");
        let _ = writeln!(out, "name = \"{}\"", escape_toml_str(&m.module_path));
        let _ = writeln!(out, "path = \"{}\"", escape_toml_str(&m.rel_path));
        let _ = writeln!(out, "sha256 = \"{}\"", escape_toml_str(&m.sha256));
        let _ = write!(out, "imports = [");
        for (i, imp) in m.imports.iter().enumerate() {
            if i > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "\"{}\"", escape_toml_str(imp));
        }
        let _ = writeln!(out, "]");
    }
    out
}

/// Verifies that an existing `sn.lock` matches the actual loaded package hashes.
pub fn verify_lockfile(lock_text: &str, actual: &PackageLock) -> Result<(), String> {
    let expected = render_lockfile(actual);
    if lock_text.replace("\r\n", "\n") == expected {
        return Ok(());
    }
    for (idx, (exp_line, act_line)) in expected
        .lines()
        .zip(lock_text.replace("\r\n", "\n").lines())
        .enumerate()
    {
        if exp_line != act_line {
            return Err(format!(
                "sn.lock drift at line {}: lock has '{act_line}', actual is '{exp_line}'.",
                idx + 1
            ));
        }
    }
    Err("sn.lock drift: module count or manifest hash changed.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "srx-sn-pkg-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_regular_utf8_capped_enforces_byte_limit() {
        let dir = unique_temp_dir("cap");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sn.toml");
        let _ = fs::write(&file, "name = \"demo\"\n");
        assert!(read_regular_utf8_capped(&file, 64).is_ok());
        assert!(read_regular_utf8_capped(&file, 4).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn lockfile_and_manifest_reads_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, "secret");
        let pkg_dir = dir.join("pkg");
        let _ = fs::create_dir_all(&pkg_dir);
        let _ = symlink(&outside, pkg_dir.join("sn.lock"));
        let _ = symlink(&outside, pkg_dir.join("sn.toml"));

        assert_eq!(lockfile_digest_or_none(&pkg_dir), "none");
        assert!(load_package(&pkg_dir.join("sn.toml")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_manifest_handles_optional_license() {
        let base = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";
        let m_none = parse_manifest(base);
        assert!(m_none.is_ok());
        assert_eq!(m_none.ok().and_then(|m| m.license), None);

        let with_lic = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n";
        let m_lic = parse_manifest(with_lic);
        assert_eq!(
            m_lic.ok().and_then(|m| m.license),
            Some("Apache-2.0 WITH LLVM-exception".to_owned())
        );

        let empty_lic = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"\"\n";
        assert!(parse_manifest(empty_lic).is_err());

        let ws_lic = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"   \"\n";
        assert!(parse_manifest(ws_lic).is_err());

        let dup_lic = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"MIT\"\nlicense = \"Apache-2.0\"\n";
        assert!(parse_manifest(dup_lic).is_err());
    }

    #[test]
    fn parse_manifest_rejects_toml_injection_control_chars_and_unsafe_entry_paths() {
        for bad_ver in [
            "0.1.0\\\"\nmanifest_sha256 = \\\"00\\\"",
            "0.1.0\u{202E}",
            "abc",
            "",
        ] {
            let src = format!("[package]\nname = \"demo\"\nversion = \"{bad_ver}\"\n");
            assert!(
                parse_manifest(&src).is_err(),
                "expected version rejection: {bad_ver:?}"
            );
        }

        for bad_lic in [
            "MIT\\\"\nfoo = \\\"bar\\\"",
            "MIT\\n",
            "MIT\\\\x",
            "MIT\u{200B}",
        ] {
            let src = format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"{bad_lic}\"\n"
            );
            assert!(
                parse_manifest(&src).is_err(),
                "expected license rejection: {bad_lic:?}"
            );
        }

        for bad_entry in [
            "C:evil.sn",
            "src//lib.sn",
            "src/./lib.sn",
            "src/lib.sn\u{202E}",
            "src/\\\"lib\\\".sn",
            "src\\\\lib.sn",
        ] {
            let src = format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentry = \"{bad_entry}\"\n"
            );
            assert!(
                parse_manifest(&src).is_err(),
                "expected entry rejection: {bad_entry:?}"
            );
        }

        let good = "[package]\nname = \"demo\"\nversion = \"0.1.0-alpha.1+build.7\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\nentry = \"src/lib.sn\"\n";
        assert!(parse_manifest(good).is_ok());
    }

    #[test]
    fn parse_manifest_rejects_leading_dash_oversized_and_reserved_pkg_names() {
        let too_long = "a".repeat(129);
        for bad in [
            "-bad",
            "CON",
            "CONIN$",
            "CONOUT$",
            "COM0",
            "LPT0",
            "con .toml",
            "nul",
            "com1",
            "LPT9",
            too_long.as_str(),
        ] {
            let pkg_toml = format!("[package]\nname = \"{bad}\"\nversion = \"0.1.0\"\n");
            assert!(
                parse_manifest(&pkg_toml).is_err(),
                "expected [package].name rejection for {bad:?}"
            );
            let dep_toml = format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\n{bad} = {{ path = \"../dep\" }}\n"
            );
            assert!(
                parse_manifest(&dep_toml).is_err(),
                "expected [dependencies] key rejection for {bad:?}"
            );
        }
        assert!(parse_manifest("[package]\nname = \"demo-pkg_1\"\nversion = \"0.1.0\"\n").is_ok());
    }

    #[test]
    fn render_lockfile_escapes_quotes_backslashes_and_newlines() {
        let lock = PackageLock {
            schema_version: 1,
            package_name: "demo".to_owned(),
            package_version: "0.1.0\"\nmanifest_sha256 = \"00\\".to_owned(),
            manifest_sha256: "ab".repeat(32),
            modules: vec![LockEntry {
                module_path: "demo".to_owned(),
                rel_path: "src\\lib\".sn\ninjected = \"1".to_owned(),
                sha256: "cd".repeat(32),
                imports: vec!["a\"b\nc\\d".to_owned()],
            }],
        };
        let rendered = render_lockfile(&lock);
        assert!(
            rendered.contains("package_version = \"0.1.0\\\"\\nmanifest_sha256 = \\\"00\\\\\"")
        );
        assert!(rendered.contains("path = \"src\\\\lib\\\".sn\\ninjected = \\\"1\""));
        assert!(rendered.contains("imports = [\"a\\\"b\\nc\\\\d\"]"));
        assert!(!rendered.lines().any(|line| line.starts_with("injected = ")));
        assert_eq!(
            rendered
                .lines()
                .filter(|line| line.starts_with("manifest_sha256 = "))
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn load_package_and_lockfile_reject_symlink_ancestor_dirs() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym-ancestor");
        let pkg_dir = dir.join("pkg");
        let real_src = pkg_dir.join("real_src");
        let _ = fs::create_dir_all(&real_src);
        let _ = fs::write(real_src.join("lib.sn"), "pub fn id(x: U64) -> U64 { x }\n");
        let _ = symlink(&real_src, pkg_dir.join("src"));
        let _ = fs::write(
            pkg_dir.join("sn.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
        );
        assert!(load_package(&pkg_dir.join("sn.toml")).is_err());

        let real_dir = dir.join("real_dir");
        let link_dir = dir.join("link_dir");
        let _ = fs::create_dir_all(&real_dir);
        let _ = fs::write(real_dir.join("sn.lock"), "schema_version = 1\n");
        let _ = symlink(&real_dir, &link_dir);
        assert_eq!(lockfile_digest_or_none(&link_dir), "none");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sn_assure_01_manifest_rejects_dup_section_and_vs() {
        let dup_pkg = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n[package]\n";
        assert!(parse_manifest(dup_pkg).is_err());

        let dup_deps =
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n[dependencies]\n[dependencies]\n";
        assert!(parse_manifest(dup_deps).is_err());

        let with_vs = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n# \u{FE0F} vs\n";
        assert!(parse_manifest(with_vs).is_err());

        let with_tag = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n# \u{E0041}\n";
        assert!(parse_manifest(with_tag).is_err());

        assert!(
            crate::CompileConfig::default()
                .with_strict_assurance()
                .strict_caps
        );
    }

    #[test]
    fn parse_manifest_enforces_strict_quotes_braces_and_size_dep_caps() {
        let valid_u =
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"\\u0041pache-2.0\"\n";
        assert_eq!(
            parse_manifest(valid_u).ok().and_then(|m| m.license),
            Some("Apache-2.0".to_owned())
        );

        for bad in [
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"MIT\" + \"Apache-2.0\"\n",
            "[package]\nname = \"demo\" extra\nversion = \"0.1.0\"\n",
            "[package]\nname = \"demo\\\"\nversion = \"0.1.0\"\n",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"\\u202eMIT\"\n",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"\\u0000MIT\"\n",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"\\ud800\"\n",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\nd = { path = \"../d\", extra = { a = 1 }\n",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\nd = { path = \"../d\", } }\n",
        ] {
            assert!(parse_manifest(bad).is_err(), "expected rejection: {bad:?}");
        }

        let big_src = format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n# {}\n",
            "x".repeat(MAX_MANIFEST_BYTES as usize)
        );
        assert!(parse_manifest(&big_src).is_err());

        let big_str = format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nlicense = \"{}\"\n",
            "A".repeat(MAX_TOML_STR_BYTES + 1)
        );
        assert!(parse_manifest(&big_str).is_err());

        let mut many_deps =
            String::from("[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\n");
        for i in 0..=MAX_MANIFEST_DEPS {
            many_deps.push_str(&format!("d{i} = \"../d{i}\"\n"));
        }
        assert!(parse_manifest(&many_deps).is_err());
    }
}
