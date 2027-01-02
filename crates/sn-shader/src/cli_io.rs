//! Hardened no-symlink file I/O helpers for `sn-shader` CLI.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sn_shader::pack::{decode_hex_32, decode_hex_64, zeroize_bytes_safe};
use sn_shader::scrub::scrub_terminal_text;

const MAX_STDERR_SANITIZE_BYTES: usize = 8 * 1024;
const MAX_SEED_FILE_BYTES: usize = 128;
const MAX_SIG_FILE_BYTES: usize = 256;

/// Distinguishes filesystem/IO errors (exit 1) from signature format errors (exit 2).
pub(crate) enum SigReadError {
    Io(String),
    Format(String),
}

pub(crate) fn sanitize_stderr(raw: &str) -> String {
    scrub_terminal_text(raw, MAX_STDERR_SANITIZE_BYTES)
}

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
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

#[cfg(unix)]
const fn unix_o_nofollow() -> i32 {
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
        compile_error!("unsupported unix target: add fcntl.h O_NOFOLLOW value")
    }
}

#[cfg(unix)]
const fn unix_o_nonblock() -> i32 {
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
        compile_error!("unsupported unix target: add fcntl.h O_NONBLOCK value")
    }
}

#[cfg(unix)]
fn current_unix_uid() -> Result<u32, String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let Ok(meta) = fs::metadata("/proc/self") {
            return Ok(meta.uid());
        }
    }
    let out = std::process::Command::new("/usr/bin/id")
        .env_clear()
        .arg("-u")
        .output()
        .map_err(|err| format!("failed to determine current uid: {err}"))?;
    if !out.status.success() {
        return Err("failed to determine current uid via /usr/bin/id".to_owned());
    }
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| "current uid output is not valid UTF-8".to_owned())?
        .trim_end_matches(['\r', '\n']);
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid uid format from /usr/bin/id".to_owned());
    }
    text.parse::<u32>()
        .map_err(|_| "uid overflow from /usr/bin/id".to_owned())
}

fn reject_symlink_ancestors(parent: &Path, display: &str, kind: &str) -> Result<(), String> {
    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component);
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let meta = match fs::symlink_metadata(&current) {
            Ok(m) => m,
            Err(err) => {
                return Err(format!(
                    "failed to inspect parent path for '{display}': {}",
                    sanitize_stderr(&err.to_string())
                ));
            }
        };
        if is_symlink_or_reparse(&meta) {
            if !is_macos_system_root_symlink(&current) {
                return Err(format!("refusing symlink ancestor in {kind} '{display}'"));
            }
        } else if !meta.file_type().is_dir() {
            return Err(format!(
                "{kind} parent ancestor is not a directory for '{display}'"
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_macos_system_root_symlink(path: &Path) -> bool {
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
fn is_macos_system_root_symlink(_path: &Path) -> bool {
    false
}

fn open_regular_no_symlink(
    path: &Path,
    kind: &str,
    require_private_0600: bool,
) -> Result<fs::File, String> {
    if path.as_os_str().is_empty() {
        return Err(format!("{kind} must not be empty"));
    }
    let display = sanitize_stderr(&path.display().to_string());
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    reject_symlink_ancestors(parent, &display, kind)?;

    let pre_meta = fs::symlink_metadata(path).map_err(|err| {
        format!(
            "failed to inspect {kind} '{display}': {}",
            sanitize_stderr(&err.to_string())
        )
    })?;
    if is_symlink_or_reparse(&pre_meta) {
        return Err(format!("refusing symlink {kind} '{display}'"));
    }
    if !pre_meta.file_type().is_file() {
        return Err(format!("refusing non-regular {kind} '{display}'"));
    }

    #[cfg(unix)]
    let expected_uid = if require_private_0600 {
        Some(current_unix_uid()?)
    } else {
        None
    };

    #[cfg(unix)]
    check_unix_meta(&pre_meta, &display, kind, expected_uid)?;

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).map_err(|err| {
        format!(
            "failed to open {kind} '{display}': {}",
            sanitize_stderr(&err.to_string())
        )
    })?;

    let post_meta = file.metadata().map_err(|err| {
        format!(
            "failed to stat opened {kind} '{display}': {}",
            sanitize_stderr(&err.to_string())
        )
    })?;
    if is_symlink_or_reparse(&post_meta) || !post_meta.file_type().is_file() {
        return Err(format!("refusing non-regular {kind} '{display}'"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if pre_meta.dev() != post_meta.dev() || pre_meta.ino() != post_meta.ino() {
            return Err(format!("{kind} '{display}' changed while opening"));
        }
        check_unix_meta(&post_meta, &display, kind, expected_uid)?;
    }
    #[cfg(not(unix))]
    let _ = require_private_0600;

    Ok(file)
}

#[cfg(unix)]
fn check_unix_meta(
    meta: &fs::Metadata,
    display: &str,
    kind: &str,
    expected_uid: Option<u32>,
) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    if let Some(uid) = expected_uid {
        let raw_mode = meta.mode() & 0o7777;
        if raw_mode & 0o7177 != 0 {
            return Err(format!(
                "refusing {kind} '{display}': permissions {raw_mode:04o} are not private (require 0600 or 0400)"
            ));
        }
        if meta.nlink() != 1 {
            return Err(format!(
                "refusing {kind} '{display}': hardlink count {} != 1",
                meta.nlink()
            ));
        }
        if meta.uid() != uid {
            return Err(format!("refusing {kind} '{display}': owner uid mismatch"));
        }
    }
    Ok(())
}

/// Reads a 32-byte raw or 64-char lowercase hex Ed25519 seed from a strict `0600` regular file.
pub(crate) fn read_seed_file_strict(path: &Path) -> Result<[u8; 32], String> {
    let file = open_regular_no_symlink(path, "signing key file", true)?;
    let mut raw = Vec::with_capacity(MAX_SEED_FILE_BYTES + 1);
    let read_res = file
        .take((MAX_SEED_FILE_BYTES + 1) as u64)
        .read_to_end(&mut raw);
    if let Err(err) = read_res {
        zeroize_bytes_safe(&mut raw);
        return Err(format!(
            "failed to read signing key file: {}",
            sanitize_stderr(&err.to_string())
        ));
    }
    if raw.len() > MAX_SEED_FILE_BYTES {
        zeroize_bytes_safe(&mut raw);
        return Err(format!(
            "signing key file exceeds {MAX_SEED_FILE_BYTES} bytes"
        ));
    }

    let decoded = if raw.len() == 32 {
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&raw);
        Ok(seed)
    } else if let Ok(text) = std::str::from_utf8(&raw) {
        let trimmed = strip_single_newline(text);
        decode_hex_32(trimmed).map_err(|_| {
            "signing key file must contain 32 raw bytes or 64 lowercase hex chars".to_owned()
        })
    } else {
        Err("signing key file must contain 32 raw bytes or 64 lowercase hex chars".to_owned())
    };
    zeroize_bytes_safe(&mut raw);
    match decoded {
        Ok(seed) if seed.iter().all(|&b| b == 0) => {
            Err("signing key file must not be all zeros".to_owned())
        }
        other => other,
    }
}

/// Reads a detached 128-char lowercase hex Ed25519 signature (`<= 256 B`) without symlinks.
pub(crate) fn read_sig_file_strict(path: &Path) -> Result<[u8; 64], SigReadError> {
    let file = open_regular_no_symlink(path, "signature file", false).map_err(SigReadError::Io)?;
    let mut raw = Vec::with_capacity(MAX_SIG_FILE_BYTES + 1);
    file.take((MAX_SIG_FILE_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|err| {
            SigReadError::Io(format!(
                "failed to read signature file: {}",
                sanitize_stderr(&err.to_string())
            ))
        })?;
    if raw.len() > MAX_SIG_FILE_BYTES {
        return Err(SigReadError::Format(format!(
            "signature file exceeds {MAX_SIG_FILE_BYTES} bytes"
        )));
    }
    let text = std::str::from_utf8(&raw)
        .map_err(|_| SigReadError::Format("signature file must be valid UTF-8".to_owned()))?;
    let trimmed = strip_single_newline(text);
    decode_hex_64(trimmed)
        .map_err(|_| SigReadError::Format("signature must be 128 lowercase hex chars".to_owned()))
}

fn strip_single_newline(text: &str) -> &str {
    if let Some(rest) = text.strip_suffix("\r\n") {
        rest
    } else if let Some(rest) = text.strip_suffix('\n') {
        rest
    } else {
        text
    }
}

fn inspect_existing_target(path: &Path, display: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) {
                return Err(format!("refusing to write symlink target '{display}'"));
            }
            if !meta.file_type().is_file() {
                return Err(format!("refusing to write non-regular target '{display}'"));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "failed to inspect output path '{display}': {}",
            sanitize_stderr(&err.to_string())
        )),
    }
}

/// Writes `bytes` atomically via a unique `0600` temp file while refusing symlinks.
pub(crate) fn write_file_atomic_no_symlink(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("output path must not be empty".to_owned());
    }
    let display = sanitize_stderr(&path.display().to_string());
    inspect_existing_target(path, &display)?;

    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    reject_symlink_ancestors(parent, &display, "output path")?;

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    let mut temp_path: Option<PathBuf> = None;
    let mut temp_file: Option<fs::File> = None;
    for attempt in 0u32..16 {
        let candidate = parent.join(format!(".sn-shader-tmp-{pid}-{nanos}-{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600)
                .custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&candidate) {
            Ok(file) => {
                temp_path = Some(candidate);
                temp_file = Some(file);
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "failed to create temp file for '{display}': {}",
                    sanitize_stderr(&err.to_string())
                ));
            }
        }
    }

    let (tmp_path, mut file) = match (temp_path, temp_file) {
        (Some(p), Some(f)) => (p, f),
        _ => {
            return Err(format!(
                "failed to allocate unique temp file for '{display}'"
            ));
        }
    };

    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(err) => {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "failed to inspect temp file for '{display}': {}",
                sanitize_stderr(&err.to_string())
            ));
        }
    };
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("refusing non-regular temp file for '{display}'"));
    }

    let write_res = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to write temp file for '{display}': {}",
            sanitize_stderr(&err.to_string())
        ));
    }

    if let Err(err) = inspect_existing_target(path, &display) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to rename temp file to '{display}': {}",
            sanitize_stderr(&err.to_string())
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut dir_opts = OpenOptions::new();
        dir_opts.read(true);
        if !is_macos_system_root_symlink(parent) {
            dir_opts.custom_flags(unix_o_nofollow());
        }
        let dir = dir_opts.open(parent).map_err(|err| {
            format!(
                "failed to open parent directory for '{display}': {}",
                sanitize_stderr(&err.to_string())
            )
        })?;
        let dmeta = dir.metadata().map_err(|err| {
            format!(
                "failed to inspect parent directory for '{display}': {}",
                sanitize_stderr(&err.to_string())
            )
        })?;
        if is_symlink_or_reparse(&dmeta) || !dmeta.file_type().is_dir() {
            return Err(format!(
                "output parent directory is not a regular directory for '{display}'"
            ));
        }
        dir.sync_all().map_err(|err| {
            format!(
                "failed to fsync parent directory for '{display}': {}",
                sanitize_stderr(&err.to_string())
            )
        })?;
    }
    Ok(())
}

/// Removes `path` only when it is a regular non-symlink file (best-effort rollback).
pub(crate) fn remove_regular_if_not_symlink(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path)
        && !is_symlink_or_reparse(&meta)
        && meta.file_type().is_file()
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_dir_and_symlink() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("sn-shader-reparse-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("reg.spk");
        let link = dir.join("link.spk");
        fs::write(&file, b"ok").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&file, &link).map_err(|e| e.to_string())?;
        let ok_dir =
            !is_symlink_or_reparse(&fs::symlink_metadata(&dir).map_err(|e| e.to_string())?);
        let ok_file =
            !is_symlink_or_reparse(&fs::symlink_metadata(&file).map_err(|e| e.to_string())?);
        let ok_link =
            is_symlink_or_reparse(&fs::symlink_metadata(&link).map_err(|e| e.to_string())?);
        let _ = fs::remove_dir_all(&dir);
        assert!(ok_dir && ok_file && ok_link);
        Ok(())
    }

    #[test]
    fn write_file_atomic_no_symlink_rejects_directory_target() {
        let dir =
            std::env::temp_dir().join(format!("sn-shader-unit-dir-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());
        let err = write_file_atomic_no_symlink(&dir, b"pack");
        let _ = fs::remove_dir_all(&dir);
        assert!(matches!(err, Err(msg) if msg.contains("non-regular target")));
    }

    #[cfg(unix)]
    #[test]
    fn remove_regular_if_not_symlink_refuses_links_and_removes_files() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("sn-shader-rm-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let target = dir.join("target.spk");
        let link = dir.join("link.spk");
        fs::write(&target, b"keep").map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&target, &link).map_err(|e| e.to_string())?;

        remove_regular_if_not_symlink(&link);
        assert!(fs::symlink_metadata(&link).is_ok());
        assert_eq!(fs::read(&target).map_err(|e| e.to_string())?, b"keep");

        remove_regular_if_not_symlink(&target);
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
