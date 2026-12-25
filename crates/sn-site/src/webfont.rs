//! Zero-new-dependency deterministic WOFF 1.0 encoder and webfont staging for `sn-site`.
//!
//! Reuses `flate2` (RFC 1950 zlib) and `srx_sn::sha256::sha256_bytes`.

use crate::error::SiteError;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use srx_sn::sha256::sha256_bytes;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Hard budget ceiling for all emitted WOFF 1.0 files under `assets/fonts/` (`1.5 MiB`).
pub const MAX_WEBFONT_TOTAL_BYTES: u64 = 1_572_864;
const MAX_MANIFEST_BYTES: u64 = 524_288;
const MAX_SUBSET_BYTES: u64 = 8 * 1024 * 1024;

const WOFF_SIGNATURE: u32 = 0x774F_4646; // "wOFF"
const WOFF_HEADER_LEN: usize = 44;
const WOFF_DIR_ENTRY_LEN: usize = 20;

/// Metadata describing one staged, content-hashed WOFF 1.0 webfont slice.
#[derive(Debug, Clone)]
pub struct EmittedWebfont {
    pub rel_path: String,
    pub family: String,
    pub weight: u16,
    pub style: String,
    pub unicode_range: String,
    pub woff_bytes: usize,
}

#[derive(Debug, Clone)]
struct ManifestSubsetEntry {
    filename: String,
    family: String,
    weight: u16,
    style: String,
    unicode_range: String,
    sha256: String,
}

struct SfntTableEntry<'a> {
    tag: [u8; 4],
    checksum: u32,
    raw: &'a [u8],
}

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

fn ensure_real_dir(dir: &Path) -> Result<(), SiteError> {
    if let Ok(meta) = fs::symlink_metadata(dir)
        && (meta.file_type().is_symlink() || !meta.file_type().is_dir())
    {
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to use non-directory or symlink '{}'.",
            dir.display()
        )));
    }
    fs::create_dir_all(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to use non-directory or symlink '{}'.",
            dir.display()
        )));
    }
    Ok(())
}

fn write_regular_atomic(path: &Path, data: &[u8]) -> Result<(), SiteError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to overwrite non-regular file or symlink '{}'.",
            path.display()
        )));
    }
    let parent = path.parent().ok_or_else(|| {
        SiteError::InvalidManifest(format!(
            "Path '{}' has no parent directory.",
            path.display()
        ))
    })?;
    ensure_real_dir(parent)?;
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".webfont-tmp-{}-{seq}", std::process::id());
    let tmp_path = parent.join(tmp_name);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow());
    }
    let write_res = (|| -> Result<(), SiteError> {
        let mut f = opts.open(&tmp_path)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to replace non-regular file or symlink '{}'.",
            path.display()
        )));
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(SiteError::Io(err));
    }
    Ok(())
}

fn read_regular_bytes_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SiteError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to read non-regular file '{}'.",
            path.display()
        )));
    }
    if meta.len() > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "File '{}' ({} B) exceeds {max_bytes} B cap.",
            path.display(),
            meta.len()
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
    if !fmeta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "Refusing to read non-regular file '{}'.",
            path.display()
        )));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "File '{}' exceeds {max_bytes} B cap.",
            path.display()
        )));
    }
    Ok(buf)
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, SiteError> {
    let bytes = read_regular_bytes_capped(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|_| {
        SiteError::InvalidManifest(format!("File '{}' is not valid UTF-8.", path.display()))
    })
}

fn read_u16_be(data: &[u8], off: usize) -> Result<u16, SiteError> {
    let slice = data
        .get(off..off + 2)
        .ok_or_else(|| SiteError::InvalidManifest("SFNT data truncated reading u16.".to_owned()))?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(data: &[u8], off: usize) -> Result<u32, SiteError> {
    let slice = data
        .get(off..off + 4)
        .ok_or_else(|| SiteError::InvalidManifest("SFNT data truncated reading u32.".to_owned()))?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn align4(n: usize) -> Result<usize, SiteError> {
    n.checked_add(3)
        .map(|v| v & !3)
        .ok_or_else(|| SiteError::InvalidManifest("WOFF 4-byte alignment overflow.".to_owned()))
}

/// Encodes a valid SFNT/TTF binary deterministically into W3C WOFF 1.0 (`font/woff`).
pub fn encode_ttf_to_woff1(ttf: &[u8]) -> Result<Vec<u8>, SiteError> {
    if ttf.len() < 12 {
        return Err(SiteError::InvalidManifest(
            "SFNT input shorter than 12-byte offset table.".to_owned(),
        ));
    }
    let flavor = read_u32_be(ttf, 0)?;
    if flavor != 0x0001_0000 && flavor != 0x4F54_544F && flavor != 0x7472_7565 {
        return Err(SiteError::InvalidManifest(format!(
            "Unsupported SFNT flavor 0x{flavor:08X}."
        )));
    }
    let num_tables = usize::from(read_u16_be(ttf, 4)?);
    if num_tables == 0 || num_tables > 64 {
        return Err(SiteError::InvalidManifest(format!(
            "Invalid SFNT numTables {num_tables}."
        )));
    }
    let dir_end = 12usize
        .checked_add(num_tables * 16)
        .ok_or_else(|| SiteError::InvalidManifest("SFNT table directory overflow.".to_owned()))?;
    if dir_end > ttf.len() {
        return Err(SiteError::InvalidManifest(
            "SFNT table directory extends beyond EOF.".to_owned(),
        ));
    }

    let mut tables: Vec<SfntTableEntry<'_>> = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let base = 12 + i * 16;
        let tag = [ttf[base], ttf[base + 1], ttf[base + 2], ttf[base + 3]];
        let checksum = read_u32_be(ttf, base + 4)?;
        let offset = read_u32_be(ttf, base + 8)? as usize;
        let length = read_u32_be(ttf, base + 12)? as usize;
        let end = offset
            .checked_add(length)
            .ok_or_else(|| SiteError::InvalidManifest("SFNT table range overflow.".to_owned()))?;
        if end > ttf.len() {
            return Err(SiteError::InvalidManifest(format!(
                "SFNT table `{}` extends beyond EOF.",
                String::from_utf8_lossy(&tag)
            )));
        }
        tables.push(SfntTableEntry {
            tag,
            checksum,
            raw: &ttf[offset..end],
        });
    }
    let mut seen_tags = HashSet::with_capacity(num_tables);
    for t in &tables {
        if !seen_tags.insert(t.tag) {
            return Err(SiteError::InvalidManifest(format!(
                "Duplicate SFNT table tag `{}`.",
                String::from_utf8_lossy(&t.tag)
            )));
        }
    }
    tables.sort_by_key(|t| t.tag);

    let mut total_sfnt_size = dir_end;
    let mut payloads: Vec<(&SfntTableEntry<'_>, Vec<u8>)> = Vec::with_capacity(num_tables);
    for entry in &tables {
        let orig_len = entry.raw.len();
        total_sfnt_size = total_sfnt_size
            .checked_add(align4(orig_len)?)
            .ok_or_else(|| SiteError::InvalidManifest("WOFF totalSfntSize overflow.".to_owned()))?;
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
        enc.write_all(entry.raw)?;
        let compressed = enc.finish()?;
        let stored = if compressed.len() < orig_len {
            compressed
        } else {
            entry.raw.to_vec()
        };
        payloads.push((entry, stored));
    }

    let data_start = WOFF_HEADER_LEN + num_tables * WOFF_DIR_ENTRY_LEN;
    let mut cur_offset = data_start;
    let mut dir_bytes = Vec::with_capacity(num_tables * WOFF_DIR_ENTRY_LEN);
    let mut data_bytes = Vec::new();
    for (entry, stored) in &payloads {
        let comp_len = stored.len();
        let orig_len = entry.raw.len();
        let cur_offset_u32 = u32::try_from(cur_offset).map_err(|_| {
            SiteError::InvalidManifest("WOFF payload offset exceeds u32::MAX.".to_owned())
        })?;
        let comp_len_u32 = u32::try_from(comp_len).map_err(|_| {
            SiteError::InvalidManifest("WOFF compressed table size exceeds u32::MAX.".to_owned())
        })?;
        let orig_len_u32 = u32::try_from(orig_len).map_err(|_| {
            SiteError::InvalidManifest("WOFF original table size exceeds u32::MAX.".to_owned())
        })?;
        dir_bytes.extend_from_slice(&entry.tag);
        dir_bytes.extend_from_slice(&cur_offset_u32.to_be_bytes());
        dir_bytes.extend_from_slice(&comp_len_u32.to_be_bytes());
        dir_bytes.extend_from_slice(&orig_len_u32.to_be_bytes());
        dir_bytes.extend_from_slice(&entry.checksum.to_be_bytes());
        data_bytes.extend_from_slice(stored);
        let aligned_comp = align4(comp_len)?;
        let pad = aligned_comp - comp_len;
        if pad > 0 {
            data_bytes.resize(data_bytes.len() + pad, 0);
        }
        cur_offset = cur_offset.checked_add(aligned_comp).ok_or_else(|| {
            SiteError::InvalidManifest("WOFF payload offset overflow.".to_owned())
        })?;
    }

    let total_len = data_start
        .checked_add(data_bytes.len())
        .ok_or_else(|| SiteError::InvalidManifest("WOFF total length overflow.".to_owned()))?;
    let total_len_u32 = u32::try_from(total_len).map_err(|_| {
        SiteError::InvalidManifest("WOFF total length exceeds u32::MAX.".to_owned())
    })?;
    let total_sfnt_u32 = u32::try_from(total_sfnt_size).map_err(|_| {
        SiteError::InvalidManifest("WOFF totalSfntSize exceeds u32::MAX.".to_owned())
    })?;
    let num_tables_u16 = u16::try_from(num_tables)
        .map_err(|_| SiteError::InvalidManifest("WOFF numTables exceeds u16::MAX.".to_owned()))?;
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&WOFF_SIGNATURE.to_be_bytes());
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&total_len_u32.to_be_bytes());
    out.extend_from_slice(&num_tables_u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&total_sfnt_u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&dir_bytes);
    out.extend_from_slice(&data_bytes);
    Ok(out)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn validate_single_subset_filename(name: &str) -> Result<(), SiteError> {
    if name.is_empty()
        || name.len() > 128
        || !name.ends_with(".ttf")
        || name.starts_with('.')
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(SiteError::SecurityViolation(format!(
            "Unsafe webfont subset filename '{name}'."
        )));
    }
    Ok(())
}

fn validate_css_font_family(family: &str) -> Result<(), SiteError> {
    if family.is_empty()
        || family.len() > 128
        || !family
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_' | b'.'))
    {
        return Err(SiteError::SecurityViolation(format!(
            "Unsafe CSS font-family '{family}'."
        )));
    }
    Ok(())
}

fn validate_css_unicode_range(range: &str) -> Result<(), SiteError> {
    if range.is_empty()
        || range.len() > 512
        || !range.split(',').all(|seg| {
            let trimmed = seg.trim();
            let Some(rest) = trimmed
                .strip_prefix("U+")
                .or_else(|| trimmed.strip_prefix("u+"))
            else {
                return false;
            };
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || matches!(b, b'-' | b'?'))
        })
    {
        return Err(SiteError::SecurityViolation(format!(
            "Unsafe CSS unicode-range '{range}'."
        )));
    }
    Ok(())
}

fn parse_web_manifest(text: &str) -> Result<Vec<ManifestSubsetEntry>, SiteError> {
    let upper = text.to_ascii_uppercase();
    if upper.contains("OFL") || upper.contains("OPEN FONT LICENSE") {
        return Err(SiteError::SecurityViolation(
            "web-manifest.toml references forbidden OFL license.".to_owned(),
        ));
    }
    let mut entries = Vec::new();
    let mut cur_filename: Option<String> = None;
    let mut cur_family: Option<String> = None;
    let mut cur_weight: Option<u16> = None;
    let mut cur_style: Option<String> = None;
    let mut cur_range: Option<String> = None;
    let mut cur_sha: Option<String> = None;

    let flush = |filename: &mut Option<String>,
                 family: &mut Option<String>,
                 weight: &mut Option<u16>,
                 style: &mut Option<String>,
                 range: &mut Option<String>,
                 sha: &mut Option<String>,
                 out: &mut Vec<ManifestSubsetEntry>|
     -> Result<(), SiteError> {
        let Some(fname) = filename.take() else {
            return Ok(());
        };
        validate_single_subset_filename(&fname)?;
        let fam = family
            .take()
            .ok_or_else(|| SiteError::InvalidManifest(format!("'{fname}' missing family.")))?;
        validate_css_font_family(&fam)?;
        let wt = weight
            .take()
            .ok_or_else(|| SiteError::InvalidManifest(format!("'{fname}' missing weight.")))?;
        let st = style
            .take()
            .ok_or_else(|| SiteError::InvalidManifest(format!("'{fname}' missing style.")))?;
        if st != "normal" && st != "italic" {
            return Err(SiteError::InvalidManifest(format!(
                "'{fname}' has invalid CSS font-style '{st}'."
            )));
        }
        let ur = range.take().ok_or_else(|| {
            SiteError::InvalidManifest(format!("'{fname}' missing unicode_range."))
        })?;
        validate_css_unicode_range(&ur)?;
        let sh = sha
            .take()
            .ok_or_else(|| SiteError::InvalidManifest(format!("'{fname}' missing sha256.")))?;
        if sh.len() != 64 || !sh.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(SiteError::InvalidManifest(format!(
                "'{fname}' has invalid sha256 digest."
            )));
        }
        out.push(ManifestSubsetEntry {
            filename: fname,
            family: fam,
            weight: wt,
            style: st,
            unicode_range: ur,
            sha256: sh.to_ascii_lowercase(),
        });
        Ok(())
    };

    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line == "[[subset]]" {
            flush(
                &mut cur_filename,
                &mut cur_family,
                &mut cur_weight,
                &mut cur_style,
                &mut cur_range,
                &mut cur_sha,
                &mut entries,
            )?;
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"');
            match key {
                "filename" => cur_filename = Some(val.to_owned()),
                "family" => cur_family = Some(val.to_owned()),
                "weight" => {
                    let parsed = val.parse::<u16>().map_err(|_| {
                        SiteError::InvalidManifest(format!("Invalid font weight '{val}'."))
                    })?;
                    cur_weight = Some(parsed);
                }
                "style" => cur_style = Some(val.to_owned()),
                "unicode_range" => cur_range = Some(val.to_owned()),
                "sha256" => cur_sha = Some(val.to_owned()),
                _ => {}
            }
        }
    }
    flush(
        &mut cur_filename,
        &mut cur_family,
        &mut cur_weight,
        &mut cur_style,
        &mut cur_range,
        &mut cur_sha,
        &mut entries,
    )?;
    if entries.is_empty() {
        return Err(SiteError::InvalidManifest(
            "web-manifest.toml contains zero [[subset]] entries.".to_owned(),
        ));
    }
    Ok(entries)
}

/// Validates subset TTFs against `web-manifest.toml`, encodes each to content-hashed WOFF 1.0
/// under `out_assets_dir/fonts/`, and returns `(emitted_list, @font-face CSS)`.
pub fn stage_webfonts(
    fonts_dir: &Path,
    out_assets_dir: &Path,
) -> Result<(Vec<EmittedWebfont>, String), SiteError> {
    let manifest_path = fonts_dir.join("web-manifest.toml");
    let manifest_text = read_regular_utf8_capped(&manifest_path, MAX_MANIFEST_BYTES)?;
    let entries = parse_web_manifest(&manifest_text)?;

    let out_fonts_dir = out_assets_dir.join("fonts");
    ensure_real_dir(&out_fonts_dir)?;

    let mut emitted = Vec::with_capacity(entries.len());
    let mut css = String::from("/* --- Self-hosted Apache-2.0 WOFF 1.0 webfonts --- */\n");
    let mut total_woff_bytes = 0u64;

    for e in entries {
        let src_path = fonts_dir.join(&e.filename);
        let ttf = read_regular_bytes_capped(&src_path, MAX_SUBSET_BYTES)?;
        let actual_sha = hex_lower(&sha256_bytes(&ttf));
        if actual_sha != e.sha256 {
            return Err(SiteError::SecurityViolation(format!(
                "Webfont subset '{}' SHA-256 mismatch (manifest={}, actual={actual_sha}).",
                e.filename, e.sha256
            )));
        }
        let woff = encode_ttf_to_woff1(&ttf)?;
        let hash8 = &hex_lower(&sha256_bytes(&woff))[..8];
        let stem = e.filename.trim_end_matches(".ttf");
        let out_name = format!("{stem}-{hash8}.woff");
        let out_path = out_fonts_dir.join(&out_name);
        write_regular_atomic(&out_path, &woff)?;

        total_woff_bytes = total_woff_bytes.saturating_add(woff.len() as u64);
        if total_woff_bytes > MAX_WEBFONT_TOTAL_BYTES {
            return Err(SiteError::BudgetExceeded(format!(
                "Emitted assets/fonts/ size {total_woff_bytes} B exceeds {MAX_WEBFONT_TOTAL_BYTES} B cap."
            )));
        }

        let _ = writeln!(
            css,
            "@font-face {{ font-family: \"{}\"; font-weight: {}; font-style: {}; font-display: swap; src: url('./fonts/{out_name}') format('woff'); unicode-range: {}; }}",
            e.family, e.weight, e.style, e.unicode_range
        );
        emitted.push(EmittedWebfont {
            rel_path: format!("fonts/{out_name}"),
            family: e.family,
            weight: e.weight,
            style: e.style,
            unicode_range: e.unicode_range,
            woff_bytes: woff.len(),
        });
    }
    Ok((emitted, css))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::Read;

    fn minimal_sfnt() -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        let mut name = b"Apache-2.0 clean-room test table padding data repeated ".repeat(8);
        while !name.len().is_multiple_of(4) {
            name.push(0);
        }
        let head_off = 12 + 2 * 16;
        let name_off = head_off + 56;
        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&32u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(b"head");
        out.extend_from_slice(&0x1234_5678u32.to_be_bytes());
        out.extend_from_slice(&(head_off as u32).to_be_bytes());
        out.extend_from_slice(&(head.len() as u32).to_be_bytes());
        out.extend_from_slice(b"name");
        out.extend_from_slice(&0x8765_4321u32.to_be_bytes());
        out.extend_from_slice(&(name_off as u32).to_be_bytes());
        out.extend_from_slice(&(name.len() as u32).to_be_bytes());
        out.extend_from_slice(&head);
        out.extend_from_slice(&[0u8; 2]);
        out.extend_from_slice(&name);
        out
    }

    #[test]
    fn woff1_round_trips_tables_and_rejects_malformed_sfnt() {
        let sfnt = minimal_sfnt();
        let woff = encode_ttf_to_woff1(&sfnt).unwrap_or_else(|e| panic!("encode failed: {e}"));
        assert_eq!(&woff[0..4], b"wOFF");
        assert_eq!(
            read_u32_be(&woff, 8).unwrap_or(0) as usize,
            woff.len(),
            "WOFF length header mismatch"
        );
        assert_eq!(read_u16_be(&woff, 12).unwrap_or(0), 2);
        let entry = WOFF_HEADER_LEN + WOFF_DIR_ENTRY_LEN;
        assert_eq!(&woff[entry..entry + 4], b"name");
        let off = read_u32_be(&woff, entry + 4).unwrap_or(0) as usize;
        let comp_len = read_u32_be(&woff, entry + 8).unwrap_or(0) as usize;
        let orig_len = read_u32_be(&woff, entry + 12).unwrap_or(0) as usize;
        assert!(comp_len < orig_len, "expected zlib compression on name");
        let mut dec = ZlibDecoder::new(&woff[off..off + comp_len]);
        let mut inflated = Vec::new();
        dec.read_to_end(&mut inflated)
            .unwrap_or_else(|e| panic!("zlib inflate failed: {e}"));
        assert_eq!(inflated.len(), orig_len);
        assert!(encode_ttf_to_woff1(b"short").is_err());
        assert!(encode_ttf_to_woff1(&[0u8; 16]).is_err());
        assert!(validate_single_subset_filename("../evil.ttf").is_err());
        assert!(parse_web_manifest("license = \"OFL-1.1\"\n[[subset]]\n").is_err());
    }

    #[test]
    fn manifest_blocks_css_injection_and_duplicate_sfnt_tags() {
        assert!(validate_single_subset_filename("evil');background:url(x).ttf").is_err());
        assert!(validate_single_subset_filename(".hidden.ttf").is_err());
        assert!(validate_single_subset_filename("sharbh-mono_400.ttf").is_ok());

        assert!(validate_css_font_family("Sharbh Mono").is_ok());
        assert!(validate_css_font_family("Sharbh\"; } body { color: red; } /*").is_err());
        assert!(validate_css_unicode_range("U+0020-007F, U+2500-257F").is_ok());
        assert!(validate_css_unicode_range("U+0020; } * { display:none }").is_err());

        let bad_manifest = concat!(
            "[[subset]]\n",
            "filename = \"a.ttf\"\n",
            "family = \"Bad\"; } * { color:red }\"\n",
            "weight = 400\n",
            "style = \"normal\"\n",
            "unicode_range = \"U+0020-007F\"\n",
            "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n"
        );
        assert!(parse_web_manifest(bad_manifest).is_err());

        let mut dup_sfnt = minimal_sfnt();
        dup_sfnt[28..32].copy_from_slice(b"head");
        assert!(encode_ttf_to_woff1(&dup_sfnt).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn webfont_io_rejects_symlinks() {
        use std::os::unix::fs::symlink;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-webfont-sym-{}-{nanos}",
            std::process::id()
        ));
        assert!(ensure_real_dir(&dir).is_ok());
        let target = dir.join("outside.bin");
        assert!(write_regular_atomic(&target, b"keep").is_ok());
        let link = dir.join("link.woff");
        assert!(symlink(&target, &link).is_ok());
        assert!(read_regular_bytes_capped(&link, 1024).is_err());
        assert!(write_regular_atomic(&link, b"overwrite").is_err());
        assert_eq!(fs::read(&target).ok().as_deref(), Some(&b"keep"[..]));
        let _ = fs::remove_dir_all(&dir);
    }
}
