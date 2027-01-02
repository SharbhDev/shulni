//! Local `sn.toml` manifest and `sn.depot.yaml` index parsers decoupled from `srx-sn` (`ADR-0009`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::path::{Component, Path};

const DEPOT_INDEX_FILE: &str = "sn.depot.yaml";
const MAX_DEPOT_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPOT_PACKAGES: usize = 2_048;
const MAX_MANIFEST_STR_BYTES: usize = 4_096;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_MANIFEST_DEPS: usize = 512;
const MAX_ENTRY_DEPTH: usize = 32;

fn has_disallowed_doc_char(raw: &str) -> bool {
    raw.chars().any(|ch| {
        (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
            || crate::scrub::is_disallowed_invisible(ch)
    })
}

fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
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

fn has_control_or_invisible(raw: &str) -> bool {
    raw.chars()
        .any(|ch| ch.is_control() || crate::scrub::is_disallowed_invisible(ch))
}

fn has_windows_forbidden_path_char(seg: &str) -> bool {
    seg.chars()
        .any(|ch| matches!(ch, '<' | '>' | '|' | '?' | '*' | '"'))
}

fn sanitize_err_token(raw: &str) -> String {
    let scrubbed = crate::scrub::scrub_and_strip_terminal_escapes(raw);
    if scrubbed.len() <= 128 {
        return scrubbed;
    }
    let mut end = 128usize;
    while end > 0 && !scrubbed.is_char_boundary(end) {
        end -= 1;
    }
    scrubbed[..end].to_owned()
}

fn sanitize_path_err(path: &Path) -> String {
    sanitize_err_token(&path.display().to_string())
}

fn validate_safe_entry_rel_path(raw: &str) -> Result<(), String> {
    if raw.is_empty() || raw.trim().is_empty() {
        return Err("sn.toml [package].entry must not be empty.".to_owned());
    }
    if raw.len() > MAX_MANIFEST_STR_BYTES {
        return Err(format!(
            "sn.toml [package].entry exceeds {MAX_MANIFEST_STR_BYTES} byte cap."
        ));
    }
    if has_control_or_invisible(raw) {
        return Err("sn.toml [package].entry contains control or invisible characters.".to_owned());
    }
    if raw.contains('\\') || raw.contains(':') {
        return Err(format!(
            "sn.toml [package].entry '{}' contains disallowed path separator or prefix.",
            sanitize_err_token(raw)
        ));
    }
    let mut depth = 0usize;
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(os) => {
                depth += 1;
                if depth > MAX_ENTRY_DEPTH {
                    return Err(format!(
                        "sn.toml [package].entry exceeds maximum depth ({MAX_ENTRY_DEPTH})."
                    ));
                }
                let Some(seg) = os.to_str() else {
                    return Err("sn.toml [package].entry must be valid UTF-8.".to_owned());
                };
                if seg.starts_with(' ')
                    || seg.ends_with(' ')
                    || seg.ends_with('.')
                    || has_windows_forbidden_path_char(seg)
                    || is_windows_reserved_device_name(seg)
                {
                    return Err(format!(
                        "sn.toml [package].entry '{}' contains an unsafe path segment.",
                        sanitize_err_token(raw)
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "sn.toml [package].entry '{}' must be a safe relative path.",
                    sanitize_err_token(raw)
                ));
            }
        }
    }
    if depth == 0 {
        return Err("sn.toml [package].entry must not be empty.".to_owned());
    }
    Ok(())
}

pub(crate) fn is_safe_relative_dep_path(raw: &str) -> bool {
    if raw.trim().is_empty()
        || raw.len() > MAX_MANIFEST_STR_BYTES
        || raw.contains('\\')
        || raw.contains(':')
        || raw.starts_with('/')
        || Path::new(raw).is_absolute()
        || has_control_or_invisible(raw)
    {
        return false;
    }
    let mut depth = 0usize;
    for comp in Path::new(raw).components() {
        depth += 1;
        if depth > MAX_ENTRY_DEPTH {
            return false;
        }
        match comp {
            Component::CurDir | Component::ParentDir => {}
            Component::Normal(os) => {
                let Some(seg) = os.to_str() else {
                    return false;
                };
                if seg.starts_with(' ')
                    || seg.ends_with(' ')
                    || seg.ends_with('.')
                    || has_windows_forbidden_path_char(seg)
                    || is_windows_reserved_device_name(seg)
                {
                    return false;
                }
            }
            Component::Prefix(_) | Component::RootDir => return false,
        }
    }
    depth > 0
}

pub(crate) fn validate_safe_depot_dir_name(raw: &str) -> Result<(), String> {
    if raw.is_empty() || raw.trim().is_empty() {
        return Err("sn.depot.yaml dir_name must not be empty.".to_owned());
    }
    if raw.len() > MAX_MANIFEST_STR_BYTES {
        return Err(format!(
            "sn.depot.yaml dir_name exceeds {MAX_MANIFEST_STR_BYTES} byte cap."
        ));
    }
    if has_control_or_invisible(raw) {
        return Err("sn.depot.yaml dir_name contains control or invisible characters.".to_owned());
    }
    if raw.contains('/')
        || raw.contains('\\')
        || raw.contains(':')
        || raw == "."
        || raw == ".."
        || raw.starts_with('-')
        || raw.starts_with('.')
        || raw.starts_with(' ')
        || raw.ends_with(' ')
        || raw.ends_with('.')
        || raw.eq_ignore_ascii_case(DEPOT_INDEX_FILE)
        || has_windows_forbidden_path_char(raw)
        || is_windows_reserved_device_name(raw)
    {
        return Err(format!(
            "sn.depot.yaml dir_name '{}' must be a single safe path segment.",
            sanitize_err_token(raw)
        ));
    }
    let mut comps = Path::new(raw).components();
    if !matches!(comps.next(), Some(Component::Normal(_))) || comps.next().is_some() {
        return Err(format!(
            "sn.depot.yaml dir_name '{}' must be a single safe path segment.",
            sanitize_err_token(raw)
        ));
    }
    Ok(())
}

/// Local path dependency entry declared in `sn.toml` `[dependencies]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalDepSpec {
    pub path: String,
}

/// Minimal `sn.toml` manifest fields required by `sn-lsp` workspace discovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalManifest {
    pub name: String,
    pub entry: String,
    pub dependencies: BTreeMap<String, LocalDepSpec>,
}

/// One pinned package entry parsed from `sn.depot.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotPkgEntry {
    pub name: String,
    pub version: String,
    pub dir_name: String,
    pub sha256: String,
    pub mcu_ready: bool,
}

/// Verified offline package index parsed from `sn.depot.yaml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepotIndex {
    pub schema_version: u32,
    pub root_name: String,
    pub root_version: String,
    pub packages: BTreeMap<String, DepotPkgEntry>,
}

fn unquote_toml_value(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        if inner.contains('"') {
            return Err(format!(
                "Malformed quoted TOML string '{}'.",
                sanitize_err_token(trimmed)
            ));
        }
        return Ok(inner.to_owned());
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        if inner.contains('\'') {
            return Err(format!(
                "Malformed quoted TOML string '{}'.",
                sanitize_err_token(trimmed)
            ));
        }
        return Ok(inner.to_owned());
    }
    Err(format!(
        "Expected quoted TOML string, found '{}'.",
        sanitize_err_token(trimmed)
    ))
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_top_level_commas(inner: &str) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut brace_depth = 0usize;

    for (idx, ch) in inner.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '{' => brace_depth += 1,
            '}' => {
                if brace_depth == 0 {
                    return Err("Unbalanced '}' in inline dependency table.".to_owned());
                }
                brace_depth -= 1;
            }
            ',' if brace_depth == 0 => {
                parts.push(&inner[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if in_double || in_single || escaped || brace_depth != 0 {
        return Err("Unbalanced quotes or braces in inline dependency table.".to_owned());
    }
    parts.push(&inner[start..]);
    Ok(parts)
}

/// Parses `[package].name`, optional `[package].entry`, and `[dependencies]` from `sn.toml`.
pub fn parse_manifest(raw: &str) -> Result<LocalManifest, String> {
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "sn.toml exceeds maximum size ({MAX_MANIFEST_BYTES} bytes)."
        ));
    }
    if let Some(bad) = raw.chars().find(|&c| {
        (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || crate::scrub::is_disallowed_invisible(c)
    }) {
        return Err(format!(
            "sn.toml contains forbidden control or invisible Unicode character U+{:04X}.",
            bad as u32
        ));
    }
    let mut section = String::new();
    let mut seen_sections: BTreeSet<String> = BTreeSet::new();
    let mut name = String::new();
    let mut seen_name = false;
    let mut entry = "src/lib.sn".to_owned();
    let mut seen_entry = false;
    let mut dependencies = BTreeMap::new();

    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let sec_name = sec.trim();
            if sec_name.is_empty() {
                return Err(format!(
                    "Empty section header in sn.toml at line {line_no}."
                ));
            }
            if !seen_sections.insert(sec_name.to_owned()) {
                return Err(format!(
                    "Duplicate section '[{}]' at line {line_no}.",
                    sanitize_err_token(sec_name)
                ));
            }
            section = sec_name.to_owned();
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!(
                "Malformed sn.toml line {line_no}: '{}'.",
                sanitize_err_token(trimmed)
            ));
        };
        let key = k.trim();
        let val = v.trim();
        match section.as_str() {
            "package" => match key {
                "name" => {
                    if seen_name {
                        return Err(format!(
                            "Duplicate [package].name in sn.toml at line {line_no}."
                        ));
                    }
                    seen_name = true;
                    let parsed = unquote_toml_value(val)?;
                    if parsed.len() > MAX_MANIFEST_STR_BYTES {
                        return Err(format!(
                            "sn.toml [package].name exceeds {MAX_MANIFEST_STR_BYTES} byte cap."
                        ));
                    }
                    if has_control_or_invisible(&parsed) {
                        return Err(
                            "sn.toml [package].name contains control or invisible characters."
                                .to_owned(),
                        );
                    }
                    name = parsed;
                }
                "entry" => {
                    if seen_entry {
                        return Err(format!(
                            "Duplicate [package].entry in sn.toml at line {line_no}."
                        ));
                    }
                    seen_entry = true;
                    let parsed = unquote_toml_value(val)?;
                    validate_safe_entry_rel_path(&parsed)?;
                    entry = parsed;
                }
                _ => {}
            },
            "dependencies" => {
                if key.is_empty() || key.len() > MAX_MANIFEST_STR_BYTES {
                    return Err(format!("Invalid dependency name length at line {line_no}."));
                }
                if has_control_or_invisible(key) {
                    return Err(format!(
                        "Dependency name contains control or invisible characters at line {line_no}."
                    ));
                }
                let dep_path =
                    if let Some(inner) = val.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                        let mut found_path: Option<String> = None;
                        for part in split_top_level_commas(inner).map_err(|msg| {
                            format!(
                                "{msg} For dependency '{}' at line {line_no}.",
                                sanitize_err_token(key)
                            )
                        })? {
                            let p = part.trim();
                            if p.is_empty() {
                                continue;
                            }
                            let Some((pk, pv)) = p.split_once('=') else {
                                return Err(format!(
                                    "Malformed dependency table for '{}' at line {line_no}.",
                                    sanitize_err_token(key)
                                ));
                            };
                            if pk.trim() == "path" {
                                if found_path.is_some() {
                                    return Err(format!(
                                        "Duplicate path key for dependency '{}' at line {line_no}.",
                                        sanitize_err_token(key)
                                    ));
                                }
                                found_path = Some(unquote_toml_value(pv)?);
                            }
                        }
                        found_path.unwrap_or_default()
                    } else {
                        unquote_toml_value(val)?
                    };
                if dep_path.len() > MAX_MANIFEST_STR_BYTES {
                    return Err(format!(
                        "Dependency path for '{}' exceeds {MAX_MANIFEST_STR_BYTES} byte cap.",
                        sanitize_err_token(key)
                    ));
                }
                if has_control_or_invisible(&dep_path) {
                    return Err(format!(
                        "Dependency path for '{}' contains control or invisible characters.",
                        sanitize_err_token(key)
                    ));
                }
                if dependencies.contains_key(key) {
                    return Err(format!(
                        "Duplicate dependency '{}' at line {line_no}.",
                        sanitize_err_token(key)
                    ));
                }
                if dependencies.len() >= MAX_MANIFEST_DEPS {
                    return Err(format!(
                        "sn.toml exceeds maximum dependency count ({MAX_MANIFEST_DEPS})."
                    ));
                }
                dependencies.insert(key.to_owned(), LocalDepSpec { path: dep_path });
            }
            _ => {}
        }
    }
    if name.is_empty() {
        return Err("sn.toml missing [package].name.".to_owned());
    }
    Ok(LocalManifest {
        name,
        entry,
        dependencies,
    })
}

fn unquote_depot_yaml(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let val = if trimmed.starts_with('"') || trimmed.ends_with('"') {
        let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            return Err(format!(
                "Unbalanced double quotes in sn.depot.yaml value '{}'.",
                sanitize_err_token(trimmed)
            ));
        };
        if inner.contains('"') {
            return Err(format!(
                "Malformed double-quoted sn.depot.yaml value '{}'.",
                sanitize_err_token(trimmed)
            ));
        }
        inner.to_owned()
    } else if trimmed.starts_with('\'') || trimmed.ends_with('\'') {
        let Some(inner) = trimmed
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
        else {
            return Err(format!(
                "Unbalanced single quotes in sn.depot.yaml value '{}'.",
                sanitize_err_token(trimmed)
            ));
        };
        if inner.contains('\'') {
            return Err(format!(
                "Malformed single-quoted sn.depot.yaml value '{}'.",
                sanitize_err_token(trimmed)
            ));
        }
        inner.to_owned()
    } else {
        trimmed.to_owned()
    };
    if val.len() > MAX_MANIFEST_STR_BYTES {
        return Err(format!(
            "sn.depot.yaml value exceeds {MAX_MANIFEST_STR_BYTES} byte cap."
        ));
    }
    if has_control_or_invisible(&val) || val.contains('\\') {
        return Err("sn.depot.yaml value contains disallowed characters.".to_owned());
    }
    Ok(val)
}

fn is_valid_pinned_sha256(hex: &str) -> bool {
    hex.len() == 64
        && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && hex.bytes().any(|b| b != b'0')
}

fn finalize_depot_entry(
    packages: &mut BTreeMap<String, DepotPkgEntry>,
    seen_dirs: &mut BTreeSet<String>,
    entry: DepotPkgEntry,
) -> Result<(), String> {
    if packages.len() >= MAX_DEPOT_PACKAGES {
        return Err(format!(
            "sn.depot.yaml exceeds maximum of {MAX_DEPOT_PACKAGES} packages."
        ));
    }
    if entry.name.is_empty() || entry.name.trim().is_empty() {
        return Err("sn.depot.yaml package entry missing name.".to_owned());
    }
    if entry.name.len() > MAX_MANIFEST_STR_BYTES || has_control_or_invisible(&entry.name) {
        return Err(format!(
            "sn.depot.yaml package name '{}' is invalid.",
            sanitize_err_token(&entry.name)
        ));
    }
    if entry.version.len() > MAX_MANIFEST_STR_BYTES || has_control_or_invisible(&entry.version) {
        return Err(format!(
            "sn.depot.yaml package '{}' has invalid version.",
            sanitize_err_token(&entry.name)
        ));
    }
    validate_safe_depot_dir_name(&entry.dir_name)?;
    if !is_valid_pinned_sha256(&entry.sha256) {
        return Err(format!(
            "sn.depot.yaml package '{}' has invalid sha256 '{}'.",
            sanitize_err_token(&entry.name),
            sanitize_err_token(&entry.sha256)
        ));
    }
    if packages.contains_key(&entry.name) {
        return Err(format!(
            "Duplicate package '{}' in sn.depot.yaml.",
            sanitize_err_token(&entry.name)
        ));
    }
    let dir_key = entry.dir_name.to_ascii_lowercase();
    if !seen_dirs.insert(dir_key) {
        return Err(format!(
            "Case-colliding or duplicate dir_name '{}' in sn.depot.yaml.",
            sanitize_err_token(&entry.dir_name)
        ));
    }
    packages.insert(entry.name.clone(), entry);
    Ok(())
}

/// Parses and validates `sn.depot.yaml` schema v1.
pub fn parse_depot_index(raw: &str) -> Result<DepotIndex, String> {
    if has_disallowed_doc_char(raw) {
        return Err(
            "sn.depot.yaml contains disallowed control or invisible characters.".to_owned(),
        );
    }
    let mut schema_version = 0u32;
    let mut seen_schema = false;
    let mut root_name = String::new();
    let mut seen_root_name = false;
    let mut root_version = String::new();
    let mut seen_root_version = false;
    let mut seen_packages_header = false;
    let mut packages = BTreeMap::new();
    let mut seen_dirs = BTreeSet::new();
    let mut cur: Option<DepotPkgEntry> = None;
    let mut seen_version = false;
    let mut seen_dir_name = false;
    let mut seen_sha256 = false;
    let mut seen_mcu_ready = false;

    for line in raw.lines() {
        let trimmed = line.trim();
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
            if seen_schema {
                return Err("Duplicate schema_version in sn.depot.yaml.".to_owned());
            }
            seen_schema = true;
            let v = rest.trim();
            if v.is_empty()
                || (v.len() > 1 && v.starts_with('0'))
                || !v.bytes().all(|b| b.is_ascii_digit())
            {
                return Err("Invalid schema_version in sn.depot.yaml.".to_owned());
            }
            schema_version = v
                .parse::<u32>()
                .map_err(|_| "Invalid schema_version in sn.depot.yaml.".to_owned())?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_name:")
            && cur.is_none()
            && !seen_packages_header
        {
            if seen_root_name {
                return Err("Duplicate root_name in sn.depot.yaml.".to_owned());
            }
            seen_root_name = true;
            root_name = unquote_depot_yaml(rest)?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("root_version:")
            && cur.is_none()
            && !seen_packages_header
        {
            if seen_root_version {
                return Err("Duplicate root_version in sn.depot.yaml.".to_owned());
            }
            seen_root_version = true;
            root_version = unquote_depot_yaml(rest)?;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if !seen_packages_header {
                return Err("sn.depot.yaml entry appears before 'packages:' header.".to_owned());
            }
            if let Some(prev) = cur.take() {
                finalize_depot_entry(&mut packages, &mut seen_dirs, prev)?;
            }
            seen_version = false;
            seen_dir_name = false;
            seen_sha256 = false;
            seen_mcu_ready = false;
            cur = Some(DepotPkgEntry {
                name: unquote_depot_yaml(rest)?,
                version: String::new(),
                dir_name: String::new(),
                sha256: String::new(),
                mcu_ready: false,
            });
            continue;
        }
        if let Some(entry) = cur.as_mut() {
            if let Some(rest) = trimmed.strip_prefix("version:") {
                if seen_version {
                    return Err(format!(
                        "Duplicate version field for package '{}'.",
                        sanitize_err_token(&entry.name)
                    ));
                }
                seen_version = true;
                entry.version = unquote_depot_yaml(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("dir_name:") {
                if seen_dir_name {
                    return Err(format!(
                        "Duplicate dir_name field for package '{}'.",
                        sanitize_err_token(&entry.name)
                    ));
                }
                seen_dir_name = true;
                entry.dir_name = unquote_depot_yaml(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("sha256:") {
                if seen_sha256 {
                    return Err(format!(
                        "Duplicate sha256 field for package '{}'.",
                        sanitize_err_token(&entry.name)
                    ));
                }
                seen_sha256 = true;
                entry.sha256 = unquote_depot_yaml(rest)?;
            } else if let Some(rest) = trimmed.strip_prefix("mcu_ready:") {
                if seen_mcu_ready {
                    return Err(format!(
                        "Duplicate mcu_ready field for package '{}'.",
                        sanitize_err_token(&entry.name)
                    ));
                }
                seen_mcu_ready = true;
                entry.mcu_ready = match rest.trim() {
                    "true" => true,
                    "false" => false,
                    other => {
                        return Err(format!(
                            "Invalid mcu_ready boolean '{}'.",
                            sanitize_err_token(other)
                        ));
                    }
                };
            } else {
                return Err(format!(
                    "Unexpected sn.depot.yaml line: '{}'.",
                    sanitize_err_token(trimmed)
                ));
            }
        } else {
            return Err(format!(
                "Unexpected sn.depot.yaml line: '{}'.",
                sanitize_err_token(trimmed)
            ));
        }
    }
    if let Some(prev) = cur.take() {
        finalize_depot_entry(&mut packages, &mut seen_dirs, prev)?;
    }
    if schema_version != 1 {
        return Err(format!(
            "Unsupported sn.depot.yaml schema_version {schema_version}."
        ));
    }
    if !seen_packages_header {
        return Err("Missing 'packages:' header in sn.depot.yaml.".to_owned());
    }
    if !seen_root_name || root_name.trim().is_empty() {
        return Err("Missing root_name in sn.depot.yaml.".to_owned());
    }
    if !seen_root_version || root_version.trim().is_empty() {
        return Err("Missing root_version in sn.depot.yaml.".to_owned());
    }
    if packages.is_empty() {
        return Err("sn.depot.yaml contains zero packages.".to_owned());
    }
    Ok(DepotIndex {
        schema_version,
        root_name,
        root_version,
        packages,
    })
}

fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let expected = match path.as_os_str().to_str() {
            Some("/tmp") => "private/tmp",
            Some("/var") => "private/var",
            Some("/etc") => "private/etc",
            _ => return false,
        };
        matches!(
            fs::read_link(path).ok().and_then(|t| t.to_str().map(str::to_owned)),
            Some(target) if target == expected || target == format!("/{expected}")
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

pub(crate) fn check_safe_ancestors_nofollow(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        for ancestor in parent.ancestors() {
            if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
                continue;
            }
            match fs::symlink_metadata(ancestor) {
                Ok(meta) => {
                    if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                        return Err(format!(
                            "Refusing to traverse symlink or non-directory ancestor '{}'.",
                            sanitize_path_err(ancestor)
                        ));
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    return Err(format!(
                        "Failed inspecting ancestor '{}': {err}",
                        sanitize_path_err(ancestor)
                    ));
                }
            }
        }
    }
    Ok(())
}

fn read_regular_file_capped(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    check_safe_ancestors_nofollow(path)?;
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", sanitize_path_err(path)))?;
    if crate::is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            sanitize_path_err(path)
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            sanitize_path_err(path),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", sanitize_path_err(path)))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", sanitize_path_err(path)))?;
    if crate::is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            sanitize_path_err(path)
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                sanitize_path_err(path)
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            sanitize_path_err(path),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", sanitize_path_err(path)))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' grew past {max_bytes} byte cap.",
            sanitize_path_err(path)
        ));
    }
    Ok(buf)
}

/// Loads and validates `<depot_dir>/sn.depot.yaml` with symlink and size caps.
pub fn load_depot_index(depot_dir: &Path) -> Result<DepotIndex, String> {
    check_safe_ancestors_nofollow(depot_dir)?;
    let dir_meta = fs::symlink_metadata(depot_dir)
        .map_err(|e| format!("Failed inspecting '{}': {e}", sanitize_path_err(depot_dir)))?;
    if crate::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(format!(
            "Refusing to load symlink or non-directory depot '{}'.",
            sanitize_path_err(depot_dir)
        ));
    }
    let depot_path = depot_dir.join(DEPOT_INDEX_FILE);
    let raw_bytes = read_regular_file_capped(&depot_path, MAX_DEPOT_FILE_BYTES)?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|e| format!("Invalid UTF-8 in '{}': {e}", sanitize_path_err(&depot_path)))?;
    parse_depot_index(&raw)
}

#[cfg(test)]
mod tests {
    use super::{parse_depot_index, parse_manifest};

    #[test]
    fn parses_manifest_and_rejects_malformed_or_missing_name() {
        let ok = "[package]\nname = \"demo\" # comment\nversion = \"0.1.0\"\nentry = \"src/main.sn\"\n[dependencies]\nsn_base = { path = \"../sn-base\" }\n";
        let m = parse_manifest(ok);
        assert!(m.is_ok());
        if let Ok(m) = m {
            assert_eq!(m.name, "demo");
            assert_eq!(m.entry, "src/main.sn");
            assert_eq!(
                m.dependencies.get("sn_base").map(|d| d.path.as_str()),
                Some("../sn-base")
            );
        }
        assert!(parse_manifest("[package]\nversion = \"0.1.0\"\n").is_err());
        assert!(parse_manifest("[package]\nname = \"demo\"\n[dependencies]\na = { path = \"x\" }\na = { path = \"y\" }\n").is_err());
    }

    #[test]
    fn parses_depot_index_and_rejects_bad_schema_or_symlinks() {
        let sha = "a".repeat(64);
        let ok = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        let idx = parse_depot_index(&ok);
        assert!(idx.is_ok());
        if let Ok(idx) = idx {
            assert_eq!(idx.schema_version, 1);
            assert!(idx.packages.get("dep").is_some_and(|p| p.mcu_ready));
        }
        assert!(parse_depot_index(&ok.replace("schema_version: 1", "schema_version: 2")).is_err());
        assert!(parse_depot_index(&ok.replace(&sha, "not-hex")).is_err());
        assert!(parse_depot_index(&format!("{ok}    version: \"0.2.0\"\n")).is_err());

        #[cfg(unix)]
        {
            use super::load_depot_index;
            use std::fs;
            use std::os::unix::fs::symlink;
            use std::time::{SystemTime, UNIX_EPOCH};
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir()
                .join(format!("sn-lsp-depot-sym-{}-{nanos}", std::process::id()));
            let _ = fs::create_dir_all(&dir);
            let real = dir.join("real.yaml");
            let _ = fs::write(&real, &ok);
            let _ = symlink(&real, dir.join("sn.depot.yaml"));
            assert!(load_depot_index(&dir).is_err());
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn manifest_and_depot_reject_traversal_case_collisions_bidi_and_unbalanced_quotes() {
        // Workspace sibling dependency path with `..` remains allowed.
        let sibling_ok = "[package]\nname = \"app\"\nentry = \"src/main.sn\"\n[dependencies]\nsn_base = { path = \"../sn-base\" }\n";
        assert!(parse_manifest(sibling_ok).is_ok());

        // Manifest entry traversal, backslash, drive prefix, duplicate name/entry, BiDi, Hangul Filler.
        for bad_entry in [
            "../escape.sn",
            "src\\main.sn",
            "C:/main.sn",
            "/abs/main.sn",
            "src/\u{202E}main.sn",
            "src/\u{3164}main.sn",
        ] {
            let raw = format!("[package]\nname = \"app\"\nentry = \"{bad_entry}\"\n");
            assert!(
                parse_manifest(&raw).is_err(),
                "expected err for {bad_entry}"
            );
        }
        assert!(
            parse_manifest("[package]\nname = \"a\"\nname = \"b\"\n").is_err(),
            "duplicate name must fail"
        );
        assert!(
            parse_manifest("[package]\nname = \"a\"\nentry = \"src/a.sn\"\nentry = \"src/b.sn\"\n")
                .is_err(),
            "duplicate entry must fail"
        );
        assert!(
            parse_manifest("[package]\nname = \"a\u{202E}\"\n").is_err(),
            "bidi in package name must fail"
        );
        assert!(
            parse_manifest(
                "[package]\nname = \"a\"\n[dependencies]\nb = { path = \"../b\u{3164}\" }\n"
            )
            .is_err(),
            "invisible char in dependency path must fail"
        );

        // Depot dir_name traversal, separator, case collision, unbalanced quote, BiDi/invisible.
        let sha = "b".repeat(64);
        for bad_dir in [
            "..",
            ".",
            "../dep",
            "sub/dep",
            "sub\\dep",
            "C:dep",
            "dep\u{202E}",
            "dep\u{3164}",
        ] {
            let raw = format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"{bad_dir}\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_index(&raw).is_err(),
                "expected err for dir_name {bad_dir}"
            );
        }
        let unbalanced_double = format!(
            "schema_version: 1\nroot_name: \"app\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&unbalanced_double).is_err());
        let unbalanced_single = format!(
            "schema_version: 1\nroot_name: 'app\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&unbalanced_single).is_err());

        let case_collision = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep_a\"\n    version: \"0.1.0\"\n    dir_name: \"CorePkg\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n  - name: \"dep_b\"\n    version: \"0.1.0\"\n    dir_name: \"corepkg\"\n    sha256: \"{sha}\"\n    mcu_ready: false\n"
        );
        assert!(parse_depot_index(&case_collision).is_err());

        for bad_manifest in [
            "[package]\nname = \"a\"\n[package]\n",
            "[package]\nname = \"a\"\n[dependencies]\n[dependencies]\n",
            "[package]\nname = \"a\"\n# \u{FE0F} vs16\n",
            "[package]\nname = \"a\"\n# \u{E0100} vs_supp\n",
        ] {
            assert!(
                parse_manifest(bad_manifest).is_err(),
                "expected manifest rejection for {bad_manifest:?}"
            );
        }

        let oversized_manifest = format!(
            "[package]\nname = \"{}\"\n",
            "a".repeat(super::MAX_MANIFEST_BYTES)
        );
        assert!(parse_manifest(&oversized_manifest).is_err());

        let upper_sha = "A".repeat(64);
        for bad_depot in [
            format!(
                "schema_version: +1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\npackages:\nroot_version: \"0.1.0\"\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\\\\x\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{upper_sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"CON\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"nul\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep.\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep \"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\n# \u{202E}bidi\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
            format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\n# \u{FE00}vs\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            ),
        ] {
            assert!(
                parse_depot_index(&bad_depot).is_err(),
                "expected depot rejection for {bad_depot:?}"
            );
        }
    }

    #[test]
    fn manifest_inline_tables_handle_quoted_commas_and_reject_dups_or_unbalanced() {
        let ok = "[package]\nname = \"app\"\n[dependencies]\ndep = { path = \"../a,b\" }\n";
        let m = parse_manifest(ok);
        assert!(m.is_ok(), "unexpected error: {m:?}");
        if let Ok(m) = m {
            assert_eq!(
                m.dependencies.get("dep").map(|d| d.path.as_str()),
                Some("../a,b")
            );
        }

        for bad in [
            "[package]\nname = \"app\"\n[dependencies]\ndep = { path = \"../a\", path = \"../b\" }\n",
            "[package]\nname = \"app\"\n[dependencies]\ndep = { path = \"../a }\n",
            "[package]\nname = \"app\"\n[dependencies]\ndep = { path = \"../a\", extra = { k = 1 }\n",
        ] {
            assert!(
                parse_manifest(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn depot_index_rejects_zero_sha_leading_zero_schema_and_unsafe_dir_names() {
        let sha = "a".repeat(64);
        let zero_sha = "0".repeat(64);
        let zero_digest = format!(
            "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{zero_sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&zero_digest).is_err());

        let leading_zero = format!(
            "schema_version: 01\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"dep\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
        );
        assert!(parse_depot_index(&leading_zero).is_err());

        for bad_dir in ["sn.depot.yaml", "SN.DEPOT.YAML", "-rf", ".hidden", " lead"] {
            let y = format!(
                "schema_version: 1\nroot_name: \"app\"\nroot_version: \"0.1.0\"\npackages:\n  - name: \"dep\"\n    version: \"0.1.0\"\n    dir_name: \"{bad_dir}\"\n    sha256: \"{sha}\"\n    mcu_ready: true\n"
            );
            assert!(
                parse_depot_index(&y).is_err(),
                "expected rejection for dir_name={bad_dir:?}"
            );
        }
    }

    #[test]
    fn windows_reserved_device_names_cover_conin_conout_zero_ports_and_trailing_spaces() {
        for bad in [
            "CONIN$",
            "conin$.txt",
            "CONOUT$",
            "COM0",
            "LPT0",
            "con .txt",
            "nul   .sn",
        ] {
            assert!(
                super::is_windows_reserved_device_name(bad),
                "expected reserved rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn manifest_and_depot_errors_scrub_secrets_and_escapes() {
        let err = parse_manifest("[package]\nname = SRX-SECRET:man_canary_1\n")
            .err()
            .unwrap_or_default();
        assert!(err.contains("[REDACTED:K-INV-12]"), "unexpected: {err}");
        assert!(!err.contains("man_canary_1"), "leaked secret: {err}");

        let depot_err = super::validate_safe_depot_dir_name("../SRX-SECRET:dep_canary_2")
            .err()
            .unwrap_or_default();
        assert!(
            depot_err.contains("[REDACTED:K-INV-12]"),
            "unexpected: {depot_err}"
        );
        assert!(
            !depot_err.contains("dep_canary_2"),
            "leaked secret: {depot_err}"
        );

        let mal = parse_manifest("SRX-SECRET:line_canary_3")
            .err()
            .unwrap_or_default();
        assert!(mal.contains("[REDACTED:K-INV-12]"), "unexpected: {mal}");
        assert!(!mal.contains("line_canary_3"), "leaked secret: {mal}");

        let dup_sec = parse_manifest("[SRX-SECRET:sec_canary_4]\n[SRX-SECRET:sec_canary_4]\n")
            .err()
            .unwrap_or_default();
        assert!(
            dup_sec.contains("[REDACTED:K-INV-12]"),
            "unexpected: {dup_sec}"
        );
        assert!(
            !dup_sec.contains("sec_canary_4"),
            "leaked secret: {dup_sec}"
        );

        let dup_dep = parse_manifest(
            "[package]\nname = \"app\"\n[dependencies]\nSRX-SECRET:depkey_canary_5 = { path = \"../a\" }\nSRX-SECRET:depkey_canary_5 = { path = \"../b\" }\n",
        )
        .err()
        .unwrap_or_default();
        assert!(
            dup_dep.contains("[REDACTED:K-INV-12]"),
            "unexpected: {dup_dep}"
        );
        assert!(
            !dup_dep.contains("depkey_canary_5"),
            "leaked secret: {dup_dep}"
        );

        let missing_path = std::path::Path::new("/nonexistent/SRX-SECRET:depot_path_canary_6");
        let missing_depot = super::load_depot_index(missing_path)
            .err()
            .unwrap_or_default();
        assert!(
            missing_depot.contains("[REDACTED:K-INV-12]"),
            "unexpected: {missing_depot}"
        );
        assert!(
            !missing_depot.contains("depot_path_canary_6"),
            "leaked secret: {missing_depot}"
        );
    }

    #[test]
    fn entry_depot_and_relative_dep_paths_reject_windows_reserved_wildcards_and_trailing_dots() {
        for bad_entry in [
            "src/CON.sn",
            "NUL/main.sn",
            "src/COM1.sn",
            "src/main*.sn",
            "src/main?.sn",
            "src/main|a.sn",
            "src/main.sn.",
            "src/main.sn ",
            " src/main.sn",
        ] {
            let raw = format!("[package]\nname = \"app\"\nentry = \"{bad_entry}\"\n");
            assert!(
                parse_manifest(&raw).is_err(),
                "expected entry rejection for {bad_entry:?}"
            );
        }

        let deep_entry = format!("{}main.sn", "a/".repeat(super::MAX_ENTRY_DEPTH));
        let deep_raw = format!("[package]\nname = \"app\"\nentry = \"{deep_entry}\"\n");
        assert!(parse_manifest(&deep_raw).is_err());

        for bad_dir in ["dep*", "dep?", "dep|a", "dep<1>", "dep\"q"] {
            assert!(
                super::validate_safe_depot_dir_name(bad_dir).is_err(),
                "expected depot dir rejection for {bad_dir:?}"
            );
        }

        assert!(super::is_safe_relative_dep_path("../sn-base"));
        assert!(super::is_safe_relative_dep_path("./sub/pkg"));
        for bad_dep in [
            "",
            "   ",
            "/abs/dep",
            "C:/dep",
            "../CON",
            "../NUL.pkg",
            "../dep*",
            "../dep?",
            "../dep.",
            "../dep ",
            "../ dep",
        ] {
            assert!(
                !super::is_safe_relative_dep_path(bad_dep),
                "expected relative dep rejection for {bad_dep:?}"
            );
        }
        let deep_dep = format!("{}pkg", "a/".repeat(super::MAX_ENTRY_DEPTH));
        assert!(!super::is_safe_relative_dep_path(&deep_dep));
    }
}
