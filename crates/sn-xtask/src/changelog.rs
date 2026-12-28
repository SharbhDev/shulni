//! `CHANGELOG.d/` fragment validation and deterministic folding into `CHANGELOG.md`.

use crate::{collect_files_with_ext, read_version};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const ALLOWED_SECTIONS: &[&str] = &["Added", "Changed", "Fixed", "Removed", "Security"];
const MAX_CHANGELOG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FRAGMENT_BYTES: u64 = 512 * 1024;

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

fn is_forbidden_fragment_char(ch: char) -> bool {
    (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) || crate::is_invisible_or_bidi(ch)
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
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err(format!("path '{}' is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != fmeta.dev() || meta.ino() != fmeta.ino() {
            return Err(format!(
                "path '{}' changed during open (TOCTOU rejected)",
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
    if (buf.len() as u64) > max_bytes {
        return Err(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("invalid UTF-8 in '{}': {e}", path.display()))
}

fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !is_real_dir(parent) {
        return Err(format!(
            "parent directory '{}' must be a regular non-symlink directory",
            parent.display()
        ));
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("changelog");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{fname}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600)
                .custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "failed creating temp file '{}': {e}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "failed allocating unique temp file for '{}'",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let fmeta = file
            .metadata()
            .map_err(|e| format!("failed stating temp file '{}': {e}", tmp.display()))?;
        if !fmeta.file_type().is_file() {
            return Err(format!(
                "temp file '{}' is not a regular file",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("failed writing temp file '{}': {e}", tmp.display()))
    })();
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed replacing '{}': {e}", path.display()));
    }
    Ok(())
}

pub fn check(repo_root: &Path) -> Result<(), String> {
    let version = read_version(repo_root)?;
    let dir = repo_root.join("CHANGELOG.d");
    if !is_real_dir(&dir) {
        return Err("CHANGELOG.d must be a regular non-symlink directory.".to_owned());
    }
    let mut errors = Vec::new();

    if !is_real_file(&dir.join("README.md")) {
        errors.push("Missing CHANGELOG.d/README.md.".to_owned());
    }

    let changelog_path = repo_root.join("CHANGELOG.md");
    if !is_real_file(&changelog_path) {
        errors.push("Missing root CHANGELOG.md.".to_owned());
    } else {
        let text = read_regular_utf8_capped(&changelog_path, MAX_CHANGELOG_BYTES)
            .map_err(|e| format!("Failed reading CHANGELOG.md: {e}"))?;
        let ver_header = format!("## [{version}]");
        if !text.contains(&ver_header) && !text.contains("## [Unreleased]") {
            errors.push(format!(
                "CHANGELOG.md must contain '{ver_header}' or '## [Unreleased]'."
            ));
        }
    }

    let fragments = collect_fragments(&dir)?;
    for path in &fragments {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.md");
        if !is_valid_fragment_name(name) {
            errors.push(format!(
                "CHANGELOG.d/{name}: name must match YYYYMMDD-<slug>.md (lowercase ASCII, digits, hyphens)."
            ));
        }
        let body = read_regular_utf8_capped(path, MAX_FRAGMENT_BYTES)
            .map_err(|e| format!("Failed reading 'CHANGELOG.d/{name}': {e}"))?;
        if let Err(msg) = parse_fragment_sections(&body) {
            errors.push(format!("CHANGELOG.d/{name}: {msg}"));
        }
    }

    if !errors.is_empty() {
        return Err(format!(
            "changelog check failed with {} error(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ));
    }

    println!(
        "OK: changelog check passed ({} pending fragment(s), VERSION={version}).",
        fragments.len()
    );
    Ok(())
}

pub fn fold(repo_root: &Path) -> Result<(), String> {
    let dir = repo_root.join("CHANGELOG.d");
    if !is_real_dir(&dir) {
        return Err("CHANGELOG.d must be a regular non-symlink directory.".to_owned());
    }
    let fragments = collect_fragments(&dir)?;
    if fragments.is_empty() {
        println!("OK: changelog fold found 0 fragments (no-op).");
        return Ok(());
    }

    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &fragments {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.md");
        if !is_valid_fragment_name(name) {
            return Err(format!(
                "CHANGELOG.d/{name}: invalid fragment filename; expected YYYYMMDD-<slug>.md."
            ));
        }
        let body = read_regular_utf8_capped(path, MAX_FRAGMENT_BYTES)
            .map_err(|e| format!("Failed reading 'CHANGELOG.d/{name}': {e}"))?;
        let sections =
            parse_fragment_sections(&body).map_err(|msg| format!("CHANGELOG.d/{name}: {msg}"))?;
        for (sec, items) in sections {
            grouped.entry(sec).or_default().extend(items);
        }
    }

    let changelog_path = repo_root.join("CHANGELOG.md");
    let existing = read_regular_utf8_capped(&changelog_path, MAX_CHANGELOG_BYTES)
        .map_err(|e| format!("Failed reading CHANGELOG.md: {e}"))?;

    let mut block = String::from("## [Unreleased]\n");
    for sec in ALLOWED_SECTIONS {
        if let Some(items) = grouped.get(*sec) {
            block.push_str(&format!("\n### {sec}\n\n"));
            for item in items {
                block.push_str(item);
                block.push('\n');
            }
        }
    }
    block.push('\n');

    let updated = if existing.lines().any(|l| l.trim() == "## [Unreleased]") {
        let mut out = String::new();
        let mut inserted = false;
        for line in existing.lines() {
            out.push_str(line);
            out.push('\n');
            if !inserted && line.trim() == "## [Unreleased]" {
                out.push('\n');
                for sec in ALLOWED_SECTIONS {
                    if let Some(items) = grouped.get(*sec) {
                        out.push_str(&format!("### {sec}\n\n"));
                        for item in items {
                            out.push_str(item);
                            out.push('\n');
                        }
                        out.push('\n');
                    }
                }
                inserted = true;
            }
        }
        if !inserted {
            return Err("Failed locating '## [Unreleased]' heading in CHANGELOG.md.".to_owned());
        }
        out
    } else if let Some(pos) = existing.find("\n## [") {
        format!("{}\n{}{}", &existing[..pos], block, &existing[pos + 1..])
    } else {
        format!("{}\n\n{block}", existing.trim_end())
    };

    write_atomic_nofollow(&changelog_path, updated.as_bytes())
        .map_err(|e| format!("Failed writing CHANGELOG.md: {e}"))?;
    for path in &fragments {
        reject_symlink_or_nonfile(path)?;
        fs::remove_file(path)
            .map_err(|e| format!("Failed removing folded fragment '{}': {e}", path.display()))?;
    }
    println!(
        "OK: changelog fold merged {} fragment(s) into CHANGELOG.md.",
        fragments.len()
    );
    Ok(())
}

fn collect_fragments(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut files = collect_files_with_ext(dir, "md")?;
    files.retain(|p| p.file_name().and_then(|n| n.to_str()) != Some("README.md"));
    Ok(files)
}

fn is_valid_yyyymmdd(bytes: &[u8]) -> bool {
    if bytes.len() != 8 {
        return false;
    }
    let mut i = 0usize;
    while i < 8 {
        if !bytes[i].is_ascii_digit() {
            return false;
        }
        i += 1;
    }
    let year = (bytes[0] - b'0') as u32 * 1000
        + (bytes[1] - b'0') as u32 * 100
        + (bytes[2] - b'0') as u32 * 10
        + (bytes[3] - b'0') as u32;
    let month = (bytes[4] - b'0') as u32 * 10 + (bytes[5] - b'0') as u32;
    let day = (bytes[6] - b'0') as u32 * 10 + (bytes[7] - b'0') as u32;
    if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= max_day
}

pub fn is_valid_fragment_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".md") else {
        return false;
    };
    let bytes = stem.as_bytes();
    if bytes.len() < 10 || bytes[8] != b'-' {
        return false;
    }
    if !is_valid_yyyymmdd(&bytes[..8]) {
        return false;
    }
    let slug = &bytes[9..];
    !slug.is_empty()
        && !slug.starts_with(b"-")
        && !slug.ends_with(b"-")
        && slug
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub fn parse_fragment_sections(body: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    if body.chars().any(is_forbidden_fragment_char) {
        return Err("contains forbidden control or invisible/BiDi character.".to_owned());
    }
    if body.contains("<<<<<<<") || body.contains(">>>>>>>") || body.contains("\n=======\n") {
        return Err("contains merge conflict markers.".to_owned());
    }
    let mut current: Option<&str> = None;
    let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if line.starts_with("<<<<<<<") || line.starts_with(">>>>>>>") || trimmed == "=======" {
            return Err("contains merge conflict markers.".to_owned());
        }
        if let Some(heading) = trimmed.strip_prefix("### ") {
            let name = heading.trim();
            if let Some(&allowed) = ALLOWED_SECTIONS.iter().find(|s| **s == name) {
                current = Some(allowed);
            } else {
                return Err(format!(
                    "unsupported section '### {name}'; allowed: {}.",
                    ALLOWED_SECTIONS.join(", ")
                ));
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            if rest.trim().is_empty() {
                return Err("bullet item must not be empty.".to_owned());
            }
            let Some(sec) = current else {
                return Err("bullet line appears before a '### <Section>' heading.".to_owned());
            };
            sections
                .entry(sec.to_owned())
                .or_default()
                .push(trimmed.to_owned());
        }
    }
    if sections.is_empty() {
        return Err("missing at least one '### <Section>' with a bullet item.".to_owned());
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = env::temp_dir().join(format!(
            "sn-xtask-changelog-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(dir.join("CHANGELOG.d"));
        dir
    }

    #[test]
    fn check_and_fold_atomic_roundtrip_and_oversize_rejection() {
        let dir = temp_dir("roundtrip");
        assert!(fs::write(dir.join("VERSION"), "0.1.0\n").is_ok());
        assert!(fs::write(dir.join("CHANGELOG.md"), "# Changelog\n\n## [Unreleased]\n").is_ok());
        assert!(fs::write(dir.join("CHANGELOG.d/README.md"), "# Fragments\n").is_ok());
        let frag = dir.join("CHANGELOG.d/20261224-test-fix.md");
        assert!(fs::write(&frag, "### Fixed\n\n- Hardened changelog I/O.\n").is_ok());

        assert!(check(&dir).is_ok());
        assert!(fold(&dir).is_ok());
        assert!(!frag.exists());
        let body = fs::read_to_string(dir.join("CHANGELOG.md")).unwrap_or_default();
        assert!(body.contains("Hardened changelog I/O."));

        let oversize = "a".repeat((MAX_FRAGMENT_BYTES as usize) + 16);
        let big = dir.join("CHANGELOG.d/20261224-oversize.md");
        assert!(fs::write(&big, oversize).is_ok());
        let err = check(&dir).err().unwrap_or_default();
        assert!(err.contains("exceeds"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_changelog() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink");
        assert!(fs::write(dir.join("VERSION"), "0.1.0\n").is_ok());
        assert!(fs::write(dir.join("CHANGELOG.d/README.md"), "# Fragments\n").is_ok());
        let real = dir.join("real.md");
        assert!(fs::write(&real, "# Changelog\n\n## [Unreleased]\n").is_ok());
        assert!(symlink(&real, dir.join("CHANGELOG.md")).is_ok());

        assert!(check(&dir).is_err());
        assert!(write_atomic_nofollow(&dir.join("CHANGELOG.md"), b"new").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fold_preserves_fragments_when_unreleased_only_appears_in_prose() {
        let dir = temp_dir("prose-unreleased");
        assert!(fs::write(dir.join("VERSION"), "0.1.0\n").is_ok());
        assert!(
            fs::write(
                dir.join("CHANGELOG.md"),
                "# Changelog\n\nSee `## [Unreleased]` notes later.\n\n## [0.1.0]\n"
            )
            .is_ok()
        );
        assert!(fs::write(dir.join("CHANGELOG.d/README.md"), "# Fragments\n").is_ok());
        let frag = dir.join("CHANGELOG.d/20261227-keep-frag.md");
        assert!(fs::write(&frag, "### Fixed\n\n- Keep me safe.\n").is_ok());

        assert!(fold(&dir).is_ok());
        assert!(!frag.exists());
        let body = fs::read_to_string(dir.join("CHANGELOG.md")).unwrap_or_default();
        assert!(body.contains("Keep me safe."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_calendar_dates_and_rejects_empty_bullets_conflicts_and_bidi() {
        assert!(is_valid_fragment_name("20240229-leap-day.md"));
        assert!(!is_valid_fragment_name("20250229-bad-leap.md"));
        assert!(!is_valid_fragment_name("20261301-bad-month.md"));
        assert!(!is_valid_fragment_name("20260431-bad-day.md"));
        assert!(!is_valid_fragment_name("19991231-old-year.md"));

        assert!(parse_fragment_sections("### Fixed\n\n-   \n").is_err());
        assert!(parse_fragment_sections("### Fixed\n\n=======\n- ok.\n").is_err());
        assert!(parse_fragment_sections("### Fixed\n\n- hidden\u{202E}bidi.\n").is_err());
        assert!(parse_fragment_sections("### Fixed\n\n- sep\u{2028}char.\n").is_err());
        assert!(parse_fragment_sections("### Fixed\n\n- fill\u{3164}char.\n").is_err());
        assert!(parse_fragment_sections("### Fixed\n\n- nul\0char.\n").is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let dir = temp_dir("symdir");
            let real = dir.join("real_d");
            let _ = fs::remove_dir_all(dir.join("CHANGELOG.d"));
            let _ = fs::create_dir_all(&real);
            let _ = fs::write(dir.join("VERSION"), "0.1.0\n");
            let _ = fs::write(dir.join("CHANGELOG.md"), "## [Unreleased]\n");
            let _ = fs::write(real.join("README.md"), "# Fragments\n");
            assert!(symlink(&real, dir.join("CHANGELOG.d")).is_ok());
            assert!(check(&dir).is_err());
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
