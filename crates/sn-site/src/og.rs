//! Deterministic pure-Rust `1200x630` OpenGraph PNG cards for `shulni.dev` routes.

use crate::error::SiteError;
use crate::og_card::{Canvas, OgCardError, Rgb};
use std::path::Path;

pub use crate::og_card::{OG_HEIGHT, OG_WIDTH};

// Emerald Obsidian & Mint palette.
const BG: Rgb = [0x06, 0x16, 0x13];
const BAR: Rgb = [0x0A, 0x22, 0x1D];
const PANEL: Rgb = [0x0D, 0x2C, 0x25];
const GRID: Rgb = [0x0B, 0x25, 0x20];
const BORDER: Rgb = [0x1D, 0x56, 0x47];
const INK: Rgb = [0xEC, 0xFD, 0xF5];
const MUTED: Rgb = [0x6E, 0xE7, 0xB7];
const ACCENT: Rgb = [0x10, 0xB9, 0x81];
const INFO: Rgb = [0x38, 0xBD, 0xF8];
const WARN: Rgb = [0xFB, 0xBF, 0x24];
const DANGER: Rgb = [0xFB, 0x71, 0x85];

fn map_og_err(err: OgCardError) -> SiteError {
    match err {
        OgCardError::ForbiddenToken { .. } => SiteError::SecurityViolation(err.to_string()),
        other => SiteError::InvalidManifest(other.to_string()),
    }
}

fn render_card(
    bar: &str,
    title: &str,
    subtitle: &str,
    stages: &[(&str, &str, Rgb); 4],
) -> Result<Vec<u8>, SiteError> {
    let mut c = Canvas::new(OG_WIDTH, OG_HEIGHT, BG);
    c.draw_grid(40, GRID);
    c.fill_rect(0, 0, OG_WIDTH as i32, 62, BAR);
    c.fill_rect(0, 60, OG_WIDTH as i32, 2, ACCENT);
    let max_right = (OG_WIDTH as i32) - 48;
    c.draw_text_checked(48, 22, bar, 2, 900, INK)
        .map_err(map_og_err)?;
    c.draw_text_checked(920, 22, "SHULNI.DEV", 2, max_right, ACCENT)
        .map_err(map_og_err)?;
    c.draw_text_checked(48, 130, title, 5, max_right, INK)
        .map_err(map_og_err)?;
    c.draw_text_checked(48, 210, subtitle, 3, max_right, MUTED)
        .map_err(map_og_err)?;

    for (idx, (eye, label, tone)) in stages.iter().enumerate() {
        let x = 48 + (idx as i32) * 284;
        c.fill_rect(x, 336, 248, 136, PANEL);
        c.stroke_rect(x, 336, 248, 136, 2, *tone);
        c.fill_rect(x, 350, 6, 108, *tone);
        c.draw_text_checked(x + 22, 366, eye, 2, x + 240, MUTED)
            .map_err(map_og_err)?;
        c.draw_text_checked(x + 22, 412, label, 3, x + 240, INK)
            .map_err(map_og_err)?;
        if idx < 3 {
            c.fill_rect(x + 252, 402, 28, 3, BORDER);
        }
    }
    c.fill_rect(0, 566, OG_WIDTH as i32, 2, ACCENT);
    c.fill_rect(0, 568, OG_WIDTH as i32, 62, BAR);
    c.draw_text_checked(
        48,
        590,
        "SHULNI // ZERO-GC EFFECTS TO ISO C11",
        2,
        max_right,
        MUTED,
    )
    .map_err(map_og_err)?;
    c.encode_png().map_err(map_og_err)
}

/// Writes deterministic `1200x630` OpenGraph PNG cards under `assets/og/`.
pub fn write_route_og_cards(out_dir: &Path) -> Result<(), SiteError> {
    let dir = out_dir.join("assets/og");
    crate::manifest::ensure_real_dir(&dir)?;
    let studio = render_card(
        "SHULNI // LIVE COMPILER STUDIO",
        "SHULNI .SN WASM STUDIO",
        "EFFECTS | ARENA FRAMES | ISO C11 | ABI",
        &[
            ("01 FRONTEND", "LEXER AST", INFO),
            ("02 EFFECTS", "SAFE ROW", DANGER),
            ("03 MEMORY", "ARENA", WARN),
            ("04 EMITTER", "ISO C11", ACCENT),
        ],
    )?;
    crate::manifest::write_regular_atomic(&dir.join("studio.png"), &studio)?;
    let waves = render_card(
        "SHULNI // COMPILED WAVES",
        "WAVE GALLERY PROOFS",
        "BUILD-TIME .SN TO ISO C11 LOWERING",
        &[
            ("WAVE 0-1", "PURE C11", ACCENT),
            ("WAVE 3-4", "CONTRACTS", INFO),
            ("NEGATIVE", "REJECTIONS", DANGER),
            ("RUNTIME", "0 B JS", ACCENT),
        ],
    )?;
    crate::manifest::write_regular_atomic(&dir.join("waves.png"), &waves)?;
    Ok(())
}

/// Maximum permitted size for each emitted favicon asset (`32 KiB`).
pub const FAVICON_HARD_CAP: usize = 32_768;

fn blend_px(dst: Rgb, src: Rgb, alpha: f64) -> Rgb {
    let a = alpha.clamp(0.0, 1.0);
    [
        (dst[0] as f64 * (1.0 - a) + src[0] as f64 * a).round() as u8,
        (dst[1] as f64 * (1.0 - a) + src[1] as f64 * a).round() as u8,
        (dst[2] as f64 * (1.0 - a) + src[2] as f64 * a).round() as u8,
    ]
}

fn lerp_rgb(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f64 * (1.0 - t) + b[0] as f64 * t).round() as u8,
        (a[1] as f64 * (1.0 - t) + b[1] as f64 * t).round() as u8,
        (a[2] as f64 * (1.0 - t) + b[2] as f64 * t).round() as u8,
    ]
}

fn in_tri(px: f64, py: f64, a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let d1 = (px - b.0) * (a.1 - b.1) - (a.0 - b.0) * (py - b.1);
    let d2 = (px - c.0) * (b.1 - c.1) - (b.0 - c.0) * (py - c.1);
    let d3 = (px - a.0) * (c.1 - a.1) - (c.0 - a.0) * (py - a.1);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn rounded_rect_sdf(x: f64, y: f64, cx: f64, cy: f64, hw: f64, hh: f64, r: f64) -> f64 {
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn sample_shulni_mark(u: f64, v: f64) -> Rgb {
    let t = (v / 256.0).clamp(0.0, 1.0);
    let mut col = lerp_rgb([0x0B, 0x24, 0x1A], [0x05, 0x13, 0x0D], t);
    let d_rim = rounded_rect_sdf(u, v, 128.0, 128.0, 118.0, 118.0, 50.0);
    if d_rim.abs() <= 4.5 {
        let rim = lerp_rgb([0x6E, 0xE7, 0xB7], [0x04, 0x78, 0x57], t);
        col = blend_px(col, rim, 0.75 * (1.0 - d_rim.abs() / 4.5));
    }
    // Left emerald eagle-wing blades
    if in_tri(u, v, (126.0, 142.0), (58.0, 68.0), (120.0, 160.0))
        || in_tri(u, v, (124.0, 166.0), (66.0, 114.0), (124.0, 182.0))
    {
        col = lerp_rgb(
            [0xA7, 0xF3, 0xD0],
            [0x10, 0xB9, 0x81],
            ((v - 68.0) / 114.0).clamp(0.0, 1.0),
        );
    }
    // Right-biased brushed-steel Trishula (x=148 center, single right outer tine)
    let shaft = (u - 148.0).abs() <= 4.5 && (60.0..=202.0).contains(&v);
    let spear = in_tri(u, v, (148.0, 32.0), (136.0, 70.0), (160.0, 70.0))
        || in_tri(u, v, (148.0, 220.0), (142.0, 198.0), (154.0, 198.0));
    let right_tine = in_tri(u, v, (188.0, 56.0), (174.0, 108.0), (152.0, 114.0))
        || ((u - 178.0).abs() <= 6.0 && (66.0..=108.0).contains(&v));
    let collar = rounded_rect_sdf(u, v, 148.0, 109.0, 14.0, 4.5, 3.0) <= 0.0;
    let outer_c = (u - 148.0).powi(2) + (v - 138.0).powi(2);
    let inner_c = (u - 148.0).powi(2) + (v - 129.0).powi(2);
    let crescent = outer_c <= 34.0 * 34.0 && inner_c >= 29.0 * 29.0 && v >= 134.0;
    if shaft || spear || right_tine || collar || crescent {
        col = [0xF8, 0xFA, 0xFC];
    }
    col
}

fn render_favicon_rgb8_png(size: u32) -> Result<Vec<u8>, SiteError> {
    let mut rgb = vec![0u8; (size as usize) * (size as usize) * 3];
    let scale = 256.0 / (size as f64);
    for y in 0..size {
        for x in 0..size {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            for sy in 0..2 {
                for sx in 0..2 {
                    let u = (x as f64 + (sx as f64 + 0.5) * 0.5) * scale;
                    let v = (y as f64 + (sy as f64 + 0.5) * 0.5) * scale;
                    let px = sample_shulni_mark(u, v);
                    r += px[0] as u32;
                    g += px[1] as u32;
                    b += px[2] as u32;
                }
            }
            let idx = ((y * size + x) * 3) as usize;
            rgb[idx] = (r / 4) as u8;
            rgb[idx + 1] = (g / 4) as u8;
            rgb[idx + 2] = (b / 4) as u8;
        }
    }
    crate::og_card::encode_rgb8_png(size, size, &rgb)
        .map_err(|e| SiteError::InvalidManifest(e.to_string()))
}

fn wrap_png_as_ico(png_32: &[u8]) -> Result<Vec<u8>, SiteError> {
    let png_len = u32::try_from(png_32.len())
        .map_err(|_| SiteError::InvalidManifest("favicon PNG exceeds u32::MAX.".to_owned()))?;
    let mut ico = Vec::with_capacity(22 + png_32.len());
    ico.extend_from_slice(&[
        0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 32, 32, 0x00, 0x00, 0x01, 0x00, 0x20, 0x00,
    ]);
    ico.extend_from_slice(&png_len.to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png_32);
    Ok(ico)
}

/// Renders deterministic `favicon.ico`, `assets/favicon-32x32.png`, and `assets/apple-touch-icon.png`.
pub fn write_favicons(out_dir: &Path) -> Result<(), SiteError> {
    let assets_dir = out_dir.join("assets");
    crate::manifest::ensure_real_dir(&assets_dir)?;
    let png_32 = render_favicon_rgb8_png(32)?;
    let png_180 = render_favicon_rgb8_png(180)?;
    let ico = wrap_png_as_ico(&png_32)?;
    if ico.len() > FAVICON_HARD_CAP
        || png_32.len() > FAVICON_HARD_CAP
        || png_180.len() > FAVICON_HARD_CAP
    {
        return Err(SiteError::BudgetExceeded(
            "Generated favicon asset exceeds 32 KiB cap.".to_owned(),
        ));
    }
    crate::manifest::write_regular_atomic(&out_dir.join("favicon.ico"), &ico)?;
    crate::manifest::write_regular_atomic(&assets_dir.join("favicon-32x32.png"), &png_32)?;
    crate::manifest::write_regular_atomic(&assets_dir.join("apple-touch-icon.png"), &png_180)?;
    Ok(())
}

fn read_optional_repo_favicon(path: &Path) -> Result<Option<Vec<u8>>, SiteError> {
    match crate::read_regular_capped(path, FAVICON_HARD_CAP as u64) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(SiteError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(SiteError::BudgetExceeded(_)) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Copies 3D Foundry favicons from `repo_root/brand/assets/` when valid and capped; else falls back to procedural favicons.
pub fn write_favicons_from_repo(repo_root: &Path, out_dir: &Path) -> Result<(), SiteError> {
    let brand_dir = repo_root.join("brand/assets");
    let ico_src = brand_dir.join("favicon.ico");
    let png32_src = brand_dir.join("favicon-32x32.png");
    let touch_src = brand_dir.join("apple-touch-icon.png");
    let png_magic: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    let ico_magic: [u8; 6] = [0x00, 0x00, 0x01, 0x00, 0x01, 0x00];
    let (Some(ico), Some(png32), Some(touch)) = (
        read_optional_repo_favicon(&ico_src)?,
        read_optional_repo_favicon(&png32_src)?,
        read_optional_repo_favicon(&touch_src)?,
    ) else {
        return write_favicons(out_dir);
    };
    let sizes_ok = !ico.is_empty()
        && ico.len() <= FAVICON_HARD_CAP
        && !png32.is_empty()
        && png32.len() <= FAVICON_HARD_CAP
        && !touch.is_empty()
        && touch.len() <= FAVICON_HARD_CAP;
    let magic_ok = ico.len() >= 30
        && ico[..6] == ico_magic
        && ico[22..30] == png_magic
        && png32.starts_with(&png_magic)
        && touch.starts_with(&png_magic);
    if sizes_ok && magic_ok {
        let assets_dir = out_dir.join("assets");
        crate::manifest::ensure_real_dir(&assets_dir)?;
        crate::manifest::write_regular_atomic(&out_dir.join("favicon.ico"), &ico)?;
        crate::manifest::write_regular_atomic(&assets_dir.join("favicon-32x32.png"), &png32)?;
        crate::manifest::write_regular_atomic(&assets_dir.join("apple-touch-icon.png"), &touch)?;
        return Ok(());
    }
    write_favicons(out_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::og_card::validate_og_text;
    use std::fs;

    #[test]
    fn route_og_cards_are_deterministic_and_under_64k() {
        let a = std::env::temp_dir().join(format!("sn-og-a-{}", std::process::id()));
        let b = std::env::temp_dir().join(format!("sn-og-b-{}", std::process::id()));
        let _ = fs::remove_dir_all(&a);
        let _ = fs::remove_dir_all(&b);
        write_route_og_cards(&a).unwrap_or_else(|e| panic!("og a: {e}"));
        write_route_og_cards(&b).unwrap_or_else(|e| panic!("og b: {e}"));
        for name in ["studio.png", "waves.png"] {
            let p1 = fs::read(a.join("assets/og").join(name)).unwrap_or_else(|e| panic!("{e}"));
            let p2 = fs::read(b.join("assets/og").join(name)).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(p1, p2);
            assert_eq!(&p1[..8], b"\x89PNG\r\n\x1a\n");
            assert!(p1.len() < 65_536, "{name} too large: {}", p1.len());
        }
        let _ = fs::remove_dir_all(&a);
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn og_text_validation_transliterates_and_rejects_bad_inputs() {
        assert_eq!(
            validate_og_text("v0.0.1 \u{00B7} J5K6Q7Z89 \u{2014} OK", Some(800), 2)
                .unwrap_or_else(|e| panic!("unexpected err: {e}")),
            "v0.0.1 | J5K6Q7Z89 - OK"
        );
        assert!(validate_og_text("BAD \u{2620}", Some(800), 2).is_err());
        assert!(validate_og_text("SRX-SN STUDIO", Some(800), 2).is_err());
        assert!(validate_og_text("LONG TEXT", Some(20), 5).is_err());
    }

    #[test]
    fn register_a_social_kit_assets_exist_and_have_valid_signatures() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let avatar = fs::read(root.join("brand/social/avatar-mark-512.png"))
            .unwrap_or_else(|e| panic!("missing Register A avatar: {e}"));
        assert!(avatar.starts_with(b"\x89PNG\r\n\x1a\n"));
        let og = fs::read(root.join("brand/social/og-foundry-1200x630.jpg"))
            .unwrap_or_else(|e| panic!("missing Register A foundry OG: {e}"));
        assert!(og.starts_with(b"\xFF\xD8\xFF"));
    }

    #[cfg(unix)]
    #[test]
    fn route_og_cards_rejects_symlink_ancestor_output_dir() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("sn-og-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real = base.join("real");
        let link = base.join("link");
        let _ = fs::create_dir_all(&real);
        let _ = symlink(&real, &link);

        assert!(write_route_og_cards(&link.join("nested")).is_err());
        assert!(!real.join("nested").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn favicons_are_deterministic_valid_ico_and_png() {
        let out_a = std::env::temp_dir().join(format!("sn-fav-a-{}", std::process::id()));
        let out_b = std::env::temp_dir().join(format!("sn-fav-b-{}", std::process::id()));
        let _ = fs::remove_dir_all(&out_a);
        let _ = fs::remove_dir_all(&out_b);
        write_favicons(&out_a).unwrap_or_else(|e| panic!("fav a: {e}"));
        write_favicons(&out_b).unwrap_or_else(|e| panic!("fav b: {e}"));
        for rel in [
            "favicon.ico",
            "assets/favicon-32x32.png",
            "assets/apple-touch-icon.png",
        ] {
            let a = fs::read(out_a.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"));
            let b = fs::read(out_b.join(rel)).unwrap_or_else(|e| panic!("read2 {rel}: {e}"));
            assert_eq!(a, b, "{rel} must be deterministic");
            assert!(!a.is_empty() && a.len() <= FAVICON_HARD_CAP);
            if rel.ends_with(".ico") {
                assert_eq!(&a[..8], &[0, 0, 1, 0, 1, 0, 32, 32]);
                assert!(a.len() > 22 && a[22..].starts_with(b"\x89PNG\r\n\x1a\n"));
            } else {
                assert!(a.starts_with(b"\x89PNG\r\n\x1a\n"));
            }
        }
        let _ = fs::remove_dir_all(&out_a);
        let _ = fs::remove_dir_all(&out_b);
    }

    #[test]
    fn favicons_from_repo_rejects_symlinks_and_falls_back_on_oversize_or_missing()
    -> Result<(), SiteError> {
        let base = std::env::temp_dir().join(format!("sn-fav-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out = base.join("out");

        write_favicons_from_repo(&base, &out)?;
        assert!(out.join("favicon.ico").is_file());

        let brand = base.join("brand/assets");
        fs::create_dir_all(&brand)?;
        let oversized = vec![0u8; FAVICON_HARD_CAP + 1];
        fs::write(brand.join("favicon.ico"), oversized)?;
        let out_over = base.join("out_over");
        write_favicons_from_repo(&base, &out_over)?;
        assert!(out_over.join("favicon.ico").is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let outside = base.join("outside.ico");
            fs::write(&outside, b"secret")?;
            let _ = fs::remove_file(brand.join("favicon.ico"));
            symlink(&outside, brand.join("favicon.ico"))?;
            assert!(write_favicons_from_repo(&base, &base.join("out_sym_file")).is_err());

            let sym_repo = base.join("sym_repo");
            let sym_brand = sym_repo.join("brand");
            fs::create_dir_all(&sym_brand)?;
            let real_assets = base.join("real_assets");
            fs::create_dir_all(&real_assets)?;
            symlink(&real_assets, sym_brand.join("assets"))?;
            assert!(write_favicons_from_repo(&sym_repo, &base.join("out_sym_dir")).is_err());
        }

        let _ = fs::remove_dir_all(&base);
        Ok(())
    }
}
