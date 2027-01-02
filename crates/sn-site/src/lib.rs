pub mod cli;
pub mod compiler;
pub mod diagrams;
pub mod drills;
pub mod error;
#[allow(dead_code)]
#[path = "icons/file_icons.rs"]
pub(crate) mod file_icons;
pub mod highlight;
pub mod http;
pub mod ingest;
#[allow(dead_code)]
#[path = "icons/ir.rs"]
pub(crate) mod ir;
pub mod manifest;
pub mod markdown;
pub mod narratives;
pub mod nx;
pub mod og;
pub mod og_card;
pub mod pages_deploy;
pub mod routes;
pub mod sha256;
pub mod showcase;
pub mod theme;
#[allow(dead_code)]
#[path = "icons/trinity_vectors.rs"]
pub(crate) mod trinity_vectors;
#[allow(dead_code)]
#[path = "icons/ui_icons.rs"]
pub(crate) mod ui_icons;
pub mod verify;
pub mod waves;
pub mod webfont;

use crate::cli::{BuildOptions, CheckOptions, SiteTarget};
use crate::error::SiteError;
use crate::ingest::ingest_repo;
use crate::manifest::{BuildManifest, CssAssetManifestEntry, ModuleManifestEntry, resolve_git_sha};
use crate::routes::{ArcadeAssets, FlagshipAssets, IslandAssets, UrlResolver, emit_site};
use crate::theme::{prune_unreferenced_brand_assets, write_theme_and_assets};
use crate::verify::{
    FLAGSHIP_BOOT_JS_GZIP_HARD_CAP, FLAGSHIP_CSS_GZIP_HARD_CAP, FLAGSHIP_WASM_GZIP_HARD_CAP,
    deterministic_gzip_len, verify_site_all,
};

const FLAGSHIP_CSS: &str = include_str!("../assets/flagship.css");
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_STAGED_ASSET_BYTES: u64 = 16 * 1024 * 1024;
const MAX_HASH_ASSET_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ASSET_SCAN_DEPTH: usize = 32;
const MAX_ASSET_SCAN_ENTRIES: usize = 16_384;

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
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(crate) fn reject_symlink_dir(dir: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err(SiteError::SecurityViolation(format!(
                    "directory '{}' must be a regular non-symlink directory",
                    dir.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SiteError::Io(e)),
    }
}

pub(crate) const fn is_bidi_or_invisible(ch: char) -> bool {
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

pub(crate) fn has_control_or_invisible(s: &str) -> bool {
    s.chars().any(|c| c.is_control() || is_bidi_or_invisible(c))
}

pub(crate) fn reject_symlink_ancestors(dir: &Path) -> Result<(), SiteError> {
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty()
            || ancestor.parent().is_none()
            || is_system_root_symlink(ancestor)
        {
            continue;
        }
        reject_symlink_dir(ancestor)?;
    }
    Ok(())
}

pub(crate) fn reject_symlink_or_nonfile(path: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                return Err(SiteError::SecurityViolation(format!(
                    "path '{}' must be a regular non-symlink file",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SiteError::Io(e)),
    }
}

pub(crate) fn read_regular_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SiteError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_symlink_ancestors(parent)?;
    }
    let meta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "file '{}' must be a regular non-symlink file",
            path.display()
        )));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "file '{}' is not a regular file",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if fmeta.dev() != meta.dev() || fmeta.ino() != meta.ino() {
            return Err(SiteError::SecurityViolation(format!(
                "file '{}' changed identity while opening",
                path.display()
            )));
        }
    }
    if fmeta.len() > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        )));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "file '{}' exceeds {max_bytes} byte limit",
            path.display()
        )));
    }
    Ok(buf)
}

pub(crate) fn write_regular_atomic(path: &Path, bytes: &[u8]) -> Result<(), SiteError> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_ancestors(parent)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("site");
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..64u32 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.{pid}.{seq}.tmp"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
        }
        match opts.open(&candidate) {
            Ok(file) => {
                opened = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(SiteError::Io(e)),
        }
    }
    let Some((tmp, mut file)) = opened else {
        return Err(SiteError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "failed allocating unique temp file for '{}'",
                path.display()
            ),
        )));
    };
    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(SiteError::Io(e));
        }
    };
    if is_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::SecurityViolation(format!(
            "temp file '{}' is not a regular file",
            tmp.display()
        )));
    }
    if let Err(e) = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::Io(e));
    }
    drop(file);
    if let Err(e) = reject_symlink_ancestors(parent) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        SiteError::Io(e)
    })
}

fn verify_existing_real_dir(dir: &Path) -> Result<(), SiteError> {
    reject_symlink_ancestors(dir)?;
    if is_system_root_symlink(dir) {
        let meta = fs::metadata(dir)?;
        if !meta.file_type().is_dir() {
            return Err(SiteError::SecurityViolation(format!(
                "directory '{}' must be a regular directory",
                dir.display()
            )));
        }
        return Ok(());
    }
    let meta = fs::symlink_metadata(dir)?;
    if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
        return Err(SiteError::SecurityViolation(format!(
            "directory '{}' must be a regular non-symlink directory",
            dir.display()
        )));
    }
    Ok(())
}

pub(crate) fn ensure_real_dir(dir: &Path) -> Result<(), SiteError> {
    if dir.as_os_str().is_empty() {
        return Ok(());
    }
    let mut to_create: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => {
                verify_existing_real_dir(cur)?;
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                to_create.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != cur => {
                        cur = parent;
                    }
                    _ => break,
                }
            }
            Err(err) => return Err(SiteError::Io(err)),
        }
    }
    for sub in to_create.into_iter().rev() {
        match fs::create_dir(&sub) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(SiteError::Io(err)),
        }
        verify_existing_real_dir(&sub)?;
    }
    verify_existing_real_dir(dir)
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub manifests: Vec<BuildManifest>,
}

/// Encode raw bytes as standard RFC 4648 base64 for Subresource Integrity.
pub fn base64_encode(bytes: &[u8]) -> String {
    const LUT: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(LUT[((triple >> 18) & 0x3f) as usize] as char);
        out.push(LUT[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(LUT[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(LUT[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Compute `sha256-<base64>` SRI digest using pure-Rust `crate::sha256`.
pub fn sha256_sri(bytes: &[u8]) -> String {
    let digest = crate::sha256::sha256_bytes(bytes);
    format!("sha256-{}", base64_encode(&digest))
}

fn stage_arcade_assets(arcade_dir: &Path, out_dir: &Path) -> Result<ArcadeAssets, SiteError> {
    reject_symlink_ancestors(arcade_dir)?;
    let wasm_src = arcade_dir.join("sn_arcade.wasm");
    let boot_src = arcade_dir.join("boot.js");
    if !fs::symlink_metadata(&wasm_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged arcade WASM '{}'.",
            wasm_src.display()
        )));
    }
    if !fs::symlink_metadata(&boot_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged arcade boot.js '{}'.",
            boot_src.display()
        )));
    }
    let wasm_bytes = read_regular_capped(&wasm_src, MAX_STAGED_ASSET_BYTES)?;
    let boot_bytes = read_regular_capped(&boot_src, MAX_STAGED_ASSET_BYTES)?;
    let dst_dir = out_dir.join("assets/arcade");
    ensure_real_dir(&dst_dir)?;
    write_regular_atomic(&dst_dir.join("sn_arcade.wasm"), &wasm_bytes)?;
    write_regular_atomic(&dst_dir.join("boot.js"), &boot_bytes)?;
    let arcade_css = crate::theme::strip_css_comments_and_blank_lines(crate::theme::ARCADE_CSS);
    crate::theme::emit_immutable_css(&out_dir.join("assets"), "arcade", &arcade_css)?;
    Ok(ArcadeAssets {
        wasm_sri: sha256_sri(&wasm_bytes),
        boot_sri: sha256_sri(&boot_bytes),
        wasm_gzip_bytes: deterministic_gzip_len(&wasm_bytes)?,
        boot_js_gzip_bytes: deterministic_gzip_len(&boot_bytes)?,
    })
}

/// Compute lowercase 12-hex-char SHA-256 content-address prefix.
pub fn sha256_hex12(bytes: &[u8]) -> String {
    crate::sha256::sha256_hex(bytes).chars().take(12).collect()
}

fn stage_island_assets(island_dir: &Path, out_dir: &Path) -> Result<IslandAssets, SiteError> {
    reject_symlink_ancestors(island_dir)?;
    let wasm_src = island_dir.join("sn_island.wasm");
    let boot_src = island_dir.join("boot.js");
    if !fs::symlink_metadata(&wasm_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged island WASM '{}'.",
            wasm_src.display()
        )));
    }
    if !fs::symlink_metadata(&boot_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged island boot.js '{}'.",
            boot_src.display()
        )));
    }
    let wasm_bytes = read_regular_capped(&wasm_src, MAX_STAGED_ASSET_BYTES)?;
    let boot_bytes = read_regular_capped(&boot_src, MAX_STAGED_ASSET_BYTES)?;
    let wasm_name = format!("{}-sn_island.wasm", sha256_hex12(&wasm_bytes));
    let boot_name = format!("{}-sn_island.js", sha256_hex12(&boot_bytes));
    let dst_dir = out_dir.join("assets/islands");
    ensure_real_dir(&dst_dir)?;
    write_regular_atomic(&dst_dir.join(&wasm_name), &wasm_bytes)?;
    write_regular_atomic(&dst_dir.join(&boot_name), &boot_bytes)?;
    Ok(IslandAssets {
        wasm_rel: format!("islands/{wasm_name}"),
        boot_rel: format!("islands/{boot_name}"),
        wasm_sri: sha256_sri(&wasm_bytes),
        boot_sri: sha256_sri(&boot_bytes),
        wasm_gzip_bytes: deterministic_gzip_len(&wasm_bytes)?,
        boot_js_gzip_bytes: deterministic_gzip_len(&boot_bytes)?,
    })
}

fn stage_flagship_assets(flagship_dir: &Path, out_dir: &Path) -> Result<FlagshipAssets, SiteError> {
    reject_symlink_ancestors(flagship_dir)?;
    let wasm_src = flagship_dir.join("sn_flagship.wasm");
    let boot_src = flagship_dir.join("boot.js");
    if !fs::symlink_metadata(&wasm_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged flagship WASM '{}'.",
            wasm_src.display()
        )));
    }
    if !fs::symlink_metadata(&boot_src)
        .is_ok_and(|m| !is_symlink_or_reparse(&m) && m.file_type().is_file())
    {
        return Err(SiteError::InvalidManifest(format!(
            "Missing staged flagship boot.js '{}'.",
            boot_src.display()
        )));
    }
    let wasm_bytes = read_regular_capped(&wasm_src, MAX_STAGED_ASSET_BYTES)?;
    let boot_bytes = read_regular_capped(&boot_src, MAX_STAGED_ASSET_BYTES)?;
    let wasm_gz = deterministic_gzip_len(&wasm_bytes)?;
    if wasm_gz > FLAGSHIP_WASM_GZIP_HARD_CAP {
        return Err(SiteError::BudgetExceeded(format!(
            "sn_flagship.wasm gzip {wasm_gz} B exceeds {FLAGSHIP_WASM_GZIP_HARD_CAP} B cap."
        )));
    }
    let boot_gz = deterministic_gzip_len(&boot_bytes)?;
    if boot_gz > FLAGSHIP_BOOT_JS_GZIP_HARD_CAP {
        return Err(SiteError::BudgetExceeded(format!(
            "flagship boot.js gzip {boot_gz} B exceeds {FLAGSHIP_BOOT_JS_GZIP_HARD_CAP} B cap."
        )));
    }
    let css_gz = deterministic_gzip_len(FLAGSHIP_CSS.as_bytes())?;
    if css_gz > FLAGSHIP_CSS_GZIP_HARD_CAP {
        return Err(SiteError::BudgetExceeded(format!(
            "flagship.css gzip {css_gz} B exceeds {FLAGSHIP_CSS_GZIP_HARD_CAP} B cap."
        )));
    }
    let wasm_name = format!("{}-sn_flagship.wasm", sha256_hex12(&wasm_bytes));
    let boot_name = format!("{}-sn_flagship.js", sha256_hex12(&boot_bytes));
    let dst_dir = out_dir.join("assets/flagship");
    ensure_real_dir(&dst_dir)?;
    write_regular_atomic(&dst_dir.join(&wasm_name), &wasm_bytes)?;
    write_regular_atomic(&dst_dir.join(&boot_name), &boot_bytes)?;
    crate::theme::emit_immutable_css(&out_dir.join("assets"), "flagship", FLAGSHIP_CSS)?;
    Ok(FlagshipAssets {
        wasm_rel: format!("flagship/{wasm_name}"),
        boot_rel: format!("flagship/{boot_name}"),
        wasm_sri: sha256_sri(&wasm_bytes),
        boot_sri: sha256_sri(&boot_bytes),
        wasm_gzip_bytes: wasm_gz,
        boot_js_gzip_bytes: boot_gz,
    })
}

fn prepare_clean_output_dir(out_dir: &Path) -> Result<(), SiteError> {
    reject_symlink_ancestors(out_dir)?;
    match fs::symlink_metadata(out_dir) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err(SiteError::SecurityViolation(format!(
                    "output directory '{}' must be a regular non-symlink directory",
                    out_dir.display()
                )));
            }
            fs::remove_dir_all(out_dir)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(SiteError::Io(e)),
    }
    ensure_real_dir(out_dir)
}

pub fn build_site(opts: &BuildOptions) -> Result<BuildManifest, SiteError> {
    let data = ingest_repo(&opts.repo)?;
    let wave_bundle = waves::compile_wave_bundle(&opts.repo)?;
    let drills = drills::load_drills(&opts.repo)?;
    narratives::validate_game_narratives(&opts.repo)?;

    prepare_clean_output_dir(&opts.out)?;

    write_theme_and_assets(
        &opts.repo,
        &opts.out,
        &data.theme,
        opts.target,
        opts.fonts_dir.as_deref(),
    )?;
    crate::og::write_route_og_cards(&opts.out)?;
    crate::og::write_favicons_from_repo(&opts.repo, &opts.out)?;
    let arcade = match (opts.target, opts.arcade_dir.as_deref()) {
        (SiteTarget::Website, Some(dir)) => Some(stage_arcade_assets(dir, &opts.out)?),
        _ => None,
    };
    let island = match (opts.target, opts.island_dir.as_deref()) {
        (SiteTarget::Website, Some(dir)) => Some(stage_island_assets(dir, &opts.out)?),
        _ => None,
    };
    let flagship = match (opts.target, opts.flagship_dir.as_deref()) {
        (SiteTarget::Website, Some(dir)) => Some(stage_flagship_assets(dir, &opts.out)?),
        _ => None,
    };
    let assets_dir = opts.out.join("assets");
    let asset_versions = compute_asset_versions(&assets_dir)?;
    let (css_assets, css_asset_names) = compute_css_assets_and_names(&assets_dir)?;
    let resolver = UrlResolver::new(&opts.origin, &opts.base_path)
        .with_asset_versions(asset_versions)
        .with_css_asset_names(css_asset_names);
    let git_sha = resolve_git_sha(&opts.repo);
    let sitemap_lastmod = crate::manifest::resolve_sitemap_lastmod(&opts.repo, &data.changelog_md);
    let route_count = emit_site(
        &data,
        &wave_bundle,
        &drills,
        opts.target,
        &resolver,
        &git_sha,
        sitemap_lastmod.as_deref(),
        arcade.as_ref(),
        island.as_ref(),
        flagship.as_ref(),
        &opts.out,
    )?;
    prune_unreferenced_brand_assets(&opts.out)?;
    let stats = verify_site_all(
        &opts.repo,
        &opts.out,
        opts.target,
        &resolver.base_path,
        arcade.is_some(),
        island.is_some(),
        flagship.is_some(),
    )?;

    let sn_modules: Vec<ModuleManifestEntry> = wave_bundle
        .modules
        .iter()
        .map(|m| ModuleManifestEntry {
            slug: m.slug.clone(),
            wave: m.wave.clone(),
            source_path: m.source_path.clone(),
            source_sha256: m.source_sha256.clone(),
            c11_sha256: m.c11_sha256.clone(),
            abi_parity: m.abi_parity,
        })
        .collect();

    let manifest = BuildManifest {
        target: opts.target.as_str().to_owned(),
        security_header_mode: opts.target.security_header_mode().to_owned(),
        git_sha,
        version: data.version,
        origin: resolver.origin,
        base_path: if resolver.base_path.is_empty() {
            "/".to_owned()
        } else {
            resolver.base_path
        },
        route_count,
        js_file_count: stats.js_file_count,
        wasm_file_count: stats.wasm_file_count,
        broken_link_count: stats.broken_link_count,
        max_page_gzip_bytes: stats.max_page_gzip_bytes,
        total_bytes: stats.total_bytes,
        stdlib_index_tokens: data.stdlib_index_tokens,
        ebnf_rule_count: data.ebnf_rule_count,
        gate_count: data.gates.primary.len() + data.gates.pqc.len(),
        g2_task_count: data.g2.tasks.len(),
        toolchain_target_count: data.toolchains.len(),
        cli_commands: data.ref_facts.cmds.len(),
        diagnostics: data.ref_facts.diags.len(),
        nx_css_sha256: crate::sha256::sha256_hex(crate::theme::NX_CSS.as_bytes()),
        tier1_js_bytes: 0,
        design_system_version: "editorial-v3".to_owned(),
        webfont_mode: "editorial-system".to_owned(),
        webfont_total_bytes: 0,
        css_assets,
        arcade_wasm_gzip_bytes: arcade.as_ref().map(|a| a.wasm_gzip_bytes),
        arcade_boot_js_gzip_bytes: arcade.as_ref().map(|a| a.boot_js_gzip_bytes),
        flagship_wasm_gzip_bytes: flagship.as_ref().map(|a| a.wasm_gzip_bytes),
        flagship_boot_js_gzip_bytes: flagship.as_ref().map(|a| a.boot_js_gzip_bytes),
        sn_modules,
    };
    manifest.write_to(&opts.out)?;
    Ok(manifest)
}

pub fn check_site(opts: &CheckOptions) -> Result<CheckReport, SiteError> {
    static CHECK_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let mut manifests = Vec::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    for target in &opts.verify_targets {
        let owned_temp;
        let out_dir = match &opts.out {
            Some(base) => base.join(target.as_str()),
            None => {
                let seq = CHECK_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
                owned_temp = std::env::temp_dir().join(format!(
                    "sn-site-check-{}-{pid}-{nanos}-{seq}",
                    target.as_str()
                ));
                owned_temp
            }
        };
        let build_opts = BuildOptions {
            target: *target,
            repo: opts.repo.clone(),
            out: out_dir.clone(),
            origin: target.default_origin().to_owned(),
            base_path: target.default_base_path().to_owned(),
            arcade_dir: opts.arcade_dir.clone(),
            island_dir: if *target == SiteTarget::Website {
                opts.island_dir.clone()
            } else {
                None
            },
            flagship_dir: if *target == SiteTarget::Website {
                opts.flagship_dir.clone()
            } else {
                None
            },
            fonts_dir: opts.fonts_dir.clone(),
        };
        let manifest = build_site(&build_opts)?;
        if opts.out.is_none() {
            let _ = fs::remove_dir_all(&out_dir);
        }
        manifests.push(manifest);
    }
    Ok(CheckReport { manifests })
}

pub fn deploy_site(
    opts: &crate::pages_deploy::DeployOptions,
) -> Result<crate::pages_deploy::DeployReport, SiteError> {
    crate::pages_deploy::deploy_pages(opts)
}

fn compute_css_assets_and_names(
    assets_dir: &Path,
) -> Result<(Vec<CssAssetManifestEntry>, BTreeMap<String, String>), SiteError> {
    let mut entries = Vec::new();
    let mut seen_stems = BTreeMap::new();
    let mut css_asset_names = BTreeMap::new();
    let dir_meta = match fs::symlink_metadata(assets_dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok((entries, css_asset_names));
        }
        Err(e) => return Err(SiteError::Io(e)),
    };
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(SiteError::SecurityViolation(format!(
            "asset directory '{}' must be a regular non-symlink directory",
            assets_dir.display()
        )));
    }
    let mut dir_entries = Vec::new();
    for entry in fs::read_dir(assets_dir)? {
        if dir_entries.len() >= MAX_ASSET_SCAN_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "asset scan exceeded {MAX_ASSET_SCAN_ENTRIES} entries at '{}'",
                assets_dir.display()
            )));
        }
        dir_entries.push(entry?);
    }
    dir_entries.sort_by_key(|e| e.file_name());
    for entry in dir_entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_symlink_or_reparse(&meta) {
            return Err(SiteError::SecurityViolation(format!(
                "asset entry '{}' must not be a symlink",
                path.display()
            )));
        }
        if !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(SiteError::SecurityViolation(format!(
                "asset filename '{}' must be valid UTF-8",
                path.display()
            )));
        };
        if !name.to_ascii_lowercase().ends_with(".css") {
            continue;
        }
        let Some((stem, hash)) = crate::theme::parse_hashed_css_name(&name) else {
            return Err(SiteError::SecurityViolation(format!(
                "top-level CSS asset 'assets/{name}' must use immutable <stem>.<sha12>.css naming"
            )));
        };
        if seen_stems
            .insert(stem.to_ascii_lowercase(), name.clone())
            .is_some()
        {
            return Err(SiteError::SecurityViolation(format!(
                "duplicate immutable CSS stem '{stem}' under assets/"
            )));
        }
        let bytes = read_regular_capped(&path, MAX_HASH_ASSET_BYTES)?;
        let sha256 = crate::sha256::sha256_hex(&bytes);
        if &sha256[..12] != hash {
            return Err(SiteError::SecurityViolation(format!(
                "immutable CSS hash mismatch for 'assets/{name}': expected '{}'",
                &sha256[..12]
            )));
        }
        let gzip_bytes = deterministic_gzip_len(&bytes)? as u64;
        entries.push(CssAssetManifestEntry {
            path: format!("assets/{name}"),
            raw_bytes: bytes.len() as u64,
            gzip_bytes,
            sha256,
        });
        css_asset_names.insert(format!("{stem}.css"), name);
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((entries, css_asset_names))
}

fn compute_asset_versions(assets_dir: &Path) -> Result<BTreeMap<String, String>, SiteError> {
    let mut out = BTreeMap::new();
    let mut visited = 0usize;
    collect_asset_hashes(assets_dir, assets_dir, 0, &mut visited, &mut out)?;
    Ok(out)
}

fn collect_asset_hashes(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut BTreeMap<String, String>,
) -> Result<(), SiteError> {
    if depth > MAX_ASSET_SCAN_DEPTH {
        return Err(SiteError::BudgetExceeded(format!(
            "asset scan depth exceeded {MAX_ASSET_SCAN_DEPTH} at '{}'",
            dir.display()
        )));
    }
    let dir_meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(SiteError::Io(e)),
    };
    if is_symlink_or_reparse(&dir_meta) {
        return Err(SiteError::SecurityViolation(format!(
            "asset directory '{}' must not be a symlink",
            dir.display()
        )));
    }
    if !dir_meta.file_type().is_dir() {
        return Ok(());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if *visited >= MAX_ASSET_SCAN_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "asset scan exceeded {MAX_ASSET_SCAN_ENTRIES} entries at '{}'",
                dir.display()
            )));
        }
        *visited += 1;
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_symlink_or_reparse(&meta) {
            return Err(SiteError::SecurityViolation(format!(
                "asset entry '{}' must not be a symlink",
                path.display()
            )));
        }
        if meta.file_type().is_dir() {
            collect_asset_hashes(root, &path, depth + 1, visited, out)?;
        } else if meta.file_type().is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            let key = rel.to_string_lossy().replace('\\', "/");
            let bytes = read_regular_capped(&path, MAX_HASH_ASSET_BYTES)?;
            let hex = crate::sha256::sha256_hex(&bytes);
            out.insert(key, hex.chars().take(12).collect());
        }
    }
    Ok(())
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use std::path::PathBuf;

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-site-lib-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_regular_capped_and_write_regular_atomic_work_and_enforce_caps() {
        let dir = unique_temp_dir("ok");
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("asset.bin");
        assert!(write_regular_atomic(&target, b"0123456789").is_ok());
        assert_eq!(
            read_regular_capped(&target, 16).ok().as_deref(),
            Some(&b"0123456789"[..])
        );
        assert!(read_regular_capped(&target, 5).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn staging_and_hashing_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, b"keep");
        let target = dir.join("link.bin");
        let _ = symlink(&outside, &target);
        assert!(write_regular_atomic(&target, b"overwrite").is_err());
        assert_eq!(fs::read(&outside).ok().as_deref(), Some(&b"keep"[..]));
        assert!(read_regular_capped(&target, 64).is_err());

        let assets = dir.join("assets");
        let _ = fs::create_dir_all(&assets);
        let _ = symlink(&outside, assets.join("leak.js"));
        assert!(compute_asset_versions(&assets).is_err());

        let real_root = dir.join("real_root");
        let existing_sub = real_root.join("existing_sub");
        let _ = fs::create_dir_all(&existing_sub);
        assert!(write_regular_atomic(&existing_sub.join("file.txt"), b"secret").is_ok());
        let dir_link = dir.join("dir_link");
        let _ = symlink(&real_root, &dir_link);
        let nested = dir_link.join("nested").join("deep");
        assert!(ensure_real_dir(&nested).is_err());
        assert!(!real_root.join("nested").exists());
        assert!(ensure_real_dir(&dir_link.join("existing_sub")).is_err());
        assert!(ensure_real_dir(&dir_link.join("existing_sub").join("new_sub")).is_err());
        assert!(!existing_sub.join("new_sub").exists());
        assert!(read_regular_capped(&dir_link.join("existing_sub").join("file.txt"), 64).is_err());
        assert!(write_regular_atomic(&nested.join("out.txt"), b"nope").is_err());

        assert!(prepare_clean_output_dir(&dir_link.join("existing_sub")).is_err());
        assert_eq!(
            fs::read(existing_sub.join("file.txt")).ok().as_deref(),
            Some(&b"secret"[..])
        );
        assert!(stage_arcade_assets(&dir_link.join("existing_sub"), &dir).is_err());
        assert!(stage_island_assets(&dir_link.join("existing_sub"), &dir).is_err());
        assert!(stage_flagship_assets(&dir_link.join("existing_sub"), &dir).is_err());
        assert!(ingest_repo(&dir_link).is_err());
        assert!(
            crate::pages_deploy::collect_deploy_bundle(&dir_link.join("existing_sub")).is_err()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_symlink_or_reparse_distinguishes_regular_entries_and_links() {
        let dir = unique_temp_dir("reparse-helper");
        let _ = fs::create_dir_all(&dir);
        let file_path = dir.join("plain.txt");
        let _ = fs::write(&file_path, b"ok");
        let dir_meta = fs::symlink_metadata(&dir);
        let file_meta = fs::symlink_metadata(&file_path);
        assert!(dir_meta.is_ok_and(|m| !is_symlink_or_reparse(&m)));
        assert!(file_meta.is_ok_and(|m| !is_symlink_or_reparse(&m)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_path = dir.join("plain.link");
            assert!(symlink(&file_path, &link_path).is_ok());
            assert!(fs::symlink_metadata(&link_path).is_ok_and(|m| is_symlink_or_reparse(&m)));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bidi_or_invisible_rejects_variation_selectors() {
        assert!(is_bidi_or_invisible('\u{0600}'));
        assert!(is_bidi_or_invisible('\u{180B}'));
        assert!(is_bidi_or_invisible('\u{1BCA0}'));
        assert!(is_bidi_or_invisible('\u{1D173}'));
        assert!(is_bidi_or_invisible('\u{FE00}'));
        assert!(is_bidi_or_invisible('\u{FE0F}'));
        assert!(is_bidi_or_invisible('\u{E0100}'));
        assert!(has_control_or_invisible("a\u{FE0F}b"));
        assert!(has_control_or_invisible("a\u{E0100}b"));
    }

    #[test]
    fn system_root_symlink_verifies_target() {
        #[cfg(target_os = "macos")]
        {
            assert!(is_system_root_symlink(Path::new("/tmp")));
            assert!(!is_system_root_symlink(Path::new("/private/tmp")));
        }
        #[cfg(not(target_os = "macos"))]
        assert!(!is_system_root_symlink(Path::new("/tmp")));
    }
}
