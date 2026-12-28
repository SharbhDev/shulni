//! Local `sn.toml` manifest and `sn.lock` lockfile parsers decoupling `sn-reg` from `srx-sn`.

use std::collections::{BTreeMap, BTreeSet};

const KNOWN_EFFECTS: &[&str] = &[
    "Io", "Timer", "Task", "Alloc", "BlockFfi", "PqcKem", "PqcSign", "Entropy",
];

/// Parsed `[dependencies]` entry from `sn.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepSpec {
    pub name: String,
    pub path: String,
    pub allowed_effects: Option<Vec<String>>,
    pub allow_extern: Option<bool>,
}

/// Parsed `sn.toml` package manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub license: Option<String>,
    pub allowed_effects: Option<Vec<String>>,
    pub allow_extern: Option<bool>,
    pub dependencies: BTreeMap<String, DepSpec>,
}

/// Parsed `[[module]]` record from `sn.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    pub name: String,
    pub path: String,
    pub sha256: String,
    pub imports: Vec<String>,
}

/// Parsed `sn.lock` lockfile (`schema_version = 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLock {
    pub schema_version: u32,
    pub package_name: String,
    pub package_version: String,
    pub manifest_sha256: String,
    pub modules: Vec<LockEntry>,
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

fn unquote_toml_str(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => return Err(format!("Unsupported escape '\\{other}' in TOML.")),
                    None => return Err("Trailing backslash in TOML string.".to_owned()),
                }
            } else {
                out.push(c);
            }
        }
        Ok(out)
    } else {
        Err(format!("Expected quoted string value, found '{trimmed}'."))
    }
}

fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_safe_rel_path(raw: &str) -> bool {
    if raw.is_empty() || raw.starts_with('/') || raw.starts_with('\\') {
        return false;
    }
    for comp in raw.split(['/', '\\']) {
        if comp == ".." {
            return false;
        }
    }
    true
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
            ',' if bracket_depth == 0 => {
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
    parts.push(&input[start..]);
    Ok(parts)
}

fn parse_str_array(key: &str, val: &str, line_no: usize) -> Result<Vec<String>, String> {
    let trimmed = val.trim();
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err(format!(
            "Expected single-line array for '{key}' at line {line_no}."
        ));
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let parts = split_top_level_commas(inner)?;
    let mut out = Vec::with_capacity(parts.len());
    for (idx, raw_item) in parts.iter().enumerate() {
        let item = raw_item.trim();
        if item.is_empty() {
            if idx + 1 == parts.len() {
                continue;
            }
            return Err(format!("Empty element in '{key}' array at line {line_no}."));
        }
        out.push(unquote_toml_str(item)?);
    }
    Ok(out)
}

fn parse_allowed_effects(val: &str, line_no: usize) -> Result<Vec<String>, String> {
    let items = parse_str_array("allowed_effects", val, line_no)?;
    let mut seen = BTreeSet::new();
    for name in &items {
        if !KNOWN_EFFECTS.contains(&name.as_str()) {
            return Err(format!(
                "Unknown effect '{name}' in 'allowed_effects' at line {line_no}."
            ));
        }
        if !seen.insert(name.as_str()) {
            return Err(format!(
                "Duplicate effect '{name}' in 'allowed_effects' at line {line_no}."
            ));
        }
    }
    Ok(items)
}

/// Parses a `sn.toml` package manifest.
pub fn parse_manifest(src: &str) -> Result<PackageManifest, String> {
    let mut section = String::new();
    let mut seen_pkg_keys: BTreeSet<String> = BTreeSet::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut entry: Option<String> = None;
    let mut license: Option<String> = None;
    let mut allowed_effects: Option<Vec<String>> = None;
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
            section = sec_name.to_owned();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("Expected key = value at line {line_no}."));
        };
        let key = k.trim();
        let val = v.trim();
        match section.as_str() {
            "package" => {
                if !seen_pkg_keys.insert(key.to_owned()) {
                    return Err(format!(
                        "Duplicate key '{key}' in [package] at line {line_no}."
                    ));
                }
                match key {
                    "name" => name = Some(unquote_toml_str(val)?),
                    "version" => version = Some(unquote_toml_str(val)?),
                    "entry" => entry = Some(unquote_toml_str(val)?),
                    "license" => license = Some(unquote_toml_str(val)?),
                    "allowed_effects" => {
                        allowed_effects = Some(parse_allowed_effects(val, line_no)?);
                    }
                    "allow_extern" => allow_extern = Some(parse_toml_bool(key, val, line_no)?),
                    other => {
                        return Err(format!(
                            "Unknown key '{other}' in [package] at line {line_no}."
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
                let mut dep_path: Option<String> = None;
                let mut dep_allowed_effects: Option<Vec<String>> = None;
                let mut dep_allow_extern: Option<bool> = None;
                if let Some(inner) = val.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    let mut seen_inline = BTreeSet::new();
                    for part in split_top_level_commas(inner)? {
                        let p = part.trim();
                        if p.is_empty() {
                            continue;
                        }
                        let Some((ik, iv)) = p.split_once('=') else {
                            return Err(format!(
                                "Malformed inline dependency '{key}' at line {line_no}."
                            ));
                        };
                        let ik = ik.trim();
                        if !seen_inline.insert(ik.to_owned()) {
                            return Err(format!(
                                "Duplicate key '{ik}' in dependency '{key}' at line {line_no}."
                            ));
                        }
                        match ik {
                            "path" => dep_path = Some(unquote_toml_str(iv)?),
                            "allowed_effects" => {
                                dep_allowed_effects = Some(parse_allowed_effects(iv, line_no)?);
                            }
                            "allow_extern" => {
                                dep_allow_extern = Some(parse_toml_bool(ik, iv, line_no)?);
                            }
                            other => {
                                return Err(format!(
                                    "Unknown key '{other}' in dependency '{key}' at line {line_no}."
                                ));
                            }
                        }
                    }
                } else {
                    dep_path = Some(unquote_toml_str(val)?);
                }
                let Some(dep_path) = dep_path else {
                    return Err(format!(
                        "Dependency '{key}' missing 'path' at line {line_no}."
                    ));
                };
                if dep_path.is_empty() || dep_path.starts_with('/') || dep_path.starts_with('\\') {
                    return Err(format!(
                        "Invalid dependency path '{dep_path}' for '{key}' at line {line_no}."
                    ));
                }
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

    let pkg_name = name.ok_or_else(|| "sn.toml missing [package].name.".to_owned())?;
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!("Invalid package name '{pkg_name}'."));
    }
    let pkg_version = version.ok_or_else(|| "sn.toml missing [package].version.".to_owned())?;
    let pkg_entry = entry.ok_or_else(|| "sn.toml missing [package].entry.".to_owned())?;
    if !is_safe_rel_path(&pkg_entry) {
        return Err(format!("Unsafe entry path '{pkg_entry}' in sn.toml."));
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

#[derive(Default)]
struct PartialLockEntry {
    name: Option<String>,
    path: Option<String>,
    sha256: Option<String>,
    imports: Option<Vec<String>>,
}

impl PartialLockEntry {
    fn finish(self) -> Result<LockEntry, String> {
        Ok(LockEntry {
            name: self
                .name
                .ok_or_else(|| "sn.lock [[module]] missing name.".to_owned())?,
            path: self
                .path
                .ok_or_else(|| "sn.lock [[module]] missing path.".to_owned())?,
            sha256: self
                .sha256
                .ok_or_else(|| "sn.lock [[module]] missing sha256.".to_owned())?,
            imports: self.imports.unwrap_or_default(),
        })
    }
}

/// Parses a deterministic `sn.lock` lockfile (`schema_version = 1`).
pub fn parse_lockfile(src: &str) -> Result<PackageLock, String> {
    let mut schema_version: Option<u32> = None;
    let mut package_name: Option<String> = None;
    let mut package_version: Option<String> = None;
    let mut manifest_sha256: Option<String> = None;
    let mut modules = Vec::new();
    let mut current: Option<PartialLockEntry> = None;

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[module]]" {
            if let Some(prev) = current.take() {
                modules.push(prev.finish()?);
            }
            current = Some(PartialLockEntry::default());
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("Malformed sn.lock line {line_no}: '{line}'."));
        };
        let key = k.trim();
        let val = v.trim();
        if let Some(entry) = current.as_mut() {
            match key {
                "name" => entry.name = Some(unquote_toml_str(val)?),
                "path" => entry.path = Some(unquote_toml_str(val)?),
                "sha256" => entry.sha256 = Some(unquote_toml_str(val)?),
                "imports" => entry.imports = Some(parse_str_array("imports", val, line_no)?),
                other => {
                    return Err(format!(
                        "Unknown key '{other}' in sn.lock [[module]] at line {line_no}."
                    ));
                }
            }
        } else {
            match key {
                "schema_version" => {
                    schema_version = Some(
                        val.parse::<u32>()
                            .map_err(|e| format!("Invalid sn.lock schema_version: {e}"))?,
                    );
                }
                "package_name" => package_name = Some(unquote_toml_str(val)?),
                "package_version" => package_version = Some(unquote_toml_str(val)?),
                "manifest_sha256" => manifest_sha256 = Some(unquote_toml_str(val)?),
                other => {
                    return Err(format!(
                        "Unknown top-level key '{other}' in sn.lock at line {line_no}."
                    ));
                }
            }
        }
    }
    if let Some(last) = current.take() {
        modules.push(last.finish()?);
    }
    let schema_version =
        schema_version.ok_or_else(|| "sn.lock missing schema_version.".to_owned())?;
    if schema_version != 1 {
        return Err(format!(
            "Unsupported sn.lock schema_version {schema_version}; expected 1."
        ));
    }
    Ok(PackageLock {
        schema_version,
        package_name: package_name.ok_or_else(|| "sn.lock missing package_name.".to_owned())?,
        package_version: package_version
            .ok_or_else(|| "sn.lock missing package_version.".to_owned())?,
        manifest_sha256: manifest_sha256
            .ok_or_else(|| "sn.lock missing manifest_sha256.".to_owned())?,
        modules,
    })
}
