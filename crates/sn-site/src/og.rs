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
}
