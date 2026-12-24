use crate::cli::SiteTarget;
use crate::error::SiteError;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_THEME_DIR_ENTRIES: usize = 8_192;
const MAX_THEME_SCAN_DEPTH: usize = 32;
const MAX_BRAND_ASSET_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SCAN_TEXT_BYTES: u64 = 8 * 1024 * 1024;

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

fn reject_symlink_dir(dir: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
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

fn ensure_real_dir(dir: &Path) -> Result<(), SiteError> {
    reject_symlink_dir(dir)?;
    fs::create_dir_all(dir)?;
    reject_symlink_dir(dir)
}

fn is_real_dir(dir: &Path) -> Result<bool, SiteError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SiteError::SecurityViolation(format!(
                    "directory '{}' must not be a symlink",
                    dir.display()
                )));
            }
            Ok(meta.file_type().is_dir())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(SiteError::Io(e)),
    }
}

fn reject_symlink_or_nonfile(path: &Path) -> Result<(), SiteError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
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

fn read_regular_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SiteError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "asset '{}' must be a regular non-symlink file",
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
    if !fmeta.file_type().is_file() {
        return Err(SiteError::SecurityViolation(format!(
            "asset '{}' is not a regular file",
            path.display()
        )));
    }
    if fmeta.len() > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "asset '{}' exceeds {max_bytes} byte limit",
            path.display()
        )));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(SiteError::BudgetExceeded(format!(
            "asset '{}' exceeds {max_bytes} byte limit",
            path.display()
        )));
    }
    Ok(buf)
}

fn write_regular_atomic(path: &Path, bytes: &[u8]) -> Result<(), SiteError> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    reject_symlink_or_nonfile(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    reject_symlink_dir(parent)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("asset");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow() | unix_o_nonblock());
    }
    let mut file = opts.open(&tmp)?;
    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(SiteError::Io(e));
        }
    };
    if !fmeta.file_type().is_file() {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::SecurityViolation(format!(
            "temp file '{}' is not a regular file",
            tmp.display()
        )));
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(SiteError::Io(e));
    }
    drop(file);
    if let Err(e) = reject_symlink_or_nonfile(path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        SiteError::Io(e)
    })
}

fn copy_regular_asset(src: &Path, dst: &Path) -> Result<(), SiteError> {
    let bytes = read_regular_capped(src, MAX_BRAND_ASSET_BYTES)?;
    write_regular_atomic(dst, &bytes)
}

fn read_dir_bounded(dir: &Path) -> Result<Vec<fs::DirEntry>, SiteError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if entries.len() >= MAX_THEME_DIR_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "directory '{}' exceeded {MAX_THEME_DIR_ENTRIES} entries",
                dir.display()
            )));
        }
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

pub const BASE_CSS: &str = include_str!("../assets/base.css");
pub const NX_CSS: &str = include_str!("../assets/nx.css");
pub const ARCADE_CSS: &str = include_str!("../assets/arcade.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    pub fn parse_hex(raw: &str) -> Option<Self> {
        let h = raw.strip_prefix('#')?;
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn rgba(self, alpha: &str) -> String {
        format!("rgba({}, {}, {}, {alpha})", self.r, self.g, self.b)
    }
}

#[derive(Debug, Clone)]
pub struct ShulniThemeMode {
    pub polarity: String,
    pub chrome: BTreeMap<String, Rgb8>,
    pub syntax: BTreeMap<String, Rgb8>,
    pub diff: BTreeMap<String, Rgb8>,
    pub cvd: BTreeMap<String, Rgb8>,
}

#[derive(Debug, Clone)]
pub struct ShulniTheme {
    pub dark: ShulniThemeMode,
    pub light: ShulniThemeMode,
}

const REQUIRED_CHROME: &[&str] = &[
    "bg_canvas",
    "bg_recessed",
    "bg_elevated",
    "bg_overlay",
    "bg_hover",
    "fg_primary",
    "fg_secondary",
    "fg_muted",
    "fg_inverse",
    "border_subtle",
    "border_default",
    "focus_ring",
    "accent_primary",
    "accent_on_primary",
    "status_pass",
    "status_warn",
    "status_fail",
    "status_info",
];

const REQUIRED_SYNTAX: &[&str] = &[
    "keyword",
    "function",
    "type",
    "string",
    "number",
    "comment",
    "operator",
    "property",
    "attribute",
    "macro",
];

const REQUIRED_DIFF: &[&str] = &["add_fg", "del_fg"];

const REQUIRED_CVD: &[&str] = &[
    "status_pass",
    "status_warn",
    "status_fail",
    "status_info",
    "diff_add_fg",
    "diff_del_fg",
];

/// Parses the strict flat TOML 1.0 subset used by `brand/themes/shulni.toml`.
pub fn parse_shulni_toml(raw: &str) -> Result<ShulniTheme, SiteError> {
    let mut section = String::new();
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for (lineno, line) in raw.lines().enumerate() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = inner.trim();
            if name.is_empty() || name.contains('[') || name.contains(']') {
                return Err(SiteError::InvalidManifest(format!(
                    "shulni.toml:{}: unsupported table header '{trimmed}'",
                    lineno + 1
                )));
            }
            section = name.to_owned();
            tables.entry(section.clone()).or_default();
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(SiteError::InvalidManifest(format!(
                "shulni.toml:{}: expected key = value, got '{trimmed}'",
                lineno + 1
            )));
        };
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() || val.starts_with('{') || val.starts_with('[') {
            return Err(SiteError::InvalidManifest(format!(
                "shulni.toml:{}: unsupported flat TOML construct '{trimmed}'",
                lineno + 1
            )));
        }
        let cleaned = if let Some(s) = val.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            s.to_owned()
        } else {
            val.to_owned()
        };
        tables
            .entry(section.clone())
            .or_default()
            .insert(key.to_owned(), cleaned);
    }

    let dark = build_mode(&tables, "shulni-dark", "dark")?;
    let light = build_mode(&tables, "shulni-light", "light")?;
    Ok(ShulniTheme { dark, light })
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quote = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quote = !in_quote;
        } else if ch == '#' && !in_quote {
            return &line[..idx];
        }
    }
    line
}

fn build_mode(
    tables: &BTreeMap<String, BTreeMap<String, String>>,
    name: &str,
    expected_polarity: &str,
) -> Result<ShulniThemeMode, SiteError> {
    let meta = tables
        .get(&format!("themes.{name}"))
        .ok_or_else(|| SiteError::InvalidManifest(format!("Missing [themes.{name}] section.")))?;
    let polarity = meta.get("polarity").cloned().unwrap_or_default();
    if polarity != expected_polarity {
        return Err(SiteError::InvalidManifest(format!(
            "Theme '{name}' expected polarity '{expected_polarity}', got '{polarity}'."
        )));
    }
    let chrome = extract_colors(tables, &format!("themes.{name}.chrome"), REQUIRED_CHROME)?;
    let syntax = extract_colors(tables, &format!("themes.{name}.syntax"), REQUIRED_SYNTAX)?;
    let diff = extract_colors(tables, &format!("themes.{name}.diff"), REQUIRED_DIFF)?;
    let cvd = extract_colors(tables, &format!("cvd_overlay.{name}"), REQUIRED_CVD)?;
    Ok(ShulniThemeMode {
        polarity,
        chrome,
        syntax,
        diff,
        cvd,
    })
}

fn extract_colors(
    tables: &BTreeMap<String, BTreeMap<String, String>>,
    section: &str,
    required: &[&str],
) -> Result<BTreeMap<String, Rgb8>, SiteError> {
    let tbl = tables
        .get(section)
        .ok_or_else(|| SiteError::InvalidManifest(format!("Missing [{section}] section.")))?;
    let mut out = BTreeMap::new();
    for (k, v) in tbl {
        if let Some(rgb) = Rgb8::parse_hex(v) {
            out.insert(k.clone(), rgb);
        }
    }
    for req in required {
        if !out.contains_key(*req) {
            return Err(SiteError::InvalidManifest(format!(
                "Missing hex color key '{req}' in [{section}]."
            )));
        }
    }
    Ok(out)
}

pub fn emit_theme_css(theme: &ShulniTheme) -> String {
    let mut out = String::from(
        "/* Generated from brand/themes/shulni.toml — do not hardcode hex values. */\n",
    );
    emit_mode_vars(&mut out, ":root", &theme.dark, false);
    emit_mode_vars(
        &mut out,
        ":root:has(#sn-mode-dark:checked)",
        &theme.dark,
        false,
    );
    emit_mode_vars(
        &mut out,
        ":root:has(#sn-mode-light:checked)",
        &theme.light,
        true,
    );
    emit_cvd_vars(&mut out, ":root:has(#sn-cvd:checked)", &theme.dark);
    emit_cvd_vars(
        &mut out,
        ":root:has(#sn-mode-light:checked):has(#sn-cvd:checked)",
        &theme.light,
    );
    out.push_str("@media (prefers-color-scheme: light) {\n");
    emit_mode_vars(
        &mut out,
        "  :root:has(#sn-mode-auto:checked), :root:not(:has(.theme-radio))",
        &theme.light,
        true,
    );
    emit_cvd_vars(
        &mut out,
        "  :root:has(#sn-mode-auto:checked):has(#sn-cvd:checked)",
        &theme.light,
    );
    out.push_str("}\n");

    // Brand preview box variables so dark/light preview card stays dynamic from shulni.toml.
    if let (Some(bg), Some(fg), Some(panel), Some(accent), Some(accent_ink)) = (
        theme.light.chrome.get("bg_canvas"),
        theme.light.chrome.get("fg_primary"),
        theme.light.chrome.get("bg_elevated"),
        theme.light.chrome.get("accent_primary"),
        theme.light.chrome.get("accent_on_primary"),
    ) {
        out.push_str(&format!(
            "#brand-preview-light:checked ~ .brand-preview-box {{\n  background: {}; color: {}; border-color: {};\n}}\n\
#brand-preview-light:checked ~ .brand-preview-box .preview-cta {{\n  background: {}; color: {};\n}}\n\
.brand-preview-box .preview-surface {{\n  background: {};\n}}\n",
            bg.to_hex(),
            fg.to_hex(),
            accent.rgba("0.45"),
            accent.to_hex(),
            accent_ink.to_hex(),
            panel.to_hex()
        ));
    }

    // Dynamic color swatch classes for /brand/ (zero inline styles, zero hardcoded hex).
    for (k, v) in &theme.dark.chrome {
        let cls = k.replace('_', "-");
        out.push_str(&format!(
            ".sw-dark-{cls} {{ background: {}; }}\n",
            v.to_hex()
        ));
    }
    for (k, v) in &theme.light.chrome {
        let cls = k.replace('_', "-");
        out.push_str(&format!(
            ".sw-light-{cls} {{ background: {}; }}\n",
            v.to_hex()
        ));
    }
    for (k, v) in &theme.dark.cvd {
        let cls = k.replace('_', "-");
        out.push_str(&format!(
            ".sw-cvd-dark-{cls} {{ background: {}; }}\n",
            v.to_hex()
        ));
    }
    for (k, v) in &theme.light.cvd {
        let cls = k.replace('_', "-");
        out.push_str(&format!(
            ".sw-cvd-light-{cls} {{ background: {}; }}\n",
            v.to_hex()
        ));
    }
    out
}

fn emit_mode_vars(out: &mut String, sel: &str, mode: &ShulniThemeMode, is_light: bool) {
    let c = &mode.chrome;
    out.push_str(&format!("{sel} {{\n"));
    out.push_str(if is_light {
        "  color-scheme: light;\n"
    } else {
        "  color-scheme: dark;\n"
    });
    let get = |m: &BTreeMap<String, Rgb8>, k: &str| m.get(k).copied();
    if let Some(v) = get(c, "bg_canvas") {
        out.push_str(&format!(
            "  --sn-bg: {};\n  --sn-header-bg: {};\n",
            v.to_hex(),
            v.to_hex()
        ));
    }
    if let Some(v) = get(c, "bg_recessed") {
        out.push_str(&format!("  --sn-band: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "bg_elevated") {
        out.push_str(&format!("  --sn-panel: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "bg_overlay") {
        out.push_str(&format!("  --sn-elevated: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "bg_hover") {
        out.push_str(&format!("  --sn-overlay: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "fg_primary") {
        out.push_str(&format!(
            "  --sn-ink: {};\n  --sn-cta-bg: {};\n",
            v.to_hex(),
            v.to_hex()
        ));
    }
    if let Some(v) = get(c, "fg_secondary") {
        out.push_str(&format!(
            "  --sn-prose: {};\n  --sn-cta-hover: {};\n",
            v.to_hex(),
            v.to_hex()
        ));
    }
    if let Some(v) = get(c, "fg_muted") {
        out.push_str(&format!("  --sn-muted: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "fg_inverse") {
        out.push_str(&format!("  --sn-cta-ink: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "border_subtle") {
        out.push_str(&format!(
            "  --sn-border: {};\n  --sn-grid: {};\n",
            v.rgba(if is_light { "0.28" } else { "0.34" }),
            v.rgba(if is_light { "0.06" } else { "0.08" })
        ));
    }
    if let Some(v) = get(c, "border_default") {
        out.push_str(&format!("  --sn-border-mid: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "accent_primary") {
        out.push_str(&format!(
            "  --sn-accent: {};\n  --sn-accent-soft: {};\n  --sn-accent-glow: {};\n  --sn-border-strong: {};\n  --sn-aura-1: {};\n",
            v.to_hex(),
            v.rgba(if is_light { "0.10" } else { "0.15" }),
            v.rgba(if is_light { "0.16" } else { "0.24" }),
            v.rgba(if is_light { "0.42" } else { "0.50" }),
            v.rgba(if is_light { "0.08" } else { "0.15" })
        ));
    }
    if let Some(v) = get(c, "accent_on_primary") {
        out.push_str(&format!("  --sn-accent-ink: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "focus_ring") {
        out.push_str(&format!(
            "  --sn-focus: {};\n  --sn-accent-hi: {};\n",
            v.to_hex(),
            if is_light {
                get(c, "accent_primary").unwrap_or(v).to_hex()
            } else {
                v.to_hex()
            }
        ));
    }
    if let Some(v) = get(c, "status_pass") {
        out.push_str(&format!(
            "  --sn-ok: {};\n  --sn-ok-soft: {};\n",
            v.to_hex(),
            v.rgba("0.13")
        ));
    }
    if let Some(v) = get(c, "status_warn") {
        out.push_str(&format!(
            "  --sn-warn: {};\n  --sn-warn-soft: {};\n",
            v.to_hex(),
            v.rgba("0.13")
        ));
    }
    if let Some(v) = get(c, "status_fail") {
        out.push_str(&format!(
            "  --sn-danger: {};\n  --sn-danger-soft: {};\n",
            v.to_hex(),
            v.rgba("0.13")
        ));
    }
    if let Some(v) = get(c, "status_info") {
        out.push_str(&format!(
            "  --sn-info: {};\n  --sn-link: {};\n  --sn-info-soft: {};\n  --sn-aura-2: {};\n",
            v.to_hex(),
            v.to_hex(),
            v.rgba("0.13"),
            v.rgba(if is_light { "0.07" } else { "0.12" })
        ));
    }
    if let Some(v) = get(c, "fg_primary") {
        out.push_str(&format!("  --sn-link-hover: {};\n", v.to_hex()));
    }
    if let Some(v) = get(c, "bg_recessed") {
        out.push_str(&format!(
            "  --sn-specular: {};\n  --sn-shadow-lg: 0 24px 60px -24px {}, 0 0 0 1px var(--sn-border);\n  --sn-shadow-md: 0 12px 28px -16px {};\n  --sn-shadow-glow: 0 0 0 1px var(--sn-border-strong), 0 18px 40px -22px var(--sn-accent-glow);\n",
            if is_light {
                Rgb8 { r: 255, g: 255, b: 255 }.rgba("0.72")
            } else {
                Rgb8 { r: 236, g: 253, b: 245 }.rgba("0.08")
            },
            v.rgba(if is_light { "0.28" } else { "0.82" }),
            v.rgba(if is_light { "0.22" } else { "0.70" })
        ));
    }
    for (k, var) in [
        ("keyword", "--sn-syn-kw"),
        ("type", "--sn-syn-ty"),
        ("function", "--sn-syn-fn"),
        ("string", "--sn-syn-str"),
        ("number", "--sn-syn-num"),
        ("comment", "--sn-syn-cmt"),
        ("macro", "--sn-syn-mac"),
        ("property", "--sn-syn-prop"),
        ("operator", "--sn-syn-op"),
        ("attribute", "--sn-syn-attr"),
    ] {
        if let Some(v) = mode.syntax.get(k) {
            out.push_str(&format!("  {var}: {};\n", v.to_hex()));
        }
    }
    if let Some(v) = mode.diff.get("add_fg") {
        out.push_str(&format!("  --sn-diff-add: {};\n", v.to_hex()));
    }
    if let Some(v) = mode.diff.get("del_fg") {
        out.push_str(&format!("  --sn-diff-del: {};\n", v.to_hex()));
    }
    out.push_str("}\n");
}

fn emit_cvd_vars(out: &mut String, sel: &str, mode: &ShulniThemeMode) {
    out.push_str(&format!("{sel} {{\n"));
    for (k, var, soft) in [
        ("status_pass", "--sn-ok", Some("--sn-ok-soft")),
        ("status_warn", "--sn-warn", Some("--sn-warn-soft")),
        ("status_fail", "--sn-danger", Some("--sn-danger-soft")),
        ("status_info", "--sn-info", Some("--sn-info-soft")),
        ("diff_add_fg", "--sn-diff-add", None),
        ("diff_del_fg", "--sn-diff-del", None),
    ] {
        if let Some(v) = mode.cvd.get(k) {
            out.push_str(&format!("  {var}: {};\n", v.to_hex()));
            if let Some(sv) = soft {
                out.push_str(&format!("  {sv}: {};\n", v.rgba("0.15")));
            }
        }
    }
    if let Some(v) = mode.cvd.get("status_info") {
        out.push_str(&format!("  --sn-link: {};\n", v.to_hex()));
    }
    out.push_str("}\n");
}

pub fn write_theme_and_assets(
    repo_root: &Path,
    out_dir: &Path,
    theme: &ShulniTheme,
    target: SiteTarget,
    fonts_dir: Option<&Path>,
) -> Result<(), SiteError> {
    reject_symlink_dir(out_dir)?;
    let assets_dir = out_dir.join("assets");
    ensure_real_dir(&assets_dir)?;
    let mut css = String::new();
    if let Some(fdir) = fonts_dir {
        let (_emitted, font_css) = crate::webfont::stage_webfonts(fdir, &assets_dir)?;
        css.push_str(&font_css);
        css.push('\n');
    }
    css.push_str(&emit_theme_css(theme));
    css.push('\n');
    css.push_str(BASE_CSS);
    css.push('\n');
    css.push_str(NX_CSS);
    css.push('\n');
    css.push_str(ARCADE_CSS);
    write_regular_atomic(&assets_dir.join("site.css"), css.as_bytes())?;

    let brand_src = repo_root.join("brand/assets");
    let brand_dst = assets_dir.join("brand");
    ensure_real_dir(&brand_dst)?;
    if is_real_dir(&brand_src)? {
        for entry in read_dir_bounded(&brand_src)? {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                continue;
            }
            let ext_ok = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "svg" | "png" | "jpg" | "jpeg" | "webp" | "gif"
                )
            });
            if ext_ok {
                copy_regular_asset(&path, &brand_dst.join(entry.file_name()))?;
            }
        }
    }

    let print_src = repo_root.join("brand/print");
    if is_real_dir(&print_src)? {
        let print_dst = assets_dir.join("print");
        ensure_real_dir(&print_dst)?;
        for entry in read_dir_bounded(&print_src)? {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let path = entry.path();
            let is_svg = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
            if is_svg {
                copy_regular_asset(&path, &print_dst.join(entry.file_name()))?;
            }
        }
    }

    if target == SiteTarget::Website {
        let wall_src = repo_root.join("brand/wallpapers");
        if is_real_dir(&wall_src)? {
            let wall_dst = assets_dir.join("wallpapers");
            ensure_real_dir(&wall_dst)?;
            for entry in read_dir_bounded(&wall_src)? {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() || !ft.is_file() {
                    continue;
                }
                let path = entry.path();
                let ext_ok = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "jpg" | "jpeg" | "png" | "webp"
                    )
                });
                if ext_ok {
                    copy_regular_asset(&path, &wall_dst.join(entry.file_name()))?;
                }
            }
        }
    }
    Ok(())
}

/// Removes files in `out_dir/assets/brand` not referenced by any HTML or `assets/site.css`.
pub fn prune_unreferenced_brand_assets(out_dir: &Path) -> Result<(), SiteError> {
    if !is_real_dir(out_dir)? {
        return Ok(());
    }
    let brand_dir = out_dir.join("assets/brand");
    if !is_real_dir(&brand_dir)? {
        return Ok(());
    }
    let mut candidates = Vec::new();
    for entry in read_dir_bounded(&brand_dir)? {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if !meta.file_type().is_symlink()
            && meta.file_type().is_file()
            && let Some(name) = entry.file_name().to_str()
        {
            candidates.push((name.to_owned(), path));
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let mut scan_files = Vec::new();
    let mut visited = 0usize;
    collect_html_files(out_dir, 0, &mut visited, &mut scan_files)?;
    let css_path = out_dir.join("assets/site.css");
    if fs::symlink_metadata(&css_path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
    {
        scan_files.push(css_path);
    }
    let mut referenced = HashSet::new();
    let mut remaining: Vec<(&str, String)> = candidates
        .iter()
        .map(|(n, _)| (n.as_str(), format!("assets/brand/{n}")))
        .collect();
    for path in scan_files {
        if remaining.is_empty() {
            break;
        }
        let Ok(bytes) = read_regular_capped(&path, MAX_SCAN_TEXT_BYTES) else {
            continue;
        };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        remaining.retain(|(name, needle)| {
            if content.contains(needle.as_str()) {
                referenced.insert((*name).to_owned());
                false
            } else {
                true
            }
        });
    }
    for (name, path) in candidates {
        if !referenced.contains(&name) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn collect_html_files(
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), SiteError> {
    if depth > MAX_THEME_SCAN_DEPTH {
        return Err(SiteError::BudgetExceeded(format!(
            "HTML scan depth exceeded {MAX_THEME_SCAN_DEPTH} at '{}'",
            dir.display()
        )));
    }
    for entry in fs::read_dir(dir)? {
        if *visited >= MAX_THEME_DIR_ENTRIES {
            return Err(SiteError::BudgetExceeded(format!(
                "HTML scan exceeded {MAX_THEME_DIR_ENTRIES} entries at '{}'",
                dir.display()
            )));
        }
        *visited += 1;
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            collect_html_files(&path, depth + 1, visited, out)?;
        } else if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("html")
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Inspects real pixel dimensions from PNG, JPEG, GIF, or SVG file bytes.
pub fn read_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let bytes = read_regular_capped(path, MAX_BRAND_ASSET_BYTES).ok()?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "png" => parse_png_dims(&bytes),
        "jpg" | "jpeg" => parse_jpeg_dims(&bytes),
        "gif" => parse_gif_dims(&bytes),
        "svg" => parse_svg_dims(&bytes),
        _ => None,
    }
}

fn parse_gif_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 10 || (&b[0..6] != b"GIF87a" && &b[0..6] != b"GIF89a") {
        return None;
    }
    let w = u32::from(u16::from_le_bytes([b[6], b[7]]));
    let h = u32::from(u16::from_le_bytes([b[8], b[9]]));
    (w > 0 && h > 0).then_some((w, h))
}

fn parse_png_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || &b[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

fn parse_jpeg_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        if marker == 0xD8 || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let seg_len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if seg_len < 2 {
            return None;
        }
        if matches!(marker, 0xC0..=0xC2) && i + 9 <= b.len() {
            let h = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
            let w = u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]]));
            return (w > 0 && h > 0).then_some((w, h));
        }
        i = i.saturating_add(2 + seg_len);
    }
    None
}

fn parse_svg_dims(b: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(b).ok()?;
    let tag_start = text.find("<svg")?;
    let tag_end = text[tag_start..].find('>')?;
    let tag = &text[tag_start..tag_start + tag_end];
    if let (Some(w), Some(h)) = (
        extract_svg_num(tag, "width=\""),
        extract_svg_num(tag, "height=\""),
    ) {
        return Some((w, h));
    }
    let vb_start = tag.find("viewBox=\"")? + 9;
    let vb_end = tag[vb_start..].find('"')?;
    let parts: Vec<f64> = tag[vb_start..vb_start + vb_end]
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    if parts.len() == 4 && parts[2] > 0.0 && parts[3] > 0.0 {
        return Some((parts[2].round() as u32, parts[3].round() as u32));
    }
    None
}

fn extract_svg_num(tag: &str, needle: &str) -> Option<u32> {
    let start = tag.find(needle)? + needle.len();
    let end = tag[start..].find('"')?;
    let raw = tag[start..start + end].trim().trim_end_matches("px");
    let v = raw.parse::<f64>().ok()?;
    (v > 0.0).then_some(v.round() as u32)
}

pub fn load_brand_asset_dims(repo_root: &Path) -> BTreeMap<String, (u32, u32)> {
    let mut map = BTreeMap::new();
    let dir = repo_root.join("brand/assets");
    if !is_real_dir(&dir).unwrap_or(false) {
        return map;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return map;
    };
    for entry in entries.take(MAX_THEME_DIR_ENTRIES).filter_map(Result::ok) {
        let path = entry.path();
        if fs::symlink_metadata(&path)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
            && let Some(name) = entry.file_name().to_str()
            && let Some(dims) = read_image_dimensions(&path)
        {
            map.insert(name.to_owned(), dims);
        }
    }
    map
}

/// Vendored Lucide (ISC) minimal inline SVG icons.
pub fn icon(name: &str) -> &'static str {
    match name {
        "check" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>"#
        }
        "x" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#
        }
        "shield" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/></svg>"#
        }
        "shield-alert" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="M12 8v4"/><path d="M12 16h.01"/></svg>"#
        }
        "layers" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z"/><path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65"/><path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65"/></svg>"#
        }
        "book-open" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 7v14"/><path d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"/></svg>"#
        }
        "cpu" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="16" height="16" x="4" y="4" rx="2"/><rect width="6" height="6" x="9" y="9" rx="1"/><path d="M15 2v2"/><path d="M15 20v2"/><path d="M2 15h2"/><path d="M2 9h2"/><path d="M20 15h2"/><path d="M20 9h2"/><path d="M9 2v2"/><path d="M9 20v2"/></svg>"#
        }
        "terminal" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/></svg>"#
        }
        "code" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>"#
        }
        "arrow-right" => {
            r#"<svg class="icon arrow-glide" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"#
        }
        "palette" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="13.5" cy="6.5" r=".5" fill="currentColor"/><circle cx="17.5" cy="10.5" r=".5" fill="currentColor"/><circle cx="8.5" cy="7.5" r=".5" fill="currentColor"/><circle cx="6.5" cy="12.5" r=".5" fill="currentColor"/><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z"/></svg>"#
        }
        "file-text" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/></svg>"#
        }
        "compass" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><polygon points="16.24 7.76 14.12 14.12 7.76 16.24 9.88 9.88 16.24 7.76"/></svg>"#
        }
        "lock" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>"#
        }
        "git-branch" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="6" x2="6" y1="3" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/></svg>"#
        }
        "zap" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/></svg>"#
        }
        "sparkles" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/></svg>"#
        }
        "sun" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/></svg>"#
        }
        "moon" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"#
        }
        "sun-moon" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 8a2.83 2.83 0 0 0 4 4 4 4 0 1 1-4-4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.9 4.9 1.4 1.4"/><path d="m17.7 17.7 1.4 1.4"/><path d="M2 12h2"/><path d="M20 12h2"/></svg>"#
        }
        "github" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 22v-4a4.8 4.8 0 0 0-1-3.5c3 0 6-2 6-5.5.08-1.25-.27-2.48-1-3.5.28-1.15.28-2.35 0-3.5 0 0-1 0-3 1.5-2.64-.5-5.36-.5-8 0C6 2 5 2 5 2c-.3 1.15-.3 2.35 0 3.5A5.403 5.403 0 0 0 4 9c0 3.5 3 5.5 6 5.5-.39.49-.68 1.05-.85 1.65-.17.6-.22 1.23-.15 1.85v4"/><path d="M9 18c-4.51 2-5-2-7-2"/></svg>"#
        }
        "eye" => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/></svg>"#
        }
        _ => {
            r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="12" cy="12" r="9"/></svg>"#
        }
    }
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sn-site-theme-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn read_regular_capped_and_write_regular_atomic_work() {
        let dir = unique_temp_dir("ok");
        assert!(ensure_real_dir(&dir).is_ok());
        let p = dir.join("site.css");
        assert!(write_regular_atomic(&p, b"body{}").is_ok());
        assert_eq!(
            read_regular_capped(&p, 16).ok().as_deref(),
            Some(&b"body{}"[..])
        );
        assert!(read_regular_capped(&p, 3).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn theme_helpers_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = unique_temp_dir("sym");
        let _ = fs::create_dir_all(&dir);
        let outside = dir.join("outside.txt");
        let _ = fs::write(&outside, b"keep");
        let link = dir.join("site.css");
        let _ = symlink(&outside, &link);
        assert!(write_regular_atomic(&link, b"overwrite").is_err());
        assert_eq!(fs::read(&outside).ok().as_deref(), Some(&b"keep"[..]));
        assert!(read_regular_capped(&link, 64).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
