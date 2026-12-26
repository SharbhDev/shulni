//! Shared deterministic pure-Rust `RGB8` `1200x630` OpenGraph card renderer.
//!
//! Mirrored byte-identically across `srx-site`, `sn-site`, and `pn-site` and
//! enforced by `check_trinity_og_card_parity` in `srx-xtask`.

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use std::fmt;
use std::io::Write;

pub const OG_WIDTH: u32 = 1200;
pub const OG_HEIGHT: u32 = 630;
pub const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
pub const FORBIDDEN_OG_TOKENS: &[&str] = &["PURE-RUST", "PN-SBC", "SRX-SN"];

pub type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OgCardError {
    ForbiddenToken {
        token: &'static str,
        raw: String,
    },
    UnsupportedGlyph {
        ch: char,
        raw: String,
    },
    LineOverflow {
        text: String,
        width_px: i32,
        max_width: i32,
    },
    InvalidBuffer(String),
    Io(String),
}

impl fmt::Display for OgCardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ForbiddenToken { token, raw } => {
                write!(
                    f,
                    "OG card text contains forbidden token '{token}': '{raw}'."
                )
            }
            Self::UnsupportedGlyph { ch, raw } => {
                write!(
                    f,
                    "OG card text contains unsupported glyph '{ch}' in '{raw}'."
                )
            }
            Self::LineOverflow {
                text,
                width_px,
                max_width,
            } => write!(
                f,
                "OG card line '{text}' ({width_px}px) overflows max width {max_width}px."
            ),
            Self::InvalidBuffer(msg) => write!(f, "{msg}"),
            Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for OgCardError {}

/// Transliterates common typographic punctuation to ASCII while leaving unmapped
/// non-ASCII characters untouched so `validate_og_text` can reject them.
pub fn transliterate_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{00B7}' => out.push('|'),
            '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            '\u{2192}' => out.push_str("->"),
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            other => out.push(other),
        }
    }
    out
}

/// Transliterates typographic punctuation and replaces remaining non-ASCII or
/// control characters with ASCII spaces for dynamic prose rendering.
pub fn sanitize_ascii_prose(input: &str) -> String {
    let translit = transliterate_ascii(input);
    let mut out = String::with_capacity(translit.len());
    for ch in translit.chars() {
        if ch.is_ascii() && !ch.is_ascii_control() {
            out.push(ch);
        } else {
            out.push(' ');
        }
    }
    out
}

/// Returns the 5x7 bitmap for any printable ASCII character (`0x20..=0x7E`).
/// Each row stores its 5 pixels in the lower 5 bits.
pub fn glyph_5x7_opt(ch: char) -> Option<[u8; 7]> {
    let rows = match ch {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '#' => [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '*' => [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        ';' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x04, 0x08],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        '\\' => [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '`' => [0x08, 0x04, 0x02, 0x00, 0x00, 0x00, 0x00],
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'c' => [0x00, 0x00, 0x0E, 0x10, 0x10, 0x11, 0x0E],
        'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        'f' => [0x06, 0x09, 0x08, 0x1C, 0x08, 0x08, 0x08],
        'g' => [0x00, 0x0F, 0x11, 0x0F, 0x01, 0x11, 0x0E],
        'h' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        'n' => [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        'p' => [0x00, 0x1E, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'q' => [0x00, 0x0F, 0x11, 0x0F, 0x01, 0x01, 0x01],
        'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        't' => [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06],
        'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x1B, 0x11],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x00, 0x11, 0x11, 0x0F, 0x01, 0x11, 0x0E],
        'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        '{' => [0x02, 0x04, 0x04, 0x08, 0x04, 0x04, 0x02],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '}' => [0x08, 0x04, 0x04, 0x02, 0x04, 0x04, 0x08],
        '~' => [0x00, 0x00, 0x08, 0x15, 0x02, 0x00, 0x00],
        _ => return None,
    };
    Some(rows)
}

/// Returns the rendered pixel width of `text` using the 5x7 font at `scale`.
pub fn measure_text_px(text: &str, scale: i32) -> i32 {
    let count = text.chars().count();
    if count == 0 {
        0
    } else {
        (count as i32) * 6 * scale - scale
    }
}

/// Validates and transliterates OG card text against forbidden tokens, glyph
/// coverage, and an optional maximum pixel width.
pub fn validate_og_text(
    raw: &str,
    max_width: Option<i32>,
    scale: i32,
) -> Result<String, OgCardError> {
    let text = transliterate_ascii(raw);
    let upper = text.to_ascii_uppercase();
    for &token in FORBIDDEN_OG_TOKENS {
        if upper.contains(token) {
            return Err(OgCardError::ForbiddenToken {
                token,
                raw: raw.to_owned(),
            });
        }
    }
    for ch in text.chars() {
        if !ch.is_ascii() || glyph_5x7_opt(ch).is_none() {
            return Err(OgCardError::UnsupportedGlyph {
                ch,
                raw: raw.to_owned(),
            });
        }
    }
    if let Some(max_w) = max_width {
        let width_px = measure_text_px(&text, scale);
        if width_px > max_w {
            return Err(OgCardError::LineOverflow {
                text,
                width_px,
                max_width: max_w,
            });
        }
    }
    Ok(text)
}

pub struct Canvas {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, bg: Rgb) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let mut rgb = Vec::with_capacity(count.saturating_mul(3));
        for _ in 0..count {
            rgb.extend_from_slice(&bg);
        }
        Self { width, height, rgb }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.rgb
    }

    pub fn set_px(&mut self, x: i32, y: i32, color: Rgb) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 3;
        if idx + 3 <= self.rgb.len() {
            self.rgb[idx..idx + 3].copy_from_slice(&color);
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.width as i32);
        let y1 = y.saturating_add(h).min(self.height as i32);
        for py in y0..y1 {
            let row = (py as usize) * (self.width as usize) * 3;
            for px in x0..x1 {
                let idx = row + (px as usize) * 3;
                if idx + 3 <= self.rgb.len() {
                    self.rgb[idx..idx + 3].copy_from_slice(&color);
                }
            }
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, color: Rgb) {
        self.fill_rect(x, y, w, t, color);
        self.fill_rect(x, y + h - t, w, t, color);
        self.fill_rect(x, y, t, h, color);
        self.fill_rect(x + w - t, y, t, h, color);
    }

    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: Rgb) {
        let r = r.max(0).min(w / 2).min(h / 2);
        let r2 = r * r;
        for dy in 0..h {
            for dx in 0..w {
                let cx = if dx < r {
                    r - 1 - dx
                } else if dx >= w - r {
                    dx - (w - r)
                } else {
                    0
                };
                let cy = if dy < r {
                    r - 1 - dy
                } else if dy >= h - r {
                    dy - (h - r)
                } else {
                    0
                };
                if cx == 0 || cy == 0 || cx * cx + cy * cy <= r2 {
                    self.set_px(x + dx, y + dy, color);
                }
            }
        }
    }

    pub fn stroke_rounded_rect(&mut self, rect: Rect, r: i32, t: i32, border: Rgb, fill: Rgb) {
        self.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, r, border);
        self.fill_rounded_rect(
            rect.x + t,
            rect.y + t,
            rect.w - 2 * t,
            rect.h - 2 * t,
            (r - t).max(0),
            fill,
        );
    }

    pub fn draw_grid(&mut self, step: i32, color: Rgb) {
        if step <= 0 {
            return;
        }
        let mut x = 0;
        while x < self.width as i32 {
            self.fill_rect(x, 0, 1, self.height as i32, color);
            x += step;
        }
        let mut y = 0;
        while y < self.height as i32 {
            self.fill_rect(0, y, self.width as i32, 1, color);
            y += step;
        }
    }

    pub fn draw_char(
        &mut self,
        x: i32,
        y: i32,
        ch: char,
        scale: i32,
        color: Rgb,
    ) -> Result<(), OgCardError> {
        let Some(rows) = glyph_5x7_opt(ch) else {
            return Err(OgCardError::UnsupportedGlyph {
                ch,
                raw: ch.to_string(),
            });
        };
        let y_off = if matches!(ch, 'g' | 'p' | 'q' | 'y') {
            scale
        } else {
            0
        };
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    self.fill_rect(
                        x + rx * scale,
                        y + y_off + (ry as i32) * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
        Ok(())
    }

    pub fn draw_text_checked(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        scale: i32,
        max_right: i32,
        color: Rgb,
    ) -> Result<i32, OgCardError> {
        let safe = validate_og_text(text, Some(max_right - x), scale)?;
        let adv = 6 * scale;
        let mut cx = x;
        for ch in safe.chars() {
            self.draw_char(cx, y, ch, scale, color)?;
            cx += adv;
        }
        Ok(cx)
    }

    pub fn draw_text_wrapped(
        &mut self,
        bounds: Rect,
        max_lines: usize,
        text: &str,
        scale: i32,
        color: Rgb,
    ) -> Result<i32, OgCardError> {
        let safe = validate_og_text(text, None, scale)?;
        let adv = 6 * scale;
        let max_cols = (bounds.w / adv).max(1) as usize;
        let line_h = 10 * scale;
        let lines = wrap_words(&safe, max_cols, max_lines);
        let mut cy = bounds.y;
        for line in &lines {
            let mut cx = bounds.x;
            for ch in line.chars() {
                self.draw_char(cx, cy, ch, scale, color)?;
                cx += adv;
            }
            cy += line_h;
        }
        Ok(cy)
    }

    pub fn draw_badge(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        scale: i32,
        bg: Rgb,
        fg: Rgb,
    ) -> Result<i32, OgCardError> {
        let safe = validate_og_text(text, None, scale)?;
        let pad_x = 12;
        let pad_y = 7;
        let text_w = measure_text_px(&safe, scale);
        let w = text_w.max(0) + pad_x * 2;
        let h = 7 * scale + pad_y * 2;
        self.fill_rounded_rect(x, y, w, h, 6, bg);
        let mut cx = x + pad_x;
        let adv = 6 * scale;
        for ch in safe.chars() {
            self.draw_char(cx, y + pad_y, ch, scale, fg)?;
            cx += adv;
        }
        Ok(w)
    }

    pub fn encode_png(&self) -> Result<Vec<u8>, OgCardError> {
        encode_rgb8_png(self.width, self.height, &self.rgb)
    }
}

fn wrap_words(text: &str, max_cols: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let needed = if cur.is_empty() {
            word.chars().count()
        } else {
            cur.chars().count() + 1 + word.chars().count()
        };
        if needed <= max_cols {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        } else {
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                if lines.len() >= max_lines {
                    break;
                }
            }
            if word.chars().count() > max_cols {
                let mut truncated: String = word.chars().take(max_cols.saturating_sub(2)).collect();
                truncated.push_str("..");
                cur.push_str(&truncated);
            } else {
                cur.push_str(word);
            }
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    if lines.len() == max_lines {
        let joined_len = text.split_whitespace().collect::<Vec<_>>().join(" ").len();
        let used_len: usize =
            lines.iter().map(String::len).sum::<usize>() + lines.len().saturating_sub(1);
        if used_len + 1 < joined_len
            && let Some(last) = lines.last_mut()
            && last.chars().count() >= 3
        {
            let keep = last.chars().count().min(max_cols).saturating_sub(3);
            let mut trimmed: String = last.chars().take(keep).collect();
            trimmed.push_str("...");
            *last = trimmed;
        }
    }
    lines
}

/// Encodes an `RGB8` buffer (`width * height * 3` bytes) into a deterministic PNG stream.
pub fn encode_rgb8_png(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, OgCardError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| OgCardError::InvalidBuffer("PNG dimensions overflow.".to_owned()))?;
    if rgb.len() != expected {
        return Err(OgCardError::InvalidBuffer(format!(
            "PNG buffer length {} does not match {width}x{height} RGB8 ({expected}).",
            rgb.len()
        )));
    }

    let stride = (width as usize) * 3;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0);
        let row_start = y * stride;
        raw.extend_from_slice(&rgb[row_start..row_start + stride]);
    }

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(6));
    enc.write_all(&raw)
        .map_err(|e| OgCardError::Io(e.to_string()))?;
    let idat = enc.finish().map_err(|e| OgCardError::Io(e.to_string()))?;

    let mut out = Vec::with_capacity(64 + idat.len());
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // RGB8 color type
    write_chunk(&mut out, b"IHDR", &ihdr)?;
    write_chunk(&mut out, b"IDAT", &idat)?;
    write_chunk(&mut out, b"IEND", &[])?;
    Ok(out)
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) -> Result<(), OgCardError> {
    let len = u32::try_from(data.len())
        .map_err(|_| OgCardError::InvalidBuffer("PNG chunk exceeds u32::MAX.".to_owned()))?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(chunk_type);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transliterates_and_covers_all_printable_ascii() {
        let out = validate_og_text(
            "v0.0.1 \u{00B7} J5K6Q7Z89 \u{2014} ok\u{2026} a\u{2192}b \u{2018}q\u{2019} \u{201C}w\u{201D}",
            None,
            2,
        );
        assert_eq!(
            out.as_deref(),
            Ok("v0.0.1 | J5K6Q7Z89 - ok... a->b 'q' \"w\"")
        );
        for code in 0x20u8..=0x7Eu8 {
            let ch = code as char;
            assert!(
                glyph_5x7_opt(ch).is_some(),
                "missing printable ASCII glyph 0x{code:02X} ({ch:?})"
            );
        }
    }

    #[test]
    fn rejects_unmapped_glyph_forbidden_token_and_overflow() {
        assert!(matches!(
            validate_og_text("BAD \u{2620}", None, 2),
            Err(OgCardError::UnsupportedGlyph { ch: '\u{2620}', .. })
        ));
        for banned in ["pure-rust", "PN-SBC", "Srx-Sn"] {
            assert!(matches!(
                validate_og_text(banned, None, 2),
                Err(OgCardError::ForbiddenToken { .. })
            ));
        }
        assert!(matches!(
            validate_og_text("LONG TEXT", Some(20), 5),
            Err(OgCardError::LineOverflow { .. })
        ));
    }

    #[test]
    fn encodes_deterministic_rgb8_png_under_64k() {
        let mut c1 = Canvas::new(OG_WIDTH, OG_HEIGHT, [0x0D, 0x11, 0x17]);
        c1.draw_grid(40, [0x16, 0x20, 0x2E]);
        assert!(
            c1.draw_badge(48, 48, "OG CARD", 2, [0x10, 0x2E, 0x1E], [0x4A, 0xDE, 0x80])
                .is_ok()
        );
        assert!(
            c1.draw_text_checked(
                48,
                120,
                "Hello World 0123456789",
                4,
                1152,
                [0xF8, 0xFA, 0xFC]
            )
            .is_ok()
        );

        let mut c2 = Canvas::new(OG_WIDTH, OG_HEIGHT, [0x0D, 0x11, 0x17]);
        c2.draw_grid(40, [0x16, 0x20, 0x2E]);
        assert!(
            c2.draw_badge(48, 48, "OG CARD", 2, [0x10, 0x2E, 0x1E], [0x4A, 0xDE, 0x80])
                .is_ok()
        );
        assert!(
            c2.draw_text_checked(
                48,
                120,
                "Hello World 0123456789",
                4,
                1152,
                [0xF8, 0xFA, 0xFC]
            )
            .is_ok()
        );

        let p1 = c1
            .encode_png()
            .unwrap_or_else(|e| panic!("encode 1 failed: {e}"));
        let p2 = c2
            .encode_png()
            .unwrap_or_else(|e| panic!("encode 2 failed: {e}"));
        assert_eq!(p1, p2);
        assert_eq!(&p1[..8], &PNG_SIGNATURE);
        assert_eq!(
            u32::from_be_bytes([p1[16], p1[17], p1[18], p1[19]]),
            OG_WIDTH
        );
        assert_eq!(
            u32::from_be_bytes([p1[20], p1[21], p1[22], p1[23]]),
            OG_HEIGHT
        );
        assert_eq!(p1[24], 8);
        assert_eq!(p1[25], 2);
        assert!(p1.len() < 65_536, "OG PNG exceeds 64 KiB: {}", p1.len());
    }
}
