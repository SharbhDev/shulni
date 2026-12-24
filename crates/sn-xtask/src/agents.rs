//! Canonical `.agents/` rule, front-door, and hook projection across Core 6 runtimes.

use crate::collect_files_with_ext;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_AGENT_FILE_BYTES: u64 = 1024 * 1024;
const MAX_SKILLS_DIR_ENTRIES: usize = 4_096;

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0x1_0000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x2_0000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(target_os = "linux")]
    {
        0x0800
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        0
    }
}

fn reject_symlink_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(format!(
                    "directory '{}' must be a regular non-symlink directory",
                    dir.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed inspecting '{}': {e}", dir.display())),
    }
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "path '{}' must be a regular non-symlink file",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed inspecting '{}': {e}", path.display())),
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "path '{}' must be a regular non-symlink file",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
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
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8: {e}"))
}

fn write_regular_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_dir(parent)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("agent");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed creating temp file '{}': {e}", tmp.display()))?;
    let fmeta = file.metadata().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed stating temp file '{}': {e}", tmp.display())
    })?;
    if !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "temp file '{}' is not a regular file",
            tmp.display()
        ));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed writing '{}': {e}", path.display()));
    }
    drop(file);
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed replacing '{}': {e}", path.display())
    })
}

pub struct Door {
    pub slug: String,
    pub description: String,
    pub body: String,
}

pub fn render(repo_root: &Path) -> Result<(), String> {
    let files = build_projected_files(repo_root)?;
    let mut expected_rels = BTreeSet::new();
    for (rel, content) in &files {
        expected_rels.insert(rel.as_str());
        let dst = repo_root.join(rel);
        if let Some(parent) = dst.parent() {
            reject_symlink_dir(parent)?;
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating '{}': {e}", parent.display()))?;
            reject_symlink_dir(parent)?;
        }
        write_regular_atomic(&dst, content.as_bytes())
            .map_err(|e| format!("Failed writing '{rel}': {e}"))?;
    }
    remove_orphan_doors(repo_root, &expected_rels)?;
    println!(
        "OK: agents render wrote {} projected files from .agents/.",
        files.len()
    );
    Ok(())
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    if !is_real_file(&repo_root.join(".agents/rules/shulni.md")) {
        return Err("Missing canonical .agents/rules/shulni.md.".to_owned());
    }
    let files = build_projected_files(repo_root)?;
    let mut drift = Vec::new();
    let mut expected_rels = BTreeSet::new();

    for (rel, expected) in &files {
        expected_rels.insert(rel.as_str());
        let dst = repo_root.join(rel);
        if !is_real_file(&dst) {
            drift.push(format!("missing: {rel}"));
            continue;
        }
        let actual = read_regular_utf8_capped(&dst, MAX_AGENT_FILE_BYTES)
            .map_err(|e| format!("Failed reading '{rel}': {e}"))?;
        if actual != *expected {
            drift.push(format!("drift: {rel}"));
        }
    }

    for orphan in find_orphan_doors(repo_root, &expected_rels)? {
        drift.push(format!("orphan: {orphan}"));
    }

    if !drift.is_empty() {
        return Err(format!(
            "agents check failed ({} issue(s)); run `cargo xtask agents render`:\n  - {}",
            drift.len(),
            drift.join("\n  - ")
        ));
    }
    println!("OK: agents check passed ({} projected files).", files.len());
    Ok(())
}

pub fn build_projected_files(repo_root: &Path) -> Result<BTreeMap<String, String>, String> {
    let rule = read_regular_utf8_capped(
        &repo_root.join(".agents/rules/shulni.md"),
        MAX_AGENT_FILE_BYTES,
    )
    .map_err(|e| format!("Failed reading .agents/rules/shulni.md: {e}"))?;
    let doors = load_doors(repo_root)?;
    let mut out = BTreeMap::new();

    out.insert("AGENTS.md".to_owned(), rule.clone());
    out.insert("GEMINI.md".to_owned(), rule.clone());
    out.insert(".claude/rules/shulni.md".to_owned(), rule.clone());
    out.insert(
        ".cursor/rules/shulni.mdc".to_owned(),
        format!(
            "---\ndescription: Canonical Shulni workspace rules\nalwaysApply: true\n---\n\n{rule}"
        ),
    );

    let mut door_slugs = BTreeSet::new();
    for d in &doors {
        door_slugs.insert(d.slug.as_str());
        let cmd_md = format!(
            "---\ndescription: {}\n---\n\n{}\n",
            d.description,
            d.body.trim()
        );
        out.insert(format!(".claude/commands/{}.md", d.slug), cmd_md.clone());
        out.insert(format!(".cursor/commands/{}.md", d.slug), cmd_md.clone());
        out.insert(format!(".opencode/commands/{}.md", d.slug), cmd_md);

        let escaped_desc = d.description.replace('"', "\\\"");
        let escaped_body = d.body.trim().replace("\"\"\"", "'\"'\"'");
        let gemini_toml =
            format!("description = \"{escaped_desc}\"\nprompt = \"\"\"\n{escaped_body}\n\"\"\"\n");
        out.insert(format!(".gemini/commands/{}.toml", d.slug), gemini_toml);

        let skill_md = format!(
            "---\nname: {}\ndescription: {}\n---\n\n{}\n",
            d.slug,
            d.description,
            d.body.trim()
        );
        out.insert(format!(".agents/skills/{}/SKILL.md", d.slug), skill_md);
    }

    // Mirror hand-authored skills (those without a matching door slug) to `.claude/skills/`.
    let skills_root = repo_root.join(".agents/skills");
    if is_real_dir(&skills_root) {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&skills_root)
            .map_err(|e| format!("Failed reading .agents/skills/: {e}"))?
        {
            if entries.len() >= MAX_SKILLS_DIR_ENTRIES {
                return Err(format!(
                    ".agents/skills/ exceeded {MAX_SKILLS_DIR_ENTRIES} entries"
                ));
            }
            entries.push(entry.map_err(|e| format!("Failed iterating .agents/skills/: {e}"))?);
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            if !is_real_dir(&path) {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if door_slugs.contains(name.as_str()) {
                continue;
            }
            let skill_file = path.join("SKILL.md");
            if !is_real_file(&skill_file) {
                continue;
            }
            let raw = read_regular_utf8_capped(&skill_file, MAX_AGENT_FILE_BYTES)
                .map_err(|e| format!("Failed reading '.agents/skills/{name}/SKILL.md': {e}"))?;
            out.insert(format!(".claude/skills/{name}/SKILL.md"), raw);
        }
    }

    let hook_cmd = "cargo xtask hook pre-tool";
    out.insert(
        ".claude/settings.json".to_owned(),
        format!(
            "{{\n  \"hooks\": {{\n    \"PreToolUse\": [\n      {{\n        \"matcher\": \"Bash|Write|Edit\",\n        \"hooks\": [{{\"type\": \"command\", \"command\": \"{hook_cmd}\"}}]\n      }}\n    ]\n  }}\n}}\n"
        ),
    );
    out.insert(
        ".gemini/settings.json".to_owned(),
        format!(
            "{{\n  \"hooks\": {{\n    \"PreToolUse\": [\n      {{\n        \"matcher\": \"run_command|write_file|edit_file\",\n        \"hooks\": [{{\"type\": \"command\", \"command\": \"{hook_cmd}\"}}]\n      }}\n    ]\n  }}\n}}\n"
        ),
    );
    out.insert(
        ".codex/hooks.json".to_owned(),
        format!(
            "{{\n  \"hooks\": {{\n    \"PreToolUse\": [{{\"command\": \"{hook_cmd}\"}}]\n  }}\n}}\n"
        ),
    );
    out.insert(
        ".cursor/hooks.json".to_owned(),
        format!(
            "{{\n  \"version\": 1,\n  \"hooks\": {{\n    \"preToolUse\": [{{\"command\": \"{hook_cmd}\"}}]\n  }}\n}}\n"
        ),
    );

    Ok(out)
}

fn load_doors(repo_root: &Path) -> Result<Vec<Door>, String> {
    let paths = collect_files_with_ext(&repo_root.join(".agents/doors"), "md")?;
    let mut doors = Vec::new();
    for path in paths {
        let slug = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("Invalid door filename '{}'.", path.display()))?
            .to_owned();
        let raw = read_regular_utf8_capped(&path, MAX_AGENT_FILE_BYTES)
            .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        let (description, body) = parse_front_matter(&raw);
        if description.is_empty() {
            return Err(format!(
                ".agents/doors/{slug}.md: missing front-matter 'description:' field."
            ));
        }
        doors.push(Door {
            slug,
            description,
            body,
        });
    }
    doors.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(doors)
}

fn parse_front_matter(raw: &str) -> (String, String) {
    if let Some(rest) = raw.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        let fm = &rest[..end];
        let body = rest[end + 5..].to_owned();
        let mut desc = String::new();
        for line in fm.lines() {
            if let Some(v) = line.strip_prefix("description:") {
                desc = v.trim().trim_matches('"').to_owned();
            }
        }
        return (desc, body);
    }
    (String::new(), raw.to_owned())
}

fn find_orphan_doors(repo_root: &Path, expected: &BTreeSet<&str>) -> Result<Vec<String>, String> {
    let mut orphans = Vec::new();
    for (dir, ext) in [
        (".claude/commands", "md"),
        (".claude/skills", "md"),
        (".cursor/commands", "md"),
        (".opencode/commands", "md"),
        (".gemini/commands", "toml"),
    ] {
        for p in collect_files_with_ext(&repo_root.join(dir), ext)? {
            if let Ok(rel) = p.strip_prefix(repo_root) {
                let r = crate::to_posix(rel);
                if !expected.contains(r.as_str()) {
                    orphans.push(r);
                }
            }
        }
    }
    Ok(orphans)
}

fn remove_orphan_doors(repo_root: &Path, expected: &BTreeSet<&str>) -> Result<(), String> {
    for rel in find_orphan_doors(repo_root, expected)? {
        let p = repo_root.join(&rel);
        reject_symlink_or_nonfile(&p)?;
        fs::remove_file(&p).map_err(|e| format!("Failed removing orphan '{rel}': {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-xtask-agents-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn atomic_write_and_capped_read_work_and_reject_oversize() {
        let dir = unique_temp_dir("ok");
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("rule.md");
        assert!(write_regular_atomic(&p, b"# Rule\n").is_ok());
        assert_eq!(
            read_regular_utf8_capped(&p, 64).ok().as_deref(),
            Some("# Rule\n")
        );
        assert!(read_regular_utf8_capped(&p, 2).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.txt");
            let _ = fs::write(&outside, b"keep");
            let link = dir.join("link.md");
            let _ = symlink(&outside, &link);
            assert!(write_regular_atomic(&link, b"overwrite").is_err());
            assert_eq!(fs::read(&outside).ok().as_deref(), Some(&b"keep"[..]));
            assert!(read_regular_utf8_capped(&link, 64).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
