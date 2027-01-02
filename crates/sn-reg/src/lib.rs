//! `sn-reg` — zero-dependency pure-Rust `SHA-256` content-addressed package registry
//! for Shulni (`.sn`) packages (`SN-FF-032`).

pub mod bundle;
pub mod pkg_local;
pub mod profile;
pub mod resolver;
pub mod scrub;
pub mod sha256;
pub mod srx_cli;
pub mod store;

pub use profile::TargetProfile;

pub use bundle::{
    BundleFile, BundleSummary, PackedBundle, pack_package, validate_safe_rel_path,
    verify_and_unpack_bundle,
};
pub use resolver::{
    DepotEntry, DepotManifest, resolve_closure, verify_depot, verify_depot_strict,
    verify_depot_with_strict_caps,
};
pub use store::{AuditReport, RegistryEntry, RegistryStore};

use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(crate) fn next_temp_seq() -> u64 {
    TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub(crate) const fn is_disallowed_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// Returns true if `s` contains any Unicode control or disallowed invisible character.
pub fn has_control_or_invisible(s: &str) -> bool {
    s.chars()
        .any(|ch| ch.is_control() || is_disallowed_invisible(ch))
}

pub(crate) fn has_disallowed_doc_char(s: &str) -> bool {
    s.chars().any(|ch| {
        (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) || is_disallowed_invisible(ch)
    })
}

const MAX_ERROR_TOKEN_BYTES: usize = 128;

pub(crate) fn sanitize_err_token(raw: &str) -> String {
    scrub::sanitize_error_output(raw, MAX_ERROR_TOKEN_BYTES)
}

pub(crate) fn parse_strict_unsigned_u32(field: &str, raw: &str) -> Result<u32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.bytes().all(|b| b.is_ascii_digit())
        || (trimmed.len() > 1 && trimmed.starts_with('0'))
    {
        let safe = sanitize_err_token(trimmed);
        return Err(format!("Invalid unsigned integer '{safe}' for '{field}'."));
    }
    trimmed.parse::<u32>().map_err(|e| {
        let safe = sanitize_err_token(trimmed);
        format!("Invalid unsigned integer '{safe}' for '{field}': {e}")
    })
}

pub(crate) fn parse_strict_unsigned_usize(field: &str, raw: &str) -> Result<usize, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.bytes().all(|b| b.is_ascii_digit())
        || (trimmed.len() > 1 && trimmed.starts_with('0'))
    {
        let safe = sanitize_err_token(trimmed);
        return Err(format!("Invalid unsigned integer '{safe}' for '{field}'."));
    }
    trimmed.parse::<usize>().map_err(|e| {
        let safe = sanitize_err_token(trimmed);
        format!("Invalid unsigned integer '{safe}' for '{field}': {e}")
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

pub(crate) fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(crate) fn reject_symlink_dir(dir: &Path) -> Result<(), String> {
    if is_system_root_symlink(dir) {
        let meta =
            fs::metadata(dir).map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
        if !meta.file_type().is_dir() {
            return Err(format!(
                "Refusing to use symlink or non-directory '{}'.",
                dir.display()
            ));
        }
    } else {
        let meta = fs::symlink_metadata(dir)
            .map_err(|e| format!("Failed inspecting '{}': {e}", dir.display()))?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            return Err(format!(
                "Refusing to use symlink or non-directory '{}'.",
                dir.display()
            ));
        }
    }
    for ancestor in dir.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() || is_system_root_symlink(ancestor) {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(ameta) => {
                if is_symlink_or_reparse(&ameta) || !ameta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to use symlink or non-directory ancestor '{}'.",
                        ancestor.display()
                    ));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Failed inspecting '{}': {e}", ancestor.display())),
        }
    }
    Ok(())
}

/// Verifies `path` (if it exists) or its nearest existing ancestor is a real non-symlink directory.
///
/// Returns `Ok(true)` if `path` already exists, or `Ok(false)` if it does not yet exist.
pub(crate) fn check_existing_ancestors_not_symlink(path: &Path) -> Result<bool, String> {
    if path.as_os_str().is_empty() {
        return Ok(false);
    }
    let mut cur = path;
    let mut target_exists = true;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_dir(cur)?;
                return Ok(target_exists);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                target_exists = false;
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => return Ok(false),
                }
            }
            Err(err) => return Err(format!("Failed inspecting '{}': {err}", cur.display())),
        }
    }
}

/// Ensures `dir` exists as a real (non-symlink) directory without creating subdirectories
/// through any symlinked ancestor.
pub(crate) fn ensure_safe_dir_nofollow(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                reject_symlink_dir(cur)?;
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(format!("Failed creating '{}': {err}", sub.display()));
            }
        }
        reject_symlink_dir(&sub)?;
    }
    reject_symlink_dir(dir)
}

/// Ensures `root` and every relative component in `rel_dir` exist as real (non-symlink) directories.
pub(crate) fn ensure_safe_dir_under(root: &Path, rel_dir: &Path) -> Result<(), String> {
    ensure_safe_dir_nofollow(root)?;
    let mut cur = root.to_path_buf();
    for comp in rel_dir.components() {
        let Component::Normal(seg) = comp else {
            return Err(format!(
                "Unsafe relative directory component in '{}'.",
                rel_dir.display()
            ));
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to use symlink or non-directory '{}'.",
                        cur.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                match fs::create_dir(&cur) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => {
                        return Err(format!("Failed creating '{}': {e}", cur.display()));
                    }
                }
                reject_symlink_dir(&cur)?;
            }
            Err(err) => {
                return Err(format!("Failed inspecting '{}': {err}", cur.display()));
            }
        }
    }
    Ok(())
}

/// Verifies `root` and every existing relative component in `rel_dir` are real (non-symlink) directories.
pub(crate) fn verify_existing_dir_chain(root: &Path, rel_dir: &Path) -> Result<(), String> {
    reject_symlink_dir(root)?;
    let mut cur = root.to_path_buf();
    for comp in rel_dir.components() {
        let Component::Normal(seg) = comp else {
            return Err(format!(
                "Unsafe relative directory component in '{}'.",
                rel_dir.display()
            ));
        };
        cur.push(seg);
        reject_symlink_dir(&cur)?;
    }
    Ok(())
}

/// Verifies `root` and every existing relative parent component of `rel_path` are real directories.
///
/// Stops cleanly if an intermediate directory does not exist yet.
pub(crate) fn reject_symlink_rel_parents(root: &Path, rel_path: &Path) -> Result<(), String> {
    reject_symlink_dir(root)?;
    let Some(parent) = rel_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    let mut cur = root.to_path_buf();
    for comp in parent.components() {
        let Component::Normal(seg) = comp else {
            return Err(format!(
                "Unsafe relative parent component in '{}'.",
                rel_path.display()
            ));
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                    return Err(format!(
                        "Refusing to use symlink or non-directory '{}'.",
                        cur.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("Failed inspecting '{}': {err}", cur.display())),
        }
    }
    Ok(())
}

pub(crate) fn read_regular_file_capped(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_dir(parent)?;
    }
    let pre = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if is_symlink_or_reparse(&pre) || !pre.file_type().is_file() {
        return Err(format!(
            "Refusing to read symlink or non-regular file '{}'.",
            path.display()
        ));
    }
    if pre.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            pre.len()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let post = file
        .metadata()
        .map_err(|e| format!("Failed stating '{}': {e}", path.display()))?;
    if is_symlink_or_reparse(&post) || !post.file_type().is_file() {
        return Err(format!(
            "Opened descriptor '{}' is not a regular file.",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return Err(format!(
                "File '{}' changed identity while opening.",
                path.display()
            ));
        }
    }
    if post.len() > max_bytes as u64 {
        return Err(format!(
            "File '{}' exceeds {max_bytes} byte cap ({} bytes).",
            path.display(),
            post.len()
        ));
    }
    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity((post.len() as usize).min(max_bytes));
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "File '{}' exceeded {max_bytes} byte cap while reading.",
            path.display()
        ));
    }
    Ok(buf)
}

pub(crate) fn check_target_not_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(format!(
                    "Refusing to overwrite symlink or non-regular path '{}'.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Failed inspecting '{}': {err}", path.display())),
    }
}

pub(crate) fn write_atomic_nofollow(
    path: &Path,
    bytes: &[u8],
    fallback_base: &str,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_safe_dir_nofollow(parent)?;
    }
    check_target_not_symlink(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback_base);
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{base}.tmp.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&tmp) {
            Ok(file) => {
                opened = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Failed creating temp file '{}': {err}",
                    tmp.display()
                ));
            }
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(format!(
            "Failed allocating unique temp file for '{}'.",
            path.display()
        ));
    };
    let write_res = (|| -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("Failed stating temp file '{}': {e}", tmp.display()))?;
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            return Err(format!(
                "Temp file '{}' is not a regular file.",
                tmp.display()
            ));
        }
        file.write_all(bytes)
            .map_err(|e| format!("Failed writing '{}': {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing '{}': {e}", tmp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = reject_symlink_dir(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = check_target_not_symlink(path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Failed committing '{}' -> '{}': {err}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

#[cfg(unix)]
pub(crate) const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

#[cfg(all(test, unix))]
mod symlink_tests {
    use super::*;

    #[test]
    fn reject_symlink_helpers_block_symlinked_ancestors_and_parents() -> Result<(), String> {
        use std::os::unix::fs::symlink;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-reg-sym-{}-{nanos}-{}",
            std::process::id(),
            next_temp_seq()
        ));
        let real = dir.join("real");
        fs::create_dir_all(&real).map_err(|e| e.to_string())?;
        let real_file = real.join("f.txt");
        fs::write(&real_file, b"ok").map_err(|e| e.to_string())?;
        let link = dir.join("link");
        symlink(&real, &link).map_err(|e| e.to_string())?;

        assert!(reject_symlink_dir(&link).is_err());
        assert!(reject_symlink_dir(&link.join("nested")).is_err());
        assert!(ensure_safe_dir_nofollow(&link.join("new_sub")).is_err());
        assert!(read_regular_file_capped(&link.join("f.txt"), 64).is_err());
        assert!(reject_symlink_rel_parents(&dir, Path::new("link/f.txt")).is_err());
        assert!(reject_symlink_rel_parents(&dir, Path::new("missing/nested/f.txt")).is_ok());
        assert!(write_atomic_nofollow(&real.join("atomic.txt"), b"ok", "atomic").is_ok());
        assert!(write_atomic_nofollow(&link.join("atomic.txt"), b"bad", "atomic").is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_strict_unsigned_accepts_canonical_and_rejects_leading_zeros() -> Result<(), String> {
        assert_eq!(parse_strict_unsigned_u32("f", "0")?, 0);
        assert_eq!(parse_strict_unsigned_u32("f", "1")?, 1);
        assert_eq!(parse_strict_unsigned_u32("f", "42")?, 42);
        assert_eq!(parse_strict_unsigned_usize("f", "0")?, 0);
        assert_eq!(parse_strict_unsigned_usize("f", "1")?, 1);
        assert_eq!(parse_strict_unsigned_usize("f", "42")?, 42);

        for bad in ["", "00", "01", "+1", "-1"] {
            assert!(
                parse_strict_unsigned_u32("f", bad).is_err(),
                "expected u32 rejection for {bad:?}"
            );
            assert!(
                parse_strict_unsigned_usize("f", bad).is_err(),
                "expected usize rejection for {bad:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn parse_strict_unsigned_scrubs_secrets_escapes_and_bounds_tokens() {
        let err_u32 = parse_strict_unsigned_u32("file_count", "\x1b[31mSRX-PQC-SK1:u32_canary")
            .err()
            .unwrap_or_default();
        assert!(err_u32.contains("[REDACTED:K-INV-12]"), "err={err_u32:?}");
        assert!(!err_u32.contains("u32_canary"), "leaked: {err_u32:?}");
        assert!(!err_u32.contains('\x1b'), "escape leaked: {err_u32:?}");

        let err_usize = parse_strict_unsigned_usize("len", "\u{009B}31mghp_usize_canary")
            .err()
            .unwrap_or_default();
        assert!(
            err_usize.contains("[REDACTED:K-INV-12]"),
            "err={err_usize:?}"
        );
        assert!(!err_usize.contains("usize_canary"), "leaked: {err_usize:?}");
        assert!(
            !err_usize.contains('\u{009B}'),
            "escape leaked: {err_usize:?}"
        );

        let long_bad = "x".repeat(512);
        let err_long = parse_strict_unsigned_u32("file_count", &long_bad)
            .err()
            .unwrap_or_default();
        assert!(
            err_long.len() <= 200,
            "unbounded error: len={}",
            err_long.len()
        );
    }
}
