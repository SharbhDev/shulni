use crate::cli::SiteTarget;
use crate::error::SiteError;
use flate2::Compression;
use flate2::GzBuilder;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const PAGE_GZIP_SOFT_WARN: usize = 61_440;
const MAX_SITE_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SITE_ASSET_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 4096;
const MAX_WALK_DEPTH: usize = 32;
const MAX_WALK_ENTRIES: usize = 16_384;

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_dir())
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| !crate::is_symlink_or_reparse(&m) && m.file_type().is_file())
}

fn is_extended_invisible(ch: char) -> bool {
    crate::is_bidi_or_invisible(ch)
        || matches!(
            ch,
            '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{206A}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

fn is_safe_local_asset_url(url: &str, expected_rel: &str) -> bool {
    if url.is_empty()
        || url.contains("://")
        || url.starts_with("//")
        || url.contains('\\')
        || url.contains('#')
        || url.contains("..")
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || is_extended_invisible(c))
    {
        return false;
    }
    let (path_part, query_ok) = match url.split_once('?') {
        Some((p, q)) => (
            p,
            q.strip_prefix("v=").is_some_and(|v| {
                !v.is_empty() && v.len() <= 16 && v.bytes().all(|b| b.is_ascii_hexdigit())
            }),
        ),
        None => (url, true),
    };
    let expected_slash = format!("/{expected_rel}");
    query_ok
        && (path_part == expected_rel
            || path_part == expected_slash
            || path_part.ends_with(&expected_slash))
}

fn find_html_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }
        i += 1;
    }
    None
}

fn extract_tag_attr(tag: &str, attr: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'/') {
        i += 1;
    }
    let mut found: Option<String> = None;
    let mut after_quoted = false;
    while i < bytes.len() {
        let saw_sep = bytes[i].is_ascii_whitespace() || bytes[i] == b'/';
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' {
            break;
        }
        if !saw_sep && !after_quoted {
            return None;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let name = &tag[name_start..i];
        after_quoted = false;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if name.eq_ignore_ascii_case(attr) {
                return None;
            }
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            if i >= bytes.len() {
                return None;
            }
            let v = &tag[val_start..i];
            i += 1;
            after_quoted = true;
            v
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            &tag[val_start..i]
        };
        if name.eq_ignore_ascii_case(attr) {
            if found.is_some() {
                return None;
            }
            found = Some(val.to_owned());
        }
    }
    found
}

fn tag_has_event_handler_attr(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'/') {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let name = &tag[name_start..i];
        if name.len() >= 2 && name[..2].eq_ignore_ascii_case("on") {
            return true;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            if i >= bytes.len() {
                return true;
            }
            i += 1;
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
        }
    }
    false
}

fn read_regular_bytes_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SiteError> {
    crate::read_regular_capped(path, max_bytes)
}

fn read_regular_utf8_capped(path: &Path, max_bytes: u64) -> Result<String, SiteError> {
    let bytes = read_regular_bytes_capped(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| {
        SiteError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid UTF-8 in '{}': {e}", path.display()),
        ))
    })
}

pub const INDEX_RAW_HARD_CAP: usize = 131_072;
pub const PAGE_GZIP_HARD_CAP: usize = 153_600;
pub const SITE_CSS_GZIP_HARD_CAP: usize = 20_480;
pub const NX_CSS_GZIP_HARD_CAP: usize = 10_240;
pub const EXPECTED_NX_CSS_SHA256: &str =
    "fc5e985af06b58bd106e1c1dae69be2fa21e416f4a43561c60dc3d766fb47478";
pub const GH_PAGES_MAX_BYTES: u64 = 25 * 1024 * 1024;
pub const LLMS_FULL_MAX_BYTES: usize = 512 * 1024;
pub const ARCADE_WASM_GZIP_HARD_CAP: usize = 512_000;
pub const ARCADE_BOOT_JS_GZIP_HARD_CAP: usize = 4_096;
const ARCADE_ROUTES: &[(&str, &str, &str)] = &[
    ("learn/effects/index.html", "/learn/effects/*", "1"),
    ("learn/arena/index.html", "/learn/arena/*", "2"),
    ("learn/secrets/index.html", "/learn/secrets/*", "3"),
    ("learn/cas/index.html", "/learn/cas/*", "4"),
    ("learn/ffi/index.html", "/learn/ffi/*", "5"),
    ("learn/pqc/index.html", "/learn/pqc/*", "6"),
];
const ARCADE_BOOT_REL: &str = "assets/arcade/boot.js";
const ARCADE_WASM_REL: &str = "assets/arcade/sn_arcade.wasm";
pub const ISLAND_WASM_GZIP_HARD_CAP: usize = 307_200;
pub const ISLAND_BOOT_JS_GZIP_HARD_CAP: usize = 4_096;
pub const FLAGSHIP_WASM_GZIP_HARD_CAP: usize = 512_000;
pub const FLAGSHIP_BOOT_JS_GZIP_HARD_CAP: usize = 12_288;
pub const FLAGSHIP_CSS_GZIP_HARD_CAP: usize = 16_384;
const FLAGSHIP_PREFIX: &str = "assets/flagship/";
const FLAGSHIP_JS_SUFFIX: &str = "-sn_flagship.js";
const FLAGSHIP_WASM_SUFFIX: &str = "-sn_flagship.wasm";
const FLAGSHIP_ROUTES: &[(&str, &str, &str)] = &[
    ("learn/forge/index.html", "/learn/forge/*", "1"),
    ("learn/crucible/index.html", "/learn/crucible/*", "2"),
    ("learn/anvil/index.html", "/learn/anvil/*", "3"),
    ("learn/citadel/index.html", "/learn/citadel/*", "4"),
    ("learn/piston/index.html", "/learn/piston/*", "5"),
    ("learn/turbo/index.html", "/learn/turbo/*", "6"),
    ("learn/starforge/index.html", "/learn/starforge/*", "7"),
    ("learn/slagputt/index.html", "/learn/slagputt/*", "8"),
    ("learn/slagcue/index.html", "/learn/slagcue/*", "9"),
    ("learn/slagbowl/index.html", "/learn/slagbowl/*", "10"),
    ("learn/slaghockey/index.html", "/learn/slaghockey/*", "11"),
    ("learn/slagstack/index.html", "/learn/slagstack/*", "12"),
    ("learn/slagmaze/index.html", "/learn/slagmaze/*", "13"),
    ("learn/slagcycle/index.html", "/learn/slagcycle/*", "14"),
    ("learn/slagroll/index.html", "/learn/slagroll/*", "15"),
    ("learn/slagcross/index.html", "/learn/slagcross/*", "16"),
    ("learn/slagtank/index.html", "/learn/slagtank/*", "17"),
    ("learn/slaghop/index.html", "/learn/slaghop/*", "18"),
    ("learn/slaginvade/index.html", "/learn/slaginvade/*", "19"),
    ("learn/slagbomber/index.html", "/learn/slagbomber/*", "20"),
    ("learn/slagmeteor/index.html", "/learn/slagmeteor/*", "21"),
    ("learn/slagmissile/index.html", "/learn/slagmissile/*", "22"),
    ("learn/slaglander/index.html", "/learn/slaglander/*", "23"),
    ("learn/slagviper/index.html", "/learn/slagviper/*", "24"),
    ("learn/slagvortex/index.html", "/learn/slagvortex/*", "25"),
    ("learn/slagdig/index.html", "/learn/slagdig/*", "26"),
    ("learn/slagdefend/index.html", "/learn/slagdefend/*", "27"),
    ("learn/slagjoust/index.html", "/learn/slagjoust/*", "28"),
    ("learn/slagclimb/index.html", "/learn/slagclimb/*", "29"),
    ("learn/slagblitz/index.html", "/learn/slagblitz/*", "30"),
    ("learn/slagslice/index.html", "/learn/slagslice/*", "31"),
    ("learn/slagburst/index.html", "/learn/slagburst/*", "32"),
    ("learn/slagdash/index.html", "/learn/slagdash/*", "33"),
    ("learn/slagslide/index.html", "/learn/slagslide/*", "34"),
    ("learn/slagvial/index.html", "/learn/slagvial/*", "35"),
    ("learn/slagraid/index.html", "/learn/slagraid/*", "36"),
    ("learn/slaglode/index.html", "/learn/slaglode/*", "37"),
    ("learn/slagrover/index.html", "/learn/slagrover/*", "38"),
    ("learn/slagheli/index.html", "/learn/slagheli/*", "39"),
    ("learn/slaglift/index.html", "/learn/slaglift/*", "40"),
    ("learn/slagdive/index.html", "/learn/slagdive/*", "41"),
    ("learn/slagdome/index.html", "/learn/slagdome/*", "42"),
    ("learn/slagfort/index.html", "/learn/slagfort/*", "43"),
    ("learn/slagdisc/index.html", "/learn/slagdisc/*", "44"),
    ("learn/slagchef/index.html", "/learn/slagchef/*", "45"),
    ("learn/slagserve/index.html", "/learn/slagserve/*", "46"),
    ("learn/slagrally/index.html", "/learn/slagrally/*", "47"),
    ("learn/slagpipe/index.html", "/learn/slagpipe/*", "48"),
    ("learn/slagsweep/index.html", "/learn/slagsweep/*", "49"),
    ("learn/slagpush/index.html", "/learn/slagpush/*", "50"),
    ("learn/slagflip/index.html", "/learn/slagflip/*", "51"),
    ("learn/slaglock/index.html", "/learn/slaglock/*", "52"),
    ("learn/slagbeam/index.html", "/learn/slagbeam/*", "53"),
];
const ISLAND_ROUTE_REL: &str = "learn/studio/index.html";
const ISLAND_HEADER_PAT: &str = "/learn/studio/*";
const ISLAND_PREFIX: &str = "assets/islands/";
const ISLAND_JS_SUFFIX: &str = "-sn_island.js";
const ISLAND_WASM_SUFFIX: &str = "-sn_island.wasm";

fn arcade_route_meta(rel_out: &str) -> Option<(&'static str, &'static str, &'static str)> {
    ARCADE_ROUTES
        .iter()
        .copied()
        .find(|(r, _, _)| *r == rel_out)
}

pub(crate) fn flagship_slugs() -> Vec<&'static str> {
    FLAGSHIP_ROUTES
        .iter()
        .filter_map(|(rel, _, _)| rel.strip_prefix("learn/")?.strip_suffix("/index.html"))
        .collect()
}

pub(crate) fn arcade_slugs() -> Vec<&'static str> {
    ARCADE_ROUTES
        .iter()
        .filter_map(|(rel, _, _)| rel.strip_prefix("learn/")?.strip_suffix("/index.html"))
        .collect()
}

#[derive(Debug, Clone)]
pub struct VerifyStats {
    pub js_file_count: usize,
    pub wasm_file_count: usize,
    pub max_page_gzip_bytes: usize,
    pub total_bytes: u64,
    pub broken_link_count: usize,
}

pub fn deterministic_gzip_len(bytes: &[u8]) -> Result<usize, SiteError> {
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .operating_system(0)
        .write(Vec::new(), Compression::best());
    encoder.write_all(bytes)?;
    let out = encoder.finish()?;
    Ok(out.len())
}

fn verify_favicons(out_dir: &Path) -> Result<(), SiteError> {
    let cap = crate::og::FAVICON_HARD_CAP;
    for rel in [
        "favicon.ico",
        "assets/favicon-32x32.png",
        "assets/apple-touch-icon.png",
    ] {
        let p = out_dir.join(rel);
        if !is_real_file(&p) {
            return Err(SiteError::InvalidManifest(format!(
                "Missing required favicon artifact '{rel}'."
            )));
        }
        let bytes = read_regular_bytes_capped(&p, MAX_SITE_ASSET_BYTES)?;
        if bytes.is_empty() || bytes.len() > cap {
            return Err(SiteError::BudgetExceeded(format!(
                "Favicon '{rel}' size {} B out of range (1..={cap} B).",
                bytes.len()
            )));
        }
        if rel.ends_with(".ico") {
            if bytes.len() <= 22
                || bytes[..8] != [0, 0, 1, 0, 1, 0, 32, 32]
                || !bytes[22..].starts_with(PNG_MAGIC)
            {
                return Err(SiteError::InvalidManifest(format!(
                    "Favicon '{rel}' missing valid PNG-in-ICO header."
                )));
            }
        } else if !bytes.starts_with(PNG_MAGIC) {
            return Err(SiteError::InvalidManifest(format!(
                "Favicon '{rel}' has invalid PNG signature."
            )));
        }
    }
    Ok(())
}

const OG_CARD_HARD_CAP: usize = 65_536;
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn verify_route_og_cards(out_dir: &Path) -> Result<(), SiteError> {
    let og_dir = out_dir.join("assets/og");
    for name in ["studio.png", "waves.png"] {
        let p = og_dir.join(name);
        if !is_real_file(&p) {
            return Err(SiteError::InvalidManifest(format!(
                "Missing required route OG card 'assets/og/{name}'."
            )));
        }
    }
    for (seen, entry) in fs::read_dir(&og_dir)?.enumerate() {
        if seen >= MAX_DIR_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "OG directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                og_dir.display()
            )));
        }
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("png") {
            continue;
        }
        let bytes = read_regular_bytes_capped(&path, MAX_SITE_ASSET_BYTES)?;
        if bytes.is_empty() || bytes.len() > OG_CARD_HARD_CAP {
            return Err(SiteError::BudgetExceeded(format!(
                "OG card '{}' size {} B is out of range (1..={OG_CARD_HARD_CAP} B).",
                path.display(),
                bytes.len()
            )));
        }
        if !bytes.starts_with(PNG_MAGIC) {
            return Err(SiteError::InvalidManifest(format!(
                "OG card '{}' has invalid PNG signature.",
                path.display()
            )));
        }
    }
    Ok(())
}

pub fn verify_site(
    repo_root: &Path,
    out_dir: &Path,
    target: SiteTarget,
    base_path: &str,
) -> Result<VerifyStats, SiteError> {
    verify_site_with_arcade(repo_root, out_dir, target, base_path, false)
}

pub fn verify_site_with_arcade(
    repo_root: &Path,
    out_dir: &Path,
    target: SiteTarget,
    base_path: &str,
    arcade_active: bool,
) -> Result<VerifyStats, SiteError> {
    verify_site_full(repo_root, out_dir, target, base_path, arcade_active, false)
}

pub fn verify_site_full(
    repo_root: &Path,
    out_dir: &Path,
    target: SiteTarget,
    base_path: &str,
    arcade_active: bool,
    island_active: bool,
) -> Result<VerifyStats, SiteError> {
    verify_site_all(
        repo_root,
        out_dir,
        target,
        base_path,
        arcade_active,
        island_active,
        false,
    )
}

pub fn verify_site_all(
    repo_root: &Path,
    out_dir: &Path,
    target: SiteTarget,
    base_path: &str,
    arcade_active: bool,
    island_active: bool,
    flagship_active: bool,
) -> Result<VerifyStats, SiteError> {
    let repo_js = count_repo_js_files(repo_root);
    if repo_js > 0 {
        return Err(SiteError::SecurityViolation(format!(
            "Repository contains {repo_js} tracked .js file(s)."
        )));
    }

    let allow_arcade = target == SiteTarget::Website && arcade_active;
    let allow_island = target == SiteTarget::Website && island_active;
    let allow_flagship = target == SiteTarget::Website && flagship_active;
    let mut acc = WalkAcc::default();
    walk_out(out_dir, out_dir, 0, &mut acc)?;

    let mut island_js_rels = Vec::new();
    let mut island_wasm_rels = Vec::new();
    let mut flagship_js_rels = Vec::new();
    let mut flagship_wasm_rels = Vec::new();
    for rel in &acc.js_files {
        if allow_arcade && rel == ARCADE_BOOT_REL {
            continue;
        }
        if allow_island && rel.starts_with(ISLAND_PREFIX) && rel.ends_with(ISLAND_JS_SUFFIX) {
            island_js_rels.push(rel.clone());
            continue;
        }
        if allow_flagship && rel.starts_with(FLAGSHIP_PREFIX) && rel.ends_with(FLAGSHIP_JS_SUFFIX) {
            flagship_js_rels.push(rel.clone());
            continue;
        }
        return Err(SiteError::SecurityViolation(format!(
            "Unexpected .js file '{rel}' in static output."
        )));
    }
    for rel in &acc.wasm_files {
        if allow_arcade && rel == ARCADE_WASM_REL {
            continue;
        }
        if allow_island && rel.starts_with(ISLAND_PREFIX) && rel.ends_with(ISLAND_WASM_SUFFIX) {
            island_wasm_rels.push(rel.clone());
            continue;
        }
        if allow_flagship && rel.starts_with(FLAGSHIP_PREFIX) && rel.ends_with(FLAGSHIP_WASM_SUFFIX)
        {
            flagship_wasm_rels.push(rel.clone());
            continue;
        }
        return Err(SiteError::SecurityViolation(format!(
            "Unexpected .wasm file '{rel}' in static output."
        )));
    }
    let flagship_pair = if allow_flagship {
        if flagship_js_rels.len() != 1 || flagship_wasm_rels.len() != 1 {
            return Err(SiteError::SecurityViolation(format!(
                "Flagship mode expects 1 JS and 1 WASM under {FLAGSHIP_PREFIX}, found js={} wasm={}.",
                flagship_js_rels.len(),
                flagship_wasm_rels.len()
            )));
        }
        let js_rel = flagship_js_rels[0].clone();
        let wasm_rel = flagship_wasm_rels[0].clone();
        verify_content_addressed_asset(
            out_dir,
            &js_rel,
            FLAGSHIP_PREFIX,
            FLAGSHIP_JS_SUFFIX,
            FLAGSHIP_BOOT_JS_GZIP_HARD_CAP,
        )?;
        verify_content_addressed_asset(
            out_dir,
            &wasm_rel,
            FLAGSHIP_PREFIX,
            FLAGSHIP_WASM_SUFFIX,
            FLAGSHIP_WASM_GZIP_HARD_CAP,
        )?;
        Some((js_rel, wasm_rel))
    } else {
        None
    };
    let island_pair = if allow_island {
        if island_js_rels.len() != 1 || island_wasm_rels.len() != 1 {
            return Err(SiteError::SecurityViolation(format!(
                "Island mode expects exactly 1 JS and 1 WASM under {ISLAND_PREFIX}, found js={} wasm={}.",
                island_js_rels.len(),
                island_wasm_rels.len()
            )));
        }
        let js_rel = island_js_rels[0].clone();
        let wasm_rel = island_wasm_rels[0].clone();
        verify_content_addressed_asset(
            out_dir,
            &js_rel,
            ISLAND_PREFIX,
            ISLAND_JS_SUFFIX,
            ISLAND_BOOT_JS_GZIP_HARD_CAP,
        )?;
        verify_content_addressed_asset(
            out_dir,
            &wasm_rel,
            ISLAND_PREFIX,
            ISLAND_WASM_SUFFIX,
            ISLAND_WASM_GZIP_HARD_CAP,
        )?;
        Some((js_rel, wasm_rel))
    } else {
        None
    };
    if allow_arcade {
        let wasm_path = out_dir.join(ARCADE_WASM_REL);
        let boot_path = out_dir.join(ARCADE_BOOT_REL);
        if !is_real_file(&wasm_path) || !is_real_file(&boot_path) {
            return Err(SiteError::SecurityViolation(
                "Arcade mode enabled but staged assets/arcade/ files are missing.".to_owned(),
            ));
        }
        let wasm_gz = deterministic_gzip_len(&read_regular_bytes_capped(
            &wasm_path,
            MAX_SITE_ASSET_BYTES,
        )?)?;
        let boot_gz = deterministic_gzip_len(&read_regular_bytes_capped(
            &boot_path,
            MAX_SITE_ASSET_BYTES,
        )?)?;
        if wasm_gz > ARCADE_WASM_GZIP_HARD_CAP {
            return Err(SiteError::BudgetExceeded(format!(
                "{ARCADE_WASM_REL} gzip {wasm_gz} B exceeds {ARCADE_WASM_GZIP_HARD_CAP} B cap."
            )));
        }
        if boot_gz > ARCADE_BOOT_JS_GZIP_HARD_CAP {
            return Err(SiteError::BudgetExceeded(format!(
                "{ARCADE_BOOT_REL} gzip {boot_gz} B exceeds {ARCADE_BOOT_JS_GZIP_HARD_CAP} B cap."
            )));
        }
    }
    let js_count = acc.js_files.len();
    let wasm_count = acc.wasm_files.len();
    let total_bytes = acc.total_bytes;
    let html_files = acc.html_files;

    let mut redirect_sources: Vec<String> = Vec::new();
    match target {
        SiteTarget::Website => {
            let headers_path = out_dir.join("_headers");
            if !is_real_file(&headers_path) {
                return Err(SiteError::SecurityViolation(
                    "website output missing Cloudflare _headers file.".to_owned(),
                ));
            }
            let headers = read_regular_utf8_capped(&headers_path, MAX_SITE_TEXT_BYTES)?;
            verify_cloudflare_headers_all(&headers, allow_arcade, allow_island, allow_flagship)?;
            let redirects_path = out_dir.join("_redirects");
            if is_real_file(&redirects_path) {
                let redirects = read_regular_utf8_capped(&redirects_path, MAX_SITE_TEXT_BYTES)?;
                redirect_sources = parse_redirect_sources(&redirects);
            }
        }
        SiteTarget::GhPages => {
            if !is_real_file(&out_dir.join(".nojekyll")) {
                return Err(SiteError::SecurityViolation(
                    "gh-pages output missing .nojekyll.".to_owned(),
                ));
            }
            if total_bytes >= GH_PAGES_MAX_BYTES {
                return Err(SiteError::BudgetExceeded(format!(
                    "gh-pages output size {total_bytes} B exceeds 25 MiB limit."
                )));
            }
        }
    }

    let llms_full = out_dir.join("llms-full.txt");
    if is_real_file(&llms_full) {
        let len = fs::symlink_metadata(&llms_full)?.len() as usize;
        if len > LLMS_FULL_MAX_BYTES {
            return Err(SiteError::BudgetExceeded(format!(
                "llms-full.txt size {len} B exceeds {LLMS_FULL_MAX_BYTES} B cap."
            )));
        }
    }

    verify_route_og_cards(out_dir)?;
    verify_favicons(out_dir)?;

    verify_top_level_css_assets(out_dir, allow_arcade, allow_flagship)?;

    let mut broken = 0usize;
    let mut max_gzip = 0usize;
    let mut seen_titles: HashMap<String, String> = HashMap::new();

    for path in &html_files {
        let bytes = read_regular_bytes_capped(path, MAX_SITE_ASSET_BYTES)?;
        let html = String::from_utf8_lossy(&bytes).into_owned();
        let lower = html.to_ascii_lowercase();
        let rel_out = path
            .strip_prefix(out_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if allow_arcade && let Some((_, _, expected_gid)) = arcade_route_meta(&rel_out) {
            let no_ld = strip_and_verify_json_ld(path, &html)?;
            verify_arcade_script_tag(out_dir, path, &no_ld, expected_gid)?;
            if lower.contains("<noscript") {
                return Err(SiteError::SecurityViolation(format!(
                    "{rel_out}: forbidden <noscript> tag; use normal-DOM fallback."
                )));
            }
        } else if let Some((ref js_rel, ref wasm_rel)) = island_pair
            && rel_out == ISLAND_ROUTE_REL
        {
            let no_ld = strip_and_verify_json_ld(path, &html)?;
            verify_island_script_tag(out_dir, &rel_out, &no_ld, js_rel, wasm_rel)?;
            if lower.contains("<noscript") {
                return Err(SiteError::SecurityViolation(format!(
                    "{rel_out}: forbidden <noscript> tag; use normal-DOM fallback."
                )));
            }
        } else if let Some((ref js_rel, ref wasm_rel)) = flagship_pair
            && let Some((_, _, gid)) = FLAGSHIP_ROUTES
                .iter()
                .copied()
                .find(|(r, _, _)| *r == rel_out)
        {
            let no_ld = strip_and_verify_json_ld(path, &html)?;
            verify_flagship_script_tag(out_dir, &rel_out, &no_ld, js_rel, wasm_rel, gid)?;
            if lower.contains("<noscript") {
                return Err(SiteError::SecurityViolation(format!(
                    "{rel_out}: forbidden <noscript> tag; use normal-DOM fallback."
                )));
            }
        } else {
            verify_tier1_no_executable_scripts(path, &html)?;
        }
        if !rel_out.starts_with("docs/") {
            check_no_legacy_org_urls(path, &lower)?;
        }

        for banned in [
            "<form",
            "href=\"javascript:",
            "src=\"javascript:",
            "action=\"javascript:",
            "formaction=\"javascript:",
            "vbscript:",
            "data:text/html",
            "<base",
            "<embed",
            "srcdoc=",
            "<iframe",
            "<object",
            "onerror=",
            "onload=",
            "onclick=",
            "style=\"",
        ] {
            if lower.contains(banned) {
                return Err(SiteError::SecurityViolation(format!(
                    "{}: forbidden token '{banned}' detected.",
                    path.display()
                )));
            }
        }
        check_pre_ga_links(path, &lower)?;
        if is_zone1_front_door(&rel_out) {
            check_zone1_terms(path, &html)?;
        }
        if lower.contains("&#64;") {
            return Err(SiteError::SecurityViolation(format!(
                "{}: entity-encoded email '&#64;' detected outside email_off review.",
                path.display()
            )));
        }
        if !html.contains("<!--email_off-->") {
            return Err(SiteError::SecurityViolation(format!(
                "{}: missing <!--email_off--> Cloudflare Scrape Shield guard.",
                path.display()
            )));
        }
        verify_m4_html_invariants(path, &rel_out, &html)?;
        if target == SiteTarget::GhPages
            && (!lower.contains("http-equiv=\"content-security-policy\"")
                || !lower.contains("script-src 'none'"))
        {
            return Err(SiteError::SecurityViolation(format!(
                "{}: gh-pages HTML missing <meta http-equiv=\"Content-Security-Policy\"> with script-src 'none'.",
                path.display()
            )));
        }

        if target == SiteTarget::Website && !redirect_sources.is_empty() {
            check_no_redirect_shadowing(path, &rel_out, &redirect_sources)?;
        }
        check_external_assets(path, &html)?;
        check_img_dimensions(path, &html)?;
        check_ids_and_labels(path, &html)?;
        check_internal_links(
            out_dir,
            path,
            &html,
            base_path,
            &redirect_sources,
            &mut broken,
        )?;

        if rel_out == "index.html" && bytes.len() > INDEX_RAW_HARD_CAP {
            return Err(SiteError::BudgetExceeded(format!(
                "{rel_out} raw size {} B exceeds {INDEX_RAW_HARD_CAP} B (128 KiB) cap.",
                bytes.len()
            )));
        }

        let gz_len = deterministic_gzip_len(&bytes)?;
        if gz_len > max_gzip {
            max_gzip = gz_len;
        }
        if rel_out == "reference/index.html" && gz_len > 61_440 {
            return Err(SiteError::BudgetExceeded(format!(
                "{rel_out} gzip size {gz_len} B exceeds 61440 B (60 KiB) cap."
            )));
        }
        if rel_out == "docs/search/index.html" && gz_len > 122_880 {
            return Err(SiteError::BudgetExceeded(format!(
                "{rel_out} gzip size {gz_len} B exceeds 122880 B (120 KiB) cap."
            )));
        }
        if gz_len > PAGE_GZIP_SOFT_WARN && gz_len <= PAGE_GZIP_HARD_CAP {
            eprintln!(
                "WARN: {rel_out} gzip size {gz_len} B exceeds {PAGE_GZIP_SOFT_WARN} B soft budget."
            );
        }
        if gz_len > PAGE_GZIP_HARD_CAP {
            return Err(SiteError::BudgetExceeded(format!(
                "{rel_out} gzip size {gz_len} B exceeds {PAGE_GZIP_HARD_CAP} B cap."
            )));
        }

        if rel_out != "404.html"
            && let Some(title) = extract_title(&html)
            && let Some(prev) = seen_titles.insert(title.clone(), rel_out.clone())
        {
            return Err(SiteError::InvalidManifest(format!(
                "Duplicate <title> '{title}' in '{prev}' and '{rel_out}'."
            )));
        }

        if !rel_out.starts_with("docs/") && !rel_out.starts_with("waves/") {
            let visible = strip_style_svg_and_code(&html);
            let lower_vis = visible.to_ascii_lowercase();
            for bad_word in ["utilize", "leverage", "ensure"] {
                if contains_whole_word(&lower_vis, bad_word) {
                    return Err(SiteError::SecurityViolation(format!(
                        "{rel_out}: non-STE100 filler verb '{bad_word}' in visible UI copy."
                    )));
                }
            }
            if contains_whole_word(&lower_vis, "prx") {
                return Err(SiteError::SecurityViolation(format!(
                    "{rel_out}: forbidden legacy prefix 'prx' in visible UI copy."
                )));
            }
            for stale in ["Active Scaffold", "MIT License", "Pure-Rust display IR"] {
                if visible.contains(stale) {
                    return Err(SiteError::SecurityViolation(format!(
                        "{rel_out}: stale narrative drift phrase '{stale}' in visible UI copy."
                    )));
                }
            }
        }
        if target == SiteTarget::Website
            && rel_out == "index.html"
            && !html.contains("<link rel=\"canonical\" href=\"https://shulni.dev/\">")
        {
            return Err(SiteError::SecurityViolation(
                "index.html missing canonical link 'https://shulni.dev/'.".to_owned(),
            ));
        }
    }

    for text_path in &acc.text_files {
        let rel_txt = text_path
            .strip_prefix(out_dir)
            .unwrap_or(text_path)
            .to_string_lossy()
            .replace('\\', "/");
        if rel_txt == "llms-full.txt" {
            continue;
        }
        let text = read_regular_utf8_capped(text_path, MAX_SITE_TEXT_BYTES)?;
        let low = text.to_ascii_lowercase();
        let checked = if rel_txt == "rss.xml" {
            strip_xml_tag_bodies(&low, "description")
        } else {
            low
        };
        check_no_legacy_org_urls(text_path, &checked)?;
    }

    let llms_txt_path = out_dir.join("llms.txt");
    if is_real_file(&llms_txt_path) {
        let llms_txt = read_regular_utf8_capped(&llms_txt_path, MAX_SITE_TEXT_BYTES)?;
        for stale in ["Active Scaffold", "MIT License", "Pure-Rust display IR"] {
            if llms_txt.contains(stale) {
                return Err(SiteError::SecurityViolation(format!(
                    "llms.txt: stale narrative drift phrase '{stale}'."
                )));
            }
        }
    }

    if broken > 0 {
        return Err(SiteError::BrokenLink(format!(
            "Found {broken} broken internal link(s)."
        )));
    }

    verify_corpus_propagation(repo_root, out_dir)?;

    Ok(VerifyStats {
        js_file_count: repo_js + js_count,
        wasm_file_count: wasm_count,
        max_page_gzip_bytes: max_gzip,
        total_bytes,
        broken_link_count: broken,
    })
}

fn verify_corpus_propagation(repo_root: &Path, out_dir: &Path) -> Result<(), SiteError> {
    if !is_real_dir(&repo_root.join("design")) {
        return Ok(());
    }
    let dirs: &[(&str, bool)] = &[
        ("design", false),
        ("specs", false),
        ("adr", true),
        ("principles", false),
        ("features", false),
        ("dossiers", false),
        ("research", false),
        ("learn", false),
        ("plan/epics", false),
        ("plan/tasks", false),
    ];
    for &(subdir, only_numbered) in dirs {
        let dir = repo_root.join(subdir);
        if !is_real_dir(&dir) {
            continue;
        }
        for (seen, entry) in fs::read_dir(&dir)?.enumerate() {
            if seen >= MAX_DIR_ENTRIES {
                return Err(SiteError::BudgetExceeded(format!(
                    "Corpus directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                    dir.display()
                )));
            }
            let entry = entry?;
            let path = entry.path();
            if subdir == "dossiers" && is_real_dir(&path) {
                if !is_real_file(&path.join("README.md")) {
                    continue;
                }
                let slug = entry.file_name().to_string_lossy().into_owned();
                let emitted = out_dir.join("docs/dossiers").join(&slug).join("index.html");
                if !is_real_file(&emitted) {
                    return Err(SiteError::InvalidManifest(format!(
                        "Missing propagated dossier route for 'dossiers/{slug}/README.md' ({}).",
                        emitted.display()
                    )));
                }
                continue;
            }
            if !is_real_file(&path) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".md") || name == "README.md" {
                continue;
            }
            if only_numbered && !name.starts_with('0') {
                continue;
            }
            let stem = name.trim_end_matches(".md");
            let emitted = out_dir
                .join("docs")
                .join(subdir)
                .join(stem)
                .join("index.html");
            if !is_real_file(&emitted) {
                return Err(SiteError::InvalidManifest(format!(
                    "Missing propagated doc route for '{subdir}/{name}' ({}).",
                    emitted.display()
                )));
            }
        }
    }
    Ok(())
}

fn verify_cloudflare_headers_all(
    headers: &str,
    allow_arcade: bool,
    allow_island: bool,
    allow_flagship: bool,
) -> Result<(), SiteError> {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for line in headers.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            sections.push((trimmed.to_owned(), Vec::new()));
        } else if let Some((_, lines)) = sections.last_mut() {
            lines.push(trimmed.to_owned());
        }
    }
    let global = sections
        .iter()
        .find(|(pat, _)| pat == "/*")
        .map(|(_, l)| l.join("\n"))
        .ok_or_else(|| SiteError::SecurityViolation("_headers missing '/*' section.".to_owned()))?;
    for required in [
        "script-src 'none'",
        "Cache-Control: no-cache, must-revalidate",
        "img-src 'self'",
        "media-src 'none'",
        "font-src 'self'",
        "frame-ancestors 'none'",
        "form-action 'none'",
        "X-Frame-Options: DENY",
    ] {
        if !global.contains(required) {
            return Err(SiteError::SecurityViolation(format!(
                "_headers '/*' missing required directive '{required}'."
            )));
        }
    }
    if headers.contains("https://sharbh.dev") {
        return Err(SiteError::SecurityViolation(
            "_headers must not grant CSP exceptions for https://sharbh.dev.".to_owned(),
        ));
    }
    for forbidden in ["'unsafe-inline'", "'unsafe-eval'", "'wasm-unsafe-eval'"] {
        if global.contains(forbidden) {
            return Err(SiteError::SecurityViolation(format!(
                "_headers '/*' must not contain '{forbidden}'."
            )));
        }
    }
    if allow_arcade {
        for &(_, pat, _) in ARCADE_ROUTES {
            let (_, lines) = sections.iter().find(|(p, _)| p == pat).ok_or_else(|| {
                SiteError::SecurityViolation(format!("_headers missing '{pat}' section."))
            })?;
            let joined = lines.join("\n");
            for req in [
                "! Content-Security-Policy",
                "'wasm-unsafe-eval'",
                "connect-src 'self'",
                "worker-src 'none'",
                "frame-ancestors 'none'",
            ] {
                if !joined.contains(req) {
                    return Err(SiteError::SecurityViolation(format!(
                        "_headers '{pat}' missing '{req}'."
                    )));
                }
            }
            if joined.contains("blob:") || joined.contains("data:") {
                return Err(SiteError::SecurityViolation(format!(
                    "_headers '{pat}' must not allow blob: or data:."
                )));
            }
            for line in lines {
                if let Some((name, _)) = line.split_once(':')
                    && !name.trim().eq_ignore_ascii_case("content-security-policy")
                {
                    return Err(SiteError::SecurityViolation(format!(
                        "_headers '{pat}' duplicates non-CSP header '{}'.",
                        name.trim()
                    )));
                }
            }
        }
    } else if (!allow_island && !allow_flagship && headers.contains("wasm-unsafe-eval"))
        || ARCADE_ROUTES
            .iter()
            .any(|&(_, pat, _)| sections.iter().any(|(p, _)| p == pat))
    {
        return Err(SiteError::SecurityViolation(
            "Non-arcade _headers must not contain wasm-unsafe-eval or arcade route override."
                .to_owned(),
        ));
    }
    if allow_island {
        let (_, lines) = sections
            .iter()
            .find(|(p, _)| p == ISLAND_HEADER_PAT)
            .ok_or_else(|| {
                SiteError::SecurityViolation(format!(
                    "_headers missing '{ISLAND_HEADER_PAT}' section."
                ))
            })?;
        let joined = lines.join("\n");
        for req in [
            "! Content-Security-Policy",
            "'wasm-unsafe-eval'",
            "connect-src 'self'",
            "worker-src 'none'",
            "frame-ancestors 'none'",
        ] {
            if !joined.contains(req) {
                return Err(SiteError::SecurityViolation(format!(
                    "_headers '{ISLAND_HEADER_PAT}' missing '{req}'."
                )));
            }
        }
        if joined.contains("blob:") || joined.contains("data:") {
            return Err(SiteError::SecurityViolation(format!(
                "_headers '{ISLAND_HEADER_PAT}' must not allow blob: or data:."
            )));
        }
    } else if sections.iter().any(|(p, _)| p == ISLAND_HEADER_PAT) {
        return Err(SiteError::SecurityViolation(format!(
            "Non-island _headers must not contain '{ISLAND_HEADER_PAT}'."
        )));
    }
    let (_, fonts_lines) = sections
        .iter()
        .find(|(p, _)| p == "/assets/fonts/*")
        .ok_or_else(|| {
            SiteError::SecurityViolation("_headers missing '/assets/fonts/*' section.".to_owned())
        })?;
    let fonts_joined = fonts_lines.join("\n");
    if !fonts_joined.contains("! Cache-Control") || !fonts_joined.contains("immutable") {
        return Err(SiteError::SecurityViolation(
            "_headers '/assets/fonts/*' must detach Cache-Control and set immutable.".to_owned(),
        ));
    }
    if allow_flagship {
        for &(_, pat, _) in FLAGSHIP_ROUTES {
            let (_, lines) = sections.iter().find(|(p, _)| p == pat).ok_or_else(|| {
                SiteError::SecurityViolation(format!("_headers missing '{pat}' section."))
            })?;
            let joined = lines.join("\n");
            for req in [
                "! Content-Security-Policy",
                "'wasm-unsafe-eval'",
                "connect-src 'self'",
                "worker-src 'none'",
                "frame-ancestors 'none'",
            ] {
                if !joined.contains(req) {
                    return Err(SiteError::SecurityViolation(format!(
                        "_headers '{pat}' missing '{req}'."
                    )));
                }
            }
            if joined.contains("blob:") || joined.contains("data:") {
                return Err(SiteError::SecurityViolation(format!(
                    "_headers '{pat}' must not allow blob: or data:."
                )));
            }
        }
    } else if FLAGSHIP_ROUTES
        .iter()
        .any(|&(_, pat, _)| sections.iter().any(|(p, _)| p == pat))
    {
        return Err(SiteError::SecurityViolation(
            "Non-flagship _headers must not contain flagship route override.".to_owned(),
        ));
    }
    let (_, islands_lines) = sections
        .iter()
        .find(|(p, _)| p == "/assets/islands/*")
        .ok_or_else(|| {
            SiteError::SecurityViolation("_headers missing '/assets/islands/*' section.".to_owned())
        })?;
    let islands_joined = islands_lines.join("\n");
    if !islands_joined.contains("! Cache-Control") || !islands_joined.contains("immutable") {
        return Err(SiteError::SecurityViolation(
            "_headers '/assets/islands/*' must detach Cache-Control and set immutable.".to_owned(),
        ));
    }
    Ok(())
}

fn verify_webfonts_and_css_urls(out_dir: &Path, css: &str) -> Result<(), SiteError> {
    let fonts_dir = out_dir.join("assets/fonts");
    let mut rest = css;
    while let Some(idx) = rest.find("url(") {
        let after = &rest[idx + 4..];
        let Some(end) = after.find(')') else {
            break;
        };
        let raw = after[..end].trim().trim_matches('\'').trim_matches('"');
        if let Some(rel) = raw.strip_prefix("./fonts/") {
            if rel.is_empty() || rel.contains("..") || rel.contains('/') || rel.contains('\\') {
                return Err(SiteError::SecurityViolation(format!(
                    "Unsafe CSS webfont URL '{raw}'."
                )));
            }
            let target = fonts_dir.join(rel);
            if !is_real_file(&target) {
                return Err(SiteError::BrokenLink(format!(
                    "CSS references missing or non-regular webfont '{raw}'."
                )));
            }
            let bytes = read_regular_bytes_capped(&target, MAX_SITE_ASSET_BYTES)?;
            if !bytes.starts_with(b"wOFF") {
                return Err(SiteError::SecurityViolation(format!(
                    "Webfont '{raw}' does not have WOFF 1.0 magic header."
                )));
            }
        } else if let Some(rel) = raw
            .strip_prefix("brand/")
            .or_else(|| raw.strip_prefix("./brand/"))
        {
            if rel.is_empty() || rel.contains("..") || rel.contains('/') || rel.contains('\\') {
                return Err(SiteError::SecurityViolation(format!(
                    "Unsafe CSS brand asset URL '{raw}'."
                )));
            }
            let target = out_dir.join("assets/brand").join(rel);
            if !is_real_file(&target) {
                return Err(SiteError::BrokenLink(format!(
                    "CSS references missing or non-regular brand asset '{raw}'."
                )));
            }
            if rel.to_ascii_lowercase().ends_with(".svg") {
                let bytes = read_regular_bytes_capped(&target, MAX_SITE_ASSET_BYTES)?;
                if bytes.len() > 3_072 {
                    return Err(SiteError::BudgetExceeded(format!(
                        "CSS-referenced SVG backdrop '{raw}' is {} B (> 3072 B cap).",
                        bytes.len()
                    )));
                }
                let svg_low = String::from_utf8_lossy(&bytes)
                    .to_ascii_lowercase()
                    .replace("xmlns=\"http://www.w3.org/2000/svg\"", "")
                    .replace("xmlns='http://www.w3.org/2000/svg'", "");
                for banned in ["data:", "http://", "https://", "<script"] {
                    if svg_low.contains(banned) {
                        return Err(SiteError::SecurityViolation(format!(
                            "CSS-referenced SVG backdrop '{raw}' contains forbidden token '{banned}'."
                        )));
                    }
                }
            }
        }
        rest = &after[end + 1..];
    }
    match fs::symlink_metadata(&fonts_dir) {
        Ok(meta) => {
            if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err(SiteError::SecurityViolation(format!(
                    "Webfont directory '{}' must be a regular non-symlink directory.",
                    fonts_dir.display()
                )));
            }
            let mut total = 0u64;
            for (seen, entry) in fs::read_dir(&fonts_dir)?.enumerate() {
                if seen >= MAX_DIR_ENTRIES {
                    return Err(SiteError::BudgetExceeded(format!(
                        "Webfont directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                        fonts_dir.display()
                    )));
                }
                let entry = entry?;
                let path = entry.path();
                let entry_meta = fs::symlink_metadata(&path)?;
                if crate::is_symlink_or_reparse(&entry_meta) {
                    return Err(SiteError::SecurityViolation(format!(
                        "Symlink '{}' is forbidden under assets/fonts/.",
                        path.display()
                    )));
                }
                if entry_meta.file_type().is_file()
                    && path.extension().and_then(|e| e.to_str()) == Some("woff")
                {
                    let bytes = read_regular_bytes_capped(&path, MAX_SITE_ASSET_BYTES)?;
                    if !bytes.starts_with(b"wOFF") {
                        return Err(SiteError::SecurityViolation(format!(
                            "Webfont '{}' does not have WOFF 1.0 magic header.",
                            path.display()
                        )));
                    }
                    total = total.saturating_add(bytes.len() as u64);
                }
            }
            if total > crate::webfont::MAX_WEBFONT_TOTAL_BYTES {
                return Err(SiteError::BudgetExceeded(format!(
                    "assets/fonts/ total {total} B exceeds {} B cap.",
                    crate::webfont::MAX_WEBFONT_TOTAL_BYTES
                )));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(SiteError::Io(e)),
    }
    Ok(())
}

fn verify_content_addressed_asset(
    out_dir: &Path,
    rel: &str,
    dir_prefix: &str,
    suffix: &str,
    gzip_cap: usize,
) -> Result<(), SiteError> {
    let name = rel
        .strip_prefix(dir_prefix)
        .ok_or_else(|| SiteError::SecurityViolation(format!("Bad asset path '{rel}'.")))?;
    let prefix = name
        .strip_suffix(suffix)
        .ok_or_else(|| SiteError::SecurityViolation(format!("Bad asset suffix '{rel}'.")))?;
    if prefix.len() != 12 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SiteError::SecurityViolation(format!(
            "Asset '{rel}' must use a 12-hex content-address prefix."
        )));
    }
    let bytes = read_regular_bytes_capped(&out_dir.join(rel), MAX_SITE_ASSET_BYTES)?;
    let actual = crate::sha256_hex12(&bytes);
    if prefix != actual {
        return Err(SiteError::SecurityViolation(format!(
            "Asset content-address mismatch for '{rel}': filename has '{prefix}', SHA-256 is '{actual}'."
        )));
    }
    let gz = deterministic_gzip_len(&bytes)?;
    if gz > gzip_cap {
        return Err(SiteError::BudgetExceeded(format!(
            "Asset '{rel}' gzip {gz} B exceeds {gzip_cap} B cap."
        )));
    }
    Ok(())
}

fn verify_flagship_script_tag(
    out_dir: &Path,
    rel_out: &str,
    html: &str,
    js_rel: &str,
    wasm_rel: &str,
    expected_gid: &str,
) -> Result<(), SiteError> {
    let lower = html.to_ascii_lowercase();
    let count = lower.matches("<script").count();
    if count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "{rel_out}: expected 1 <script> tag on flagship page, found {count}."
        )));
    }
    let start = lower.find("<script").unwrap_or(0);
    let end_open = find_html_tag_end(&html[start..])
        .ok_or_else(|| SiteError::SecurityViolation("Unclosed <script> tag.".to_owned()))?;
    let tag = &html[start..start + end_open + 1];
    let after_open = &html[start + end_open + 1..];
    let Some(close_idx) = after_open.to_ascii_lowercase().find("</script>") else {
        return Err(SiteError::SecurityViolation(
            "Missing </script> closing tag on flagship page.".to_owned(),
        ));
    };
    if !after_open[..close_idx].trim().is_empty() {
        return Err(SiteError::SecurityViolation(
            "Flagship <script> tag must have an empty body.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "type").as_deref() != Some("module") {
        return Err(SiteError::SecurityViolation(
            "Flagship <script> tag missing 'type=\"module\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "crossorigin").as_deref() != Some("anonymous") {
        return Err(SiteError::SecurityViolation(
            "Flagship <script> tag missing 'crossorigin=\"anonymous\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "data-game-id").as_deref() != Some(expected_gid) {
        return Err(SiteError::SecurityViolation(format!(
            "{rel_out}: flagship <script> tag missing 'data-game-id=\"{expected_gid}\"'."
        )));
    }
    if tag_has_event_handler_attr(tag) {
        return Err(SiteError::SecurityViolation(format!(
            "{rel_out}: flagship <script> tag must not contain event handler attributes."
        )));
    }
    let src = extract_tag_attr(tag, "src")
        .ok_or_else(|| SiteError::SecurityViolation("Missing flagship script src.".to_owned()))?;
    let wasm_url = extract_tag_attr(tag, "data-wasm")
        .ok_or_else(|| SiteError::SecurityViolation("Missing flagship wasm URL.".to_owned()))?;
    if !is_safe_local_asset_url(&src, js_rel) {
        return Err(SiteError::SecurityViolation(format!(
            "Flagship script src '{src}' is unsafe or does not reference '{js_rel}'."
        )));
    }
    if !is_safe_local_asset_url(&wasm_url, wasm_rel) {
        return Err(SiteError::SecurityViolation(format!(
            "Flagship wasm URL '{wasm_url}' is unsafe or does not reference '{wasm_rel}'."
        )));
    }
    let boot_sri = extract_tag_attr(tag, "integrity")
        .ok_or_else(|| SiteError::SecurityViolation("Missing flagship JS integrity.".to_owned()))?;
    let wasm_sri = extract_tag_attr(tag, "data-wasm-sri").ok_or_else(|| {
        SiteError::SecurityViolation("Missing flagship WASM integrity.".to_owned())
    })?;
    if !boot_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Flagship <script> tag missing 'integrity=\"sha256-'.".to_owned(),
        ));
    }
    if !wasm_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Flagship <script> tag missing 'data-wasm-sri=\"sha256-'.".to_owned(),
        ));
    }
    let expected_boot = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(js_rel),
        MAX_SITE_ASSET_BYTES,
    )?);
    let expected_wasm = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(wasm_rel),
        MAX_SITE_ASSET_BYTES,
    )?);
    if boot_sri != expected_boot {
        return Err(SiteError::SecurityViolation(format!(
            "Flagship JS SRI mismatch: HTML has '{boot_sri}', disk is '{expected_boot}'."
        )));
    }
    if wasm_sri != expected_wasm {
        return Err(SiteError::SecurityViolation(format!(
            "Flagship WASM SRI mismatch: HTML has '{wasm_sri}', disk is '{expected_wasm}'."
        )));
    }
    Ok(())
}

fn verify_island_script_tag(
    out_dir: &Path,
    rel_out: &str,
    html: &str,
    js_rel: &str,
    wasm_rel: &str,
) -> Result<(), SiteError> {
    let lower = html.to_ascii_lowercase();
    let count = lower.matches("<script").count();
    if count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "{rel_out}: expected exactly 1 <script> tag on studio page, found {count}."
        )));
    }
    let start = lower.find("<script").unwrap_or(0);
    let end_open = find_html_tag_end(&html[start..])
        .ok_or_else(|| SiteError::SecurityViolation("Unclosed <script> tag.".to_owned()))?;
    let tag = &html[start..start + end_open + 1];
    let after_open = &html[start + end_open + 1..];
    let Some(close_idx) = after_open.to_ascii_lowercase().find("</script>") else {
        return Err(SiteError::SecurityViolation(
            "Missing </script> closing tag on studio page.".to_owned(),
        ));
    };
    if !after_open[..close_idx].trim().is_empty() {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag must have an empty body.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "type").as_deref() != Some("module") {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag missing 'type=\"module\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "data-island").as_deref() != Some("studio") {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag missing 'data-island=\"studio\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "crossorigin").as_deref() != Some("anonymous") {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag missing 'crossorigin=\"anonymous\"'.".to_owned(),
        ));
    }
    if tag_has_event_handler_attr(tag) {
        return Err(SiteError::SecurityViolation(format!(
            "{rel_out}: studio <script> tag must not contain event handler attributes."
        )));
    }
    let src = extract_tag_attr(tag, "src")
        .ok_or_else(|| SiteError::SecurityViolation("Missing studio script src.".to_owned()))?;
    let wasm_url = extract_tag_attr(tag, "data-wasm-url")
        .ok_or_else(|| SiteError::SecurityViolation("Missing studio wasm URL.".to_owned()))?;
    if !is_safe_local_asset_url(&src, js_rel) {
        return Err(SiteError::SecurityViolation(format!(
            "Studio script src '{src}' is unsafe or does not reference '{js_rel}'."
        )));
    }
    if !is_safe_local_asset_url(&wasm_url, wasm_rel) {
        return Err(SiteError::SecurityViolation(format!(
            "Studio wasm URL '{wasm_url}' is unsafe or does not reference '{wasm_rel}'."
        )));
    }
    let boot_sri = extract_tag_attr(tag, "integrity")
        .ok_or_else(|| SiteError::SecurityViolation("Missing studio JS integrity.".to_owned()))?;
    let wasm_sri = extract_tag_attr(tag, "data-wasm-integrity")
        .ok_or_else(|| SiteError::SecurityViolation("Missing studio WASM integrity.".to_owned()))?;
    if !boot_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag missing 'integrity=\"sha256-'.".to_owned(),
        ));
    }
    if !wasm_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Studio <script> tag missing 'data-wasm-integrity=\"sha256-'.".to_owned(),
        ));
    }
    let expected_boot = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(js_rel),
        MAX_SITE_ASSET_BYTES,
    )?);
    let expected_wasm = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(wasm_rel),
        MAX_SITE_ASSET_BYTES,
    )?);
    if boot_sri != expected_boot {
        return Err(SiteError::SecurityViolation(format!(
            "Studio JS SRI mismatch: HTML has '{boot_sri}', disk is '{expected_boot}'."
        )));
    }
    if wasm_sri != expected_wasm {
        return Err(SiteError::SecurityViolation(format!(
            "Studio WASM SRI mismatch: HTML has '{wasm_sri}', disk is '{expected_wasm}'."
        )));
    }
    Ok(())
}

fn verify_arcade_script_tag(
    out_dir: &Path,
    path: &Path,
    html: &str,
    expected_gid: &str,
) -> Result<(), SiteError> {
    let lower = html.to_ascii_lowercase();
    let count = lower.matches("<script").count();
    if count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "{}: expected exactly 1 <script> tag on arcade page, found {count}.",
            path.display()
        )));
    }
    let start = lower.find("<script").unwrap_or(0);
    let end_open = find_html_tag_end(&html[start..])
        .ok_or_else(|| SiteError::SecurityViolation("Unclosed <script> tag.".to_owned()))?;
    let tag = &html[start..start + end_open + 1];
    let after_open = &html[start + end_open + 1..];
    let Some(close_idx) = after_open.to_ascii_lowercase().find("</script>") else {
        return Err(SiteError::SecurityViolation(
            "Missing </script> closing tag on arcade page.".to_owned(),
        ));
    };
    if !after_open[..close_idx].trim().is_empty() {
        return Err(SiteError::SecurityViolation(
            "Arcade <script> tag must have an empty body.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "type").as_deref() != Some("module") {
        return Err(SiteError::SecurityViolation(
            "Arcade <script> tag missing 'type=\"module\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "crossorigin").as_deref() != Some("anonymous") {
        return Err(SiteError::SecurityViolation(
            "Arcade <script> tag missing 'crossorigin=\"anonymous\"'.".to_owned(),
        ));
    }
    if extract_tag_attr(tag, "data-game-id").as_deref() != Some(expected_gid) {
        return Err(SiteError::SecurityViolation(format!(
            "{}: missing expected 'data-game-id=\"{expected_gid}\"'.",
            path.display()
        )));
    }
    if tag_has_event_handler_attr(tag) {
        return Err(SiteError::SecurityViolation(format!(
            "{}: arcade <script> tag must not contain event handler attributes.",
            path.display()
        )));
    }
    let src = extract_tag_attr(tag, "src")
        .ok_or_else(|| SiteError::SecurityViolation("Missing arcade script src.".to_owned()))?;
    let wasm_url = extract_tag_attr(tag, "data-wasm-url")
        .ok_or_else(|| SiteError::SecurityViolation("Missing arcade wasm URL.".to_owned()))?;
    if !is_safe_local_asset_url(&src, ARCADE_BOOT_REL) {
        return Err(SiteError::SecurityViolation(format!(
            "Arcade script src '{src}' is unsafe or does not reference '{ARCADE_BOOT_REL}'."
        )));
    }
    if !is_safe_local_asset_url(&wasm_url, ARCADE_WASM_REL) {
        return Err(SiteError::SecurityViolation(format!(
            "Arcade wasm URL '{wasm_url}' is unsafe or does not reference '{ARCADE_WASM_REL}'."
        )));
    }
    let boot_sri = extract_tag_attr(tag, "integrity")
        .ok_or_else(|| SiteError::SecurityViolation("Missing boot.js integrity.".to_owned()))?;
    let wasm_sri = extract_tag_attr(tag, "data-wasm-integrity").ok_or_else(|| {
        SiteError::SecurityViolation("Missing sn_arcade.wasm integrity.".to_owned())
    })?;
    if !boot_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Arcade <script> tag missing 'integrity=\"sha256-'.".to_owned(),
        ));
    }
    if !wasm_sri.starts_with("sha256-") {
        return Err(SiteError::SecurityViolation(
            "Arcade <script> tag missing 'data-wasm-integrity=\"sha256-'.".to_owned(),
        ));
    }
    let expected_boot = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(ARCADE_BOOT_REL),
        MAX_SITE_ASSET_BYTES,
    )?);
    let expected_wasm = crate::sha256_sri(&read_regular_bytes_capped(
        &out_dir.join(ARCADE_WASM_REL),
        MAX_SITE_ASSET_BYTES,
    )?);
    if boot_sri != expected_boot {
        return Err(SiteError::SecurityViolation(format!(
            "boot.js SRI mismatch: HTML has '{boot_sri}', disk is '{expected_boot}'."
        )));
    }
    if wasm_sri != expected_wasm {
        return Err(SiteError::SecurityViolation(format!(
            "sn_arcade.wasm SRI mismatch: HTML has '{wasm_sri}', disk is '{expected_wasm}'."
        )));
    }
    Ok(())
}

fn count_repo_js_files(repo_root: &Path) -> usize {
    if repo_root.join(".git").exists()
        && let Ok(out) = Command::new("git")
            .args(["ls-files", "*.js"])
            .current_dir(repo_root)
            .output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        return text.lines().filter(|l| !l.trim().is_empty()).count();
    }
    0
}

#[derive(Default)]
struct WalkAcc {
    js_files: Vec<String>,
    wasm_files: Vec<String>,
    total_bytes: u64,
    html_files: Vec<PathBuf>,
    text_files: Vec<PathBuf>,
    entries_seen: usize,
}

fn walk_out(root: &Path, dir: &Path, depth: usize, acc: &mut WalkAcc) -> Result<(), SiteError> {
    if depth > MAX_WALK_DEPTH {
        return Err(SiteError::BudgetExceeded(format!(
            "Output tree exceeded {MAX_WALK_DEPTH} directory levels at '{}'.",
            dir.display()
        )));
    }
    let dir_meta = fs::symlink_metadata(dir)?;
    if crate::is_symlink_or_reparse(&dir_meta) || !dir_meta.file_type().is_dir() {
        return Err(SiteError::SecurityViolation(format!(
            "Output directory '{}' must be a regular non-symlink directory.",
            dir.display()
        )));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if entries.len() >= MAX_DIR_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "Output directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                dir.display()
            )));
        }
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if acc.entries_seen >= MAX_WALK_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "Output tree exceeded {MAX_WALK_ENTRIES} total entry cap."
            )));
        }
        acc.entries_seen += 1;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if crate::is_symlink_or_reparse(&meta) {
            return Err(SiteError::SecurityViolation(format!(
                "Symlink '{}' is forbidden inside static site output.",
                path.display()
            )));
        }
        if meta.is_dir() {
            walk_out(root, &path, depth + 1, acc)?;
        } else if meta.is_file() {
            acc.total_bytes = acc.total_bytes.saturating_add(meta.len());
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            match path.extension().and_then(|e| e.to_str()) {
                Some("js") | Some("mjs") => acc.js_files.push(rel),
                Some("wasm") => acc.wasm_files.push(rel),
                Some("html") => acc.html_files.push(path),
                Some("xml") | Some("txt") | Some("svg") => acc.text_files.push(path),
                _ => {}
            }
        }
    }
    Ok(())
}

fn strip_xml_tag_bodies(lower_xml: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(lower_xml.len());
    let mut offset = 0usize;
    while let Some(rel) = lower_xml[offset..].find(&open) {
        let start = offset + rel;
        out.push_str(&lower_xml[offset..start + open.len()]);
        let body_start = start + open.len();
        let Some(end_rel) = lower_xml[body_start..].find(&close) else {
            out.push_str(&lower_xml[body_start..]);
            return out;
        };
        out.push_str(&close);
        offset = body_start + end_rel + close.len();
    }
    out.push_str(&lower_xml[offset..]);
    out
}

fn check_no_legacy_org_urls(path: &Path, lower_content: &str) -> Result<(), SiteError> {
    for legacy in ["sharbhdev.github.io", "github.com/sharbhdev"] {
        if lower_content.contains(legacy) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: legacy org URL '{legacy}' detected in emitted output.",
                path.display()
            )));
        }
    }
    Ok(())
}

fn check_pre_ga_links(path: &Path, lower_html: &str) -> Result<(), SiteError> {
    for prefix in ["href=\"https://app.", "href=\"https://sharbh.shop"] {
        if lower_html.contains(prefix) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: forbidden pre-GA clickable origin '{prefix}'.",
                path.display()
            )));
        }
    }
    Ok(())
}

fn is_zone1_front_door(rel_out: &str) -> bool {
    matches!(rel_out, "index.html" | "brand/index.html")
}

fn check_zone1_terms(path: &Path, html: &str) -> Result<(), SiteError> {
    let text = strip_style_svg_and_code(html);
    for banned in [
        "Ugra-Shulini",
        "Maha-Pratyangira",
        "Sharabheshwara",
        "Dakshinacara",
        "Vamacara",
        "Aghora",
        "Mundamala",
    ] {
        if text.contains(banned) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: Zone-1 forbidden term '{banned}' detected.",
                path.display()
            )));
        }
    }
    Ok(())
}

fn normalize_url_for_scheme_check(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control() && !c.is_whitespace() && !is_extended_invisible(c))
        .collect::<String>()
        .to_ascii_lowercase()
}

fn check_external_assets(path: &Path, html: &str) -> Result<(), SiteError> {
    for attr in ["src=\"", "srcset=\""] {
        let mut rest = html;
        while let Some(pos) = rest.find(attr) {
            let after = &rest[pos + attr.len()..];
            let Some(end) = after.find('"') else { break };
            let val = &after[..end];
            if attr == "srcset=\"" {
                for candidate in val.split(',') {
                    let url_tok = candidate.split_whitespace().next().unwrap_or("");
                    let norm = normalize_url_for_scheme_check(url_tok);
                    if norm.starts_with("http://")
                        || norm.starts_with("https://")
                        || norm.starts_with("//")
                    {
                        return Err(SiteError::SecurityViolation(format!(
                            "{}: external asset reference '{url_tok}'.",
                            path.display()
                        )));
                    }
                }
            } else {
                let norm = normalize_url_for_scheme_check(val);
                if norm.starts_with("http://")
                    || norm.starts_with("https://")
                    || norm.starts_with("//")
                {
                    return Err(SiteError::SecurityViolation(format!(
                        "{}: external asset reference '{val}'.",
                        path.display()
                    )));
                }
            }
            rest = &after[end + 1..];
        }
    }
    Ok(())
}

fn check_img_dimensions(path: &Path, html: &str) -> Result<(), SiteError> {
    let mut rest = html;
    while let Some(pos) = rest.find("<img ") {
        let after = &rest[pos + 5..];
        let Some(gt) = find_html_tag_end(after) else {
            break;
        };
        let attrs = &after[..gt];
        if !has_positive_int_attr(attrs, "width=\"") || !has_positive_int_attr(attrs, "height=\"") {
            return Err(SiteError::InvalidManifest(format!(
                "{}: <img> missing positive integer width/height: <img {attrs}>",
                path.display()
            )));
        }
        rest = &after[gt + 1..];
    }
    Ok(())
}

fn has_positive_int_attr(attrs: &str, needle: &str) -> bool {
    let Some(pos) = attrs.find(needle) else {
        return false;
    };
    let rest = &attrs[pos + needle.len()..];
    let Some(end) = rest.find('"') else {
        return false;
    };
    let val = &rest[..end];
    !val.is_empty() && val.bytes().all(|b| b.is_ascii_digit()) && val != "0"
}

fn check_ids_and_labels(path: &Path, html: &str) -> Result<(), SiteError> {
    let mut ids = HashSet::new();
    let mut rest = html;
    while let Some(pos) = rest.find(" id=\"") {
        let after = &rest[pos + 5..];
        let Some(end) = after.find('"') else { break };
        let id = &after[..end];
        if !id.is_empty() && !ids.insert(id.to_owned()) {
            return Err(SiteError::InvalidManifest(format!(
                "{}: duplicate id=\"{id}\".",
                path.display()
            )));
        }
        rest = &after[end + 1..];
    }

    let mut rest_lbl = html;
    while let Some(pos) = rest_lbl.find(" for=\"") {
        let after = &rest_lbl[pos + 6..];
        let Some(end) = after.find('"') else { break };
        let target = &after[..end];
        if !target.is_empty() && !ids.contains(target) {
            return Err(SiteError::InvalidManifest(format!(
                "{}: orphaned label for=\"{target}\" with no matching id.",
                path.display()
            )));
        }
        rest_lbl = &after[end + 1..];
    }
    Ok(())
}

fn parse_redirect_sources(redirects: &str) -> Vec<String> {
    let mut sources = Vec::new();
    for line in redirects.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 3 && matches!(parts[2], "301" | "302") {
            sources.push(parts[0].to_owned());
        }
    }
    sources
}

fn check_no_redirect_shadowing(
    path: &Path,
    rel_out: &str,
    redirect_sources: &[String],
) -> Result<(), SiteError> {
    let rel = rel_out.trim_start_matches('/');
    let route = if rel == "index.html" {
        "/".to_owned()
    } else if let Some(dir) = rel.strip_suffix("/index.html") {
        format!("/{dir}/")
    } else {
        format!("/{rel}")
    };
    let pretty = route.strip_suffix(".html");
    let shadowed = is_redirect_source(&route, redirect_sources)
        || pretty.is_some_and(|p| is_redirect_source(p, redirect_sources));
    if shadowed {
        return Err(SiteError::SecurityViolation(format!(
            "{}: emitted HTML route '{route}' shadows a _redirects 301/302 rule.",
            path.display()
        )));
    }
    Ok(())
}

fn is_redirect_source(path: &str, redirect_sources: &[String]) -> bool {
    let norm = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    let trimmed = norm.trim_end_matches('/');
    redirect_sources.iter().any(|src| {
        if let Some(prefix) = src.strip_suffix("/*") {
            let p = prefix.trim_end_matches('/');
            norm.starts_with(&format!("{p}/"))
        } else {
            let s = src.trim_end_matches('/');
            trimmed == s
        }
    })
}

fn resolve_safe_internal_rel(stripped: &str) -> Option<String> {
    if stripped.contains('\\')
        || stripped
            .chars()
            .any(|c| c.is_control() || is_extended_invisible(c))
    {
        return None;
    }
    let rel = stripped.trim_start_matches('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn check_internal_links(
    out_dir: &Path,
    page_path: &Path,
    html: &str,
    base_path: &str,
    redirect_sources: &[String],
    broken: &mut usize,
) -> Result<(), SiteError> {
    let bp = base_path.trim_end_matches('/');
    let mut checked = HashSet::new();
    for attr in ["href=\"", "src=\""] {
        let mut rest = html;
        while let Some(pos) = rest.find(attr) {
            let after = &rest[pos + attr.len()..];
            let Some(end) = after.find('"') else { break };
            let raw = &after[..end];
            rest = &after[end + 1..];
            if raw.is_empty()
                || raw.starts_with('#')
                || raw.starts_with("http://")
                || raw.starts_with("https://")
                || raw.starts_with("mailto:")
            {
                continue;
            }
            let path_part = raw.split(['#', '?']).next().unwrap_or(raw);
            if !checked.insert(path_part.to_owned()) {
                continue;
            }
            let stripped = if !bp.is_empty() {
                path_part.strip_prefix(bp).unwrap_or(path_part)
            } else {
                path_part
            };
            if is_redirect_source(stripped, redirect_sources) {
                eprintln!("REDIRECT SOURCE LINK in {}: '{raw}'", page_path.display());
                *broken += 1;
                continue;
            }
            let Some(rel) = resolve_safe_internal_rel(stripped) else {
                eprintln!("UNSAFE INTERNAL LINK in {}: '{raw}'", page_path.display());
                *broken += 1;
                continue;
            };
            if rel == "build-manifest.json" {
                continue;
            }
            let exists = if rel.is_empty() {
                is_real_file(&out_dir.join("index.html"))
            } else if stripped.ends_with('/') {
                is_real_file(&out_dir.join(&rel).join("index.html"))
            } else {
                let candidate = out_dir.join(&rel);
                is_real_file(&candidate) || is_real_file(&candidate.join("index.html"))
            };
            if !exists {
                eprintln!("BROKEN LINK in {}: '{raw}'", page_path.display());
                *broken += 1;
            }
        }
    }
    Ok(())
}

fn verify_top_level_css_assets(
    out_dir: &Path,
    allow_arcade: bool,
    allow_flagship: bool,
) -> Result<(), SiteError> {
    let assets_dir = out_dir.join("assets");
    let mut seen_stems: HashSet<String> = HashSet::new();
    let mut seen_keyframes: HashSet<String> = HashSet::new();
    let mut arcade_css_count = 0usize;
    let mut flagship_css_count = 0usize;
    let mut nx_css_count = 0usize;
    match fs::symlink_metadata(&assets_dir) {
        Ok(meta) => {
            if crate::is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
                return Err(SiteError::SecurityViolation(format!(
                    "Assets directory '{}' must be a regular non-symlink directory.",
                    assets_dir.display()
                )));
            }
            let mut entries = Vec::new();
            for entry in fs::read_dir(&assets_dir)? {
                if entries.len() >= MAX_DIR_ENTRIES {
                    return Err(SiteError::BudgetExceeded(format!(
                        "Assets directory '{}' exceeds {MAX_DIR_ENTRIES} entry cap.",
                        assets_dir.display()
                    )));
                }
                entries.push(entry?);
            }
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                let meta = fs::symlink_metadata(&path)?;
                if crate::is_symlink_or_reparse(&meta) {
                    return Err(SiteError::SecurityViolation(format!(
                        "Asset entry '{}' must not be a symlink.",
                        path.display()
                    )));
                }
                if !meta.file_type().is_file() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    return Err(SiteError::SecurityViolation(format!(
                        "Asset filename '{}' must be valid UTF-8.",
                        path.display()
                    )));
                };
                if !name.to_ascii_lowercase().ends_with(".css") {
                    continue;
                }
                let Some((stem, hash)) = crate::theme::parse_hashed_css_name(&name) else {
                    return Err(SiteError::SecurityViolation(format!(
                        "Top-level CSS asset 'assets/{name}' must use immutable <stem>.<sha12>.css naming."
                    )));
                };
                if !seen_stems.insert(stem.to_ascii_lowercase()) {
                    return Err(SiteError::SecurityViolation(format!(
                        "Duplicate immutable CSS stem '{stem}' under assets/."
                    )));
                }
                let bytes = read_regular_bytes_capped(&path, MAX_SITE_TEXT_BYTES)?;
                let actual = crate::sha256_hex12(&bytes);
                if hash != actual {
                    return Err(SiteError::SecurityViolation(format!(
                        "CSS content-address mismatch for 'assets/{name}': filename has '{hash}', SHA-256 is '{actual}'."
                    )));
                }
                let css = String::from_utf8(bytes).map_err(|e| {
                    SiteError::Io(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid UTF-8 in '{}': {e}", path.display()),
                    ))
                })?;
                check_duplicate_keyframes_into(&path, &css, &mut seen_keyframes)?;
                let gz_len = deterministic_gzip_len(css.as_bytes())?;
                match stem {
                    "site" => {
                        if gz_len > SITE_CSS_GZIP_HARD_CAP {
                            return Err(SiteError::BudgetExceeded(format!(
                                "assets/{name} gzip size {gz_len} B exceeds {SITE_CSS_GZIP_HARD_CAP} B cap."
                            )));
                        }
                        verify_m4_site_css_invariants(&path, &css)?;
                    }
                    "nx" => {
                        nx_css_count += 1;
                        let full_sha = crate::sha256::sha256_hex(css.as_bytes());
                        if full_sha != EXPECTED_NX_CSS_SHA256 {
                            return Err(SiteError::SecurityViolation(format!(
                                "assets/{name} SHA-256 mismatch: expected '{EXPECTED_NX_CSS_SHA256}', got '{full_sha}'."
                            )));
                        }
                        if gz_len > NX_CSS_GZIP_HARD_CAP {
                            return Err(SiteError::BudgetExceeded(format!(
                                "assets/{name} gzip size {gz_len} B exceeds {NX_CSS_GZIP_HARD_CAP} B cap."
                            )));
                        }
                    }
                    "flagship" => {
                        flagship_css_count += 1;
                        if gz_len > FLAGSHIP_CSS_GZIP_HARD_CAP {
                            return Err(SiteError::BudgetExceeded(format!(
                                "assets/{name} gzip {gz_len} B exceeds {FLAGSHIP_CSS_GZIP_HARD_CAP} B cap."
                            )));
                        }
                    }
                    "themes" => {
                        return Err(SiteError::SecurityViolation(format!(
                            "Deprecated community themes stylesheet 'assets/{name}' is forbidden in editorial-v2."
                        )));
                    }
                    "studio" | "interactive" => {}
                    "arcade" => {
                        arcade_css_count += 1;
                    }
                    _ => {}
                }
                verify_webfonts_and_css_urls(out_dir, &css)?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(SiteError::Io(e)),
    }
    if nx_css_count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "Expected exactly 1 assets/nx.<sha12>.css, found {nx_css_count}."
        )));
    }
    if allow_flagship && flagship_css_count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "Flagship mode enabled but expected 1 assets/flagship.<sha12>.css, found {flagship_css_count}."
        )));
    }
    if allow_arcade && arcade_css_count != 1 {
        return Err(SiteError::SecurityViolation(format!(
            "Arcade mode enabled but expected 1 assets/arcade.<sha12>.css, found {arcade_css_count}."
        )));
    }
    Ok(())
}

fn check_duplicate_keyframes_into(
    path: &Path,
    css: &str,
    seen: &mut HashSet<String>,
) -> Result<(), SiteError> {
    let mut rest = css;
    while let Some(pos) = rest.find("@keyframes ") {
        let after = &rest[pos + 11..];
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !name.is_empty() && !seen.insert(name.clone()) {
            return Err(SiteError::InvalidManifest(format!(
                "{}: duplicate @keyframes '{name}'.",
                path.display()
            )));
        }
        rest = after;
    }
    Ok(())
}

fn extract_title(html: &str) -> Option<String> {
    let start = html.find("<title>")? + 7;
    let end = html[start..].find("</title>")?;
    Some(html[start..start + end].trim().to_owned())
}

fn strip_style_svg_and_code(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while !rest.is_empty() {
        let mut next: Option<(usize, &str)> = None;
        for (open, close) in [("<svg", "</svg>"), ("<pre", "</pre>"), ("<code", "</code>")] {
            if let Some(pos) = rest.find(open)
                && next.is_none_or(|(best, _)| pos < best)
            {
                next = Some((pos, close));
            }
        }
        if let Some((start, end_tag)) = next {
            out.push_str(&rest[..start]);
            if let Some(end_pos) = rest[start..].find(end_tag) {
                rest = &rest[start + end_pos + end_tag.len()..];
            } else {
                break;
            }
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

fn contains_whole_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut i = 0usize;
    while let Some(pos) = haystack[i..].find(needle) {
        let abs = i + pos;
        let prev_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let next_idx = abs + needle.len();
        let next_ok = next_idx >= bytes.len() || !bytes[next_idx].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            return true;
        }
        i = abs + needle.len();
    }
    false
}

#[cfg(test)]
mod p0_tests {
    use super::*;

    #[test]
    fn pre_ga_links_reject_clickable_and_allow_plain_text() {
        let p = Path::new("index.html");
        assert!(check_pre_ga_links(p, "<a href=\"https://app.shulni.dev/\">App</a>").is_err());
        assert!(check_pre_ga_links(p, "<a href=\"https://hub.shulni.dev/\">Hub</a>").is_ok());
        assert!(check_pre_ga_links(p, "<a href=\"https://market.shulni.dev/\">Mkt</a>").is_ok());
        assert!(check_pre_ga_links(p, "<a href=\"https://sharbh.shop/\">Shop</a>").is_err());
        assert!(check_pre_ga_links(p, "<p>https://app.shulni.dev/ (Planned)</p>").is_ok());
    }

    #[test]
    fn zone1_terms_reject_front_door_leaks_and_allow_code() {
        let p = Path::new("brand/index.html");
        assert!(check_zone1_terms(p, "<p>Ugra-Shulini wing</p>").is_err());
        assert!(check_zone1_terms(p, "<p><code>Dakshinacara</code></p>").is_ok());
        assert!(check_zone1_terms(p, "<p>viewer-left emerald wing</p>").is_ok());
    }

    #[test]
    fn verify_top_level_css_assets_rejects_symlinks_bad_names_mismatches_and_duplicate_stems() {
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-css-hardening-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let assets = dir.join("assets");
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&assets).is_ok());

        let css_a = b"body{color:#000}main .alert{border-left:4px solid var(--sn-info);}\n";
        let hash_a = crate::sha256_hex12(css_a);
        let ok_file = assets.join(format!("site.{hash_a}.css"));
        assert!(fs::write(&ok_file, css_a).is_ok());
        // Missing locked nx.<sha12>.css must be rejected.
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let nx_bytes = crate::theme::NX_CSS.as_bytes();
        let nx_hash = crate::sha256_hex12(nx_bytes);
        let nx_file = assets.join(format!("nx.{nx_hash}.css"));
        assert!(fs::write(&nx_file, nx_bytes).is_ok());
        assert!(verify_top_level_css_assets(&dir, false, false).is_ok());

        // Unhashed CSS file must be rejected.
        let unhashed = assets.join("site.css");
        assert!(fs::write(&unhashed, css_a).is_ok());
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let _ = fs::remove_file(&unhashed);

        // Unhashed nx.css must be rejected.
        let unhashed_nx = assets.join("nx.css");
        assert!(fs::write(&unhashed_nx, nx_bytes).is_ok());
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let _ = fs::remove_file(&unhashed_nx);

        // Content-address mismatch must be rejected.
        let mismatch = assets.join("site.000000000000.css");
        assert!(fs::write(&mismatch, css_a).is_ok());
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let _ = fs::remove_file(&mismatch);

        // Duplicate immutable stem with distinct content/hash must be rejected.
        let css_b = b"body{color:#111}\n";
        let hash_b = crate::sha256_hex12(css_b);
        let dup_stem = assets.join(format!("site.{hash_b}.css"));
        assert!(fs::write(&dup_stem, css_b).is_ok());
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let _ = fs::remove_file(&dup_stem);

        // Uppercase stem must be rejected.
        let upper = assets.join(format!("Site.{hash_b}.css"));
        assert!(fs::write(&upper, css_b).is_ok());
        assert!(matches!(
            verify_top_level_css_assets(&dir, false, false),
            Err(SiteError::SecurityViolation(_))
        ));
        let _ = fs::remove_file(&upper);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.css");
            assert!(fs::write(&outside, css_b).is_ok());
            let link = assets.join(format!("other.{hash_b}.css"));
            assert!(symlink(&outside, &link).is_ok());
            assert!(matches!(
                verify_top_level_css_assets(&dir, false, false),
                Err(SiteError::SecurityViolation(_))
            ));
            let _ = fs::remove_file(&link);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn verify_walk_and_capped_read_reject_symlinks_and_oversize() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-verify-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok());

        let file = dir.join("index.html");
        assert!(fs::write(&file, b"<html>ok</html>").is_ok());
        assert!(read_regular_bytes_capped(&file, 64).is_ok());
        assert!(read_regular_bytes_capped(&file, 4).is_err());

        let mut acc = WalkAcc::default();
        assert!(walk_out(&dir, &dir, 0, &mut acc).is_ok());
        assert_eq!(acc.html_files.len(), 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("evil.html");
            assert!(symlink(&file, &link).is_ok());
            assert!(read_regular_bytes_capped(&link, 64).is_err());
            let mut acc2 = WalkAcc::default();
            assert!(walk_out(&dir, &dir, 0, &mut acc2).is_err());

            let real_font = dir.join("outside.woff");
            assert!(fs::write(&real_font, b"wOFFdummy").is_ok());
            let fonts_dir = dir.join("assets/fonts");
            assert!(fs::create_dir_all(&fonts_dir).is_ok());
            assert!(symlink(&real_font, fonts_dir.join("sym.woff")).is_ok());
            assert!(
                verify_webfonts_and_css_urls(&dir, "url('./fonts/sym.woff')").is_err(),
                "verify_webfonts_and_css_urls must reject symlinked webfonts"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tier1_script_guard_allows_only_strict_json_ld() {
        let p = Path::new("index.html");
        let ok = r#"<head><script type="application/ld+json">{"@context":"https://schema.org","@graph":[{"@type":"Organization","@id":"https://tantrh.com/#org","name":"Tantrh"},{"@type":"ProgrammingLanguage","@id":"https://shulni.dev/#lang","name":"Shulni"},{"@type":"SoftwareApplication","@id":"https://shulni.dev/#compiler","name":"Shulni Compiler","softwareVersion":"0.0.1"}]}</script></head>"#;
        assert!(verify_tier1_no_executable_scripts(p, ok).is_ok());

        for bad in [
            r#"<head></head><body><script type="application/ld+json">{"@context":"https://schema.org","@type":"SoftwareApplication","name":"Shulni"}</script></body>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","@type":"ProgrammingLanguage","name":"Shulni","softwareVersion":"0.0.1"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","@type":"ProgrammingLanguage","name":"Shulni","applicationCategory":"DeveloperApplication"}</script></head>"#,
            r#"<head><script type="application/ld+json">{bad json}</script></head>"#,
            r#"<script>alert(1)</script>"#,
            r#"<script type="module" src="x.js"></script>"#,
            r#"<script type="application/ld+json" src="x.js">{"@context":"https://schema.org"}</script>"#,
            r#"<script type="application/ld+json" onload="x">{"@context":"https://schema.org"}</script>"#,
            r#"<script type="application/ld+json">alert(1)</script>"#,
            r#"<script type="application/ld+json">{"@context":"https://schema.org","a":"</script><script>"}</script>"#,
            r#"<script type="application/ld+json">{"@context":"https://schema.org","u":"javascript:alert(1)"}</script>"#,
        ] {
            assert!(
                verify_tier1_no_executable_scripts(p, bad).is_err(),
                "must reject: {bad}"
            );
        }
    }

    #[test]
    fn legacy_org_url_guard_rejects_sharbhdev_urls() {
        let p = Path::new("sitemap.xml");
        assert!(check_no_legacy_org_urls(p, "https://tantrh.github.io/shulni/").is_ok());
        assert!(check_no_legacy_org_urls(p, "https://sharbhdev.github.io/shulni/").is_err());
        assert!(check_no_legacy_org_urls(p, "https://github.com/sharbhdev/shulni").is_err());
    }

    #[test]
    fn redirect_shadowing_guard_rejects_301_and_302_matches() {
        let rules = "/investors https://tantrh.com/investors/ 301\n/investors/* https://tantrh.com/investors/ 301\n/tmp-page https://tantrh.com/ 302\n/tmp-dir/* https://tantrh.com/ 302\n# comment 301\n";
        let sources = parse_redirect_sources(rules);
        assert_eq!(sources.len(), 4);
        assert!(
            check_no_redirect_shadowing(
                Path::new("investors/index.html"),
                "investors/index.html",
                &sources
            )
            .is_err()
        );
        assert!(
            check_no_redirect_shadowing(Path::new("investors.html"), "investors.html", &sources)
                .is_err()
        );
        assert!(
            check_no_redirect_shadowing(
                Path::new("investors/deck/index.html"),
                "investors/deck/index.html",
                &sources
            )
            .is_err()
        );
        assert!(
            check_no_redirect_shadowing(
                Path::new("tmp-page/index.html"),
                "tmp-page/index.html",
                &sources
            )
            .is_err()
        );
        assert!(
            check_no_redirect_shadowing(
                Path::new("tmp-dir/nested.html"),
                "tmp-dir/nested.html",
                &sources
            )
            .is_err()
        );
        assert!(
            check_no_redirect_shadowing(
                Path::new("investors-guide/index.html"),
                "investors-guide/index.html",
                &sources
            )
            .is_ok()
        );
        assert!(
            check_no_redirect_shadowing(Path::new("index.html"), "index.html", &sources).is_ok()
        );
    }

    #[test]
    fn json_ld_rejects_bad_unicode_escapes_and_accepts_surrogate_pairs() {
        let p = Path::new("index.html");
        let valid_pair = r#"<head><script type="application/ld+json">{"@context":"https://schema.org","name":"Shulni \uD83D\uDE00"}</script></head>"#;
        assert!(verify_tier1_no_executable_scripts(p, valid_pair).is_ok());

        for bad in [
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","name":"\u+041"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","name":"\uD83D"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","name":"\uDE00"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","u":"\u006aavascript:alert(1)"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","x":"\u003c/script>"}</script></head>"#,
            r#"<head><script type="application/ld+json">{"@context":"https://schema.org","\u006aavascript:x":"1"}</script></head>"#,
        ] {
            assert!(
                verify_tier1_no_executable_scripts(p, bad).is_err(),
                "must reject JSON-LD: {bad}"
            );
        }
    }

    #[test]
    fn script_tag_verifiers_reject_spoofed_attrs_urls_and_event_handlers() -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-script-tags-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let arcade_dir = dir.join("assets/arcade");
        let island_dir = dir.join("assets/islands");
        let flag_dir = dir.join("assets/flagship");
        fs::create_dir_all(&arcade_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&island_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&flag_dir).map_err(|e| e.to_string())?;
        let js_bytes = b"export {};";
        let wasm_bytes = b"\0asm\x01\0\0\0";
        let js_sri = crate::sha256_sri(js_bytes);
        let wasm_sri = crate::sha256_sri(wasm_bytes);
        fs::write(arcade_dir.join("boot.js"), js_bytes).map_err(|e| e.to_string())?;
        fs::write(arcade_dir.join("sn_arcade.wasm"), wasm_bytes).map_err(|e| e.to_string())?;
        let isl_js = "assets/islands/0123456789ab-sn_island.js";
        let isl_wasm = "assets/islands/0123456789ab-sn_island.wasm";
        fs::write(dir.join(isl_js), js_bytes).map_err(|e| e.to_string())?;
        fs::write(dir.join(isl_wasm), wasm_bytes).map_err(|e| e.to_string())?;
        let flg_js = "assets/flagship/0123456789ab-sn_flagship.js";
        let flg_wasm = "assets/flagship/0123456789ab-sn_flagship.wasm";
        fs::write(dir.join(flg_js), js_bytes).map_err(|e| e.to_string())?;
        fs::write(dir.join(flg_wasm), wasm_bytes).map_err(|e| e.to_string())?;

        let page = Path::new("learn/effects/index.html");
        let ok_arcade = format!(
            r#"<script type="module" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
        );
        assert!(verify_arcade_script_tag(&dir, page, &ok_arcade, "1").is_ok());

        for bad in [
            format!(
                r#"<script type="module" src="/assets/arcade/boot.js" data-wasm-integrity="{js_sri}" integrity="{wasm_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm"></script>"#
            ),
            format!(
                r#"<script type="module" src="https://evil.example/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script type="module" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="//evil.example/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script type="module" onbeforescriptexecute="x" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            // HTML5 `/` tag-name delimiter and mid-tag `/` separator must not smuggle event handlers or shadow `src`.
            format!(
                r#"<script/onload="x" type="module" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script type="module" src="/assets/arcade/boot.js" /onload="x" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script/src="https://evil.example/x.js" type="module" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            // Attribute-value substring spoofing must not satisfy required script attributes.
            format!(
                r#"<script data-spoof='type="module" crossorigin="anonymous" data-game-id="1"' src="/assets/arcade/boot.js" integrity="{js_sri}" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            // Quoted `>` inside an attribute value must not truncate tag parsing before an event handler.
            format!(
                r#"<script type="module" data-note=">" onload="x" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
        ] {
            assert!(
                verify_arcade_script_tag(&dir, page, &bad, "1").is_err(),
                "arcade must reject: {bad}"
            );
        }

        let ok_arcade_quoted_gt = format!(
            r#"<script type="module" data-note="a > b" src="/assets/arcade/boot.js" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm-url="/assets/arcade/sn_arcade.wasm" data-wasm-integrity="{wasm_sri}"></script>"#
        );
        assert!(verify_arcade_script_tag(&dir, page, &ok_arcade_quoted_gt, "1").is_ok());

        for bad_isl in [
            format!(
                r#"<script type="module" data-island="studio" src="//evil.example/{isl_js}" integrity="{js_sri}" crossorigin="anonymous" data-wasm-url="/{isl_wasm}" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script data-spoof='type="module" data-island="studio" crossorigin="anonymous"' src="/{isl_js}" integrity="{js_sri}" data-wasm-url="/{isl_wasm}" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script/onload="x" type="module" data-island="studio" src="/{isl_js}" integrity="{js_sri}" crossorigin="anonymous" data-wasm-url="/{isl_wasm}" data-wasm-integrity="{wasm_sri}"></script>"#
            ),
        ] {
            assert!(
                verify_island_script_tag(
                    &dir,
                    "learn/studio/index.html",
                    &bad_isl,
                    isl_js,
                    isl_wasm
                )
                .is_err(),
                "island must reject: {bad_isl}"
            );
        }

        for bad_flg in [
            format!(
                r#"<script type="module" ontoggle="x" src="/{flg_js}" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm="/{flg_wasm}" data-wasm-sri="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script data-spoof='type="module" crossorigin="anonymous" data-game-id="1"' src="/{flg_js}" integrity="{js_sri}" data-wasm="/{flg_wasm}" data-wasm-sri="{wasm_sri}"></script>"#
            ),
            format!(
                r#"<script type="module" src="/{flg_js}" /onload="x" integrity="{js_sri}" crossorigin="anonymous" data-game-id="1" data-wasm="/{flg_wasm}" data-wasm-sri="{wasm_sri}"></script>"#
            ),
        ] {
            assert!(
                verify_flagship_script_tag(
                    &dir,
                    "learn/forge/index.html",
                    &bad_flg,
                    flg_js,
                    flg_wasm,
                    "1"
                )
                .is_err(),
                "flagship must reject: {bad_flg}"
            );
        }

        assert!(
            check_img_dimensions(
                page,
                r#"<img alt="a > b" width="640" height="360" src="/assets/x.webp">"#
            )
            .is_ok()
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn external_assets_and_internal_links_block_protocol_rel_srcset_traversal_and_symlinks()
    -> Result<(), String> {
        let p = Path::new("index.html");
        assert!(
            check_external_assets(p, r#"<script src="//evil.example/x.js"></script>"#).is_err()
        );
        assert!(
            check_external_assets(
                p,
                r#"<img srcset="/local.png 1x, https://evil.example/x.png 2x">"#
            )
            .is_err()
        );
        assert!(check_external_assets(p, r#"<img srcset="/a.png 1x, /b.png 2x">"#).is_ok());

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-links-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let index = dir.join("index.html");
        fs::write(&index, b"ok").map_err(|e| e.to_string())?;

        let mut broken = 0usize;
        check_internal_links(
            &dir,
            p,
            r#"<a href="/../../etc/passwd">x</a>"#,
            "/",
            &[],
            &mut broken,
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(broken, 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.join("outside.html");
            fs::write(&outside, b"secret").map_err(|e| e.to_string())?;
            symlink(&outside, dir.join("sym.html")).map_err(|e| e.to_string())?;
            let mut sym_broken = 0usize;
            check_internal_links(
                &dir,
                p,
                r#"<a href="/sym.html">sym</a>"#,
                "/",
                &[],
                &mut sym_broken,
            )
            .map_err(|e| e.to_string())?;
            assert_eq!(sym_broken, 1);
        }
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn verify_top_level_css_assets_enforces_hash_and_cross_file_keyframes() -> Result<(), String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sn-site-css-verify-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let assets = dir.join("assets");
        fs::create_dir_all(&assets).map_err(|e| e.to_string())?;

        // Unhashed CSS must be rejected.
        fs::write(assets.join("site.css"), b"body{}").map_err(|e| e.to_string())?;
        assert!(verify_top_level_css_assets(&dir, false, false).is_err());
        fs::remove_file(assets.join("site.css")).map_err(|e| e.to_string())?;

        // Hash mismatch must be rejected.
        fs::write(assets.join("site.0123456789ab.css"), b"body{}").map_err(|e| e.to_string())?;
        assert!(verify_top_level_css_assets(&dir, false, false).is_err());
        fs::remove_file(assets.join("site.0123456789ab.css")).map_err(|e| e.to_string())?;

        // Duplicate @keyframes across two valid hashed CSS files must be rejected.
        let css_a = "@keyframes shared-spin { from { opacity: 0; } to { opacity: 1; } } main .alert{border-left:4px solid var(--sn-info);}\n";
        let css_b = "@keyframes shared-spin { from { opacity: 1; } to { opacity: 0; } }\n";
        let name_a = format!("site.{}.css", crate::sha256_hex12(css_a.as_bytes()));
        let name_b = format!("studio.{}.css", crate::sha256_hex12(css_b.as_bytes()));
        fs::write(assets.join(&name_a), css_a).map_err(|e| e.to_string())?;
        fs::write(assets.join(&name_b), css_b).map_err(|e| e.to_string())?;
        assert!(verify_top_level_css_assets(&dir, false, false).is_err());

        // Distinct @keyframes pass when locked nx.<sha12>.css is present.
        fs::remove_file(assets.join(&name_b)).map_err(|e| e.to_string())?;
        let css_c = "@keyframes other-spin { from { opacity: 1; } to { opacity: 0; } }\n";
        let name_c = format!("studio.{}.css", crate::sha256_hex12(css_c.as_bytes()));
        fs::write(assets.join(&name_c), css_c).map_err(|e| e.to_string())?;
        // Missing locked nx.<sha12>.css fails.
        assert!(verify_top_level_css_assets(&dir, false, false).is_err());
        // Wrong-digest nx.<sha12>.css fails.
        let bad_nx = b".nx-badge{color:red}\n";
        let bad_nx_name = format!("nx.{}.css", crate::sha256_hex12(bad_nx));
        fs::write(assets.join(&bad_nx_name), bad_nx).map_err(|e| e.to_string())?;
        assert!(verify_top_level_css_assets(&dir, false, false).is_err());
        fs::remove_file(assets.join(&bad_nx_name)).map_err(|e| e.to_string())?;
        // Valid locked nx.<sha12>.css passes.
        let nx_bytes = crate::theme::NX_CSS.as_bytes();
        let nx_name = format!("nx.{}.css", crate::sha256_hex12(nx_bytes));
        fs::write(assets.join(&nx_name), nx_bytes).map_err(|e| e.to_string())?;
        assert!(verify_top_level_css_assets(&dir, false, false).is_ok());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}

#[derive(Debug)]
enum JsonVal {
    Object(Vec<(String, JsonVal)>),
    Array(Vec<JsonVal>),
    Str(String),
    Other,
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonVal> {
        if depth > 32 {
            return None;
        }
        self.skip_ws();
        match self.peek()? {
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b'"' => self.parse_string().map(JsonVal::Str),
            b't' => self.consume(b"true").then_some(JsonVal::Other),
            b'f' => self.consume(b"false").then_some(JsonVal::Other),
            b'n' => self.consume(b"null").then_some(JsonVal::Other),
            b'-' | b'0'..=b'9' => self.parse_number().then_some(JsonVal::Other),
            _ => None,
        }
    }

    fn consume(&mut self, lit: &[u8]) -> bool {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b < 0x20 {
                return None;
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let unit = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&unit) {
                            if !self.consume(b"\\u") {
                                return None;
                            }
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            let ch = char::decode_utf16([unit, low]).next()?.ok()?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&unit) {
                            return None;
                        } else {
                            out.push(char::from_u32(u32::from(unit))?);
                        }
                    }
                    _ => return None,
                }
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                let ch = s.chars().next()?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        None
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let hex = self.bytes.get(self.pos..self.pos + 4)?;
        if !hex.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let hex_s = std::str::from_utf8(hex).ok()?;
        let val = u16::from_str_radix(hex_s, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn parse_number(&mut self) -> bool {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return false,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let fstart = self.pos;
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
            if self.pos == fstart {
                return false;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let estart = self.pos;
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
            if self.pos == estart {
                return false;
            }
        }
        self.pos > start
    }

    fn parse_array(&mut self, depth: usize) -> Option<JsonVal> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(JsonVal::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(JsonVal::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<JsonVal> {
        self.pos += 1;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JsonVal::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek()? != b':' {
                return None;
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            fields.push((key, val));
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(JsonVal::Object(fields));
                }
                _ => return None,
            }
        }
    }
}

fn check_decoded_json_ld_str(s: &str, path: &Path) -> Result<(), SiteError> {
    let norm = normalize_url_for_scheme_check(s);
    for forbidden in ["</script", "javascript:", "vbscript:", "data:text/html"] {
        if norm.contains(forbidden) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: forbidden token '{forbidden}' in decoded JSON-LD string.",
                path.display()
            )));
        }
    }
    Ok(())
}

fn validate_json_ld_node(val: &JsonVal, path: &Path) -> Result<(), SiteError> {
    match val {
        JsonVal::Object(fields) => {
            let is_prog_lang = fields.iter().any(|(k, v)| {
                k == "@type" && matches!(v, JsonVal::Str(s) if s == "ProgrammingLanguage")
            });
            if is_prog_lang {
                for (k, _) in fields {
                    if k == "applicationCategory" || k == "softwareVersion" {
                        return Err(SiteError::SecurityViolation(format!(
                            "{}: ProgrammingLanguage JSON-LD node must not contain '{k}'.",
                            path.display()
                        )));
                    }
                }
            }
            for (k, v) in fields {
                check_decoded_json_ld_str(k, path)?;
                validate_json_ld_node(v, path)?;
            }
        }
        JsonVal::Array(items) => {
            for item in items {
                validate_json_ld_node(item, path)?;
            }
        }
        JsonVal::Str(s) => check_decoded_json_ld_str(s, path)?,
        JsonVal::Other => {}
    }
    Ok(())
}

/// Validates and strips inert `<script type="application/ld+json">` blocks strictly inside `<head>`.
pub fn strip_and_verify_json_ld(path: &Path, html: &str) -> Result<String, SiteError> {
    const OPEN: &str = "<script type=\"application/ld+json\">";
    const CLOSE: &str = "</script>";
    let lower = html.to_ascii_lowercase();
    let head_end = lower.find("</head>");
    let mut out = String::with_capacity(html.len());
    let mut offset = 0usize;
    while let Some(rel) = lower[offset..].find("<script") {
        let start = offset + rel;
        let rest_raw = &html[start..];
        let rest_low = &lower[start..];
        let is_ld = rest_low.starts_with("<script type=\"application/ld+json\"");
        if !is_ld {
            out.push_str(&html[offset..start + "<script".len()]);
            offset = start + "<script".len();
            continue;
        }
        if !rest_raw.starts_with(OPEN) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: non-canonical application/ld+json <script> tag.",
                path.display()
            )));
        }
        if let Some(he) = head_end {
            if start >= he {
                return Err(SiteError::SecurityViolation(format!(
                    "{}: application/ld+json <script> tag must appear strictly inside <head>.",
                    path.display()
                )));
            }
        } else {
            return Err(SiteError::SecurityViolation(format!(
                "{}: application/ld+json requires a closing </head> tag.",
                path.display()
            )));
        }
        let body_start = OPEN.len();
        let Some(close_rel) = rest_low[body_start..].find(CLOSE) else {
            return Err(SiteError::SecurityViolation(format!(
                "{}: unclosed application/ld+json <script> tag.",
                path.display()
            )));
        };
        let body = rest_raw[body_start..body_start + close_rel].trim();
        let body_low = body.to_ascii_lowercase();
        if body.is_empty()
            || !body.starts_with('{')
            || !body.ends_with('}')
            || body.contains('<')
            || body_low.contains("javascript:")
            || body_low.contains("vbscript:")
            || body_low.contains("data:text/html")
        {
            return Err(SiteError::SecurityViolation(format!(
                "{}: invalid application/ld+json payload.",
                path.display()
            )));
        }
        let mut parser = JsonParser::new(body);
        let parsed = parser.parse_value(0).ok_or_else(|| {
            SiteError::SecurityViolation(format!(
                "{}: malformed RFC 8259 JSON in application/ld+json.",
                path.display()
            ))
        })?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(SiteError::SecurityViolation(format!(
                "{}: trailing characters in application/ld+json.",
                path.display()
            )));
        }
        let JsonVal::Object(ref fields) = parsed else {
            return Err(SiteError::SecurityViolation(format!(
                "{}: application/ld+json root must be a JSON object.",
                path.display()
            )));
        };
        let has_ctx = fields.iter().any(|(k, v)| {
            k == "@context" && matches!(v, JsonVal::Str(s) if s == "https://schema.org")
        });
        if !has_ctx {
            return Err(SiteError::SecurityViolation(format!(
                "{}: application/ld+json missing @context https://schema.org.",
                path.display()
            )));
        }
        validate_json_ld_node(&parsed, path)?;
        out.push_str(&html[offset..start]);
        offset = start + body_start + close_rel + CLOSE.len();
    }
    out.push_str(&html[offset..]);
    Ok(out)
}

/// Permit `<script>` on Tier-1 routes strictly when it is an inert `application/ld+json` block
/// inside `<head>`.
pub fn verify_tier1_no_executable_scripts(path: &Path, html: &str) -> Result<(), SiteError> {
    let no_ld = strip_and_verify_json_ld(path, html)?;
    let lower = no_ld.to_ascii_lowercase();
    if lower.contains("<script") {
        return Err(SiteError::SecurityViolation(format!(
            "{}: forbidden executable or non-canonical <script> tag detected.",
            path.display()
        )));
    }
    Ok(())
}

fn is_dense_rel_out(rel_out: &str) -> bool {
    rel_out.starts_with("docs/")
        || rel_out.starts_with("tools/")
        || rel_out.starts_with("crates/")
        || rel_out.starts_with("waves/")
        || rel_out.starts_with("gates/")
        || rel_out.starts_with("reference/")
        || rel_out.starts_with("matrix/")
}

fn html_has_class_token(html: &str, token: &str) -> bool {
    let mut rest = html;
    while let Some(pos) = rest.find("class=\"") {
        let after = &rest[pos + 7..];
        let Some(end) = after.find('"') else {
            break;
        };
        if after[..end].split_whitespace().any(|c| c == token) {
            return true;
        }
        rest = &after[end + 1..];
    }
    false
}

fn verify_m4_html_invariants(path: &Path, rel_out: &str, html: &str) -> Result<(), SiteError> {
    for class_tok in [
        "btn--primary",
        "ade-stage",
        "ade-topbar",
        "ade-tab",
        "stage-frame",
        "cli-strip-lbl",
        "cli-label",
        "stage-card",
        "stage-bar",
    ] {
        if html_has_class_token(html, class_tok) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: dangling legacy class '{class_tok}' detected.",
                path.display()
            )));
        }
    }
    for attr_tok in [
        "id=\"main\"",
        "id=\"morph-popover\"",
        "id=\"density-popover\"",
        "id=\"pal-popover\"",
    ] {
        if html.contains(attr_tok) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: dangling legacy selector token '{attr_tok}' detected.",
                path.display()
            )));
        }
    }
    if is_dense_rel_out(rel_out) && html.contains("class=\"page-backdrop\"") {
        return Err(SiteError::SecurityViolation(format!(
            "{}: dense subpage '{rel_out}' must not emit .page-backdrop.",
            path.display()
        )));
    }
    if let Some(start) = html.find("id=\"appearance-popover\"")
        && let Some(end) = html[start..].find("</div>\n<main")
    {
        let pop = &html[start..start + end];
        if pop.contains("SEAM-04") {
            return Err(SiteError::SecurityViolation(format!(
                "{}: #appearance-popover exposes internal ID 'SEAM-04'.",
                path.display()
            )));
        }
    }
    if rel_out == "index.html" {
        let band_count = html.matches("class=\"home-band").count();
        if !(5..=6).contains(&band_count) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: homepage must have 5..=6 .home-band sections, found {band_count}.",
                path.display()
            )));
        }
        for required in [
            "appearance-popover",
            "id=\"morph-auto\" checked",
            "id=\"density-normal\" checked",
            "id=\"theme-auto\" checked",
            "class=\"ed-stage\"",
        ] {
            if !html.contains(required) {
                return Err(SiteError::SecurityViolation(format!(
                    "{}: homepage missing required editorial-v3 marker '{required}'.",
                    path.display()
                )));
            }
        }
        for banned in [
            "foundry-hero.jpg",
            "icon.jpg",
            "/assets/themes.",
            "/assets/studio.",
            "/assets/interactive.",
            "nx-stepper",
            "nx-compare",
            "nx-gauges",
            "probes/blood/main.sn",
            "edit-CAS",
            "SN-INV-01",
            "G15",
        ] {
            if html.contains(banned) {
                return Err(SiteError::SecurityViolation(format!(
                    "{}: homepage contains banned editorial-v2 token '{banned}'.",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

fn verify_m4_site_css_invariants(path: &Path, css: &str) -> Result<(), SiteError> {
    for legacy in [
        ".btn--primary",
        ".ade-stage",
        ".ade-topbar",
        ".ade-tab",
        ".stage-frame",
        ".cli-strip-lbl",
        ".cli-label",
        ".stage-card",
        ".stage-bar",
        ".pal-trigger",
        ".pal-popover",
        ".morph-trigger:",
        ".morph-trigger ",
        ".morph-popover",
        ".density-trigger",
        ".density-popover",
        "#main",
        "Sharbh Mono Nerd Font",
        "Sharbh Nerd Font",
        "backdrop-filter",
        "foundry-hero.jpg",
        "border-radius: 999px",
        "border-radius:999px",
    ] {
        if css.contains(legacy) {
            return Err(SiteError::SecurityViolation(format!(
                "{}: banned or legacy CSS token '{legacy}' detected.",
                path.display()
            )));
        }
    }
    for line in css.lines() {
        let lower = line.to_ascii_lowercase();
        if (lower.contains("--sn-font-sans:") || lower.contains("--sn-font-mono:"))
            && lower.replace("sans-serif", "").contains("serif")
        {
            return Err(SiteError::SecurityViolation(format!(
                "{}: Tier-1 font stack must not reference a serif font: '{line}'",
                path.display()
            )));
        }
    }
    if !css.contains("main .alert{border-left:4px solid")
        && !css.contains("main .alert { border-left: 4px solid")
    {
        return Err(SiteError::SecurityViolation(format!(
            "{}: missing higher-specificity main .alert border-left accent rule.",
            path.display()
        )));
    }
    Ok(())
}
