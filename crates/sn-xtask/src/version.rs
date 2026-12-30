//! Sync repository release fields without changing historical or independent versions.

use crate::{changelog, docs, read_regular_utf8_capped, read_version, write_atomic_nofollow};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
const INDEPENDENT_SN: &[&str] = &[
    "compiler/srx-sn/sn.toml",
    "compiler/studio-wasm/sn.toml",
    "stdlib/prangri-core/sn.toml",
    "stdlib/sharbh-core/sn.toml",
    "stdlib/sn-base/sn.toml",
    "stdlib/sn-bridge/sn.toml",
    "stdlib/sn-sys/sn.toml",
    "tools/sn-cli/sn.toml",
    "tools/sn-verify/sn.toml",
    "tools/sn-verify-worker/sn.toml",
    "wave4/selfhost/sn.toml",
];

type Changes = BTreeMap<PathBuf, String>;

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [cmd] if cmd == "check" => check(root),
        [cmd] if cmd == "sync" => {
            let version = read_version(root)?;
            validate(&version)?;
            apply(&plan(root, &version)?, &version)
        }
        _ => Err("Usage: cargo xtask version <sync|check>".to_owned()),
    }
}

pub fn check(root: &Path) -> Result<(), String> {
    let version = read_version(root)?;
    validate(&version)?;
    let changes = plan(root, &version)?;
    if !changes.is_empty() {
        println!("Version drift (run `cargo xtask version sync`):");
        print_paths(root, changes.keys());
        return Err(format!(
            "Version drift in {} file(s), starting with {}.",
            changes.len(),
            changes
                .keys()
                .next()
                .and_then(|p| p.strip_prefix(root).ok())
                .map_or_else(String::new, crate::to_posix)
        ));
    }
    println!("OK: version check passed (VERSION={version}).");
    Ok(())
}

pub fn prepare(root: &Path, args: &[String]) -> Result<(), String> {
    let (version, preview) = match args {
        [version] => (version, false),
        [version, flag] if flag == "--dry-run" => (version, true),
        _ => return Err("Usage: cargo xtask release prepare <version> [--dry-run]".to_owned()),
    };
    validate(version)?;
    let current = read_version(root)?;
    let changes = plan(root, version)?;
    changelog::check(root)?;
    let fragments = changelog::collect_fragments(&root.join("CHANGELOG.d"))?;
    let version_path = root.join("VERSION");
    let changelog_path = root.join("CHANGELOG.md");
    let next_version = format!("{version}\n");
    let write_version = read(&version_path)? != next_version;
    if preview {
        println!("Dry run: release {current} -> {version}");
        let mut paths: BTreeSet<&PathBuf> = changes.keys().chain(&fragments).collect();
        if write_version {
            paths.insert(&version_path);
        }
        if !fragments.is_empty() {
            paths.insert(&changelog_path);
        }
        print_paths(root, paths);
        return Ok(());
    }

    if write_version {
        write_atomic_nofollow(&version_path, next_version.as_bytes())?;
    }
    apply(&changes, version)?;
    changelog::fold(root)?;
    println!(
        "Review the diff and run the release checks. Commit the changes before you tag v{version}."
    );
    Ok(())
}

fn print_paths<'a>(root: &Path, paths: impl IntoIterator<Item = &'a PathBuf>) {
    for path in paths {
        println!(
            "  {}",
            crate::to_posix(path.strip_prefix(root).unwrap_or(path))
        );
    }
}

fn apply(changes: &Changes, version: &str) -> Result<(), String> {
    for (path, body) in changes {
        write_atomic_nofollow(path, body.as_bytes())?;
    }
    println!(
        "OK: version sync updated {} file(s) to {version}.",
        changes.len()
    );
    Ok(())
}

fn numeric(field: &str) -> bool {
    !field.is_empty()
        && (field.len() == 1 || !field.starts_with('0'))
        && field.bytes().all(|b| b.is_ascii_digit())
        && field.parse::<u64>().is_ok()
}

fn validate(input: &str) -> Result<(), String> {
    let (core, suffix) = input.split_once('-').unwrap_or((input, ""));
    let parts: Vec<_> = core.split('.').collect();
    let release = parts.len() == 3 && parts.into_iter().all(numeric);
    let prerelease = suffix
        .split_once('.')
        .is_some_and(|(stage, n)| matches!(stage, "alpha" | "beta" | "rc") && numeric(n));
    if input.len() <= 64 && release && (!input.contains('-') || prerelease) {
        Ok(())
    } else {
        Err("Use MAJOR.MINOR.PATCH with an optional -alpha.N, -beta.N, or -rc.N suffix.".to_owned())
    }
}

fn read(path: &Path) -> Result<String, String> {
    read_regular_utf8_capped(path, MAX_TEXT_BYTES)
        .map_err(|e| format!("Cannot read '{}': {e}", path.display()))
}

fn source_paths(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .output()
        .map_err(|e| format!("Cannot list release files: {e}"))?;
    if !output.status.success() {
        return Err(format!("git ls-files failed with {}.", output.status));
    }
    let listing = String::from_utf8(output.stdout).map_err(|e| format!("Invalid Git path: {e}"))?;
    let mut paths = BTreeSet::new();
    for rel in listing.split_terminator('\0').filter(|rel| {
        let name = rel.rsplit('/').next().unwrap_or_default();
        matches!(name, "Cargo.toml" | "Cargo.lock" | "sn.toml")
            || name.ends_with(".md")
            || matches!(*rel, ".srx/reference-facts.yaml" | "brand/tokens.toml")
    }) {
        let path = Path::new(rel);
        if rel.chars().any(crate::is_control_or_invisible)
            || !path.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err("Release file list contains an invalid path.".to_owned());
        }
        let path = root.join(path);
        if !matches!(fs::symlink_metadata(&path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            paths.insert(path);
        }
    }
    Ok(paths)
}

fn plan(root: &Path, version: &str) -> Result<Changes, String> {
    let paths = source_paths(root)?;
    let workspace = root.join("Cargo.toml");
    let root_manifest = read(&workspace)?;
    let old = field(&root_manifest, "workspace.package", "version")
        .ok_or("Cargo.toml must declare a quoted [workspace.package] version.")?;
    let mut manifests = BTreeMap::new();
    for path in paths
        .iter()
        .filter(|p| p.ends_with("Cargo.toml") && **p != workspace)
    {
        let content = read(path)?;
        if let (Some(parent), Some(name)) = (path.parent(), field(&content, "package", "name")) {
            manifests.insert(parent.to_path_buf(), name.to_owned());
        }
    }
    let names: BTreeSet<_> = manifests.values().map(String::as_str).collect();
    let mut changes: Changes = docs::sync_changes(root, version)?.into_iter().collect();
    for path in paths {
        let current = read(&path)?;
        let base = changes.get(&path).unwrap_or(&current);
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?;
        let next = match path.file_name().and_then(|s| s.to_str()) {
            Some("Cargo.toml") => cargo_manifest(&path, base, version, &workspace, &manifests),
            Some("Cargo.lock") => {
                cargo_lock(base, version, &names).map_err(|e| format!("{}: {e}", rel.display()))?
            }
            Some("sn.toml") => shulni_manifest(rel, base, old, version),
            _ if rel == Path::new("brand/tokens.toml") => {
                rewrite_lines(base, |_, line| set_quoted(line, "version", '=', version))
            }
            _ if rel == Path::new(".srx/reference-facts.yaml") => {
                rewrite_lines(base, |_, line| set_quoted(line, "version", ':', version))
            }
            _ => markdown(rel, base, version),
        };
        if next != current {
            changes.insert(path, next);
        }
    }
    Ok(changes)
}

fn quoted<'a>(line: &'a str, key: &str, separator: char) -> Option<&'a str> {
    let (left, right) = line.split_once(separator)?;
    if left.trim() != key {
        return None;
    }
    right
        .trim_start()
        .strip_prefix('"')?
        .split_once('"')
        .map(|p| p.0)
}

fn set_quoted(line: &str, key: &str, separator: char, version: &str) -> String {
    if let Some(old) = quoted(line, key, separator)
        && let Some((prefix, rest)) = line.split_once('"')
        && let Some(tail) = rest.strip_prefix(old)
    {
        return format!("{prefix}\"{version}{tail}");
    }
    line.to_owned()
}

fn section_header(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

fn field<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut current = "";
    for line in text.lines() {
        if let Some(next) = section_header(line) {
            current = next;
        } else if current == section
            && let Some(value) = quoted(line, key, '=')
        {
            return Some(value);
        }
    }
    None
}

fn rewrite_lines(text: &str, mut rewrite: impl FnMut(&str, &str) -> String) -> String {
    let mut section = "";
    let mut result = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(next) = section_header(line) {
            section = next;
            result.push_str(line);
        } else {
            result.push_str(&rewrite(section, line));
        }
    }
    result
}

fn cargo_manifest(
    path: &Path,
    text: &str,
    version: &str,
    workspace: &Path,
    manifests: &BTreeMap<PathBuf, String>,
) -> String {
    let release_section = if path == workspace {
        "workspace.package"
    } else {
        "package"
    };
    rewrite_lines(text, |section, line| {
        if section == release_section {
            return set_quoted(line, "version", '=', version);
        }
        if section.ends_with("dependencies")
            && let (Some(parent), Some((left, fields))) = (path.parent(), line.split_once('{'))
            && let Some(local) = fields.split(',').find_map(|part| quoted(part, "path", '='))
            && let Ok(target) = std::path::absolute(parent.join(local))
            && manifests.contains_key(&normalize(&target))
        {
            return format!(
                "{left}{{{}",
                fields
                    .split_inclusive(',')
                    .map(|part| { set_quoted(part, "version", '=', version) })
                    .collect::<String>()
            );
        }
        line.to_owned()
    })
}

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

fn cargo_lock(text: &str, version: &str, local_names: &BTreeSet<&str>) -> Result<String, String> {
    let mut result = String::with_capacity(text.len());
    let mut blocks = text.split("[[package]]");
    result.push_str(blocks.next().unwrap_or_default());
    for block in blocks {
        let local = block
            .lines()
            .any(|line| quoted(line, "name", '=').is_some_and(|name| local_names.contains(name)))
            && !block
                .lines()
                .any(|line| quoted(line, "source", '=').is_some());
        // A qualified local dependency may require Cargo to rewrite both package identities.
        // Do not edit such a lockfile by hand; today's local references are unqualified.
        if block.lines().any(|line| {
            line.trim_start()
                .strip_prefix('"')
                .and_then(|dependency| dependency.split_once(' '))
                .is_some_and(|(name, tail)| local_names.contains(name) && !tail.contains(" ("))
        }) {
            return Err(
                "Regenerate the lockfile with Cargo: it has a qualified local dependency."
                    .to_owned(),
            );
        }
        result.push_str("[[package]]");
        if local {
            result.push_str(&rewrite_lines(block, |_, line| {
                set_quoted(line, "version", '=', version)
            }));
        } else {
            result.push_str(block);
        }
    }
    Ok(result)
}

fn shulni_manifest(rel: &Path, text: &str, old: &str, version: &str) -> String {
    const MARKER: &str = "# version follows VERSION";
    let marked = text.lines().any(|line| line == MARKER);
    let inferred = !INDEPENDENT_SN.contains(&crate::to_posix(rel).as_str())
        && field(text, "package", "version") == Some(old);
    rewrite_lines(text, |section, line| {
        if (marked || inferred) && section == "package" {
            let next = set_quoted(line, "version", '=', version);
            if !marked && next != line {
                return format!("{MARKER}\n{next}");
            }
            next
        } else {
            line.to_owned()
        }
    })
}

fn markdown(rel: &Path, text: &str, version: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (idx, line) in text.split_inclusive('\n').enumerate() {
        let label = line.trim_start_matches(['*', '-', ' ']).trim_start();
        if idx < 24
            && (label.starts_with("Version:")
                || (rel == Path::new("README.md")
                    && line.starts_with("<p align=\"center\"><sub>Author:")))
            && let Some((prefix, tail)) = line.split_once("Version:")
            && let Some((before, rest)) = tail.split_once('`')
            && let Some((_, after)) = rest.split_once('`')
        {
            result.push_str(&format!("{prefix}Version:{before}`{version}`{after}"));
        } else if idx < 24 && rel == Path::new("brand/DESIGN.md") {
            result.push_str(&set_quoted(line, "version", ':', version));
        } else {
            result.push_str(line);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::normalize;
    use std::path::{Path, PathBuf};

    #[test]
    fn normalize_collapses_curdir_and_parentdir() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(normalize(Path::new("./x/./y")), PathBuf::from("x/y"));
    }
}
