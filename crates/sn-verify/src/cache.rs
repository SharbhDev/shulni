//! Opt-in SHA-256 content-addressed provenance cache for `sn-verify`.

use srx_sn::inspect::scrub_secret_text;
use srx_sn::sha256::sha256_hex;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub const VERIFIER_VERSION: &str = "sn-verify-v1.11";
pub const VERIFIER_VERSION_V2: &str = "sn-verify-v2.8";
const MAX_CACHE_ENTRY_BYTES: u64 = 64 * 1024;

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

fn is_valid_cache_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && !key.starts_with('-')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "cache path '{}' must be a regular non-symlink file",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed inspecting '{}': {e}", path.display())),
    }
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path).ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.file_type().is_file() || fmeta.len() > max_bytes {
        return None;
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if (buf.len() as u64) > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Multi-input provenance record stored per cached function verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedVerdict {
    pub is_no_trap: bool,
    pub verdict: String,
    pub proved: usize,
    pub refuted: usize,
    pub unknown: usize,
    pub cex: String,
}

/// Computes the deterministic SHA-256 provenance cache key for `Verify Lane V1`.
pub fn provenance_key(
    source_hash: &str,
    sig_hash: &str,
    contract_hash: &str,
    body_hash: &str,
    dep_env_hash: &str,
    is_no_trap: bool,
) -> String {
    let payload = format!(
        "{VERIFIER_VERSION}\n{source_hash}\n{sig_hash}\n{contract_hash}\n{body_hash}\n{dep_env_hash}\nno_trap={is_no_trap}"
    );
    sha256_hex(payload.as_bytes())
}

/// Computes the deterministic SHA-256 provenance cache key for `Verify Lane V2`.
#[allow(clippy::too_many_arguments)]
pub fn provenance_key_v2(
    cvc5_version: &str,
    rlimit: u64,
    source_hash: &str,
    sig_hash: &str,
    contract_hash: &str,
    body_hash: &str,
    dep_env_hash: &str,
    is_no_trap: bool,
) -> String {
    let payload = format!(
        "{VERIFIER_VERSION_V2}\n{cvc5_version}\nrlimit={rlimit}\n{source_hash}\n{sig_hash}\n{contract_hash}\n{body_hash}\n{dep_env_hash}\nno_trap={is_no_trap}"
    );
    sha256_hex(payload.as_bytes())
}

pub fn load(cache_dir: &Path, key: &str) -> Option<CachedVerdict> {
    load_ext(cache_dir, key, "v1")
}

pub fn store(cache_dir: &Path, key: &str, entry: &CachedVerdict) -> Result<(), String> {
    store_ext(cache_dir, key, "v1", entry)
}

pub fn load_v2(cache_dir: &Path, key: &str) -> Option<CachedVerdict> {
    load_ext(cache_dir, key, "v2")
}

pub fn store_v2(cache_dir: &Path, key: &str, entry: &CachedVerdict) -> Result<(), String> {
    store_ext(cache_dir, key, "v2", entry)
}

fn load_ext(cache_dir: &Path, key: &str, ext: &str) -> Option<CachedVerdict> {
    if !is_valid_cache_key(key) {
        return None;
    }
    let path = cache_dir.join(format!("{key}.{ext}"));
    let text = read_regular_utf8_capped(&path, MAX_CACHE_ENTRY_BYTES)?;
    let mut is_no_trap: Option<bool> = None;
    let mut verdict: Option<String> = None;
    let mut proved = 0usize;
    let mut refuted = 0usize;
    let mut unknown = 0usize;
    let mut cex = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("no_trap=") {
            is_no_trap = match v {
                "true" => Some(true),
                "false" => Some(false),
                _ => return None,
            };
        } else if let Some(v) = line.strip_prefix("verdict=") {
            verdict = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("proved=") {
            proved = v.parse::<usize>().ok()?;
        } else if let Some(v) = line.strip_prefix("refuted=") {
            refuted = v.parse::<usize>().ok()?;
        } else if let Some(v) = line.strip_prefix("unknown=") {
            unknown = v.parse::<usize>().ok()?;
        } else if let Some(v) = line.strip_prefix("cex=") {
            cex = v.to_owned();
        }
    }
    Some(CachedVerdict {
        is_no_trap: is_no_trap?,
        verdict: verdict?,
        proved,
        refuted,
        unknown,
        cex,
    })
}

fn store_ext(cache_dir: &Path, key: &str, ext: &str, entry: &CachedVerdict) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if !is_valid_cache_key(key) {
        return Err(format!("invalid cache key '{key}'"));
    }
    if let Ok(meta) = fs::symlink_metadata(cache_dir)
        && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
    {
        return Err(format!(
            "cache dir '{}' must be a regular non-symlink directory",
            cache_dir.display()
        ));
    }
    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed creating cache dir '{}': {e}", cache_dir.display()))?;
    let safe_cex = scrub_secret_text(&entry.cex).replace(['\n', '\r'], " ");
    let body = format!(
        "no_trap={}\nverdict={}\nproved={}\nrefuted={}\nunknown={}\ncex={safe_cex}\n",
        entry.is_no_trap, entry.verdict, entry.proved, entry.refuted, entry.unknown
    );
    let dst = cache_dir.join(format!("{key}.{ext}"));
    reject_symlink_or_nonfile(&dst)?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = cache_dir.join(format!(".{key}.{ext}.tmp.{}.{seq}", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed creating cache temp file: {e}"))?;
    if let Err(e) = file
        .write_all(body.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed writing cache temp file: {e}"));
    }
    drop(file);
    if let Err(e) = reject_symlink_or_nonfile(&dst) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, &dst) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed renaming cache file: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod hardening_tests {
    use super::*;

    #[test]
    fn cache_rejects_traversal_keys_oversize_and_symlinks() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-verify-cache-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let sample = CachedVerdict {
            is_no_trap: true,
            verdict: "proved".to_owned(),
            proved: 1,
            refuted: 0,
            unknown: 0,
            cex: String::new(),
        };
        assert!(store(&dir, "../escape", &sample).is_err());
        assert_eq!(load(&dir, "../escape"), None);

        let key = "0123456789abcdef";
        assert!(store(&dir, key, &sample).is_ok());
        assert_eq!(load(&dir, key), Some(sample.clone()));

        let big = "a".repeat((MAX_CACHE_ENTRY_BYTES as usize) + 32);
        assert!(fs::write(dir.join(format!("{key}.v1")), big).is_ok());
        assert_eq!(load(&dir, key), None);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real = dir.join("real.v1");
            assert!(fs::write(&real, "no_trap=true\nverdict=proved\n").is_ok());
            let link_key = "fedcba9876543210";
            assert!(symlink(&real, dir.join(format!("{link_key}.v1"))).is_ok());
            assert_eq!(load(&dir, link_key), None);
            assert!(store(&dir, link_key, &sample).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
