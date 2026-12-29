use crate::cli::SiteTarget;
use crate::error::SiteError;
use crate::{ensure_real_dir, read_regular_capped, reject_symlink_dir, write_regular_atomic};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_THEME_DIR_ENTRIES: usize = 8_192;
const MAX_THEME_SCAN_DEPTH: usize = 32;
const MAX_BRAND_ASSET_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SCAN_TEXT_BYTES: u64 = 8 * 1024 * 1024;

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
pub const NX_CSS: &str = pn_web::NX_COMPONENTS_CSS;
pub const PREFS_JS_REL: &str = "assets/prefs.js";
pub const PREFS_JS: &str = "(()=>{try{const s=localStorage,g=[[\"sn-morph\",\"sn_morph\"],[\"sn-mode\",\"sn_theme_v3\"],[\"sn-density\",\"sn_density\"],[\"sn-pal\",\"sn_pal\"]];g.forEach(([n,k])=>{const v=s.getItem(k),e=v&&document.getElementById(v);if(e&&e.name===n)e.checked=true;});const c=document.getElementById(\"sn-cvd\");if(c&&s.getItem(\"sn_vision\")===\"1\")c.checked=true;document.addEventListener(\"change\",ev=>{const t=ev.target;if(!t||!t.id)return;for(const[n,k]of g){if(t.name===n&&t.checked){s.setItem(k,t.id);return;}}if(t.id===\"sn-cvd\")s.setItem(\"sn_vision\",t.checked?\"1\":\"0\");});}catch(_){}})();";

/// Verified MIT-licensed community theme palette entry (dark + light paired).
pub struct CommunityTheme {
    pub slug: &'static str,
    pub label: &'static str,
    pub dark: [&'static str; 11],
    pub light: [&'static str; 11],
}

/// Ordered as `[bg, band, panel, elevated, ink, prose, muted, border, border_strong, accent, accent_ink]`.
pub const COMMUNITY_THEMES: &[CommunityTheme] = &[
    CommunityTheme {
        slug: "catppuccin",
        label: "Catppuccin",
        dark: [
            "#1E1E2E", "#181825", "#252639", "#313244", "#CDD6F4", "#BAC2DE", "#A6ADC8", "#585B70",
            "#6C7086", "#CBA6F7", "#1E1E2E",
        ],
        light: [
            "#EFF1F5", "#E6E9EF", "#FFFFFF", "#DCE0E8", "#4C4F69", "#5C5F77", "#6C6F85", "#9CA0B0",
            "#8C8FA1", "#8839EF", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "nord",
        label: "Nord",
        dark: [
            "#2E3440", "#242933", "#353C4A", "#3B4252", "#ECEFF4", "#E5E9F0", "#D8DEE9", "#4C566A",
            "#616E88", "#88C0D0", "#2E3440",
        ],
        light: [
            "#ECEFF4", "#E5E9F0", "#F8FAFC", "#D8DEE9", "#2E3440", "#3B4252", "#4C566A", "#C5CEDB",
            "#8C9AB0", "#5E81AC", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "ayu",
        label: "Ayu",
        dark: [
            "#0F1419", "#0B0E14", "#151A1F", "#1C2128", "#BFBDB6", "#ACB6BF", "#73808E", "#3D424D",
            "#565B66", "#E6B450", "#0F1419",
        ],
        light: [
            "#FCFCFC", "#F3F4F5", "#FFFFFF", "#EBEDEF", "#5C6166", "#6E7378", "#828C99", "#BCC1C7",
            "#9AA1AA", "#C96A00", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "rosepine",
        label: "Rosé Pine",
        dark: [
            "#191724", "#14121E", "#1F1D2E", "#26233A", "#E0DEF4", "#C4C2D8", "#908CAA", "#403D52",
            "#524F67", "#EBBCBA", "#191724",
        ],
        light: [
            "#FAF4ED", "#F2E9E1", "#FFFAF3", "#EBE1D7", "#575279", "#6E6A86", "#797593", "#CECACD",
            "#9893A5", "#B4637A", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "tokyonight",
        label: "Tokyo Night",
        dark: [
            "#1A1B26", "#16161E", "#1F2335", "#24283B", "#C0CAF5", "#A9B1D6", "#737AA2", "#3B4261",
            "#565F89", "#7AA2F7", "#1A1B26",
        ],
        light: [
            "#E1E2E7", "#D5D6DB", "#F0F1F5", "#EAEBED", "#3760BF", "#4C505E", "#6172B0", "#A8AECB",
            "#848CB5", "#2E7DE9", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "gruvbox",
        label: "Gruvbox",
        dark: [
            "#282828", "#1D2021", "#32302F", "#3C3836", "#EBDBB2", "#D5C4A1", "#A89984", "#504945",
            "#665C54", "#FE8019", "#1D2021",
        ],
        light: [
            "#FBF1C7", "#F2E5BC", "#FFF9DE", "#EBDBB2", "#3C3836", "#504945", "#665C54", "#BDAE93",
            "#928374", "#AF3A03", "#FBF1C7",
        ],
    },
    CommunityTheme {
        slug: "everforest",
        label: "Everforest",
        dark: [
            "#2D353B", "#232A2E", "#343F44", "#3D484D", "#D3C6AA", "#B8B09A", "#9DA9A0", "#4F585E",
            "#56635F", "#A7C080", "#232A2E",
        ],
        light: [
            "#FDF6E3", "#EFEBD4", "#FFFBEF", "#F4F0D9", "#5C6A72", "#6F7C82", "#829181", "#BDC3AF",
            "#939F91", "#5C7A00", "#FDF6E3",
        ],
    },
    CommunityTheme {
        slug: "kanagawa",
        label: "Kanagawa",
        dark: [
            "#1F1F28", "#16161D", "#252531", "#2A2A37", "#DCD7BA", "#C8C093", "#9CABCA", "#363646",
            "#54546D", "#7E9CD8", "#16161D",
        ],
        light: [
            "#F2ECBC", "#E5DDB0", "#F9F5D7", "#E7DBA0", "#545464", "#43436C", "#716E61", "#C9CBD1",
            "#8A8980", "#4D699B", "#F2ECBC",
        ],
    },
    CommunityTheme {
        slug: "dracula",
        label: "Dracula",
        dark: [
            "#282A36", "#21222C", "#2F3241", "#343746", "#F8F8F2", "#E2E2DC", "#ABB2C9", "#44475A",
            "#6272A4", "#BD93F9", "#282A36",
        ],
        light: [
            "#F8F8F2", "#EEEEF2", "#FFFFFF", "#E4E4EE", "#282A36", "#44475A", "#6272A4", "#CBCBE0",
            "#9898B8", "#6D28D9", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "solarized",
        label: "Solarized",
        dark: [
            "#002B36", "#001E26", "#04313C", "#073642", "#93A1A1", "#839496", "#657B83", "#0F4655",
            "#586E75", "#268BD2", "#002B36",
        ],
        light: [
            "#FDF6E3", "#EEE8D5", "#FFFDF5", "#E4DEC8", "#586E75", "#657B83", "#839496", "#C9C3AE",
            "#93A1A1", "#1D6FA5", "#FDF6E3",
        ],
    },
    CommunityTheme {
        slug: "github",
        label: "GitHub",
        dark: [
            "#0D1117", "#010409", "#151B23", "#1F2630", "#F0F6FC", "#C9D1D9", "#9198A1", "#30363D",
            "#484F58", "#4493F8", "#0D1117",
        ],
        light: [
            "#FFFFFF", "#F6F8FA", "#FFFFFF", "#EAECEF", "#1F2328", "#424A53", "#59636E", "#D0D7DE",
            "#8C959F", "#0969DA", "#FFFFFF",
        ],
    },
    CommunityTheme {
        slug: "onedark",
        label: "One Dark",
        dark: [
            "#282C34", "#21252B", "#2C313A", "#353B45", "#ABB2BF", "#9DA5B4", "#7F848E", "#3E4451",
            "#5C6370", "#61AFEF", "#21252B",
        ],
        light: [
            "#FAFAFA", "#F0F0F2", "#FFFFFF", "#EAEAEB", "#383A42", "#4F525E", "#696C77", "#C8C8CC",
            "#A0A1A7", "#4078F2", "#FFFFFF",
        ],
    },
];

pub fn community_theme_radios() -> String {
    let mut out = String::from(
        "<input class=\"pal-radio\" type=\"radio\" name=\"sn-pal\" id=\"pal-default\" checked>",
    );
    for t in COMMUNITY_THEMES {
        out.push_str(&format!(
            "<input class=\"pal-radio\" type=\"radio\" name=\"sn-pal\" id=\"pal-{}\">",
            t.slug
        ));
    }
    out.push('\n');
    out
}

fn community_theme_options_html() -> String {
    let mut out = String::new();
    for t in COMMUNITY_THEMES {
        out.push_str(&format!(
            "<label class=\"pal-opt\" for=\"pal-{0}\"><span class=\"pal-dot pal-dot--{0}\" aria-hidden=\"true\"></span><span>{1}</span></label>",
            t.slug, t.label
        ));
    }
    out
}

pub fn community_theme_popover() -> String {
    let opts = community_theme_options_html();
    format!(
        "<div id=\"pal-popover\" class=\"pal-popover\" popover=\"auto\" aria-label=\"Color theme\">\n\
<div class=\"pop-head\"><strong>Themes</strong><button type=\"button\" class=\"pop-close\" popovertarget=\"pal-popover\" popovertargetaction=\"hide\">Esc</button></div>\n\
<div class=\"pal-default-row\"><label class=\"pal-default-pill\" for=\"pal-default\">Default</label><span class=\"pal-meta\">Active: <strong class=\"pal-val\"></strong></span></div>\n\
<div class=\"pal-grid\" role=\"group\" aria-label=\"Community themes\">{opts}</div>\n\
</div>\n"
    )
}

pub fn community_theme_mobile_block() -> String {
    let opts = community_theme_options_html();
    format!(
        "<div class=\"mobile-density-block\">\n\
<div class=\"density-head\"><strong>Themes</strong></div>\n\
<div class=\"pal-default-row\"><label class=\"pal-default-pill\" for=\"pal-default\">Default</label><span class=\"pal-meta\">Active: <strong class=\"pal-val\"></strong></span></div>\n\
<div class=\"pal-grid\" role=\"group\" aria-label=\"Community themes\">{opts}</div>\n\
</div>\n"
    )
}

pub fn emit_community_themes_css() -> String {
    let mut out = String::from(
        ".pal-radio{position:absolute;width:1px;height:1px;opacity:0;pointer-events:none;}\n\
.mobile-nav{max-height:calc(100dvh - 88px);overflow-y:auto;}\n\
.mobile-nav :is(.pal-opt,.pal-default-pill){min-height:44px;}\n\
.pal-trigger{position:relative;display:inline-flex;align-items:center;justify-content:center;width:34px;height:34px;padding:0;border-radius:var(--sn-r-ctrl);border:1px solid var(--sn-border);background:var(--sn-panel);color:var(--sn-ink);cursor:pointer;flex-shrink:0;transition:background-color 140ms ease,color 140ms ease,border-color 140ms ease;}\n\
.pal-trigger:hover{color:var(--sn-ink);border-color:var(--sn-border-strong);background:var(--sn-elevated);transform:none;}\n\
.pal-trigger svg{width:16px;height:16px;display:block;}\n\
.pal-trigger-dot{position:absolute;top:5px;right:5px;width:5px;height:5px;border-radius:50%;background:var(--sn-accent);pointer-events:none;}\n\
@media (max-width:640px){.nav-actions .pal-trigger{display:none;}}\n\
@media (pointer:coarse) and (max-width:760px){.nav-actions .pal-trigger{display:none;}}\n\
@media (pointer:coarse){.pal-trigger{min-width:44px;min-height:44px;width:44px;height:44px;}.pal-opt,.pal-default-pill{min-height:44px;}}\n\
:root:has(#morph-f2:checked) .pal-trigger{border-radius:var(--sn-r-sm);transform:none;}\n\
:root:has(:is(#morph-f4,#morph-f5):checked) .pal-trigger{border-color:var(--sn-border-strong);color:var(--sn-ink);}\n\
:root:has(#morph-f0:checked) .pal-trigger-dot{border-radius:0;background:var(--sn-muted);}\n\
:root:has(#morph-f5:checked) .pal-trigger-dot{box-shadow:0 0 8px var(--sn-accent);}\n\
.pal-popover{position:fixed;inset:0;margin:auto;width:min(360px,calc(100vw - 24px));height:fit-content;max-height:calc(100dvh - 32px);overflow-y:auto;border-radius:var(--sn-r-md);border:1px solid var(--sn-border-strong);background:var(--sn-panel);color:var(--sn-ink);box-shadow:var(--sn-shadow-lg);}\n\
.pal-popover::backdrop{background:rgba(7,10,15,0.45);}\n\
:root:has(:is(#morph-f4,#morph-f5):checked) .pal-popover{background:var(--sn-elevated);}\n\
.pal-default-row{display:flex;align-items:center;justify-content:space-between;gap:0.5rem;margin-bottom:0.55rem;}\n\
.pal-default-pill{display:inline-flex;align-items:center;justify-content:center;min-height:30px;padding:0 0.75rem;border-radius:var(--sn-r-pill);border:1px solid var(--sn-border);background:var(--sn-band);font-family:var(--sn-font-mono);font-size:0.72rem;font-weight:700;color:var(--sn-muted);cursor:pointer;}\n\
.pal-default-pill:hover{color:var(--sn-ink);border-color:var(--sn-border-strong);}\n\
.pal-meta{font-family:var(--sn-font-mono);font-size:0.72rem;color:var(--sn-muted);}\n\
.pal-val{color:var(--sn-ink);}\n\
:root:has(#pal-default:checked) .pal-default-pill{background:var(--sn-accent);color:var(--sn-accent-ink);border-color:transparent;}\n\
:root:has(#pal-default:checked) .pal-val::after{content:\"Default\";}\n\
.pal-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:0.38rem;}\n\
.pal-opt{display:flex;align-items:center;gap:0.45rem;min-height:34px;padding:0.25rem 0.65rem;border-radius:var(--sn-r-pill);border:1px solid var(--sn-border);background:var(--sn-band);color:var(--sn-prose);font-size:0.78rem;font-weight:600;cursor:pointer;}\n\
.pal-opt:hover{color:var(--sn-ink);border-color:var(--sn-border-strong);}\n\
.pal-dot{width:10px;height:10px;flex-shrink:0;border-radius:50%;border:1px solid var(--sn-border-strong);}\n",
    );
    let mut sys_light = String::new();
    for t in COMMUNITY_THEMES {
        let [
            bg,
            band,
            panel,
            elev,
            ink,
            prose,
            muted,
            border,
            border_s,
            accent,
            accent_ink,
        ] = t.dark;
        out.push_str(&format!(
            ":root:has(#pal-{0}:checked) .pal-val::after{{content:\"{1}\";}}\n\
:root:has(#pal-{0}:checked) .pal-opt[for=\"pal-{0}\"]{{background:var(--sn-accent);color:var(--sn-accent-ink);border-color:transparent;}}\n\
.pal-dot--{0}{{background:linear-gradient(135deg,{bg} 50%,{accent} 50%);}}\n\
:root:has(#pal-{0}:checked){{color-scheme:dark;--sn-bg:{bg};--sn-band:{band};--sn-panel:{panel};--sn-elevated:{elev};--sn-overlay:{elev};--sn-ink:{ink};--sn-prose:{prose};--sn-muted:{muted};--sn-border:{border};--sn-border-strong:{border_s};--sn-accent:{accent};--sn-accent-hi:{accent};--sn-accent-ink:{accent_ink};--sn-focus:{accent};}}\n",
            t.slug, t.label
        ));
        let [
            lbg,
            lband,
            lpanel,
            lelev,
            link,
            lprose,
            lmuted,
            lborder,
            lborder_s,
            laccent,
            laccent_ink,
        ] = t.light;
        out.push_str(&format!(
            ":root:has(#pal-{0}:checked):has(#sn-mode-light:checked){{color-scheme:light;--sn-bg:{lbg};--sn-band:{lband};--sn-panel:{lpanel};--sn-elevated:{lelev};--sn-overlay:{lelev};--sn-ink:{link};--sn-prose:{lprose};--sn-muted:{lmuted};--sn-border:{lborder};--sn-border-strong:{lborder_s};--sn-accent:{laccent};--sn-accent-hi:{laccent};--sn-accent-ink:{laccent_ink};--sn-focus:{laccent};}}\n",
            t.slug
        ));
        sys_light.push_str(&format!(
            ":root:has(#pal-{0}:checked):has(#sn-mode-auto:checked),:root:has(#pal-{0}:checked):not(:has(#sn-mode-dark:checked)):not(:has(#sn-mode-light:checked)){{color-scheme:light;--sn-bg:{lbg};--sn-band:{lband};--sn-panel:{lpanel};--sn-elevated:{lelev};--sn-overlay:{lelev};--sn-ink:{link};--sn-prose:{lprose};--sn-muted:{lmuted};--sn-border:{lborder};--sn-border-strong:{lborder_s};--sn-accent:{laccent};--sn-accent-hi:{laccent};--sn-accent-ink:{laccent_ink};--sn-focus:{laccent};}}\n",
            t.slug
        ));
    }
    out.push_str("@media (prefers-color-scheme:light){\n");
    out.push_str(&sys_light);
    out.push_str("}\n");
    out.push_str(
        ":root:has([name=\"sn-pal\"]:checked:not(#pal-default)){--sn-accent-soft:color-mix(in srgb,var(--sn-accent) 15%,transparent);--sn-accent-glow:color-mix(in srgb,var(--sn-accent) 36%,transparent);--sn-header-bg:color-mix(in srgb,var(--sn-bg) 82%,transparent);--sn-cta-bg:var(--sn-accent);--sn-cta-ink:var(--sn-accent-ink);--sn-cta-hover:var(--sn-accent-hi);--sn-link:var(--sn-accent-hi);--sn-link-hover:var(--sn-ink);}\n\
:root:has([name=\"sn-pal\"]:checked:not(#pal-default)):has(#sn-cvd:checked){--sn-ok:#009E73;--sn-ok-soft:color-mix(in srgb,#009E73 14%,transparent);--sn-warn:#E69F00;--sn-warn-soft:color-mix(in srgb,#E69F00 14%,transparent);--sn-danger:#D55E00;--sn-danger-soft:color-mix(in srgb,#D55E00 14%,transparent);--sn-info:#56B4E9;--sn-info-soft:color-mix(in srgb,#56B4E9 14%,transparent);--sn-accent:#E69F00;--sn-accent-hi:#F0C44A;--sn-accent-ink:#0B0D12;}\n\
:root:has([name=\"sn-pal\"]:checked:not(#pal-default)):has(#sn-mode-light:checked):has(#sn-cvd:checked){--sn-ok:#007253;--sn-ok-soft:color-mix(in srgb,#007253 14%,transparent);--sn-warn:#946200;--sn-warn-soft:color-mix(in srgb,#946200 14%,transparent);--sn-danger:#B34400;--sn-danger-soft:color-mix(in srgb,#B34400 14%,transparent);--sn-info:#00669E;--sn-info-soft:color-mix(in srgb,#00669E 14%,transparent);--sn-accent:#946200;--sn-accent-hi:#734C00;--sn-accent-ink:#FFFFFF;}\n\
@media (prefers-color-scheme:light){:root:has([name=\"sn-pal\"]:checked:not(#pal-default)):has(#sn-mode-auto:checked):has(#sn-cvd:checked),:root:has([name=\"sn-pal\"]:checked:not(#pal-default)):not(:has(#sn-mode-dark:checked)):not(:has(#sn-mode-light:checked)):has(#sn-cvd:checked){--sn-ok:#007253;--sn-ok-soft:color-mix(in srgb,#007253 14%,transparent);--sn-warn:#946200;--sn-warn-soft:color-mix(in srgb,#946200 14%,transparent);--sn-danger:#B34400;--sn-danger-soft:color-mix(in srgb,#B34400 14%,transparent);--sn-info:#00669E;--sn-info-soft:color-mix(in srgb,#00669E 14%,transparent);--sn-accent:#946200;--sn-accent-hi:#734C00;--sn-accent-ink:#FFFFFF;}}\n",
    );
    out
}

/// Returns the deterministic SHA-256 SRI hash for `assets/prefs.js`.
pub fn prefs_js_sri() -> String {
    crate::sha256_sri(PREFS_JS.as_bytes())
}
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
        "  :root:has(#sn-mode-auto:checked), :root:not(:has(#sn-mode-dark:checked)):not(:has(#sn-mode-light:checked))",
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

/// Strips CSS `/* ... */` comments outside quoted strings and removes blank lines.
pub fn strip_css_comments_and_blank_lines(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            no_comments.push(b);
            if b == b'\\' && i + 1 < bytes.len() {
                no_comments.push(bytes[i + 1]);
                i += 2;
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            no_comments.push(b);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < bytes.len() {
                i + 2
            } else {
                bytes.len()
            };
            continue;
        }
        no_comments.push(b);
        i += 1;
    }
    let cleaned = String::from_utf8_lossy(&no_comments);
    let mut out = String::with_capacity(cleaned.len());
    let mut quote: Option<u8> = None;
    for raw_line in cleaned.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let was_in_quote = quote.is_some();
        let lb = line.as_bytes();
        let mut j = 0usize;
        while j < lb.len() {
            let b = lb[j];
            if let Some(q) = quote {
                if b == b'\\' && j + 1 < lb.len() {
                    j += 2;
                    continue;
                }
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            }
            j += 1;
        }
        if !was_in_quote && line.trim().is_empty() {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

const MAX_CSS_STEM_LEN: usize = 64;

/// Validates an immutable CSS asset stem (`[a-z0-9][a-z0-9_-]*`, length `1..=64`).
pub(crate) fn is_valid_css_stem(stem: &str) -> bool {
    let bytes = stem.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_CSS_STEM_LEN
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

/// Parses a top-level `<stem>.<12-lowercase-hex>.css` filename into `(stem, sha12)`.
pub(crate) fn parse_hashed_css_name(filename: &str) -> Option<(&str, &str)> {
    if filename.contains('/') || filename.contains('\\') {
        return None;
    }
    let without_ext = filename.strip_suffix(".css")?;
    let (stem, hash) = without_ext.rsplit_once('.')?;
    if !is_valid_css_stem(stem)
        || hash.len() != 12
        || !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    Some((stem, hash))
}

/// Writes `assets/<stem>.<sha12>.css` atomically and returns its filename.
pub(crate) fn emit_immutable_css(
    assets_dir: &Path,
    stem: &str,
    css: &str,
) -> Result<String, SiteError> {
    if !is_valid_css_stem(stem) {
        return Err(SiteError::SecurityViolation(format!(
            "invalid immutable CSS stem '{stem}'"
        )));
    }
    let sha12 = crate::sha256_hex12(css.as_bytes());
    let name = format!("{stem}.{sha12}.css");
    write_regular_atomic(&assets_dir.join(&name), css.as_bytes())?;
    Ok(name)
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
    let site_css = strip_css_comments_and_blank_lines(&css);
    emit_immutable_css(&assets_dir, "site", &site_css)?;
    emit_immutable_css(&assets_dir, "themes", &emit_community_themes_css())?;
    emit_immutable_css(&assets_dir, "nx", NX_CSS)?;
    write_regular_atomic(&assets_dir.join("prefs.js"), PREFS_JS.as_bytes())?;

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

/// Removes files in `out_dir/assets/brand` not referenced by any HTML or `assets/*.css`.
pub fn prune_unreferenced_brand_assets(out_dir: &Path) -> Result<(), SiteError> {
    crate::reject_symlink_ancestors(out_dir)?;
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
    let mut scan_files: Vec<(PathBuf, bool)> = Vec::new();
    let mut visited = 0usize;
    let mut html_files = Vec::new();
    collect_html_files(out_dir, 0, &mut visited, &mut html_files)?;
    for p in html_files {
        scan_files.push((p, false));
    }
    let assets_dir = out_dir.join("assets");
    if is_real_dir(&assets_dir)? {
        for entry in read_dir_bounded(&assets_dir)? {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if !meta.file_type().is_symlink()
                && meta.file_type().is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("css"))
            {
                scan_files.push((path, true));
            }
        }
    }
    let mut referenced = HashSet::new();
    let mut remaining: Vec<(&str, String, String)> = candidates
        .iter()
        .map(|(n, _)| {
            (
                n.as_str(),
                format!("assets/brand/{n}"),
                format!("brand/{n}"),
            )
        })
        .collect();
    for (path, is_css) in scan_files {
        if remaining.is_empty() {
            break;
        }
        let Ok(bytes) = read_regular_capped(&path, MAX_SCAN_TEXT_BYTES) else {
            continue;
        };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        remaining.retain(|(name, html_needle, css_needle)| {
            if content.contains(html_needle.as_str())
                || (is_css && content.contains(css_needle.as_str()))
            {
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
    if b.len() < 24 || &b[0..8] != b"\x89PNG\r\n\x1a\n" || &b[8..16] != b"\x00\x00\x00\x0dIHDR" {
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
    while i + 1 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        while i + 1 < b.len() && b[i + 1] == 0xFF {
            i += 1;
        }
        if i + 1 >= b.len() {
            break;
        }
        let marker = b[i + 1];
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if i + 3 >= b.len() {
            return None;
        }
        let seg_len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if seg_len < 2 || i.saturating_add(2).saturating_add(seg_len) > b.len() {
            return None;
        }
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 7 && i + 9 <= b.len() {
            let h = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
            let w = u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]]));
            return (w > 0 && h > 0).then_some((w, h));
        }
        i = i.saturating_add(2 + seg_len);
    }
    None
}

fn find_svg_attr_val<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let mut search_from = 0usize;
    while let Some(rel) = tag[search_from..].find(&needle) {
        let pos = search_from + rel;
        if pos > 0 && tag.as_bytes()[pos - 1].is_ascii_whitespace() {
            let val_start = pos + needle.len();
            let val_end = tag[val_start..].find('"')?;
            return Some(&tag[val_start..val_start + val_end]);
        }
        search_from = pos + needle.len();
    }
    None
}

fn parse_positive_finite_dim(raw: &str) -> Option<u32> {
    let v = raw.parse::<f64>().ok()?;
    if !v.is_finite() || v <= 0.0 || v > f64::from(u32::MAX) {
        return None;
    }
    let r = v.round();
    (r >= 1.0 && r <= f64::from(u32::MAX)).then_some(r as u32)
}

fn parse_svg_dims(b: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(b).ok()?;
    let tag_start = text.find("<svg")?;
    let tag_end = text[tag_start..].find('>')?;
    let tag = &text[tag_start..tag_start + tag_end];
    if let (Some(w), Some(h)) = (
        extract_svg_num(tag, "width"),
        extract_svg_num(tag, "height"),
    ) {
        return Some((w, h));
    }
    let vb = find_svg_attr_val(tag, "viewBox")?;
    let raw_parts: Vec<&str> = vb
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if raw_parts.len() == 4
        && raw_parts[0].parse::<f64>().is_ok_and(f64::is_finite)
        && raw_parts[1].parse::<f64>().is_ok_and(f64::is_finite)
        && let (Some(w), Some(h)) = (
            parse_positive_finite_dim(raw_parts[2]),
            parse_positive_finite_dim(raw_parts[3]),
        )
    {
        return Some((w, h));
    }
    None
}

fn extract_svg_num(tag: &str, attr: &str) -> Option<u32> {
    let val = find_svg_attr_val(tag, attr)?.trim();
    let raw = val.strip_suffix("px").unwrap_or(val);
    parse_positive_finite_dim(raw)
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

pub const ICON_NAMES: &[&str] = &[
    "check",
    "x",
    "shield",
    "shield-alert",
    "layers",
    "book-open",
    "cpu",
    "terminal",
    "code",
    "arrow-right",
    "palette",
    "file-text",
    "compass",
    "lock",
    "git-branch",
    "zap",
    "sparkles",
    "sliders",
    "sun",
    "monitor",
    "moon",
    "sun-moon",
    "github",
    "eye",
];

/// Shulni clean-room `Apache-2.0` inline SVG icons rendered from the mirrored `srx-icons` packed `0.25 px` vector IR.
pub fn icon(name: &str) -> &'static str {
    use crate::ir::{IconStyle, OpticalSize, render_svg_inner};
    use crate::ui_icons::lookup_ui_icon;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    const FALLBACK: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" aria-hidden="true"><circle cx="12" cy="12" r="9"/></svg>"#;
    match name {
        "sparkles" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3L14.2 9.8L21 12L14.2 14.2L12 21L9.8 14.2L3 12L9.8 9.8Z"/></svg>"#;
        }
        "sliders" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 6H20M4 12H20M4 18H20"/><circle cx="9" cy="6" r="2" fill="currentColor" stroke="none"/><circle cx="15" cy="12" r="2" fill="currentColor" stroke="none"/><circle cx="11" cy="18" r="2" fill="currentColor" stroke="none"/></svg>"#;
        }
        "palette" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="13.5" cy="6.5" r="0.75" fill="currentColor"/><circle cx="17.5" cy="10.5" r="0.75" fill="currentColor"/><circle cx="8.5" cy="7.5" r="0.75" fill="currentColor"/><circle cx="6.5" cy="12.5" r="0.75" fill="currentColor"/><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.93 0 1.65-.75 1.65-1.69 0-.44-.18-.84-.44-1.12-.29-.29-.44-.65-.44-1.13a1.64 1.64 0 0 1 1.67-1.67h2c3.05 0 5.56-2.5 5.56-5.55C21.97 6.01 17.46 2 12 2Z"/></svg>"#;
        }
        "sun" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 3V5M12 19V21M3 12H5M19 12H21M5.6 5.6L7 7M17 17L18.4 18.4M5.6 18.4L7 17M17 7L18.4 5.6"/></svg>"#;
        }
        "monitor" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20H16M12 16V20"/></svg>"#;
        }
        "moon" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 14.5A8 8 0 1 1 9.5 4A6.5 6.5 0 0 0 20 14.5Z"/></svg>"#;
        }
        "eye" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12C4.5 7.5 8 5.5 12 5.5C16 5.5 19.5 7.5 22 12C19.5 16.5 16 18.5 12 18.5C8 18.5 4.5 16.5 2 12Z"/><circle cx="12" cy="12" r="2.75"/></svg>"#;
        }
        "github" => {
            return r#"<svg class="icon" width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 .5a12 12 0 0 0-3.79 23.4c.6.11.82-.26.82-.58v-2.03c-3.34.73-4.04-1.61-4.04-1.61-.55-1.39-1.33-1.76-1.33-1.76-1.09-.74.08-.73.08-.73 1.2.09 1.84 1.24 1.84 1.24 1.07 1.84 2.81 1.31 3.5 1 .11-.78.42-1.31.76-1.61-2.66-.3-5.47-1.33-5.47-5.93 0-1.31.47-2.38 1.24-3.22-.12-.3-.54-1.52.12-3.18 0 0 1.01-.32 3.3 1.23a11.5 11.5 0 0 1 6 0c2.29-1.55 3.3-1.23 3.3-1.23.66 1.66.24 2.88.12 3.18.77.84 1.24 1.91 1.24 3.22 0 4.61-2.81 5.63-5.48 5.92.43.37.81 1.1.81 2.22v3.29c0 .32.22.7.83.58A12 12 0 0 0 12 .5Z"/></svg>"#;
        }
        _ => {}
    }
    static CACHE: OnceLock<HashMap<&'static str, String>> = OnceLock::new();

    let cache = CACHE.get_or_init(|| {
        let mut map = HashMap::with_capacity(ICON_NAMES.len());
        for &site_name in ICON_NAMES {
            let ir_id = match site_name {
                "x" => "close",
                "code" => "file-code",
                "github" => "git-forge",
                "sparkles" => "sparkle",
                other => other,
            };
            let Some(spec) = lookup_ui_icon(ir_id) else {
                continue;
            };
            let cls = if site_name == "arrow-right" {
                "icon arrow-glide"
            } else {
                "icon"
            };
            let inner = render_svg_inner(spec.vector, OpticalSize::Size24, IconStyle::Outline);
            map.insert(
                site_name,
                format!(
                    r#"<svg class="{cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{inner}</svg>"#
                ),
            );
        }
        map
    });

    cache.get(name).map_or(FALLBACK, String::as_str)
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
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
    fn all_site_icons_render_from_shared_ir() {
        let fallback = icon("__unknown_icon_name__");
        assert!(fallback.contains(r#"<circle cx="12" cy="12" r="9"/>"#));

        for &name in ICON_NAMES {
            let svg = icon(name);
            assert!(
                svg.starts_with(r#"<svg class="icon"#),
                "icon {name} missing icon class: {svg}"
            );
            assert!(
                svg.contains(r#"aria-hidden="true""#),
                "icon {name} missing aria-hidden: {svg}"
            );
            assert!(
                svg.ends_with("</svg>"),
                "icon {name} missing closing svg: {svg}"
            );
            assert_ne!(
                svg, fallback,
                "icon {name} fell back instead of resolving from srx-icons IR"
            );
            if name == "arrow-right" {
                assert!(
                    svg.contains("arrow-glide"),
                    "arrow-right missing arrow-glide class: {svg}"
                );
            }
        }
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

    #[test]
    fn image_dimension_parsers_reject_malformed_png_jpeg_and_svg_edge_cases() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR");
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        assert_eq!(parse_png_dims(&png), Some((32, 16)));
        let mut bad_png = png;
        bad_png[12..16].copy_from_slice(b"FAKE");
        assert_eq!(parse_png_dims(&bad_png), None);

        // JPEG with fill byte before SOF0 and exact segment length.
        let jpeg_ok = [
            0xFF, 0xD8, 0xFF, 0xFF, 0xC0, 0x00, 0x07, 0x08, 0x00, 0x30, 0x00, 0x40,
        ];
        assert_eq!(parse_jpeg_dims(&jpeg_ok), Some((64, 48)));
        // Fake SOF0 after SOS must not be parsed.
        let jpeg_after_sos = [
            0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xC0, 0x00, 0x07, 0x08, 0x00, 0x30, 0x00,
            0x40,
        ];
        assert_eq!(parse_jpeg_dims(&jpeg_after_sos), None);
        // Truncated segment length must return None.
        let jpeg_trunc = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x20, 0x08, 0x00, 0x30, 0x00];
        assert_eq!(parse_jpeg_dims(&jpeg_trunc), None);

        assert_eq!(
            parse_svg_dims(br#"<svg stroke-width="2" width="120px" height="80px"></svg>"#),
            Some((120, 80))
        );
        assert_eq!(
            parse_svg_dims(br#"<svg width="inf" height="10"></svg>"#),
            None
        );
        assert_eq!(
            parse_svg_dims(br#"<svg viewBox="0 0 inf inf"></svg>"#),
            None
        );
        assert_eq!(
            parse_svg_dims(br#"<svg width="100pxpx" height="50"></svg>"#),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn prune_unreferenced_brand_assets_rejects_symlink_ancestor_dir() {
        use std::os::unix::fs::symlink;

        let base = unique_temp_dir("prune-anc");
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        let brand_dir = real_dir.join("assets/brand");
        assert!(fs::create_dir_all(&brand_dir).is_ok());
        let asset = brand_dir.join("unused.svg");
        assert!(fs::write(&asset, b"<svg/>").is_ok());
        assert!(symlink(&real_dir, &link_dir).is_ok());

        assert!(matches!(
            prune_unreferenced_brand_assets(&link_dir),
            Err(SiteError::SecurityViolation(_))
        ));
        assert!(asset.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn strip_css_comments_and_blank_lines_preserves_quoted_strings() {
        let raw = "/* top banner\n * multi-line */\n\nbody { color: #fff; } /* trailing */\n\n  \n.a::before { content: \"/* keep double */\"; }\n.b::after { content: '/* keep single */'; }\n.c::after { content: \"esc \\\"/* kept */\\\" end\"; }\n/* unclosed tail";
        let out = strip_css_comments_and_blank_lines(raw);
        assert!(!out.contains("top banner"), "{out}");
        assert!(!out.contains("trailing"), "{out}");
        assert!(!out.contains("unclosed tail"), "{out}");
        assert!(out.contains("content: \"/* keep double */\";"), "{out}");
        assert!(out.contains("content: '/* keep single */';"), "{out}");
        assert!(
            out.contains("content: \"esc \\\"/* kept */\\\" end\";"),
            "{out}"
        );
        assert!(
            out.lines().all(|l| !l.trim().is_empty()),
            "blank line remained in {out:?}"
        );
    }

    #[test]
    fn parse_hashed_css_name_validates_stem_and_lowercase_sha12() {
        assert_eq!(
            parse_hashed_css_name("site.0123456789ab.css"),
            Some(("site", "0123456789ab"))
        );
        assert_eq!(
            parse_hashed_css_name("my-theme_2.0123456789ab.css"),
            Some(("my-theme_2", "0123456789ab"))
        );
        let too_long = format!("{}.0123456789ab.css", "a".repeat(65));
        for bad in [
            "site.css",
            ".0123456789ab.css",
            "..0123456789ab.css",
            ".hidden.0123456789ab.css",
            "site.extra.0123456789ab.css",
            "-site.0123456789ab.css",
            "Site.0123456789ab.css",
            "site name.0123456789ab.css",
            "site\u{202E}.0123456789ab.css",
            "site\u{FE0F}.0123456789ab.css",
            "site.0123456789AB.css",
            "site.0123456789a.css",
            "site.0123456789abc.css",
            "sub/site.0123456789ab.css",
            "site.0123456789ab.js",
            too_long.as_str(),
        ] {
            assert_eq!(parse_hashed_css_name(bad), None, "must reject {bad}");
        }

        let dir = unique_temp_dir("emit-bad-stem");
        for bad_stem in ["../evil", "Site"] {
            assert!(matches!(
                emit_immutable_css(&dir, bad_stem, "body{}"),
                Err(SiteError::SecurityViolation(_))
            ));
        }
        assert!(!dir.exists());
    }
}
