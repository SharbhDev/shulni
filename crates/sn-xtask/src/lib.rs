//! Zero-dependency pure-Rust repository automation for Shulni (`sn` / `.sn`).

pub mod agents;
pub mod bench;
pub mod changelog;
pub mod docs;
pub mod g2;
pub mod gates;
pub mod hook;
pub mod plan;
pub mod release;
pub mod sha256;
pub mod site;
pub mod sn_diff;
pub mod verify;

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_VERSION_FILE_BYTES: u64 = 64 * 1024;
const MAX_WALK_DEPTH: usize = 64;
const MAX_WALK_ENTRIES: usize = 32_768;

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

/// Normalize a path string to POSIX forward slashes for cross-OS checks.
pub fn to_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Read the repository `VERSION` string.
pub fn read_version(repo_root: &Path) -> Result<String, String> {
    let raw = read_regular_utf8_capped(&repo_root.join("VERSION"), MAX_VERSION_FILE_BYTES)
        .map_err(|e| format!("Failed reading VERSION: {e}"))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("VERSION file is empty.".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Locate the repository root from the current directory or `CARGO_MANIFEST_DIR`.
pub fn detect_repo_root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("Failed reading cwd: {e}"))?;
    let mut cur = cwd.as_path();
    loop {
        if cur.join("VERSION").is_file() && cur.join(".srx/gates.yaml").is_file() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    if let Some(manifest) = std::env::var_os("CARGO_MANIFEST_DIR") {
        let m = PathBuf::from(manifest);
        if let Some(root) = m.parent().and_then(Path::parent)
            && root.join("VERSION").is_file()
        {
            return Ok(root.to_path_buf());
        }
    }
    Err("Could not locate Shulni repository root (missing VERSION and .srx/gates.yaml).".to_owned())
}

/// Collect files with a given extension recursively in deterministic sorted order.
pub fn collect_files_with_ext(dir: &Path, ext: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let dir_meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("Failed inspecting dir '{}': {e}", dir.display())),
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return Ok(out);
    }
    let mut visited = 0usize;
    walk_ext(dir, ext, 0, &mut visited, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_ext(
    dir: &Path,
    ext: &str,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > MAX_WALK_DEPTH {
        return Err(format!(
            "Directory recursion exceeded {MAX_WALK_DEPTH} levels at '{}'",
            dir.display()
        ));
    }
    let mut entries = Vec::new();
    for entry in
        fs::read_dir(dir).map_err(|e| format!("Failed reading dir '{}': {e}", dir.display()))?
    {
        if *visited >= MAX_WALK_ENTRIES {
            return Err(format!(
                "Directory scan exceeded {MAX_WALK_ENTRIES} entries at '{}'",
                dir.display()
            ));
        }
        *visited += 1;
        entries.push(entry.map_err(|e| format!("Failed iterating dir '{}': {e}", dir.display()))?);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Failed reading metadata '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            let name = entry.file_name();
            if name == "target" || name == ".git" || name == "drafts" {
                continue;
            }
            walk_ext(&path, ext, depth + 1, visited, out)?;
        } else if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some(ext)
        {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod lib_hardening_tests {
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
            "sn-xtask-lib-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_version_and_collect_files_enforce_caps() {
        let dir = unique_temp_dir("ok");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("VERSION"), "0.1.0\n");
        let _ = fs::write(dir.join("a.md"), "# hi\n");
        assert_eq!(read_version(&dir).ok().as_deref(), Some("0.1.0"));
        assert_eq!(collect_files_with_ext(&dir, "md").map(|v| v.len()), Ok(1));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.txt");
            let _ = fs::write(&outside, "9.9.9\n");
            let _ = fs::remove_file(dir.join("VERSION"));
            let _ = symlink(&outside, dir.join("VERSION"));
            assert!(read_version(&dir).is_err());

            let _ = symlink(&outside, dir.join("sym.md"));
            assert_eq!(collect_files_with_ext(&dir, "md").map(|v| v.len()), Ok(1));
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
