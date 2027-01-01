//! Local `sn.toml` manifest and `sn.lock` lockfile parsers decoupling `sn-reg` from `srx-sn`.

use std::collections::{BTreeMap, BTreeSet};

const KNOWN_EFFECTS: &[&str] = &[
    "Io", "Timer", "Task", "Alloc", "BlockFfi", "PqcKem", "PqcSign", "Entropy",
];

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_LOCKFILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_LOCK_MODULES: usize = 4096;
const MAX_LOCK_MODULE_IMPORTS: usize = 1_024;
const MAX_MANIFEST_DEPS: usize = 512;
const MAX_TOML_STR_BYTES: usize = 4_096;
const MAX_PKG_NAME_BYTES: usize = 128;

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

fn parse_toml_unicode4(chars: &mut std::str::Chars<'_>) -> Result<char, String> {
    let mut hex = String::with_capacity(4);
    for _ in 0..4 {
        let ch = chars
            .next()
            .ok_or_else(|| "Truncated \\u escape in TOML string.".to_owned())?;
        hex.push(ch);
    }
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "Invalid \\u escape '\\u{}' in TOML string.",
            crate::scrub::sanitize_error_output(&hex, 16)
        ));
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
        return Err(format!(
            "Expected quoted string value, found '{}'.",
            crate::scrub::sanitize_error_output(trimmed, 128)
        ));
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
                Some('n' | 'r' | 't' | 'b' | 'f') => {
                    return Err("Disallowed control escape in TOML string.".to_owned());
                }
                Some('u') => {
                    let ch = parse_toml_unicode4(&mut chars)?;
                    if ch.is_control() || crate::is_disallowed_invisible(ch) {
                        return Err(
                            "Disallowed control or invisible \\u escape in TOML string.".to_owned()
                        );
                    }
                    out.push(ch);
                }
                Some(other) => {
                    let mut buf = [0u8; 4];
                    let safe = crate::sanitize_err_token(other.encode_utf8(&mut buf));
                    return Err(format!("Unsupported escape '\\{safe}' in TOML."));
                }
                None => return Err("Trailing backslash in TOML string.".to_owned()),
            },
            ch if ch.is_control() || crate::is_disallowed_invisible(ch) => {
                return Err("Disallowed control or invisible character in TOML string.".to_owned());
            }
            ch => out.push(ch),
        }
    }
    if !closed {
        return Err(format!(
            "Unterminated TOML string '{}'.",
            crate::scrub::sanitize_error_output(trimmed, 128)
        ));
    }
    if !chars.as_str().trim().is_empty() {
        return Err(format!(
            "Unexpected trailing characters after TOML string '{}'.",
            crate::scrub::sanitize_error_output(trimmed, 128)
        ));
    }
    if out.len() > MAX_TOML_STR_BYTES {
        return Err(format!(
            "TOML string exceeds {MAX_TOML_STR_BYTES} byte cap."
        ));
    }
    Ok(out)
}

fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_PKG_NAME_BYTES
        && !name.starts_with('-')
        && !crate::bundle::is_windows_reserved_device_name(name)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.as_bytes()[0].is_ascii_digit()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

fn is_safe_dep_path(raw: &str) -> bool {
    if raw.trim().is_empty()
        || raw.trim() != raw
        || raw.len() > 1_024
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.contains('"')
        || raw.contains("//")
        || raw
            .bytes()
            .any(|b| matches!(b, b'<' | b'>' | b'|' | b'?' | b'*'))
        || crate::has_control_or_invisible(raw)
    {
        return false;
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let mut depth = 0usize;
    for seg in trimmed.split('/') {
        depth += 1;
        if depth > 64 || seg.is_empty() {
            return false;
        }
        if seg == "." || seg == ".." {
            continue;
        }
        if seg.ends_with('.')
            || seg.ends_with(' ')
            || crate::bundle::is_windows_reserved_device_name(seg)
        {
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
            "Invalid boolean '{}' for '{}' at line {line_no} (expected true or false).",
            crate::sanitize_err_token(other),
            crate::sanitize_err_token(key)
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

fn parse_str_array(
    key: &str,
    val: &str,
    line_no: usize,
    max_items: usize,
) -> Result<Vec<String>, String> {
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
    if parts.len() > max_items.saturating_add(1) {
        return Err(format!(
            "Array '{key}' at line {line_no} exceeds maximum item count ({max_items})."
        ));
    }
    let mut out = Vec::with_capacity(parts.len().min(max_items));
    for (idx, raw_item) in parts.iter().enumerate() {
        let item = raw_item.trim();
        if item.is_empty() {
            if idx + 1 == parts.len() {
                continue;
            }
            return Err(format!("Empty element in '{key}' array at line {line_no}."));
        }
        if out.len() >= max_items {
            return Err(format!(
                "Array '{key}' at line {line_no} exceeds maximum item count ({max_items})."
            ));
        }
        out.push(unquote_toml_str(item)?);
    }
    Ok(out)
}

fn parse_allowed_effects(val: &str, line_no: usize) -> Result<Vec<String>, String> {
    let items = parse_str_array("allowed_effects", val, line_no, KNOWN_EFFECTS.len())?;
    let mut seen = BTreeSet::new();
    for name in &items {
        if !KNOWN_EFFECTS.contains(&name.as_str()) {
            return Err(format!(
                "Unknown effect '{}' in 'allowed_effects' at line {line_no}.",
                crate::sanitize_err_token(name)
            ));
        }
        if !seen.insert(name.as_str()) {
            return Err(format!(
                "Duplicate effect '{}' in 'allowed_effects' at line {line_no}.",
                crate::sanitize_err_token(name)
            ));
        }
    }
    Ok(items)
}

/// Parses a `sn.toml` package manifest.
pub fn parse_manifest(src: &str) -> Result<PackageManifest, String> {
    if src.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "sn.toml exceeds maximum size ({MAX_MANIFEST_BYTES} bytes)."
        ));
    }
    if crate::has_disallowed_doc_char(src) {
        return Err("sn.toml contains disallowed control or invisible characters.".to_owned());
    }
    let mut section = String::new();
    let mut seen_sections: BTreeSet<String> = BTreeSet::new();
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
                return Err(format!(
                    "Unknown section '[{}]' at line {line_no}.",
                    crate::sanitize_err_token(sec_name)
                ));
            }
            if !seen_sections.insert(sec_name.to_owned()) {
                return Err(format!(
                    "Duplicate section '[{}]' at line {line_no}.",
                    crate::sanitize_err_token(sec_name)
                ));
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
                        "Duplicate key '{}' in [package] at line {line_no}.",
                        crate::sanitize_err_token(key)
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
                            "Unknown key '{}' in [package] at line {line_no}.",
                            crate::sanitize_err_token(other)
                        ));
                    }
                }
            }
            "dependencies" => {
                if !is_valid_pkg_name(key) {
                    return Err(format!(
                        "Invalid dependency name '{}' at line {line_no}.",
                        crate::sanitize_err_token(key)
                    ));
                }
                if dependencies.contains_key(key) {
                    return Err(format!(
                        "Duplicate dependency '{}' at line {line_no}.",
                        crate::sanitize_err_token(key)
                    ));
                }
                if dependencies.len() >= MAX_MANIFEST_DEPS {
                    return Err(format!(
                        "sn.toml exceeds maximum dependency count ({MAX_MANIFEST_DEPS})."
                    ));
                }
                let mut dep_path: Option<String> = None;
                let mut dep_allowed_effects: Option<Vec<String>> = None;
                let mut dep_allow_extern: Option<bool> = None;
                if let Some(inner) = val.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    let mut seen_inline = BTreeSet::new();
                    let parts = split_top_level_commas(inner)?;
                    for (pidx, raw_part) in parts.iter().enumerate() {
                        let p = raw_part.trim();
                        if p.is_empty() {
                            if pidx + 1 == parts.len() {
                                continue;
                            }
                            return Err(format!(
                                "Empty field in inline dependency '{}' at line {line_no}.",
                                crate::sanitize_err_token(key)
                            ));
                        }
                        let Some((ik, iv)) = p.split_once('=') else {
                            return Err(format!(
                                "Malformed inline dependency '{}' at line {line_no}.",
                                crate::sanitize_err_token(key)
                            ));
                        };
                        let ik = ik.trim();
                        if !seen_inline.insert(ik.to_owned()) {
                            return Err(format!(
                                "Duplicate key '{}' in dependency '{}' at line {line_no}.",
                                crate::sanitize_err_token(ik),
                                crate::sanitize_err_token(key)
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
                                    "Unknown key '{}' in dependency '{}' at line {line_no}.",
                                    crate::sanitize_err_token(other),
                                    crate::sanitize_err_token(key)
                                ));
                            }
                        }
                    }
                } else {
                    dep_path = Some(unquote_toml_str(val)?);
                }
                let Some(dep_path) = dep_path else {
                    return Err(format!(
                        "Dependency '{}' missing 'path' at line {line_no}.",
                        crate::sanitize_err_token(key)
                    ));
                };
                if !is_safe_dep_path(&dep_path) {
                    return Err(format!(
                        "Invalid dependency path '{}' for '{}' at line {line_no}.",
                        crate::sanitize_err_token(&dep_path),
                        crate::sanitize_err_token(key)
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
                    "Key '{}' appears outside [package] or [dependencies] at line {line_no}.",
                    crate::sanitize_err_token(key)
                ));
            }
        }
    }

    let pkg_name = name.ok_or_else(|| "sn.toml missing [package].name.".to_owned())?;
    if !is_valid_pkg_name(&pkg_name) {
        return Err(format!(
            "Invalid package name '{}'.",
            crate::sanitize_err_token(&pkg_name)
        ));
    }
    let pkg_version = version.ok_or_else(|| "sn.toml missing [package].version.".to_owned())?;
    if !is_valid_version(&pkg_version) {
        return Err(format!(
            "Invalid package version '{}'.",
            crate::sanitize_err_token(&pkg_version)
        ));
    }
    if let Some(ref lic) = license
        && (lic.trim().is_empty()
            || crate::has_control_or_invisible(lic)
            || lic.contains('"')
            || lic.contains('\\'))
    {
        return Err("Disallowed character in [package].license.".to_owned());
    }
    let pkg_entry = entry.ok_or_else(|| "sn.toml missing [package].entry.".to_owned())?;
    crate::bundle::validate_safe_rel_path(&pkg_entry)?;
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
        let name = self
            .name
            .ok_or_else(|| "sn.lock [[module]] missing name.".to_owned())?;
        if name.is_empty() || crate::has_control_or_invisible(&name) {
            return Err(format!(
                "Invalid module name '{}' in sn.lock.",
                crate::sanitize_err_token(&name)
            ));
        }
        let path = self
            .path
            .ok_or_else(|| "sn.lock [[module]] missing path.".to_owned())?;
        crate::bundle::validate_safe_rel_path(&path)?;
        let sha256 = self
            .sha256
            .ok_or_else(|| "sn.lock [[module]] missing sha256.".to_owned())?;
        if !is_valid_sha256_hex(&sha256) {
            return Err(format!(
                "Invalid sha256 '{}' for module '{}' in sn.lock.",
                crate::sanitize_err_token(&sha256),
                crate::sanitize_err_token(&name)
            ));
        }
        let imports = self.imports.unwrap_or_default();
        if imports.len() > MAX_LOCK_MODULE_IMPORTS {
            return Err(format!(
                "sn.lock module '{}' exceeds maximum import count ({MAX_LOCK_MODULE_IMPORTS}).",
                crate::sanitize_err_token(&name)
            ));
        }
        for imp in &imports {
            if imp.is_empty() || crate::has_control_or_invisible(imp) {
                return Err(format!(
                    "Invalid import '{}' in sn.lock module '{}'.",
                    crate::sanitize_err_token(imp),
                    crate::sanitize_err_token(&name)
                ));
            }
        }
        Ok(LockEntry {
            name,
            path,
            sha256,
            imports,
        })
    }
}

/// Parses a deterministic `sn.lock` lockfile (`schema_version = 1`).
pub fn parse_lockfile(src: &str) -> Result<PackageLock, String> {
    if src.len() > MAX_LOCKFILE_BYTES {
        return Err(format!(
            "sn.lock exceeds maximum size ({MAX_LOCKFILE_BYTES} bytes)."
        ));
    }
    if crate::has_disallowed_doc_char(src) {
        return Err("sn.lock contains disallowed control or invisible characters.".to_owned());
    }
    let mut schema_version: Option<u32> = None;
    let mut package_name: Option<String> = None;
    let mut package_version: Option<String> = None;
    let mut manifest_sha256: Option<String> = None;
    let mut seen_top: BTreeSet<String> = BTreeSet::new();
    let mut seen_mod_keys: BTreeSet<String> = BTreeSet::new();
    let mut seen_mod_paths: BTreeSet<String> = BTreeSet::new();
    let mut seen_mod_names: BTreeSet<String> = BTreeSet::new();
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
                let finished = prev.finish()?;
                if !seen_mod_paths.insert(finished.path.to_ascii_lowercase()) {
                    return Err(format!(
                        "Duplicate or case-colliding module path '{}' in sn.lock.",
                        crate::sanitize_err_token(&finished.path)
                    ));
                }
                if !seen_mod_names.insert(finished.name.clone()) {
                    return Err(format!(
                        "Duplicate module name '{}' in sn.lock.",
                        crate::sanitize_err_token(&finished.name)
                    ));
                }
                if modules.len() >= MAX_LOCK_MODULES {
                    return Err(format!(
                        "sn.lock exceeds maximum module count ({MAX_LOCK_MODULES})."
                    ));
                }
                modules.push(finished);
            }
            seen_mod_keys.clear();
            current = Some(PartialLockEntry::default());
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!(
                "Malformed sn.lock line {line_no}: '{}'.",
                crate::sanitize_err_token(line)
            ));
        };
        let key = k.trim();
        let val = v.trim();
        if let Some(entry) = current.as_mut() {
            if !seen_mod_keys.insert(key.to_owned()) {
                return Err(format!(
                    "Duplicate key '{}' in sn.lock [[module]] at line {line_no}.",
                    crate::sanitize_err_token(key)
                ));
            }
            match key {
                "name" => entry.name = Some(unquote_toml_str(val)?),
                "path" => entry.path = Some(unquote_toml_str(val)?),
                "sha256" => entry.sha256 = Some(unquote_toml_str(val)?),
                "imports" => {
                    entry.imports = Some(parse_str_array(
                        "imports",
                        val,
                        line_no,
                        MAX_LOCK_MODULE_IMPORTS,
                    )?);
                }
                other => {
                    return Err(format!(
                        "Unknown key '{}' in sn.lock [[module]] at line {line_no}.",
                        crate::sanitize_err_token(other)
                    ));
                }
            }
        } else {
            if !seen_top.insert(key.to_owned()) {
                return Err(format!(
                    "Duplicate top-level key '{}' in sn.lock at line {line_no}.",
                    crate::sanitize_err_token(key)
                ));
            }
            match key {
                "schema_version" => {
                    schema_version = Some(crate::parse_strict_unsigned_u32(
                        "sn.lock schema_version",
                        val,
                    )?);
                }
                "package_name" => package_name = Some(unquote_toml_str(val)?),
                "package_version" => package_version = Some(unquote_toml_str(val)?),
                "manifest_sha256" => manifest_sha256 = Some(unquote_toml_str(val)?),
                other => {
                    return Err(format!(
                        "Unknown top-level key '{}' in sn.lock at line {line_no}.",
                        crate::sanitize_err_token(other)
                    ));
                }
            }
        }
    }
    if let Some(last) = current.take() {
        let finished = last.finish()?;
        if !seen_mod_paths.insert(finished.path.to_ascii_lowercase()) {
            return Err(format!(
                "Duplicate or case-colliding module path '{}' in sn.lock.",
                crate::sanitize_err_token(&finished.path)
            ));
        }
        if !seen_mod_names.insert(finished.name.clone()) {
            return Err(format!(
                "Duplicate module name '{}' in sn.lock.",
                crate::sanitize_err_token(&finished.name)
            ));
        }
        if modules.len() >= MAX_LOCK_MODULES {
            return Err(format!(
                "sn.lock exceeds maximum module count ({MAX_LOCK_MODULES})."
            ));
        }
        modules.push(finished);
    }
    let schema_version =
        schema_version.ok_or_else(|| "sn.lock missing schema_version.".to_owned())?;
    if schema_version != 1 {
        return Err(format!(
            "Unsupported sn.lock schema_version {schema_version}; expected 1."
        ));
    }
    let package_name = package_name.ok_or_else(|| "sn.lock missing package_name.".to_owned())?;
    if !is_valid_pkg_name(&package_name) {
        return Err(format!(
            "Invalid package_name '{}' in sn.lock.",
            crate::sanitize_err_token(&package_name)
        ));
    }
    let package_version =
        package_version.ok_or_else(|| "sn.lock missing package_version.".to_owned())?;
    if !is_valid_version(&package_version) {
        return Err(format!(
            "Invalid package_version '{}' in sn.lock.",
            crate::sanitize_err_token(&package_version)
        ));
    }
    let manifest_sha256 =
        manifest_sha256.ok_or_else(|| "sn.lock missing manifest_sha256.".to_owned())?;
    if !is_valid_sha256_hex(&manifest_sha256) {
        return Err(format!(
            "Invalid manifest_sha256 '{}' in sn.lock.",
            crate::sanitize_err_token(&manifest_sha256)
        ));
    }
    Ok(PackageLock {
        schema_version,
        package_name,
        package_version,
        manifest_sha256,
        modules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_hash() -> String {
        "0".repeat(64)
    }

    #[test]
    fn parses_valid_manifest_with_relative_dep_and_valid_lockfile() -> Result<(), String> {
        let m_src = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nlicense = \"Apache-2.0\"\nallowed_effects = [\"Io\"]\nallow_extern = false\n\n[dependencies]\ndep_a = { path = \"../dep_a\", allow_extern = false }\n";
        let m = parse_manifest(m_src)?;
        assert_eq!(m.name, "app");
        assert_eq!(m.dependencies["dep_a"].path, "../dep_a");

        let h = zero_hash();
        let l_src = format!(
            "schema_version = 1\npackage_name = \"app\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n\n[[module]]\nname = \"app\"\npath = \"src/lib.sn\"\nsha256 = \"{h}\"\nimports = [\"dep_a::f\"]\n"
        );
        let l = parse_lockfile(&l_src)?;
        assert_eq!(l.modules.len(), 1);
        assert_eq!(l.modules[0].imports, vec!["dep_a::f".to_owned()]);
        Ok(())
    }

    #[test]
    fn rejects_malformed_toml_strings_duplicates_and_unsafe_paths() {
        assert!(unquote_toml_str("\"foo\" + \"bar\"").is_err());
        assert!(unquote_toml_str("\"ctrl\nchar\"").is_err());
        assert!(unquote_toml_str("\"bidi\u{202E}\"").is_err());
        assert!(unquote_toml_str("\"\\uD800\"").is_err());
        assert!(unquote_toml_str("\"\\uZZZZ\"").is_err());

        let dup_sec =
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[package]\n";
        assert!(parse_manifest(dup_sec).is_err());
        let dup_deps = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\n[dependencies]\n";
        assert!(parse_manifest(dup_deps).is_err());
        let bad_entry = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"../escape.sn\"\n";
        assert!(parse_manifest(bad_entry).is_err());
        let win_dep = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"C:/abs\"\n";
        assert!(parse_manifest(win_dep).is_err());
        let empty_inline = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = { path = \"../d\", , allow_extern = false }\n";
        assert!(parse_manifest(empty_inline).is_err());

        let h = zero_hash();
        let dup_top = format!(
            "schema_version = 1\nschema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&dup_top).is_err());
        let bad_hash = "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"abc\"\n";
        assert!(parse_lockfile(bad_hash).is_err());
        let dup_mod_path = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/a.sn\"\nsha256 = \"{h}\"\n[[module]]\nname = \"m2\"\npath = \"src/a.sn\"\nsha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&dup_mod_path).is_err());
        let dup_mod_name = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/a.sn\"\nsha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/b.sn\"\nsha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&dup_mod_name).is_err());
        let dup_mod_key = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\nname = \"m1\"\npath = \"src/a.sn\"\nsha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&dup_mod_key).is_err());
    }

    #[test]
    fn rejects_unicode_escape_controls_dep_backslashes_and_case_colliding_lock_paths() {
        assert_eq!(unquote_toml_str("\"\\u00E9\""), Ok("é".to_owned()));
        for bad in ["\"\\u0000\"", "\"\\u001B\"", "\"\\u202E\"", "\"\\u3164\""] {
            assert!(unquote_toml_str(bad).is_err(), "expected err for {bad}");
        }
        let over = format!("\"{}\"", "a".repeat(MAX_TOML_STR_BYTES + 1));
        assert!(unquote_toml_str(&over).is_err());

        let dep_ok = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"../dep_a\"\n";
        assert!(parse_manifest(dep_ok).is_ok());
        for bad_dep in ["foo\\\\bar", "foo:ads"] {
            let raw = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"{bad_dep}\"\n"
            );
            assert!(parse_manifest(&raw).is_err(), "expected err for {bad_dep}");
        }

        let h = zero_hash();
        let case_mod_path = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/Lib.sn\"\nsha256 = \"{h}\"\n[[module]]\nname = \"m2\"\npath = \"src/lib.sn\"\nsha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&case_mod_path).is_err());
    }

    #[test]
    fn rejects_signed_schema_comment_controls_bad_versions_and_bad_license() {
        let h = zero_hash();
        let signed_schema = format!(
            "schema_version = +1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n"
        );
        assert!(parse_lockfile(&signed_schema).is_err());

        for ctrl in ["\0", "\x1b[31m", "\u{202E}"] {
            let bad_manifest = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n# {ctrl}\n"
            );
            assert!(parse_manifest(&bad_manifest).is_err());
            let bad_lock = format!(
                "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n# {ctrl}\n"
            );
            assert!(parse_lockfile(&bad_lock).is_err());
        }

        let long_ver = format!("1.{}", "0".repeat(127));
        for bad_ver in ["v0.1.0", "0.1.0\\\"evil", long_ver.as_str()] {
            let m = format!(
                "[package]\nname = \"a\"\nversion = \"{bad_ver}\"\nentry = \"src/lib.sn\"\n"
            );
            assert!(
                parse_manifest(&m).is_err(),
                "expected rejection for {bad_ver}"
            );
        }
        for bad_lic in ["MIT\\\"bad", "MIT\\\\bad"] {
            let m = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nlicense = \"{bad_lic}\"\n"
            );
            assert!(
                parse_manifest(&m).is_err(),
                "expected rejection for {bad_lic}"
            );
        }
        let quote_dep = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"../a\\\"b\"\n";
        assert!(parse_manifest(quote_dep).is_err());
    }

    #[test]
    fn rejects_whitespace_dep_path_and_sanitizes_control_error() -> Result<(), String> {
        for bad_dep in ["   ", " ../a", "../a ", "a//b"] {
            let m = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"{bad_dep}\"\n"
            );
            assert!(
                parse_manifest(&m).is_err(),
                "expected rejection for dep path {bad_dep:?}"
            );
        }

        for bad_lic in ["", "   "] {
            let m = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nlicense = \"{bad_lic}\"\n"
            );
            assert!(
                parse_manifest(&m).is_err(),
                "expected rejection for license {bad_lic:?}"
            );
        }

        for (input, forbidden) in [("\"\u{202E}\"", '\u{202E}'), ("\"\x1b\"", '\x1b')] {
            let err = unquote_toml_str(input)
                .err()
                .ok_or_else(|| "expected control/invisible error".to_owned())?;
            assert!(!err.contains(forbidden));
        }
        Ok(())
    }

    #[test]
    fn rejects_control_escapes_unsafe_windows_dep_paths_and_oversized_arrays() {
        for bad in [
            "\"a\\nb\"",
            "\"a\\rb\"",
            "\"a\\tb\"",
            "\"a\\bb\"",
            "\"a\\fb\"",
        ] {
            assert!(
                unquote_toml_str(bad).is_err(),
                "expected control escape rejection for {bad}"
            );
        }
        for bad_dep in [
            "../CON",
            "../nul.pkg",
            "../COM1",
            "../a<b",
            "../a|b",
            "../a*b",
            "../dir.",
            "../dir /sub",
        ] {
            let m = format!(
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"{bad_dep}\"\n"
            );
            assert!(
                parse_manifest(&m).is_err(),
                "expected dep path rejection for {bad_dep:?}"
            );
        }
        assert!(is_safe_dep_path("../dep_a"));
        assert!(is_safe_dep_path("./sub/dep_b"));

        let many_effects = vec!["\"Io\""; KNOWN_EFFECTS.len() + 1].join(", ");
        let m_over = format!(
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nallowed_effects = [{many_effects}]\n"
        );
        assert!(parse_manifest(&m_over).is_err());

        let h = zero_hash();
        let many_imports = vec!["\"m::f\""; MAX_LOCK_MODULE_IMPORTS + 1].join(", ");
        let l_over = format!(
            "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/lib.sn\"\nsha256 = \"{h}\"\nimports = [{many_imports}]\n"
        );
        assert!(parse_lockfile(&l_over).is_err());

        assert!(unquote_toml_str("\"\\u+041\"").is_err());
        let bad_unquoted = unquote_toml_str("\x1b[31mSRX-SECRET:toml_canary")
            .err()
            .unwrap_or_default();
        assert!(!bad_unquoted.contains('\x1b'));
        assert!(!bad_unquoted.contains("toml_canary"));
        assert!(bad_unquoted.contains("[REDACTED:K-INV-12]"));

        let long_name = "a".repeat(MAX_PKG_NAME_BYTES + 1);
        for bad_name in [
            "-flag",
            "--evil",
            "CON",
            "nul",
            "COM1",
            "lpt9",
            long_name.as_str(),
        ] {
            assert!(
                !is_valid_pkg_name(bad_name),
                "expected invalid pkg name {bad_name:?}"
            );
        }
        assert!(is_valid_pkg_name("my_pkg-1"));
    }

    #[test]
    fn scrubs_and_bounds_untrusted_manifest_and_lockfile_error_tokens() {
        for (input, forbidden) in [("\"\\\x1b\"", '\x1b'), ("\"\\\u{202E}\"", '\u{202E}')] {
            let err = unquote_toml_str(input).err().unwrap_or_default();
            assert!(!err.contains(forbidden), "leaked {forbidden:?} in {err:?}");
        }

        for (src, secret) in [
            ("[Bearer tok_sec_1]\n", "tok_sec_1"),
            ("[package]\nSRX-PQC-SK1:tok_key_2 = \"x\"\n", "tok_key_2"),
            (
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nallow_extern = Bearer tok_bool_3\n",
                "tok_bool_3",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\nallowed_effects = [\"Bearer tok_eff_4\"]\n",
                "tok_eff_4",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n[dependencies]\nd = \"C:/Bearer tok_dep_5\"\n",
                "tok_dep_5",
            ),
            (
                "[package]\nname = \"Bearer tok_pkg_6\"\nversion = \"0.1.0\"\nentry = \"src/lib.sn\"\n",
                "tok_pkg_6",
            ),
        ] {
            let err = parse_manifest(src).err().unwrap_or_default();
            assert!(!err.contains(secret), "leaked {secret} in {err:?}");
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "missing redaction in {err:?}"
            );
        }

        let big_sec = format!("[{}]\n", "s".repeat(400));
        let big_sec_err = parse_manifest(&big_sec).err().unwrap_or_default();
        assert!(
            big_sec_err.len() < 300,
            "unbounded section error: len={}",
            big_sec_err.len()
        );

        let h = zero_hash();
        for (src, secret) in [
            ("Bearer tok_lock_line\n".to_owned(), "tok_lock_line"),
            (
                "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"Bearer tok_sha_7\"\n".to_owned(),
                "tok_sha_7",
            ),
            (
                format!(
                    "schema_version = 1\npackage_name = \"a\"\npackage_version = \"0.1.0\"\nmanifest_sha256 = \"{h}\"\n[[module]]\nname = \"m1\"\npath = \"src/a.sn\"\nsha256 = \"SRX-PQC-SK1:tok_mod_8\"\n"
                ),
                "tok_mod_8",
            ),
        ] {
            let err = parse_lockfile(&src).err().unwrap_or_default();
            assert!(!err.contains(secret), "leaked {secret} in {err:?}");
            assert!(
                err.contains("[REDACTED:K-INV-12]"),
                "missing redaction in {err:?}"
            );
        }

        let big_line = format!("{}\n", "x".repeat(400));
        let big_line_err = parse_lockfile(&big_line).err().unwrap_or_default();
        assert!(
            big_line_err.len() < 300,
            "unbounded lockfile error: len={}",
            big_line_err.len()
        );
    }
}
