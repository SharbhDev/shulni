//! Documentation, header, link, Mermaid, arXiv, ASD-STE100, and version checks.

use crate::{
    collect_files_with_ext, is_real_dir, read_regular_utf8_capped, read_version,
    reject_symlink_ancestors, to_posix, write_atomic_nofollow,
};
use std::fs::{self, DirEntry};
use std::path::{Component, Path, PathBuf};

const MAX_DOC_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 4096;

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn inspect_optional_regular_file(path: &Path, rel: &str, errors: &mut Vec<String>) -> bool {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = reject_symlink_ancestors(parent)
    {
        errors.push(format!("{rel}: unsafe parent path ({e})."));
        return false;
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if !crate::is_symlink_or_reparse(&meta) && meta.file_type().is_file() => true,
        Ok(_) => {
            errors.push(format!("{rel} must be a regular non-symlink file."));
            false
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            errors.push(format!("Cannot inspect '{rel}': {e}"));
            false
        }
    }
}

fn read_dir_bounded(dir: &Path, label: &str, max_entries: usize) -> Result<Vec<DirEntry>, String> {
    reject_symlink_ancestors(dir)?;
    if !is_real_dir(dir) {
        return Err(format!("{label} must be a regular non-symlink directory"));
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("Failed reading {label}: {e}"))? {
        if out.len() >= max_entries {
            return Err(format!("{label} exceeds {max_entries} entry limit"));
        }
        let entry = entry.map_err(|e| format!("Failed iterating {label}: {e}"))?;
        out.push(entry);
    }
    out.sort_by_key(DirEntry::file_name);
    Ok(out)
}

const DOC_DIRS: &[&str] = &[
    "design",
    "principles",
    "specs",
    "adr",
    "features",
    "brand",
    "dossiers",
    "research",
    "plan",
    "learn",
    "scripts",
    "CHANGELOG.d",
    "fuzz",
];

const DOSSIER_BASE_FRAMEWORKS: &[&str] = &[
    "### SWOT Analysis",
    "### STRIDE Threat Model",
    "### Competitive Positioning and TCO",
    "### Jobs-to-be-Done, Personas, and Switching Costs",
    "### Failure-Mode and Effects Analysis (FMEA)",
    "### Go-to-Market (GTM) Strategy",
];

const REQUIRED_ROOT_CONFIGS: &[&str] = &[
    "rust-toolchain.toml",
    "rustfmt.toml",
    "about.toml",
    ".srx/allowed_signers",
    ".srx/ste-glossary.toml",
];

const ROOT_DOCS: &[&str] = &["README.md", "AGENTS.md", "CONTRIBUTING.md", "DEFERRED.md"];
const DOC_AUTHOR: &str = "Sarvex ☠ Jatasra (`sarvex@tantrh.com`)";

const BANNED_FILLER_VERBS: &[&str] = &[
    "utilize",
    "utilizes",
    "utilized",
    "leverage",
    "leverages",
    "leveraged",
    "ensure",
    "ensures",
    "ensured",
];

const BANNED_CONTRACTIONS: &[&str] = &[
    "don't",
    "can't",
    "won't",
    "isn't",
    "aren't",
    "doesn't",
    "haven't",
    "it's",
    "didn't",
    "wasn't",
    "weren't",
    "couldn't",
    "wouldn't",
    "shouldn't",
];

const BANNED_DRIFT_PHRASES: &[(&str, &str)] = &[
    (
        "Pure-Rust display IR",
        "Prangri targets Shulni exclusively per ADR-0003.",
    ),
    (
        "pure-Rust GPU GUI toolkit",
        "Prangri targets Shulni exclusively per ADR-0003.",
    ),
    (
        "pure-Rust GPU and low-memory",
        "Prangri targets Shulni exclusively per ADR-0003.",
    ),
];

const BANNED_LICENSE_DRIFT_APACHE: &[&str] = &[
    "License-MIT",
    "MIT License",
    "clean-room `MIT`",
    "under clean `MIT`",
    "Shulni stays `MIT`",
    "under the `MIT` license",
    "zero-dep `MIT` Rust",
];

fn has_shulni_table_mit_drift(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("| **Shulni (") && trimmed.contains("| `MIT` |")
    })
}

const SYNC_TARGETS: &[&str] = &["README.md", "design/gtm.md", "specs/sn.md"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagingConfig {
    pub canonical_url: String,
    pub title: String,
    pub meta_description: String,
    pub github_description: String,
    pub hero_eyebrow: String,
    pub hero_h1: String,
    pub hero_lead: String,
    pub maturity: String,
    pub nav_maturity: String,
    pub backends: String,
    pub trinity_sharbh: String,
    pub trinity_shulni: String,
    pub trinity_prangri: String,
    pub trinity_mandrh: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceCrateInfo {
    pub name: String,
    pub rel_path: String,
    pub no_std: bool,
    pub license: String,
    pub description: String,
}

pub fn sync(repo_root: &Path) -> Result<(), String> {
    let version = read_version(repo_root)?;
    let changes = sync_changes(repo_root, &version)?;
    for (path, next) in &changes {
        write_atomic_nofollow(path, next.as_bytes())
            .map_err(|e| format!("Failed writing '{}': {e}", path.display()))?;
    }
    println!(
        "OK: docs sync completed ({} file(s) updated, VERSION={version}).",
        changes.len()
    );
    Ok(())
}

pub(crate) fn sync_changes(
    repo_root: &Path,
    version: &str,
) -> Result<Vec<(PathBuf, String)>, String> {
    if !SYNC_TARGETS
        .iter()
        .any(|rel| is_real_file(&repo_root.join(rel)))
    {
        return Ok(Vec::new());
    }
    let messaging = load_messaging(repo_root)?;
    let (ws_license, crates) = load_workspace_crates(repo_root)?;
    let license_summary = format_license_summary(&ws_license, &crates);

    let mut changes = Vec::new();
    for rel in SYNC_TARGETS {
        let path = repo_root.join(rel);
        if !is_real_file(&path) {
            continue;
        }
        let current = read_regular_utf8_capped(&path, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        let next = apply_sync_blocks(
            &current,
            version,
            &messaging,
            &ws_license,
            &license_summary,
            &crates,
        )?;
        if next != current {
            changes.push((path, next));
        }
    }
    Ok(changes)
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    check_with_options(repo_root, false)
}

pub fn check_with_options(repo_root: &Path, strict: bool) -> Result<(), String> {
    let version = read_version(repo_root)?;
    let mut errors = Vec::new();

    check_crate_versions(repo_root, &version, &mut errors)?;
    check_root_configs(repo_root, &mut errors);
    check_sovereignty_guards(repo_root, &mut errors);
    check_no_shell_scripts(repo_root, &mut errors)?;
    check_research_artifacts(repo_root, &mut errors);
    check_messaging_and_drift(repo_root, &version, &mut errors)?;

    let mut files = Vec::new();
    for rel in ROOT_DOCS {
        let p = repo_root.join(rel);
        let prev_errs = errors.len();
        if inspect_optional_regular_file(&p, rel, &mut errors) {
            files.push(p);
        } else if *rel == "DEFERRED.md" && errors.len() == prev_errs {
            // DEFERRED.md lands in Wave C; warn only if absent? Let's require once created or skip cleanly.
            // To keep Wave A pre-commit green before Wave C lands, check only existing files here
            // and require DEFERRED.md presence if plan/ exists.
            let plan_dir = repo_root.join("plan");
            if let Err(e) = reject_symlink_ancestors(&plan_dir) {
                errors.push(format!("plan/: unsafe path ({e})."));
            } else if is_real_dir(&plan_dir) {
                errors.push("Missing required root file DEFERRED.md.".to_owned());
            } else if fs::symlink_metadata(&plan_dir).is_ok() {
                errors.push("plan/ must be a regular non-symlink directory.".to_owned());
            }
        }
    }
    for dir in DOC_DIRS {
        let dir_path = repo_root.join(dir);
        let found = collect_files_with_ext(&dir_path, "md")?;
        files.extend(found);
    }
    files.sort();
    files.dedup();

    for path in &files {
        let rel = path
            .strip_prefix(repo_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(path));
        let content = read_regular_utf8_capped(path, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        validate_markdown_doc(repo_root, path, &rel, &content, &version, &mut errors);
        if rel.starts_with("dossiers/")
            && rel != "dossiers/README.md"
            && rel.ends_with("/README.md")
        {
            validate_dossier_frameworks(&rel, &content, strict, &mut errors);
        }
    }
    check_other_doc_authors(repo_root, &mut errors)?;

    if inspect_optional_regular_file(
        &repo_root.join("fuzz/Cargo.toml"),
        "fuzz/Cargo.toml",
        &mut errors,
    ) {
        let fuzz_cargo =
            read_regular_utf8_capped(&repo_root.join("fuzz/Cargo.toml"), MAX_DOC_BYTES)
                .map_err(|e| format!("Failed reading fuzz/Cargo.toml: {e}"))?;
        let expected = format!("version = \"{version}\"");
        if !fuzz_cargo.lines().any(|l| l.trim() == expected) {
            errors.push(format!(
                "fuzz/Cargo.toml: crate version must match {expected}."
            ));
        }
    }

    if inspect_optional_regular_file(&repo_root.join("DEFERRED.md"), "DEFERRED.md", &mut errors) {
        let deferred = read_regular_utf8_capped(&repo_root.join("DEFERRED.md"), MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading DEFERRED.md: {e}"))?;
        if !deferred.contains("| ID |") {
            errors.push("DEFERRED.md missing register table header '| ID |'.".to_owned());
        }
    }

    if inspect_optional_regular_file(
        &repo_root.join(".srx/reference-facts.yaml"),
        ".srx/reference-facts.yaml",
        &mut errors,
    ) && let Err(ref_errs) = crate::refcheck::check(repo_root)
    {
        errors.extend(ref_errs);
    }

    if !errors.is_empty() {
        return Err(format!(
            "docs check failed with {} error(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ));
    }
    println!(
        "OK: docs check passed ({} markdown files, VERSION={version}).",
        files.len()
    );
    Ok(())
}

pub fn validate_markdown_doc(
    repo_root: &Path,
    path: &Path,
    rel: &str,
    content: &str,
    version: &str,
    errors: &mut Vec<String>,
) {
    let is_plan_item = rel.starts_with("plan/epics/") || rel.starts_with("plan/tasks/");
    let is_agents_readme = rel == ".agents/README.md";
    let is_changelog_fragment = rel.starts_with("CHANGELOG.d/") && rel != "CHANGELOG.d/README.md";
    let requires_header = !is_plan_item && !is_agents_readme && !is_changelog_fragment;
    check_author(rel, content, requires_header, errors);
    if requires_header {
        let head = strip_front_matter(content);
        let header_window: String = head.lines().take(24).collect::<Vec<_>>().join("\n");
        let expected_ver = format!("`{version}`");
        if !header_window.contains("Version:") || !header_window.contains(&expected_ver) {
            errors.push(format!(
                "{rel}: missing 'Version:' header matching {expected_ver}."
            ));
        }
        if !header_window.contains("Status:") {
            errors.push(format!("{rel}: missing 'Status:' header field."));
        }
        if !header_window.contains("ASD-STE100 Issue 9") {
            errors.push(format!(
                "{rel}: missing 'Standard: ASD-STE100 Issue 9' header field."
            ));
        }
    }

    let mut in_fence = false;
    let mut in_mermaid = false;
    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if !in_fence {
                in_fence = true;
                in_mermaid = trimmed.starts_with("```mermaid");
            } else {
                in_fence = false;
                in_mermaid = false;
            }
            continue;
        }
        if in_fence {
            if in_mermaid {
                check_mermaid_line(rel, line_no, line, errors);
            }
            continue;
        }

        let prose = strip_inline_code(line);
        check_ste_prose(rel, line_no, &prose, errors);
        check_bare_arxiv(rel, line_no, &prose, errors);
        check_relative_links(repo_root, path, rel, line_no, &prose, errors);
    }
}

fn check_author(rel: &str, content: &str, required: bool, errors: &mut Vec<String>) {
    let mut authors = strip_front_matter(content)
        .lines()
        .take(24)
        .filter_map(|line| {
            let line = line.trim();
            let field = line
                .strip_prefix("* ")
                .or_else(|| line.strip_prefix("- "))
                .unwrap_or(line)
                .trim_start();
            if let Some(author) = field
                .strip_prefix("**Author:**")
                .or_else(|| field.strip_prefix("Author:"))
            {
                return Some(author.trim());
            }
            let (author, _) = line
                .strip_prefix("<p align=\"center\"><sub>Author:")?
                .split_once(" · Version:")?;
            Some(author.trim())
        });
    match (authors.next(), authors.next()) {
        (None, None) if !required => {}
        (Some(DOC_AUTHOR), None) => {}
        _ => errors.push(format!("{rel}: set one Author header to {DOC_AUTHOR}.")),
    }
}

fn check_other_doc_authors(repo_root: &Path, errors: &mut Vec<String>) -> Result<(), String> {
    let mut paths = Vec::new();
    for entry in read_dir_bounded(repo_root, "repository root", MAX_DIR_ENTRIES)? {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| ROOT_DOCS.contains(&name))
        {
            continue;
        }
        let rel = path
            .strip_prefix(repo_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(&path));
        match fs::symlink_metadata(&path) {
            Ok(meta) if !crate::is_symlink_or_reparse(&meta) && meta.file_type().is_file() => {
                paths.push(path);
            }
            Ok(meta) if meta.file_type().is_dir() && !crate::is_symlink_or_reparse(&meta) => {}
            Ok(_) => {
                errors.push(format!("{rel} must be a regular non-symlink file."));
            }
            Err(e) => {
                errors.push(format!("Cannot inspect '{rel}': {e}"));
            }
        }
    }
    for dir in [".agents", "bench", "tools"] {
        paths.extend(collect_files_with_ext(&repo_root.join(dir), "md")?);
    }
    for path in paths {
        let rel = path
            .strip_prefix(repo_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(&path));
        let content = read_regular_utf8_capped(&path, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        check_author(&rel, &content, false, errors);
    }
    Ok(())
}

fn strip_front_matter(content: &str) -> &str {
    if let Some(rest) = content.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        return &rest[end + 5..];
    }
    content
}

fn strip_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_code = false;
    for ch in line.chars() {
        if ch == '`' {
            in_code = !in_code;
            out.push(' ');
        } else if !in_code {
            out.push(ch);
        }
    }
    out
}

fn check_mermaid_line(rel: &str, line_no: usize, line: &str, errors: &mut Vec<String>) {
    let lower = line.to_ascii_lowercase();
    for bad_tag in [
        "<br>", "<br/>", "<br />", "<b>", "</b>", "<i>", "</i>", "<span>", "</div>",
    ] {
        if lower.contains(bad_tag) {
            errors.push(format!(
                "{rel}:{line_no}: HTML tag '{bad_tag}' is forbidden inside Mermaid diagram."
            ));
        }
    }
}

fn check_ste_prose(rel: &str, line_no: usize, prose: &str, errors: &mut Vec<String>) {
    // Strip markdown link targets before prose scanning so URLs never trigger false positives.
    let stripped = strip_link_urls(prose);
    let lower = stripped.to_ascii_lowercase();
    for word in BANNED_FILLER_VERBS {
        if contains_word(&lower, word) {
            errors.push(format!(
                "{rel}:{line_no}: banned ASD-STE100 filler verb '{word}'."
            ));
        }
    }
    let normalized = lower.replace('\u{2019}', "'");
    for contraction in BANNED_CONTRACTIONS {
        if contains_word(&normalized, contraction) {
            errors.push(format!(
                "{rel}:{line_no}: banned ASD-STE100 contraction '{contraction}'."
            ));
        }
    }
}

fn strip_link_urls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b']' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            out.push(']');
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }
        if let Some(ch) = s[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let left_ok =
            abs == 0 || (!bytes[abs - 1].is_ascii_alphanumeric() && bytes[abs - 1] != b'_');
        let right_ok =
            end >= bytes.len() || (!bytes[end].is_ascii_alphanumeric() && bytes[end] != b'_');
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn check_bare_arxiv(rel: &str, line_no: usize, prose: &str, errors: &mut Vec<String>) {
    let lower = prose.to_ascii_lowercase();
    let mut start = 0usize;
    while let Some(pos) = lower[start..].find("arxiv:") {
        let abs = start + pos;
        let after = &lower[abs + 6..];
        let digits: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if digits.len() >= 9 && digits.contains('.') {
            // Check whether it is inside a clickable markdown link label or URL.
            let line_prefix = &prose[..abs];
            if !line_prefix.ends_with('[') && !line_prefix.contains("https://arxiv.org/abs/") {
                errors.push(format!(
                    "{rel}:{line_no}: bare 'arXiv:{digits}' must be a clickable https://arxiv.org/abs/{digits} link."
                ));
            }
        }
        start = abs + 6;
    }
}

fn check_relative_links(
    repo_root: &Path,
    path: &Path,
    rel: &str,
    line_no: usize,
    prose: &str,
    errors: &mut Vec<String>,
) {
    let mut rest = prose;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else {
            break;
        };
        let target = after[..close].trim();
        rest = &after[close + 1..];
        if target.is_empty()
            || target.starts_with('#')
            || target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("mailto:")
        {
            continue;
        }
        if target.chars().any(crate::is_control_or_invisible) {
            errors.push(format!(
                "{rel}:{line_no}: relative link contains forbidden control or invisible characters."
            ));
            continue;
        }
        let target_no_frag = target.split('#').next().unwrap_or(target);
        if target_no_frag.is_empty() {
            continue;
        }
        let posix_target = target_no_frag.replace('\\', "/");
        let Some(normalized) = resolve_repo_relative_link(repo_root, path, &posix_target) else {
            errors.push(format!(
                "{rel}:{line_no}: relative link '{target}' escapes repository root."
            ));
            continue;
        };
        if let Some(parent) = normalized.parent().filter(|p| !p.as_os_str().is_empty())
            && reject_symlink_ancestors(parent).is_err()
        {
            errors.push(format!(
                "{rel}:{line_no}: relative link '{target}' traverses a symlink."
            ));
            continue;
        }
        match fs::symlink_metadata(&normalized) {
            Ok(meta) if crate::is_symlink_or_reparse(&meta) => {
                errors.push(format!(
                    "{rel}:{line_no}: relative link '{target}' points to a symlink."
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{rel}:{line_no}: broken relative link '{target}'."));
            }
            Err(e) => {
                errors.push(format!(
                    "{rel}:{line_no}: cannot inspect relative link '{target}': {e}"
                ));
            }
        }
    }
}

fn resolve_repo_relative_link(
    repo_root: &Path,
    path: &Path,
    posix_target: &str,
) -> Option<PathBuf> {
    let mut stack: Vec<&std::ffi::OsStr> = Vec::new();
    let rel_target = if let Some(abs) = posix_target.strip_prefix('/') {
        abs
    } else {
        let base_rel = match path.strip_prefix(repo_root) {
            Ok(stripped) => stripped,
            Err(_) if !path.is_absolute() => path,
            Err(_) => return None,
        };
        if let Some(parent) = base_rel.parent() {
            for comp in parent.components() {
                match comp {
                    Component::CurDir => {}
                    Component::Normal(seg) => stack.push(seg),
                    Component::ParentDir => {
                        stack.pop()?;
                    }
                    Component::RootDir | Component::Prefix(_) => return None,
                }
            }
        }
        posix_target
    };
    for comp in Path::new(rel_target).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => stack.push(seg),
            Component::ParentDir => {
                stack.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let mut out = repo_root.to_path_buf();
    for seg in stack {
        out.push(seg);
    }
    Some(out)
}

fn check_crate_versions(
    repo_root: &Path,
    version: &str,
    errors: &mut Vec<String>,
) -> Result<(), String> {
    let root_cargo = repo_root.join("Cargo.toml");
    let root_text = read_regular_utf8_capped(&root_cargo, MAX_DOC_BYTES)
        .map_err(|e| format!("Failed reading root Cargo.toml: {e}"))?;
    let expected = format!("version = \"{version}\"");
    if !root_text.lines().any(|l| l.trim() == expected) {
        errors.push(format!(
            "Cargo.toml: missing workspace version matching {expected}."
        ));
    }

    let crates_dir = repo_root.join("crates");
    reject_symlink_ancestors(&crates_dir)?;
    match fs::symlink_metadata(&crates_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Failed inspecting crates/: {e}")),
        Ok(meta) if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() => {
            return Err("crates/ must be a regular non-symlink directory".to_owned());
        }
        Ok(_) => {}
    }
    let entries = read_dir_bounded(&crates_dir, "crates/", MAX_DIR_ENTRIES)?;
    for entry in entries {
        let entry_path = entry.path();
        let entry_rel = entry_path
            .strip_prefix(repo_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(&entry_path));
        let meta = fs::symlink_metadata(&entry_path)
            .map_err(|e| format!("Failed inspecting '{entry_rel}': {e}"))?;
        if crate::is_symlink_or_reparse(&meta) {
            errors.push(format!(
                "{entry_rel}: symlinked crate directory is forbidden."
            ));
            continue;
        }
        if !meta.file_type().is_dir() {
            continue;
        }
        let cargo = entry_path.join("Cargo.toml");
        let rel = cargo
            .strip_prefix(repo_root)
            .map(to_posix)
            .unwrap_or_else(|_| to_posix(&cargo));
        if !inspect_optional_regular_file(&cargo, &rel, errors) {
            continue;
        }
        let text = read_regular_utf8_capped(&cargo, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        let inherits = text.lines().any(|l| l.trim() == "version.workspace = true");
        let literal = text.lines().any(|l| l.trim() == expected);
        if !inherits && !literal {
            errors.push(format!(
                "{rel}: crate version must match {expected} or version.workspace = true."
            ));
        }
    }
    Ok(())
}

fn check_root_configs(repo_root: &Path, errors: &mut Vec<String>) {
    for rel in REQUIRED_ROOT_CONFIGS {
        let p = repo_root.join(rel);
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = reject_symlink_ancestors(parent)
        {
            errors.push(format!("{rel}: unsafe parent path ({e})."));
            continue;
        }
        match fs::symlink_metadata(&p) {
            Ok(meta)
                if !crate::is_symlink_or_reparse(&meta) && meta.is_file() && meta.len() > 0 =>
            {
                if *rel == ".srx/allowed_signers" {
                    let content = match read_regular_utf8_capped(&p, MAX_DOC_BYTES) {
                        Ok(c) => c,
                        Err(e) => {
                            errors.push(format!("Cannot read .srx/allowed_signers: {e}"));
                            continue;
                        }
                    };
                    if content.to_ascii_lowercase().contains("private key") {
                        errors.push(
                            ".srx/allowed_signers must never contain a private key.".to_owned(),
                        );
                    }
                    if !content.contains("ssh-ed25519 ") {
                        errors.push(
                            ".srx/allowed_signers missing required ssh-ed25519 entry.".to_owned(),
                        );
                    }
                    const RETIRED_CI_KEY: &str =
                        "AAAAC3NzaC1lZDI1NTE5AAAAIFT4YLf2P+HKJipB0rJGdey15CWgiO5mDYHEycHkpEXP";
                    let active_lines: String = content
                        .lines()
                        .map(|l| l.split('#').next().unwrap_or(""))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if active_lines.contains(RETIRED_CI_KEY) {
                        errors.push(
                            ".srx/allowed_signers contains retired CI signing key.".to_owned(),
                        );
                    }
                }
            }
            _ => errors.push(format!("Missing or empty required config file '{rel}'.")),
        }
    }
}

fn check_sovereignty_guards(repo_root: &Path, errors: &mut Vec<String>) {
    // 1. Path-locked .github/CODEOWNERS.
    let co_path = repo_root.join(".github/CODEOWNERS");
    if let Some(parent) = co_path.parent()
        && let Err(e) = reject_symlink_ancestors(parent)
    {
        errors.push(format!(".github/CODEOWNERS: unsafe parent path ({e})."));
    } else {
        match fs::symlink_metadata(&co_path) {
            Ok(m) if !crate::is_symlink_or_reparse(&m) && m.is_file() => {
                if let Ok(content) = read_regular_utf8_capped(&co_path, MAX_DOC_BYTES) {
                    let entries: Vec<&str> = content
                        .lines()
                        .map(|l| l.split('#').next().unwrap_or("").trim())
                        .filter(|l| !l.is_empty())
                        .filter_map(|l| l.split_whitespace().next())
                        .collect();
                    for lock in [
                        "/LICENSE",
                        "/NOTICE",
                        "/DCO",
                        "/TRADEMARKS.md",
                        "/REUSE.toml",
                        "/Cargo.lock",
                        "/deny.toml",
                        "/.srx/ratchet.toml",
                        "/.srx/allowed_signers",
                        "/.github/workflows/",
                    ] {
                        if !entries.contains(&lock) {
                            errors.push(format!(
                                ".github/CODEOWNERS missing required sovereignty path lock '{lock}'."
                            ));
                        }
                    }
                } else {
                    errors.push("Cannot read .github/CODEOWNERS.".to_owned());
                }
            }
            _ => errors.push("Missing or non-regular .github/CODEOWNERS file.".to_owned()),
        }
    }

    // 2. REUSE.toml: zero bare '**' catch-all, covers sn-base LLVM-exception and every crate dir.
    let reuse_path = repo_root.join("REUSE.toml");
    let reuse_text = if let Some(parent) = reuse_path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = reject_symlink_ancestors(parent)
    {
        errors.push(format!("REUSE.toml: unsafe parent path ({e})."));
        None
    } else {
        match fs::symlink_metadata(&reuse_path) {
            Ok(m) if !crate::is_symlink_or_reparse(&m) && m.is_file() => {
                match read_regular_utf8_capped(&reuse_path, MAX_DOC_BYTES) {
                    Ok(t) => {
                        let stripped: String = t
                            .lines()
                            .map(|l| l.split('#').next().unwrap_or(""))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if stripped.contains("\"**\"") || stripped.contains("'**'") {
                            errors.push(
                                "REUSE.toml must not contain a bare '**' catch-all.".to_owned(),
                            );
                        }
                        if !stripped.contains("\"stdlib/sn-base/**\"") {
                            errors.push(
                                "REUSE.toml missing required LLVM-exception path \"stdlib/sn-base/**\"."
                                    .to_owned(),
                            );
                        }
                        let sn_base_dir = repo_root.join("crates/sn-base");
                        if let Err(e) = reject_symlink_ancestors(&sn_base_dir) {
                            errors.push(format!("crates/sn-base: unsafe path ({e})."));
                        } else {
                            match fs::symlink_metadata(&sn_base_dir) {
                                Ok(meta) if !crate::is_symlink_or_reparse(&meta) => {
                                    if !stripped.contains("\"crates/sn-base/**\"") {
                                        errors.push(
                                            "REUSE.toml missing required LLVM-exception path \"crates/sn-base/**\"."
                                                .to_owned(),
                                        );
                                    }
                                }
                                Ok(_) => {
                                    errors.push("crates/sn-base must not be a symlink.".to_owned())
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                Err(e) => {
                                    errors.push(format!("Cannot inspect crates/sn-base: {e}"))
                                }
                            }
                        }
                        for dir in ["tools", "compiler"] {
                            let dir_path = repo_root.join(dir);
                            let needle = format!("\"{dir}/**\"");
                            if let Err(e) = reject_symlink_ancestors(&dir_path) {
                                errors.push(format!("{dir}/: unsafe path ({e})."));
                                continue;
                            }
                            match fs::symlink_metadata(&dir_path) {
                                Ok(meta)
                                    if !crate::is_symlink_or_reparse(&meta)
                                        && meta.file_type().is_dir() =>
                                {
                                    if !stripped.contains(&needle) {
                                        errors.push(format!(
                                            "REUSE.toml missing coverage entry {needle}."
                                        ));
                                    }
                                }
                                Ok(meta) if crate::is_symlink_or_reparse(&meta) => {
                                    errors.push(format!(
                                        "{dir}/ must be a regular non-symlink directory."
                                    ));
                                }
                                Ok(_) => {}
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                Err(e) => errors.push(format!("Cannot inspect {dir}/: {e}")),
                            }
                        }
                        Some(stripped)
                    }
                    Err(_) => {
                        errors.push("Cannot read REUSE.toml.".to_owned());
                        None
                    }
                }
            }
            _ => {
                errors.push("Missing or non-regular REUSE.toml file.".to_owned());
                None
            }
        }
    };

    // 3. Crate & fuzz manifest licenses.
    let crates_dir = repo_root.join("crates");
    if let Err(e) = reject_symlink_ancestors(&crates_dir) {
        errors.push(format!("crates/: unsafe path ({e})."));
    } else {
        match fs::symlink_metadata(&crates_dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => errors.push(format!("Cannot inspect crates/: {e}")),
            Ok(meta) if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() => {
                errors.push("crates/ must be a regular non-symlink directory.".to_owned());
            }
            Ok(_) => match read_dir_bounded(&crates_dir, "crates/", MAX_DIR_ENTRIES) {
                Ok(entries) => {
                    let mut names = Vec::new();
                    for entry in entries {
                        let p = entry.path();
                        let Some(n) = p.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        match fs::symlink_metadata(&p) {
                            Ok(meta) if crate::is_symlink_or_reparse(&meta) => {
                                errors.push(format!(
                                    "crates/{n}: symlinked crate directory is forbidden."
                                ));
                            }
                            Ok(meta) if meta.file_type().is_dir() => {
                                let manifest = p.join("Cargo.toml");
                                match fs::symlink_metadata(&manifest) {
                                    Ok(_) => names.push(n.to_owned()),
                                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                    Err(e) => errors
                                        .push(format!("Cannot inspect crates/{n}/Cargo.toml: {e}")),
                                }
                            }
                            Ok(_) => {}
                            Err(e) => errors.push(format!("Cannot inspect crates/{n}: {e}")),
                        }
                    }
                    names.sort();
                    for name in names {
                        let rel = format!("crates/{name}/Cargo.toml");
                        let manifest = repo_root.join(&rel);
                        check_manifest_license(&manifest, &rel, name == "sn-base", errors);
                        if let Some(ref rt) = reuse_text {
                            let needle = format!("\"crates/{name}/**\"");
                            if !rt.contains(&needle) {
                                errors.push(format!("REUSE.toml missing coverage entry {needle}."));
                            }
                        }
                    }
                }
                Err(e) => errors.push(e),
            },
        }
    }
    let fuzz_manifest = repo_root.join("fuzz/Cargo.toml");
    if inspect_optional_regular_file(&fuzz_manifest, "fuzz/Cargo.toml", errors) {
        check_manifest_license(&fuzz_manifest, "fuzz/Cargo.toml", false, errors);
    }
    let stdlib_sn_base = repo_root.join("stdlib/sn-base/sn.toml");
    check_manifest_license(&stdlib_sn_base, "stdlib/sn-base/sn.toml", true, errors);
    for rel in ["tools/sn-verify/sn.toml", "compiler/srx-sn/sn.toml"] {
        let path = repo_root.join(rel);
        if inspect_optional_regular_file(&path, rel, errors) {
            check_manifest_license(&path, rel, false, errors);
        }
    }
}

fn check_manifest_license(
    path: &Path,
    rel: &str,
    expect_llvm_exception: bool,
    errors: &mut Vec<String>,
) {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = reject_symlink_ancestors(parent)
    {
        errors.push(format!("{rel}: unsafe parent path ({e})."));
        return;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        errors.push(format!("Cannot inspect {rel}."));
        return;
    };
    if crate::is_symlink_or_reparse(&meta) || !meta.is_file() {
        errors.push(format!("{rel} must be a regular non-symlink file."));
        return;
    }
    let Ok(content) = read_regular_utf8_capped(path, MAX_DOC_BYTES) else {
        errors.push(format!("Cannot read {rel}."));
        return;
    };
    let normalized: String = content
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if expect_llvm_exception {
        if !normalized.contains("license=\"Apache-2.0WITHLLVM-exception\"") {
            errors.push(format!(
                "{rel}: must declare `license = \"Apache-2.0 WITH LLVM-exception\"`."
            ));
        }
    } else if !normalized.contains("license.workspace=true")
        && !normalized.contains("license=\"Apache-2.0\"")
    {
        errors.push(format!(
            "{rel}: must declare `license.workspace = true` or `license = \"Apache-2.0\"`."
        ));
    }
}

fn check_no_shell_scripts(repo_root: &Path, errors: &mut Vec<String>) -> Result<(), String> {
    for dir_name in ["scripts", "benches"] {
        let dir = repo_root.join(dir_name);
        if let Err(e) = reject_symlink_ancestors(&dir) {
            errors.push(format!("{dir_name}/: unsafe path ({e})."));
            continue;
        }
        match fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                errors.push(format!("Cannot inspect {dir_name}/: {e}"));
                continue;
            }
            Ok(meta) if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() => {
                errors.push(format!(
                    "{dir_name}/ must be a regular non-symlink directory."
                ));
                continue;
            }
            Ok(_) => {}
        }
        for ext in ["sh", "bash", "ps1"] {
            for p in collect_files_with_ext(&dir, ext)? {
                let rel = p
                    .strip_prefix(repo_root)
                    .map(to_posix)
                    .unwrap_or_else(|_| to_posix(&p));
                errors.push(format!(
                    "{rel}: shell and PowerShell scripts are forbidden under {dir_name}/."
                ));
            }
        }
    }
    Ok(())
}

fn check_research_artifacts(repo_root: &Path, errors: &mut Vec<String>) {
    for rel in ["research/references.bib", "research/receipts.jsonl"] {
        let p = repo_root.join(rel);
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = reject_symlink_ancestors(parent)
        {
            errors.push(format!("{rel}: unsafe parent path ({e})."));
            continue;
        }
        match fs::symlink_metadata(&p) {
            Ok(meta)
                if !crate::is_symlink_or_reparse(&meta) && meta.is_file() && meta.len() > 0 => {}
            _ => errors.push(format!("Missing or empty required research file '{rel}'.")),
        }
    }
}

pub fn validate_dossier_frameworks(
    rel: &str,
    content: &str,
    _strict: bool,
    errors: &mut Vec<String>,
) {
    if !content.contains("## How Shulni Surpasses or Uses This") {
        errors.push(format!(
            "{rel}: missing required '## How Shulni Surpasses or Uses This' section."
        ));
    }
    for heading in DOSSIER_BASE_FRAMEWORKS {
        if !content.contains(heading) {
            errors.push(format!("{rel}: missing required framework '{heading}'."));
        }
    }
}

fn unquote_yaml_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn parse_messaging_yaml(text: &str) -> Result<MessagingConfig, String> {
    let mut flat = std::collections::BTreeMap::new();
    let mut sections: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, String>,
    > = std::collections::BTreeMap::new();
    let mut current_section: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if val.is_empty() {
                    current_section = Some(key.to_owned());
                    sections.entry(key.to_owned()).or_default();
                } else {
                    current_section = None;
                    flat.insert(key.to_owned(), unquote_yaml_value(val));
                }
            }
        } else if indent == 2
            && let Some(sec) = current_section.as_deref()
            && let Some((k, v)) = trimmed.split_once(':')
        {
            sections
                .entry(sec.to_owned())
                .or_default()
                .insert(k.trim().to_owned(), unquote_yaml_value(v));
        }
    }

    let get = |sec: &str, key: &str| {
        sections
            .get(sec)
            .and_then(|m| m.get(key))
            .filter(|v| !v.is_empty())
            .cloned()
    };
    let req = |candidates: &[Option<String>], label: &str| {
        candidates
            .iter()
            .find_map(|c| c.clone())
            .ok_or_else(|| format!("brand/narrative.yaml missing required key '{label}'."))
    };

    Ok(MessagingConfig {
        canonical_url: req(
            &[
                get("site", "canonical_url"),
                flat.get("canonical_url").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.canonical_url",
        )?,
        title: req(
            &[
                get("site", "title"),
                flat.get("title").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.title",
        )?,
        meta_description: req(
            &[
                get("site", "meta_description"),
                get("positioning", "tagline"),
                flat.get("meta_description")
                    .filter(|v| !v.is_empty())
                    .cloned(),
            ],
            "site.meta_description",
        )?,
        github_description: req(
            &[
                get("site", "github_description"),
                flat.get("github_description")
                    .filter(|v| !v.is_empty())
                    .cloned(),
            ],
            "site.github_description",
        )?,
        hero_eyebrow: req(
            &[
                get("site", "hero_eyebrow"),
                flat.get("hero_eyebrow").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.hero_eyebrow",
        )?,
        hero_h1: req(
            &[
                get("positioning", "headline"),
                flat.get("hero_h1").filter(|v| !v.is_empty()).cloned(),
            ],
            "positioning.headline",
        )?,
        hero_lead: req(
            &[
                get("positioning", "subhead"),
                flat.get("hero_lead").filter(|v| !v.is_empty()).cloned(),
            ],
            "positioning.subhead",
        )?,
        maturity: req(
            &[
                get("maturity", "label"),
                flat.get("maturity").filter(|v| !v.is_empty()).cloned(),
            ],
            "maturity.label",
        )?,
        nav_maturity: req(
            &[
                get("maturity", "nav_label"),
                flat.get("nav_maturity").filter(|v| !v.is_empty()).cloned(),
            ],
            "maturity.nav_label",
        )?,
        backends: req(
            &[
                get("site", "backends"),
                flat.get("backends").filter(|v| !v.is_empty()).cloned(),
            ],
            "site.backends",
        )?,
        trinity_sharbh: req(&[get("trinity", "sharbh")], "trinity.sharbh")?,
        trinity_shulni: req(&[get("trinity", "shulni")], "trinity.shulni")?,
        trinity_prangri: req(&[get("trinity", "prangri")], "trinity.prangri")?,
        trinity_mandrh: req(&[get("trinity", "mandrh")], "trinity.mandrh")?,
    })
}

pub fn load_messaging(repo_root: &Path) -> Result<MessagingConfig, String> {
    let narrative_path = repo_root.join("brand/narrative.yaml");
    let path = if is_real_file(&narrative_path) {
        narrative_path
    } else {
        repo_root.join("brand/messaging.yaml")
    };
    let raw = read_regular_utf8_capped(&path, MAX_DOC_BYTES)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    parse_messaging_yaml(&raw)
}

pub fn load_workspace_crates(
    repo_root: &Path,
) -> Result<(String, Vec<WorkspaceCrateInfo>), String> {
    let root_text = read_regular_utf8_capped(&repo_root.join("Cargo.toml"), MAX_DOC_BYTES)
        .map_err(|e| format!("Failed reading Cargo.toml: {e}"))?;
    let mut section = String::new();
    let mut in_members = false;
    let mut members: Vec<String> = Vec::new();
    let mut ws_license = String::new();

    for line in root_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            section = sec.trim().to_owned();
            in_members = false;
            continue;
        }
        if section == "workspace" && trimmed.starts_with("members") && trimmed.contains('[') {
            in_members = !trimmed.contains(']');
            extract_quoted_strings(trimmed, &mut members);
            continue;
        }
        if in_members {
            extract_quoted_strings(trimmed, &mut members);
            if trimmed.contains(']') {
                in_members = false;
            }
            continue;
        }
        if section == "workspace.package"
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "license"
        {
            ws_license = unquote_yaml_value(v);
        }
    }
    if ws_license.is_empty() {
        return Err("Cargo.toml missing [workspace.package].license.".to_owned());
    }

    let mut crates = Vec::new();
    for rel in members {
        let cargo_path = repo_root.join(&rel).join("Cargo.toml");
        if !is_real_file(&cargo_path) {
            continue;
        }
        let text = read_regular_utf8_capped(&cargo_path, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}/Cargo.toml': {e}"))?;
        let mut pkg_sec = String::new();
        let mut name = String::new();
        let mut license = ws_license.clone();
        let mut description = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                pkg_sec = sec.trim().to_owned();
                continue;
            }
            if pkg_sec == "package"
                && let Some((k, v)) = trimmed.split_once('=')
            {
                match k.trim() {
                    "name" => name = unquote_yaml_value(v),
                    "license" => license = unquote_yaml_value(v),
                    "description" => description = unquote_yaml_value(v),
                    _ => {}
                }
            }
        }
        let lib_path = repo_root.join(&rel).join("src/lib.rs");
        let no_std = read_regular_utf8_capped(&lib_path, MAX_DOC_BYTES)
            .map(|src| src.lines().take(20).any(|l| l.contains("#![no_std]")))
            .unwrap_or(false);
        if name.is_empty() {
            name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
        }
        crates.push(WorkspaceCrateInfo {
            name,
            rel_path: rel,
            no_std,
            license,
            description,
        });
    }
    if !crates.iter().any(|c| c.name == "sn-base") {
        let stdlib_sn_base = repo_root.join("stdlib/sn-base/sn.toml");
        if is_real_file(&stdlib_sn_base) {
            let license =
                read_sn_manifest_license(&stdlib_sn_base, "stdlib/sn-base/sn.toml", &ws_license)?;
            crates.push(WorkspaceCrateInfo {
                name: "sn-base".to_owned(),
                rel_path: "stdlib/sn-base".to_owned(),
                no_std: true,
                license,
                description: "Zero-allocation Shulni standard library base package.".to_owned(),
            });
        }
    }
    if !crates.iter().any(|c| c.name == "srx-sn") {
        let compiler_manifest = repo_root.join("compiler/srx-sn/sn.toml");
        if is_real_file(&compiler_manifest) {
            let license = read_sn_manifest_license(
                &compiler_manifest,
                "compiler/srx-sn/sn.toml",
                &ws_license,
            )?;
            crates.push(WorkspaceCrateInfo {
                name: "srx-sn".to_owned(),
                rel_path: "compiler/srx-sn".to_owned(),
                no_std: false,
                license,
                description: "Self-hosted Shulni compiler package.".to_owned(),
            });
        }
    }
    Ok((ws_license, crates))
}

fn read_sn_manifest_license(
    path: &Path,
    rel: &str,
    default_license: &str,
) -> Result<String, String> {
    let text = read_regular_utf8_capped(path, MAX_DOC_BYTES)
        .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
    let mut pkg_sec = String::new();
    let mut license = default_license.to_owned();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            pkg_sec = sec.trim().to_owned();
            continue;
        }
        if pkg_sec == "package"
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "license"
        {
            license = unquote_yaml_value(v);
        }
    }
    Ok(license)
}

fn extract_quoted_strings(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        out.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
}

fn format_license_summary(ws_license: &str, crates: &[WorkspaceCrateInfo]) -> String {
    let exceptions: Vec<String> = crates
        .iter()
        .filter(|c| c.license != ws_license)
        .map(|c| format!("`{}`: `{}`", c.name, c.license))
        .collect();
    if exceptions.is_empty() {
        format!("`{ws_license}`")
    } else {
        format!("`{ws_license}` ({})", exceptions.join(", "))
    }
}

fn badge_escape(s: &str) -> String {
    s.replace('-', "--").replace(' ', "_")
}

fn render_sync_block(
    id: &str,
    version: &str,
    m: &MessagingConfig,
    ws_license: &str,
    license_summary: &str,
    crates: &[WorkspaceCrateInfo],
) -> Option<String> {
    match id {
        "compiler_license" => Some(format!(
            "`srx-sn` inherits `{ws_license}` from the workspace with `license.workspace = true`."
        )),
        "badges" => Some(format!(
            "<p align=\"center\">\n  <a href=\"./LICENSE\"><img src=\"https://img.shields.io/badge/License-{}-059669?style=flat-square\" alt=\"License: {ws_license}\" /></a>\n  <a href=\"./specs/wasm.md\"><img src=\"https://img.shields.io/badge/Backends-ISO_C11_%C2%B7_WASI_0.3-120A16?style=flat-square\" alt=\"Backends: {}\" /></a>\n  <a href=\"./design/roadmap.md\"><img src=\"https://img.shields.io/badge/Status-v{}_%C2%B7_{}-065F46?style=flat-square\" alt=\"Status: v{version} {maturity}\" /></a>\n  <a href=\"./Cargo.toml\"><img src=\"https://img.shields.io/badge/Safety-forbid(unsafe__code)_%C2%B7_SN--INV--01-0F766E?style=flat-square\" alt=\"Safety: forbid unsafe_code and SN-INV-01\" /></a>\n  <a href=\"https://github.com/Tantrh/shulni/actions/workflows/ci.yml\"><img src=\"https://github.com/Tantrh/shulni/actions/workflows/ci.yml/badge.svg\" alt=\"CI status\" /></a>\n</p>",
            badge_escape(ws_license),
            m.backends,
            badge_escape(version),
            badge_escape(&m.maturity),
            maturity = m.maturity,
        )),
        "one_liner" => Some(format!(
            "<p align=\"center\">\n  <strong>{}</strong><br />\n  {}\n</p>",
            m.hero_h1, m.hero_lead
        )),
        "workspace_crates" => {
            let mut s = String::from(
                "| Crate | Environment | License | Purpose |\n| :--- | :--- | :--- | :--- |\n",
            );
            for c in crates {
                let env = if c.no_std {
                    "`#![no_std]`, zero-alloc"
                } else {
                    "Pure Rust `std`"
                };
                s.push_str(&format!(
                    "| [`{}`](./{}) | {env} | `{}` | {} |\n",
                    c.name, c.rel_path, c.license, c.description
                ));
            }
            Some(s.trim_end().to_owned())
        }
        "trinity_matrix" => Some(format!(
            "| Pillar | Prefix | Role |\n| :--- | :--- | :--- |\n| [**Sharbh**](https://sharbh.dev/) | `sr` / `srx` | {} |\n| [**Shulni**]({}) | `sn` / `.sn` | {} |\n| [**Prangri**](https://prangri.dev/) | `pn` | {} |\n| [**Mandrh**](https://mandrh.dev/) | `mn` | {} |",
            m.trinity_sharbh,
            m.canonical_url,
            m.trinity_shulni,
            m.trinity_prangri,
            m.trinity_mandrh
        )),
        "license_footer" => Some(format!(
            "{license_summary} (the `LLVM-exception` on `sn-base` does not imply an LLVM backend) — Copyright 2026 Sarvex Jatasra (`sarvex.jatasra@gmail.com`). Zero CLA required. Permissive Cargo dependencies only ([LICENSE](./LICENSE))."
        )),
        _ => None,
    }
}

pub fn apply_sync_blocks(
    content: &str,
    version: &str,
    m: &MessagingConfig,
    ws_license: &str,
    license_summary: &str,
    crates: &[WorkspaceCrateInfo],
) -> Result<String, String> {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    let start_prefix = "<!-- srx:sync:start:";

    while let Some(pos) = rest.find(start_prefix) {
        out.push_str(&rest[..pos]);
        let after_prefix = &rest[pos + start_prefix.len()..];
        let Some(end_tag) = after_prefix.find(" -->") else {
            return Err("Unclosed srx:sync:start marker.".to_owned());
        };
        let id = after_prefix[..end_tag].trim();
        let body_start = end_tag + 4;
        let end_marker = format!("<!-- srx:sync:end:{id} -->");
        let after_start = &after_prefix[body_start..];
        let Some(end_pos) = after_start.find(&end_marker) else {
            return Err(format!("Missing closing marker '{end_marker}'."));
        };
        out.push_str(start_prefix);
        out.push_str(id);
        out.push_str(" -->\n");
        if let Some(rendered) =
            render_sync_block(id, version, m, ws_license, license_summary, crates)
        {
            out.push_str(&rendered);
            out.push('\n');
        } else {
            out.push_str(after_start[..end_pos].trim_start_matches('\n'));
        }
        out.push_str(&end_marker);
        rest = &after_start[end_pos + end_marker.len()..];
    }
    out.push_str(rest);
    Ok(out)
}

fn check_messaging_and_drift(
    repo_root: &Path,
    version: &str,
    errors: &mut Vec<String>,
) -> Result<(), String> {
    let narrative_path = repo_root.join("brand/narrative.yaml");
    let messaging_path = repo_root.join("brand/messaging.yaml");
    if !is_real_file(&narrative_path) && !is_real_file(&messaging_path) {
        errors.push("Missing required canonical file 'brand/narrative.yaml'.".to_owned());
        return Ok(());
    }
    let messaging = match load_messaging(repo_root) {
        Ok(m) => m,
        Err(e) => {
            errors.push(e);
            return Ok(());
        }
    };
    let (ws_license, crates) = match load_workspace_crates(repo_root) {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            return Ok(());
        }
    };
    let license_summary = format_license_summary(&ws_license, &crates);

    let license_path = repo_root.join("LICENSE");
    if inspect_optional_regular_file(&license_path, "LICENSE", errors) {
        match read_regular_utf8_capped(&license_path, MAX_DOC_BYTES) {
            Ok(license_text)
                if ws_license == "Apache-2.0" && !license_text.contains("Apache License") =>
            {
                errors.push(
                    "LICENSE file does not match Cargo.toml license 'Apache-2.0'.".to_owned(),
                );
            }
            Ok(_) => {}
            Err(e) => errors.push(format!("Cannot read LICENSE: {e}")),
        }
    }

    for rel in SYNC_TARGETS {
        let p = repo_root.join(rel);
        if !inspect_optional_regular_file(&p, rel, errors) {
            continue;
        }
        let current = read_regular_utf8_capped(&p, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        if *rel == "specs/sn.md" && !current.contains("<!-- srx:sync:start:compiler_license -->") {
            errors.push(format!("{rel}: missing compiler license sync block."));
        }
        match apply_sync_blocks(
            &current,
            version,
            &messaging,
            &ws_license,
            &license_summary,
            &crates,
        ) {
            Ok(expected) if expected != current => {
                errors.push(format!("{rel}: out of sync. Run `cargo xtask docs sync`."));
            }
            Err(e) => errors.push(format!("{rel}: {e}")),
            _ => {}
        }
    }

    for rel in [
        "README.md",
        "design/gtm.md",
        "design/vision.md",
        "design/shulni.md",
        "design/roadmap.md",
        "design/portal.md",
        "design/landscape.md",
        "dossiers/README.md",
        "principles/cleanroom.md",
    ] {
        let p = repo_root.join(rel);
        if !inspect_optional_regular_file(&p, rel, errors) {
            continue;
        }
        let content = read_regular_utf8_capped(&p, MAX_DOC_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        if ws_license == "Apache-2.0" {
            for bad in BANNED_LICENSE_DRIFT_APACHE {
                if content.contains(bad) {
                    errors.push(format!(
                        "{rel}: stale license phrase '{bad}' found in Apache-2.0 repository."
                    ));
                }
            }
            if has_shulni_table_mit_drift(&content) {
                errors.push(format!(
                    "{rel}: Shulni table row claims MIT license in Apache-2.0 repository."
                ));
            }
        }
        for &(bad, reason) in BANNED_DRIFT_PHRASES {
            if content.contains(bad) {
                errors.push(format!("{rel}: stale phrase '{bad}' — {reason}"));
            }
        }
        if rel == "README.md" && content.contains("Active Scaffold") {
            errors.push(
                "README.md: stale label 'Active Scaffold'. Use brand/narrative.yaml maturity."
                    .to_owned(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    const SAMPLE_MSG: &str = r#"canonical_url: "https://shulni.dev"
title: "Shulni — Explicit Systems and UI Programming Language"
meta_description: "Meta."
github_description: "GH."
hero_eyebrow: "EYEBROW"
hero_h1: "Explicit systems code with zero hidden state."
hero_lead: "Shulni lead."
maturity: "Language Preview"
nav_maturity: "Preview"
backends: "ISO C11 · WASI 0.3"
trinity:
  sharbh: "Sharbh desc."
  shulni: "Shulni desc."
  prangri: "Prangri desc."
  mandrh: "Mandrh desc."
"#;

    #[test]
    fn parses_messaging_and_syncs_markers() -> Result<(), String> {
        let msg = parse_messaging_yaml(SAMPLE_MSG)?;
        assert_eq!(msg.canonical_url, "https://shulni.dev");
        assert_eq!(msg.trinity_prangri, "Prangri desc.");
        assert_eq!(msg.trinity_mandrh, "Mandrh desc.");

        let crates = vec![WorkspaceCrateInfo {
            name: "sn-base".to_owned(),
            rel_path: "crates/sn-base".to_owned(),
            no_std: true,
            license: "Apache-2.0 WITH LLVM-exception".to_owned(),
            description: "Core stdlib.".to_owned(),
        }];
        let input = "<!-- srx:sync:start:one_liner -->\nold\n<!-- srx:sync:end:one_liner -->\n";
        let out = apply_sync_blocks(
            input,
            "0.0.1",
            &msg,
            "Apache-2.0",
            "`Apache-2.0` (`sn-base`: `Apache-2.0 WITH LLVM-exception`)",
            &crates,
        )?;
        assert!(out.contains("Explicit systems code with zero hidden state."));
        assert!(!out.contains("\nold\n"));
        Ok(())
    }

    #[test]
    fn parses_nested_narrative_yaml_and_syncs_markers() -> Result<(), String> {
        let nested = r#"schema_version: 1
owner: "brand/narrative.yaml"
standard: "ASD-STE100 Issue 9"
site:
  canonical_url: "https://shulni.dev"
  title: "Shulni — Explicit Systems and UI Programming Language"
  meta_description: "Meta."
  github_description: "GH."
  hero_eyebrow: "EYEBROW"
  backends: "ISO C11 · WASI 0.3"
positioning:
  headline: "Explicit systems code with zero hidden state."
  tagline: "Tagline."
  subhead: "Shulni lead."
maturity:
  stage: "pre_ga"
  label: "Language Preview"
  nav_label: "Preview"
trinity:
  sharbh: "Sharbh desc."
  shulni: "Shulni desc."
  prangri: "Prangri desc."
  mandrh: "Mandrh desc."
"#;
        let msg = parse_messaging_yaml(nested)?;
        assert_eq!(msg.canonical_url, "https://shulni.dev");
        assert_eq!(msg.maturity, "Language Preview");
        assert_eq!(msg.trinity_shulni, "Shulni desc.");
        assert_eq!(msg.trinity_mandrh, "Mandrh desc.");
        let input = "<!-- srx:sync:start:one_liner -->\nold\n<!-- srx:sync:end:one_liner -->\n";
        let out = apply_sync_blocks(input, "0.0.1", &msg, "Apache-2.0", "`Apache-2.0`", &[])?;
        assert!(out.contains("Explicit systems code with zero hidden state."));
        assert!(!out.contains("\nold\n"));
        Ok(())
    }

    #[test]
    fn syncs_compiler_license_from_workspace() -> Result<(), String> {
        let msg = parse_messaging_yaml(SAMPLE_MSG)?;
        let input = "<!-- srx:sync:start:compiler_license -->\n`license = \"MIT\"`\n<!-- srx:sync:end:compiler_license -->\n";
        let out = apply_sync_blocks(input, "0.0.1", &msg, "Apache-2.0", "`Apache-2.0`", &[])?;
        assert!(out.contains("inherits `Apache-2.0`"));
        assert!(out.contains("`license.workspace = true`"));
        assert!(!out.contains("\"MIT\""));
        Ok(())
    }

    #[test]
    fn rejects_stale_author_in_markdown_and_inline_header() {
        for author in [
            "* **Author:** Sarvex Jatasra",
            r#"<p align="center"><sub>Author: Sarvex Jatasra · Version: `0.0.1`</sub></p>"#,
        ] {
            let doc = format!(
                "# Sample\n\n{author}\n* **Version:** `0.0.1`\n* **Status:** Active\n* **Standard:** ASD-STE100 Issue 9\n"
            );
            let mut errors = Vec::new();
            validate_markdown_doc(
                Path::new("."),
                Path::new("README.md"),
                "README.md",
                &doc,
                "0.0.1",
                &mut errors,
            );
            assert!(
                errors
                    .iter()
                    .any(|error| error.contains("sarvex@tantrh.com"))
            );
        }
    }

    #[test]
    fn rejects_unclosed_sync_marker() -> Result<(), String> {
        let msg = parse_messaging_yaml(SAMPLE_MSG)?;
        let input = "<!-- srx:sync:start:one_liner -->\nold\n";
        assert!(
            apply_sync_blocks(input, "0.0.1", &msg, "Apache-2.0", "`Apache-2.0`", &[]).is_err()
        );
        Ok(())
    }

    #[test]
    fn hardened_io_enforces_caps_and_bounds() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-docs-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());
        let file = dir.join("doc.md");
        assert!(write_atomic_nofollow(&file, b"hello world").is_ok());
        assert_eq!(
            read_regular_utf8_capped(&file, 64).as_deref(),
            Ok("hello world")
        );
        assert!(read_regular_utf8_capped(&file, 4).is_err());

        let extra = dir.join("b.md");
        assert!(write_atomic_nofollow(&extra, b"ok").is_ok());
        assert!(read_dir_bounded(&dir, "tmp/", 1).is_err());
        assert_eq!(read_dir_bounded(&dir, "tmp/", 4).map(|v| v.len()), Ok(2));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("link.md");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_utf8_capped(&link, 64).is_err());
            assert!(write_atomic_nofollow(&link, b"nope").is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_shulni_mit_drift_without_flagging_peers() {
        assert!(has_shulni_table_mit_drift(
            "| **Shulni (`sn`)** | `256 KiB` MCU | 3-Stratum | `MIT` | **First-Party** |"
        ));
        assert!(!has_shulni_table_mit_drift(
            "| **Shulni (`sn`)** | `256 KiB` MCU | 3-Stratum | `Apache-2.0` | **First-Party** |"
        ));
        assert!(!has_shulni_table_mit_drift(
            "| **Blood** | `LLVM` | Value | `MIT` | `Interop` |"
        ));
        for phrase in [
            "under clean `MIT`.",
            "Shulni stays `MIT`",
            "under the `MIT` license",
            "zero-dep `MIT` Rust",
        ] {
            assert!(
                BANNED_LICENSE_DRIFT_APACHE
                    .iter()
                    .any(|b| phrase.contains(b)),
                "Missing drift phrase check for: {phrase}"
            );
        }
    }

    #[test]
    fn sovereignty_guards_reject_retired_key_bare_codeowners_and_mit_manifests() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-sov-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join(".srx")).is_ok());
        assert!(fs::create_dir_all(dir.join(".github")).is_ok());
        assert!(fs::create_dir_all(dir.join("crates/sn-base")).is_ok());
        assert!(fs::create_dir_all(dir.join("crates/sn-demo")).is_ok());
        assert!(fs::create_dir_all(dir.join("stdlib/sn-base")).is_ok());
        assert!(fs::create_dir_all(dir.join("fuzz")).is_ok());
        assert!(fs::write(dir.join("rust-toolchain.toml"), "x").is_ok());
        assert!(fs::write(dir.join("rustfmt.toml"), "x").is_ok());
        assert!(fs::write(dir.join("about.toml"), "x").is_ok());
        assert!(fs::write(dir.join(".srx/ste-glossary.toml"), "x").is_ok());
        assert!(
            fs::write(
                dir.join(".srx/allowed_signers"),
                "sarvex@sharbh namespaces=\"file,git\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFT4YLf2P+HKJipB0rJGdey15CWgiO5mDYHEycHkpEXP\n"
            )
            .is_ok()
        );
        let mut errs = Vec::new();
        check_root_configs(&dir, &mut errs);
        assert!(errs.iter().any(|e| e.contains("retired CI signing key")));

        assert!(fs::write(dir.join(".github/CODEOWNERS"), "* @sarvex\n").is_ok());
        assert!(fs::write(dir.join("REUSE.toml"), "path = [\"**\"]\n").is_ok());
        assert!(
            fs::write(
                dir.join("crates/sn-base/Cargo.toml"),
                "[package]\nname = \"sn-base\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("crates/sn-demo/Cargo.toml"),
                "[package]\nname = \"sn-demo\"\nlicense = \"MIT\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("fuzz/Cargo.toml"),
                "[package]\nname = \"sn-fuzz\"\nlicense = \"MIT\"\n"
            )
            .is_ok()
        );
        let mut errs = Vec::new();
        check_sovereignty_guards(&dir, &mut errs);
        assert!(errs.iter().any(|e| e.contains("CODEOWNERS missing")));
        assert!(errs.iter().any(|e| e.contains("bare '**'")));
        assert!(errs.iter().any(|e| e.contains("crates/sn-base/Cargo.toml")));
        assert!(errs.iter().any(|e| e.contains("crates/sn-demo/Cargo.toml")));
        assert!(errs.iter().any(|e| e.contains("fuzz/Cargo.toml")));
        assert!(errs.iter().any(|e| e.contains("stdlib/sn-base/sn.toml")));

        assert!(
            fs::write(
                dir.join("stdlib/sn-base/sn.toml"),
                "[package]\nname = \"sn_base\"\nversion = \"0.2.0\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        let mut errs_wrong = Vec::new();
        check_sovereignty_guards(&dir, &mut errs_wrong);
        assert!(
            errs_wrong
                .iter()
                .any(|e| e.contains("stdlib/sn-base/sn.toml"))
        );
        assert!(
            fs::write(
                dir.join("stdlib/sn-base/sn.toml"),
                "[package]\nname = \"sn_base\"\nversion = \"0.2.0\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n"
            )
            .is_ok()
        );

        assert!(
            fs::write(
                dir.join(".github/CODEOWNERS"),
                "/LICENSE @sarvex\n/NOTICE @sarvex\n/DCO @sarvex\n/TRADEMARKS.md @sarvex\n/REUSE.toml @sarvex\n/Cargo.lock @sarvex\n/deny.toml @sarvex\n/.srx/ratchet.toml @sarvex\n/.srx/allowed_signers @sarvex\n/.github/workflows/ @sarvex\n* @sarvex\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("REUSE.toml"),
                "path = [\"crates/sn-base/**\", \"crates/sn-demo/**\", \"stdlib/sn-base/**\"]\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("crates/sn-base/Cargo.toml"),
                "[package]\nname = \"sn-base\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("crates/sn-demo/Cargo.toml"),
                "[package]\nname = \"sn-demo\"\nlicense.workspace = true\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("fuzz/Cargo.toml"),
                "[package]\nname = \"sn-fuzz\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        let mut errs = Vec::new();
        check_sovereignty_guards(&dir, &mut errs);
        assert!(errs.is_empty(), "expected clean guards, got {errs:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sovereignty_guards_support_post_retirement_and_canonical_sn_dirs() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-sov-retire-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join(".github")).is_ok());
        assert!(fs::create_dir_all(dir.join("stdlib/sn-base")).is_ok());
        assert!(fs::create_dir_all(dir.join("tools/sn-verify")).is_ok());
        assert!(fs::create_dir_all(dir.join("compiler/srx-sn")).is_ok());
        assert!(
            fs::write(
                dir.join(".github/CODEOWNERS"),
                "/LICENSE @sarvex\n/NOTICE @sarvex\n/DCO @sarvex\n/TRADEMARKS.md @sarvex\n/REUSE.toml @sarvex\n/Cargo.lock @sarvex\n/deny.toml @sarvex\n/.srx/ratchet.toml @sarvex\n/.srx/allowed_signers @sarvex\n/.github/workflows/ @sarvex\n* @sarvex\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("stdlib/sn-base/sn.toml"),
                "[package]\nname = \"sn_base\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("tools/sn-verify/sn.toml"),
                "[package]\nname = \"sn_verify\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("compiler/srx-sn/sn.toml"),
                "[package]\nname = \"srx_sn_compiler\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        assert!(fs::write(dir.join("REUSE.toml"), "path = [\"stdlib/sn-base/**\"]\n").is_ok());
        let mut missing_errs = Vec::new();
        check_sovereignty_guards(&dir, &mut missing_errs);
        assert!(missing_errs.iter().any(|e| e.contains("\"tools/**\"")));
        assert!(missing_errs.iter().any(|e| e.contains("\"compiler/**\"")));
        assert!(!missing_errs.iter().any(|e| e.contains("crates/sn-base/**")));

        assert!(
            fs::write(
                dir.join("REUSE.toml"),
                "path = [\"stdlib/sn-base/**\", \"tools/**\", \"compiler/**\"]\n"
            )
            .is_ok()
        );
        let mut clean_errs = Vec::new();
        check_sovereignty_guards(&dir, &mut clean_errs);
        assert!(
            clean_errs.is_empty(),
            "expected clean guards, got {clean_errs:?}"
        );

        assert!(
            fs::write(
                dir.join("tools/sn-verify/sn.toml"),
                "[package]\nname = \"sn_verify\"\nlicense = \"MIT\"\n"
            )
            .is_ok()
        );
        let mut lic_errs = Vec::new();
        check_sovereignty_guards(&dir, &mut lic_errs);
        assert!(
            lic_errs
                .iter()
                .any(|e| e.contains("tools/sn-verify/sn.toml"))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_workspace_crates_falls_back_to_stdlib_sn_base_license() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-sn-base-fb-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join("crates/sn-demo/src")).is_ok());
        assert!(fs::create_dir_all(dir.join("stdlib/sn-base")).is_ok());
        assert!(
            fs::write(
                dir.join("Cargo.toml"),
                "[workspace]\nmembers = [\"crates/sn-demo\"]\n[workspace.package]\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("crates/sn-demo/Cargo.toml"),
                "[package]\nname = \"sn-demo\"\nlicense.workspace = true\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("stdlib/sn-base/sn.toml"),
                "[package]\nname = \"sn_base\"\nversion = \"0.2.0\"\nentry = \"src/lib.sn\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n"
            )
            .is_ok()
        );
        let loaded = load_workspace_crates(&dir);
        assert!(loaded.is_ok());
        if let Ok((ws_lic, crates)) = loaded {
            assert_eq!(ws_lic, "Apache-2.0");
            let sn_base = crates.iter().find(|c| c.name == "sn-base");
            assert!(sn_base.is_some());
            if let Some(c) = sn_base {
                assert_eq!(c.license, "Apache-2.0 WITH LLVM-exception");
                assert_eq!(c.rel_path, "stdlib/sn-base");
                assert!(c.no_std);
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_workspace_crates_falls_back_to_compiler_srx_sn_post_retirement() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-srx-sn-fb-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join("crates/sn-demo/src")).is_ok());
        assert!(fs::create_dir_all(dir.join("stdlib/sn-base")).is_ok());
        assert!(fs::create_dir_all(dir.join("compiler/srx-sn")).is_ok());
        assert!(
            fs::write(
                dir.join("Cargo.toml"),
                "[workspace]\nmembers = [\"crates/sn-demo\"]\n[workspace.package]\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("crates/sn-demo/Cargo.toml"),
                "[package]\nname = \"sn-demo\"\nlicense.workspace = true\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("stdlib/sn-base/sn.toml"),
                "[package]\nname = \"sn_base\"\nversion = \"0.4.0\"\nentry = \"src/lib.sn\"\nlicense = \"Apache-2.0 WITH LLVM-exception\"\n"
            )
            .is_ok()
        );
        assert!(
            fs::write(
                dir.join("compiler/srx-sn/sn.toml"),
                "[package]\nname = \"srx_sn_compiler\"\nversion = \"0.4.0\"\nentry = \"src/main.sn\"\nlicense = \"Apache-2.0\"\n"
            )
            .is_ok()
        );
        let loaded = load_workspace_crates(&dir);
        assert!(loaded.is_ok());
        if let Ok((ws_lic, crates)) = loaded {
            assert_eq!(ws_lic, "Apache-2.0");
            assert!(
                crates
                    .iter()
                    .any(|c| c.name == "sn-base" && c.rel_path == "stdlib/sn-base" && c.no_std)
            );
            let srx = crates.iter().find(|c| c.name == "srx-sn");
            assert!(srx.is_some());
            if let Some(c) = srx {
                assert_eq!(c.rel_path, "compiler/srx-sn");
                assert_eq!(c.license, "Apache-2.0");
                assert!(!c.no_std);
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_links_block_repo_escape_and_controls_while_allowing_valid_links() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-links-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join("design")).is_ok());
        assert!(fs::write(dir.join("README.md"), "# Root\n").is_ok());
        let doc_path = dir.join("design/spec.md");
        assert!(fs::write(&doc_path, "# Spec\n").is_ok());

        let mut errs = Vec::new();
        check_relative_links(
            &dir,
            &doc_path,
            "design/spec.md",
            1,
            "See [ok](../README.md) and [bad](../../../../etc/passwd) and [bidi](../README.md\u{202E}).",
            &mut errs,
        );
        assert!(
            errs.iter().any(|e| e.contains("escapes repository root")),
            "expected escape error, got {errs:?}"
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("forbidden control or invisible characters")),
            "expected control char error, got {errs:?}"
        );
        assert!(
            !errs.iter().any(|e| e.contains("../README.md")),
            "valid link should pass, got {errs:?}"
        );

        let mut rel_errs = Vec::new();
        check_relative_links(
            Path::new("."),
            Path::new("design/spec.md"),
            "design/spec.md",
            1,
            "See [escape](../../outside.md).",
            &mut rel_errs,
        );
        assert!(
            rel_errs
                .iter()
                .any(|e| e.contains("escapes repository root")),
            "expected relative root escape error, got {rel_errs:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn docs_guards_fail_closed_on_symlinks_and_symlink_ancestors() {
        use std::os::unix::fs::symlink;
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-symlinks-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let real_srx = dir.join("real_srx");
        let real_crates = dir.join("real_crates/sn-pkg");
        let real_scripts = dir.join("real_scripts");
        let sub = dir.join("real_sub");
        assert!(fs::create_dir_all(&real_srx).is_ok());
        assert!(fs::create_dir_all(&real_crates).is_ok());
        assert!(fs::create_dir_all(&real_scripts).is_ok());
        assert!(fs::create_dir_all(&sub).is_ok());
        assert!(fs::create_dir_all(dir.join("crates")).is_ok());
        assert!(fs::write(real_srx.join("allowed_signers"), "ssh-ed25519 AAAA\n").is_ok());
        assert!(
            fs::write(
                real_crates.join("Cargo.toml"),
                "[package]\nlicense.workspace = true\n"
            )
            .is_ok()
        );
        assert!(symlink(&real_srx, dir.join(".srx")).is_ok());
        assert!(symlink(&real_crates, dir.join("crates/sn-pkg")).is_ok());
        assert!(symlink(&real_scripts, dir.join("scripts")).is_ok());
        assert!(symlink(&sub, dir.join("link_sub")).is_ok());

        assert!(read_dir_bounded(&dir.join("link_sub"), "link_sub/", 16).is_err());

        let mut cfg_errs = Vec::new();
        check_root_configs(&dir, &mut cfg_errs);
        assert!(
            cfg_errs.iter().any(|e| e.contains(".srx/allowed_signers")),
            "expected symlinked .srx error, got {cfg_errs:?}"
        );

        let mut sov_errs = Vec::new();
        check_sovereignty_guards(&dir, &mut sov_errs);
        assert!(
            sov_errs
                .iter()
                .any(|e| e.contains("crates/sn-pkg: symlinked crate directory")),
            "expected symlinked crate error, got {sov_errs:?}"
        );

        let mut ver_errs = Vec::new();
        assert!(
            fs::write(
                dir.join("Cargo.toml"),
                "[workspace.package]\nversion = \"0.1.0\"\n"
            )
            .is_ok()
        );
        assert!(check_crate_versions(&dir, "0.1.0", &mut ver_errs).is_ok());
        assert!(
            ver_errs
                .iter()
                .any(|e| e.contains("crates/sn-pkg: symlinked crate directory")),
            "expected symlinked crate version error, got {ver_errs:?}"
        );

        let mut sh_errs = Vec::new();
        assert!(check_no_shell_scripts(&dir, &mut sh_errs).is_ok());
        assert!(
            sh_errs.iter().any(|e| e.contains("scripts/")),
            "expected symlinked scripts/ error, got {sh_errs:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn relative_link_rejects_symlink_target_and_ancestor() {
        use std::os::unix::fs::symlink;
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-xtask-link-sym-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(dir.join("design")).is_ok());
        assert!(fs::create_dir_all(dir.join("real_dir")).is_ok());
        assert!(fs::write(dir.join("real_dir/file.md"), "# Real\n").is_ok());
        assert!(fs::write(dir.join("target.md"), "# Target\n").is_ok());
        assert!(symlink(dir.join("target.md"), dir.join("design/link.md")).is_ok());
        assert!(symlink(dir.join("real_dir"), dir.join("design/sym_dir")).is_ok());
        let doc_path = dir.join("design/spec.md");
        assert!(fs::write(&doc_path, "# Spec\n").is_ok());

        let mut errs = Vec::new();
        check_relative_links(
            &dir,
            &doc_path,
            "design/spec.md",
            1,
            "See [direct](link.md) and [nested](sym_dir/file.md).",
            &mut errs,
        );
        assert!(
            errs.iter().any(|e| e.contains("points to a symlink")),
            "expected direct symlink error, got {errs:?}"
        );
        assert!(
            errs.iter().any(|e| e.contains("traverses a symlink")),
            "expected symlink ancestor error, got {errs:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
