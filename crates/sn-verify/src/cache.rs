//! Opt-in SHA-256 content-addressed provenance cache for `sn-verify`.

use crate::scrub::scrub_and_strip_terminal_escapes;
use crate::sha256::sha256_hex;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

const MAX_CACHE_BYTES: u64 = 16 * 1024;

pub const VERIFIER_VERSION: &str = "sn-verify-v1.49";
pub const VERIFIER_VERSION_V2: &str = "sn-verify-v2.46";

fn sanitize_cex(raw: &str) -> String {
    scrub_and_strip_terminal_escapes(raw).replace(['\n', '\r', '\t'], " ")
}

fn is_valid_cache_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_valid_verdict(v: &str) -> bool {
    matches!(v, "proved" | "refuted" | "unknown" | "unsupported")
}

fn is_consistent_cached_verdict(entry: &CachedVerdict) -> bool {
    if !is_valid_verdict(&entry.verdict) {
        return false;
    }
    if entry.vacuous {
        return entry.verdict == "unknown" && entry.proved == 0 && entry.refuted == 0;
    }
    match entry.verdict.as_str() {
        "proved" => entry.refuted == 0 && entry.unknown == 0,
        "refuted" => entry.refuted > 0,
        "unknown" => entry.refuted == 0 && entry.unknown > 0,
        "unsupported" => entry.proved == 0 && entry.refuted == 0 && entry.unknown == 0,
        _ => false,
    }
}

fn parse_strict_unsigned_usize(val: &str) -> Option<usize> {
    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    val.parse::<usize>().ok()
}

/// Multi-input provenance record stored per cached function verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedVerdict {
    pub is_no_trap: bool,
    pub verdict: String,
    pub proved: usize,
    pub refuted: usize,
    pub unknown: usize,
    pub vacuous: bool,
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
    crate::check_safe_ancestors_nofollow(cache_dir, "cache directory").ok()?;
    let dir_meta = fs::symlink_metadata(cache_dir).ok()?;
    if crate::is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return None;
    }
    let path = cache_dir.join(format!("{key}.{ext}"));
    let pre = fs::symlink_metadata(&path).ok()?;
    if crate::is_symlink_or_reparse(&pre) || !pre.is_file() || pre.len() > MAX_CACHE_BYTES {
        return None;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(crate::unix_o_nofollow() | crate::unix_o_nonblock());
    }
    let file = opts.open(&path).ok()?;
    let post = file.metadata().ok()?;
    if crate::is_symlink_or_reparse(&post)
        || !post.file_type().is_file()
        || post.len() > MAX_CACHE_BYTES
    {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if pre.dev() != post.dev() || pre.ino() != post.ino() {
            return None;
        }
    }
    let mut buf = Vec::new();
    file.take(MAX_CACHE_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if (buf.len() as u64) > MAX_CACHE_BYTES {
        return None;
    }
    let text = String::from_utf8(buf).ok()?;
    let mut is_no_trap: Option<bool> = None;
    let mut verdict: Option<String> = None;
    let mut proved: Option<usize> = None;
    let mut refuted: Option<usize> = None;
    let mut unknown: Option<usize> = None;
    let mut vacuous = false;
    let mut cex = String::new();
    let mut seen_keys = BTreeSet::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let (field, val) = line.split_once('=')?;
        if !seen_keys.insert(field) {
            return None;
        }
        match field {
            "no_trap" => {
                is_no_trap = match val {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => return None,
                };
            }
            "verdict" => {
                if !is_valid_verdict(val) {
                    return None;
                }
                verdict = Some(val.to_owned());
            }
            "proved" => proved = Some(parse_strict_unsigned_usize(val)?),
            "refuted" => refuted = Some(parse_strict_unsigned_usize(val)?),
            "unknown" => unknown = Some(parse_strict_unsigned_usize(val)?),
            "vacuous" => {
                vacuous = match val {
                    "true" => true,
                    "false" => false,
                    _ => return None,
                };
            }
            "cex" => cex = sanitize_cex(val),
            _ => return None,
        }
    }
    let entry = CachedVerdict {
        is_no_trap: is_no_trap?,
        verdict: verdict?,
        proved: proved?,
        refuted: refuted?,
        unknown: unknown?,
        vacuous,
        cex,
    };
    if !is_consistent_cached_verdict(&entry) {
        return None;
    }
    Some(entry)
}

fn store_ext(cache_dir: &Path, key: &str, ext: &str, entry: &CachedVerdict) -> Result<(), String> {
    if !is_valid_cache_key(key) {
        return Err("invalid cache key".to_owned());
    }
    if !is_consistent_cached_verdict(entry) {
        return Err("invalid or inconsistent cached verdict".to_owned());
    }
    let safe_cex = sanitize_cex(&entry.cex);
    let body = format!(
        "no_trap={}\nverdict={}\nproved={}\nrefuted={}\nunknown={}\nvacuous={}\ncex={safe_cex}\n",
        entry.is_no_trap, entry.verdict, entry.proved, entry.refuted, entry.unknown, entry.vacuous
    );
    if (body.len() as u64) > MAX_CACHE_BYTES {
        return Err("cache entry exceeds 16 KiB size cap".to_owned());
    }
    crate::ensure_safe_dir_nofollow(cache_dir, "cache directory")?;
    let dst = cache_dir.join(format!("{key}.{ext}"));
    crate::write_atomic_nofollow(&dst, body.as_bytes(), "cache")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-verify-cache-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    fn sample_verdict() -> CachedVerdict {
        CachedVerdict {
            is_no_trap: true,
            verdict: "proved".to_owned(),
            proved: 3,
            refuted: 0,
            unknown: 0,
            vacuous: false,
            cex: String::new(),
        }
    }

    #[test]
    fn cache_roundtrip_and_oversized_rejection() -> Result<(), String> {
        let dir = unique_temp_dir("rt");
        let key = "a".repeat(64);
        let entry = sample_verdict();
        store(&dir, &key, &entry)?;
        let loaded = load(&dir, &key).ok_or_else(|| "expected cached verdict".to_owned())?;
        assert_eq!(loaded, entry);

        let oversized = vec![b'x'; (MAX_CACHE_BYTES as usize) + 1];
        fs::write(dir.join(format!("{key}.v1")), oversized).map_err(|e| e.to_string())?;
        assert!(load(&dir, &key).is_none());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn cache_rejects_symlink_dir_and_target_file() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let root = unique_temp_dir("sym");
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        let key = "b".repeat(64);
        let entry = sample_verdict();

        let link_dir = root.join("link_dir");
        symlink(&real_dir, &link_dir).map_err(|e| e.to_string())?;
        assert!(store(&link_dir, &key, &entry).is_err());
        assert!(load(&link_dir, &key).is_none());

        let outside = root.join("outside.v1");
        fs::write(&outside, "keep").map_err(|e| e.to_string())?;
        let link_file = real_dir.join(format!("{key}.v1"));
        symlink(&outside, &link_file).map_err(|e| e.to_string())?;
        assert!(store(&real_dir, &key, &entry).is_err());
        assert!(load(&real_dir, &key).is_none());
        assert_eq!(
            fs::read_to_string(&outside).map_err(|e| e.to_string())?,
            "keep"
        );

        let nested_via_link = link_dir.join("nested_cache");
        assert!(store(&nested_via_link, &key, &entry).is_err());
        assert!(!real_dir.join("nested_cache").exists());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn cache_rejects_invalid_verdict_store_and_duplicate_or_unknown_keys_on_load()
    -> Result<(), String> {
        let dir = unique_temp_dir("strict");
        let key = "c".repeat(64);
        let mut bad_entry = sample_verdict();
        bad_entry.verdict = "forged".to_owned();
        assert!(store(&dir, &key, &bad_entry).is_err());

        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let p = dir.join(format!("{key}.v1"));
        fs::write(
            &p,
            "no_trap=false\nverdict=refuted\nverdict=proved\nproved=1\nrefuted=0\nunknown=0\ncex=\n",
        )
        .map_err(|e| e.to_string())?;
        assert!(load(&dir, &key).is_none());

        fs::write(
            &p,
            "no_trap=false\nverdict=proved\nextra=1\nproved=1\nrefuted=0\nunknown=0\ncex=\n",
        )
        .map_err(|e| e.to_string())?;
        assert!(load(&dir, &key).is_none());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cache_strips_terminal_escapes_and_blocks_split_secrets_in_cex() -> Result<(), String> {
        let dir = unique_temp_dir("cex-scrub");
        let key = "d".repeat(64);
        let mut entry = sample_verdict();
        entry.cex = "bad \x1b[31mSRX-PQC-\u{009B}31mSK1:cache_cex_canary_1\u{202E}\tend".to_owned();
        store(&dir, &key, &entry)?;
        let loaded = load(&dir, &key).ok_or_else(|| "expected cached verdict".to_owned())?;
        assert!(loaded.cex.contains("[REDACTED:K-INV-12]"), "{}", loaded.cex);
        assert!(!loaded.cex.contains("cache_cex_canary_1"));
        assert!(!loaded.cex.contains('\x1b'));
        assert!(!loaded.cex.contains('\u{009B}'));
        assert!(!loaded.cex.contains('\u{202E}'));
        assert!(!loaded.cex.contains('\t'));

        // Tampered on-disk cache file must also be sanitized on load.
        let p = dir.join(format!("{key}.v1"));
        fs::write(
            &p,
            "no_trap=false\nverdict=refuted\nproved=0\nrefuted=1\nunknown=0\nvacuous=false\ncex=SRX-PQC-\x1b[32mSK1:tamper_cex_2\u{3164}\n",
        )
        .map_err(|e| e.to_string())?;
        let tampered = load(&dir, &key).ok_or_else(|| "expected tampered verdict".to_owned())?;
        assert!(
            tampered.cex.contains("[REDACTED:K-INV-12]"),
            "{}",
            tampered.cex
        );
        assert!(!tampered.cex.contains("tamper_cex_2"));
        assert!(!tampered.cex.contains('\x1b'));
        assert!(!tampered.cex.contains('\u{3164}'));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cache_rejects_signed_missing_counts_and_oversized_store() -> Result<(), String> {
        let dir = unique_temp_dir("counts");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let key = "e".repeat(64);
        let p = dir.join(format!("{key}.v1"));

        for bad in [
            "no_trap=false\nverdict=proved\nproved=+1\nrefuted=0\nunknown=0\ncex=\n",
            "no_trap=false\nverdict=proved\nrefuted=0\nunknown=0\ncex=\n",
        ] {
            fs::write(&p, bad).map_err(|e| e.to_string())?;
            assert!(load(&dir, &key).is_none(), "expected None for {bad:?}");
        }

        let mut oversized = sample_verdict();
        oversized.cex = "x".repeat(MAX_CACHE_BYTES as usize);
        assert!(store(&dir, &key, &oversized).is_err());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cache_rejects_unavailable_and_inconsistent_verdicts_on_store_and_load() -> Result<(), String>
    {
        let dir = unique_temp_dir("inconsistent");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let key = "f".repeat(64);
        let p = dir.join(format!("{key}.v1"));

        let bad_cases = [
            ("unavailable", 0, 0, 1, false),
            ("proved", 1, 1, 0, false),
            ("proved", 1, 0, 1, false),
            ("proved", 0, 0, 0, true),
            ("refuted", 0, 0, 0, false),
            ("refuted", 0, 1, 0, true),
            ("unknown", 0, 0, 0, false),
            ("unknown", 0, 1, 1, false),
            ("unsupported", 1, 0, 0, false),
        ];
        for (verdict, proved, refuted, unknown, vacuous) in bad_cases {
            let entry = CachedVerdict {
                is_no_trap: false,
                verdict: verdict.to_owned(),
                proved,
                refuted,
                unknown,
                vacuous,
                cex: String::new(),
            };
            assert!(
                store(&dir, &key, &entry).is_err(),
                "store must reject {entry:?}"
            );
            let raw = format!(
                "no_trap=false\nverdict={verdict}\nproved={proved}\nrefuted={refuted}\nunknown={unknown}\nvacuous={vacuous}\ncex=\n"
            );
            fs::write(&p, raw).map_err(|e| e.to_string())?;
            assert!(load(&dir, &key).is_none(), "load must reject {entry:?}");
        }

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn cache_rejects_windows_ntfs_junction_dir() -> Result<(), String> {
        let root = unique_temp_dir("junction");
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).map_err(|e| e.to_string())?;
        let junction = root.join("junction_dir");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&real_dir)
            .status()
            .map_err(|e| e.to_string())?;
        assert!(status.success(), "mklink /J failed");

        let key = "e".repeat(64);
        let entry = sample_verdict();
        store(&real_dir, &key, &entry)?;
        assert!(store(&junction, &key, &entry).is_err());
        assert!(load(&junction, &key).is_none());

        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn write_atomic_nofollow_rejects_missing_or_dot_file_names() {
        assert!(crate::write_atomic_nofollow(Path::new("."), b"x", "cache").is_err());
        assert!(crate::write_atomic_nofollow(Path::new(".."), b"x", "cache").is_err());
    }
}
