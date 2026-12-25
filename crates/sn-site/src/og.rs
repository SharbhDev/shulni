//! Deterministic pure-Rust `1200x630` OpenGraph PNG cards for `shulni.dev` routes.

use crate::error::SiteError;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use std::io::Write;
use std::path::Path;

pub const OG_WIDTH: u32 = 1200;
pub const OG_HEIGHT: u32 = 630;

// Emerald Obsidian & Mint palette.
const BG: [u8; 3] = [0x06, 0x16, 0x13];
const BAR: [u8; 3] = [0x0A, 0x22, 0x1D];
const PANEL: [u8; 3] = [0x0D, 0x2C, 0x25];
const GRID: [u8; 3] = [0x0B, 0x25, 0x20];
const BORDER: [u8; 3] = [0x1D, 0x56, 0x47];
const INK: [u8; 3] = [0xEC, 0xFD, 0xF5];
const MUTED: [u8; 3] = [0x6E, 0xE7, 0xB7];
const ACCENT: [u8; 3] = [0x10, 0xB9, 0x81];
const INFO: [u8; 3] = [0x38, 0xBD, 0xF8];
const WARN: [u8; 3] = [0xFB, 0xBF, 0x24];
const DANGER: [u8; 3] = [0xFB, 0x71, 0x85];

fn fill(buf: &mut [u8], x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(OG_WIDTH as i32);
    let y1 = (y + h).min(OG_HEIGHT as i32);
    for py in y0..y1 {
        let row = (py as usize) * (OG_WIDTH as usize) * 3;
        for px in x0..x1 {
            let i = row + (px as usize) * 3;
            buf[i..i + 3].copy_from_slice(&c);
        }
    }
}

fn stroke(buf: &mut [u8], x: i32, y: i32, w: i32, h: i32, t: i32, c: [u8; 3]) {
    fill(buf, x, y, w, t, c);
    fill(buf, x, y + h - t, w, t, c);
    fill(buf, x, y, t, h, c);
    fill(buf, x + w - t, y, t, h, c);
}

fn transliterate_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{00B7}' => out.push('|'),
            '\u{2014}' | '\u{2013}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            other => out.push(other),
        }
    }
    out
}

fn glyph_opt(ch: char) -> Option<[u8; 7]> {
    match ch.to_ascii_uppercase() {
        ' ' => Some([0; 7]),
        'A' => Some([0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'B' => Some([0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
        'C' => Some([0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
        'D' => Some([0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C]),
        'E' => Some([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
        'F' => Some([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
        'G' => Some([0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
        'H' => Some([0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'I' => Some([0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        'J' => Some([0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C]),
        'K' => Some([0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
        'L' => Some([0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
        'M' => Some([0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11]),
        'N' => Some([0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11]),
        'O' => Some([0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'P' => Some([0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
        'Q' => Some([0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
        'R' => Some([0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
        'S' => Some([0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
        'T' => Some([0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        'U' => Some([0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'V' => Some([0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
        'W' => Some([0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11]),
        'X' => Some([0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
        'Y' => Some([0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04]),
        'Z' => Some([0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
        '0' => Some([0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
        '1' => Some([0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        '2' => Some([0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F]),
        '3' => Some([0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E]),
        '4' => Some([0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
        '5' => Some([0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
        '6' => Some([0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E]),
        '7' => Some([0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
        '8' => Some([0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
        '9' => Some([0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
        '-' => Some([0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00]),
        '.' => Some([0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C]),
        '/' => Some([0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10]),
        '|' => Some([0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        ':' => Some([0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00]),
        _ => None,
    }
}

fn validate_og_text(raw: &str, max_width: i32, scale: i32) -> Result<String, SiteError> {
    let text = transliterate_ascii(raw);
    let upper = text.to_ascii_uppercase();
    for banned in ["SRX-SN", "PN-SBC", "PURE-RUST"] {
        if upper.contains(banned) {
            return Err(SiteError::InvalidManifest(format!(
                "OG card text contains forbidden token '{banned}': '{raw}'."
            )));
        }
    }
    let mut width = 0i32;
    for ch in text.chars() {
        if glyph_opt(ch).is_none() {
            return Err(SiteError::InvalidManifest(format!(
                "OG card text contains unmapped glyph '{ch}': '{raw}'."
            )));
        }
        width += 6 * scale;
    }
    if width > max_width {
        return Err(SiteError::InvalidManifest(format!(
            "OG card text width {width}px exceeds {max_width}px bound: '{raw}'."
        )));
    }
    Ok(text)
}

fn draw_text(
    buf: &mut [u8],
    mut x: i32,
    y: i32,
    text: &str,
    scale: i32,
    max_right: i32,
    c: [u8; 3],
) -> Result<(), SiteError> {
    let safe = validate_og_text(text, max_right - x, scale)?;
    for ch in safe.chars() {
        let Some(rows) = glyph_opt(ch) else {
            return Err(SiteError::InvalidManifest(format!(
                "OG card text contains unmapped glyph '{ch}'."
            )));
        };
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    fill(
                        buf,
                        x + rx * scale,
                        y + (ry as i32) * scale,
                        scale,
                        scale,
                        c,
                    );
                }
            }
        }
        x += 6 * scale;
    }
    Ok(())
}

fn write_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(tag);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

fn encode_rgb8(rgb: &[u8]) -> Result<Vec<u8>, SiteError> {
    let stride = (OG_WIDTH as usize) * 3;
    let mut raw = Vec::with_capacity((stride + 1) * (OG_HEIGHT as usize));
    for y in 0..OG_HEIGHT as usize {
        raw.push(0);
        raw.extend_from_slice(&rgb[y * stride..(y + 1) * stride]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw)?;
    let idat = enc.finish()?;
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&OG_WIDTH.to_be_bytes());
    ihdr[4..8].copy_from_slice(&OG_HEIGHT.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 2;
    let mut out = Vec::with_capacity(8 + 25 + 12 + idat.len() + 12);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &idat);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn render_card(
    bar: &str,
    title: &str,
    subtitle: &str,
    stages: &[(&str, &str, [u8; 3]); 4],
) -> Result<Vec<u8>, SiteError> {
    let mut rgb = vec![0u8; (OG_WIDTH as usize) * (OG_HEIGHT as usize) * 3];
    fill(&mut rgb, 0, 0, OG_WIDTH as i32, OG_HEIGHT as i32, BG);
    for gx in (0..OG_WIDTH as i32).step_by(40) {
        fill(&mut rgb, gx, 0, 1, OG_HEIGHT as i32, GRID);
    }
    for gy in (0..OG_HEIGHT as i32).step_by(40) {
        fill(&mut rgb, 0, gy, OG_WIDTH as i32, 1, GRID);
    }
    fill(&mut rgb, 0, 0, OG_WIDTH as i32, 62, BAR);
    fill(&mut rgb, 0, 60, OG_WIDTH as i32, 2, ACCENT);
    let max_right = (OG_WIDTH as i32) - 48;
    draw_text(&mut rgb, 48, 22, bar, 2, 900, INK)?;
    draw_text(&mut rgb, 920, 22, "SHULNI.DEV", 2, max_right, ACCENT)?;
    draw_text(&mut rgb, 48, 130, title, 5, max_right, INK)?;
    draw_text(&mut rgb, 48, 210, subtitle, 3, max_right, MUTED)?;

    for (idx, (eye, label, tone)) in stages.iter().enumerate() {
        let x = 48 + (idx as i32) * 284;
        fill(&mut rgb, x, 336, 248, 136, PANEL);
        stroke(&mut rgb, x, 336, 248, 136, 2, *tone);
        fill(&mut rgb, x, 350, 6, 108, *tone);
        draw_text(&mut rgb, x + 22, 366, eye, 2, x + 240, MUTED)?;
        draw_text(&mut rgb, x + 22, 412, label, 3, x + 240, INK)?;
        if idx < 3 {
            fill(&mut rgb, x + 252, 402, 28, 3, BORDER);
        }
    }
    fill(&mut rgb, 0, 566, OG_WIDTH as i32, 2, ACCENT);
    fill(&mut rgb, 0, 568, OG_WIDTH as i32, 62, BAR);
    draw_text(
        &mut rgb,
        48,
        590,
        "SHULNI // ZERO-GC EFFECTS TO ISO C11",
        2,
        max_right,
        MUTED,
    )?;
    encode_rgb8(&rgb)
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
            validate_og_text("v0.0.1 \u{00B7} J5K6Q7Z89 \u{2014} OK", 800, 2)
                .unwrap_or_else(|e| panic!("unexpected err: {e}")),
            "v0.0.1 | J5K6Q7Z89 - OK"
        );
        assert!(validate_og_text("BAD \u{2620}", 800, 2).is_err());
        assert!(validate_og_text("SRX-SN STUDIO", 800, 2).is_err());
        assert!(validate_og_text("LONG TEXT", 20, 5).is_err());
    }
}
