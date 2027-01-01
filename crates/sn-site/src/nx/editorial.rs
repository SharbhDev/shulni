//! Zero-JS editorial state inputs, appearance controls, and interactive stage (`.ed-stage`).

use std::fmt::Write as _;

use super::{esc, esc_code, safe_href};

/// One tab inside a zero-JS 4-tab Editorial Interactive Stage (`.ed-stage`).
#[derive(Debug, Clone, Copy)]
pub struct EdStageTab<'a> {
    pub tab_label: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub code: &'a str,
    pub links: &'a [(&'a str, &'a str)],
}

/// Emits unified zero-JS hidden state inputs (`theme`, `vision`, `morph`, `density`, `pal`).
#[must_use]
pub const fn render_editorial_state_inputs() -> &'static str {
    "<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-theme\" id=\"theme-light\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-theme\" id=\"theme-auto\" checked>\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-theme\" id=\"theme-dark\">\
<input class=\"nx-sr-in\" type=\"checkbox\" id=\"vision\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-auto\" checked>\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f0\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f1\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f2\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f3\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f4\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-morph\" id=\"morph-f5\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-density\" id=\"density-compact\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-density\" id=\"density-normal\" checked>\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-density\" id=\"density-comfortable\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-default\" checked>\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-catppuccin\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-nord\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-ayu\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-rosepine\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-tokyonight\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-gruvbox\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-everforest\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-kanagawa\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-dracula\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-solarized\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-github\">\
<input class=\"nx-sr-in\" type=\"radio\" name=\"nx-pal\" id=\"pal-onedark\">\n"
}

/// Emits compact `Light / System / Dark` switch, icon-only Appearance button, and GitHub link.
#[must_use]
pub fn render_editorial_header_controls(github_url: &str, github_label: &str) -> String {
    format!(
        "<div class=\"mode-switch\" role=\"group\" aria-label=\"Color mode\">\
<label class=\"mode-opt\" for=\"theme-light\" title=\"Light theme\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"12\" r=\"4\"/><path d=\"M12 3V5M12 19V21M3 12H5M19 12H21M5.6 5.6L7 7M17 17L18.4 18.4M5.6 18.4L7 17M17 7L18.4 5.6\"/></svg><span class=\"nx-sr-in\">Light</span></label>\
<label class=\"mode-opt\" for=\"theme-auto\" title=\"Follow system theme\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" aria-hidden=\"true\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"12\" rx=\"2\"/><path d=\"M8 20H16M12 16V20\"/></svg><span class=\"nx-sr-in\">System</span></label>\
<label class=\"mode-opt\" for=\"theme-dark\" title=\"Dark theme\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" aria-hidden=\"true\"><path d=\"M20 14.5A8 8 0 1 1 9.5 4A6.5 6.5 0 0 0 20 14.5Z\"/></svg><span class=\"nx-sr-in\">Dark</span></label>\
</div>\
<button type=\"button\" class=\"appearance-trigger\" popovertarget=\"appearance-popover\" title=\"Appearance &amp; Hardware Morph\" aria-label=\"Appearance settings\"><svg width=\"16\" height=\"16\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" aria-hidden=\"true\"><path d=\"M4 6H20M4 12H20M4 18H20\"/><circle cx=\"9\" cy=\"6\" r=\"2\" fill=\"currentColor\" stroke=\"none\"/><circle cx=\"15\" cy=\"12\" r=\"2\" fill=\"currentColor\" stroke=\"none\"/><circle cx=\"11\" cy=\"18\" r=\"2\" fill=\"currentColor\" stroke=\"none\"/></svg><span class=\"appearance-dot\" aria-hidden=\"true\"></span></button>\
<a class=\"nav-icon-btn\" href=\"{}\" rel=\"noopener noreferrer\" title=\"GitHub\" aria-label=\"{}\"><svg class=\"icon\" width=\"16\" height=\"16\" viewBox=\"0 0 24 24\" fill=\"currentColor\" aria-hidden=\"true\"><path d=\"M12 .5a12 12 0 0 0-3.79 23.4c.6.11.82-.26.82-.58v-2.03c-3.34.73-4.04-1.61-4.04-1.61-.55-1.39-1.33-1.76-1.33-1.76-1.09-.74.08-.73.08-.73 1.2.09 1.84 1.24 1.84 1.24 1.07 1.84 2.81 1.31 3.5 1 .11-.78.42-1.31.76-1.61-2.66-.3-5.47-1.33-5.47-5.93 0-1.31.47-2.38 1.24-3.22-.12-.3-.54-1.52.12-3.18 0 0 1.01-.32 3.3 1.23a11.5 11.5 0 0 1 6 0c2.29-1.55 3.3-1.23 3.3-1.23.66 1.66.24 2.88.12 3.18.77.84 1.24 1.91 1.24 3.22 0 4.61-2.81 5.63-5.48 5.92.43.37.81 1.1.81 2.22v3.29c0 .32.22.7.83.58A12 12 0 0 0 12 .5Z\"/></svg></a>",
        safe_href(github_url),
        esc(github_label),
    )
}

const SHARED_APPEARANCE_BODY: &str = "\
<div class=\"ctl-lbl\"><span>Spacing Density</span></div>\
<div class=\"seg-row\" role=\"group\" aria-label=\"Spacing density\">\
<label class=\"seg-opt\" for=\"density-compact\">Compact</label>\
<label class=\"seg-opt\" for=\"density-normal\">Normal</label>\
<label class=\"seg-opt\" for=\"density-comfortable\">Roomy</label>\
</div>\
<div class=\"ctl-lbl\"><span>Hardware Morph</span><strong class=\"morph-val\"></strong></div>\
<div class=\"seg-row seg-row--4\" role=\"group\" aria-label=\"Hardware fidelity tier\">\
<label class=\"seg-opt\" for=\"morph-auto\">Auto</label>\
<label class=\"seg-opt\" for=\"morph-f0\">F0</label>\
<label class=\"seg-opt\" for=\"morph-f1\">F1</label>\
<label class=\"seg-opt\" for=\"morph-f2\">F2</label>\
<label class=\"seg-opt\" for=\"morph-f3\">F3</label>\
<label class=\"seg-opt\" for=\"morph-f4\">F4</label>\
<label class=\"seg-opt\" for=\"morph-f5\">F5</label>\
</div>\
<div class=\"hw-chips\" aria-label=\"Detected hardware capabilities\">\
<span class=\"hw-chip hw-chip--ok hw-chip--p3\">P3 Gamut</span>\
<span class=\"hw-chip hw-chip--ok hw-chip--hdr\">HDR</span>\
<span class=\"hw-chip hw-chip--ok hw-chip--blur\">Blur OK</span>\
<span class=\"hw-chip hw-chip--touch\">Touch 44px</span>\
<span class=\"hw-chip hw-chip--motion\">Reduced Motion</span>\
<span class=\"hw-chip hw-chip--contrast\">High Contrast</span>\
<span class=\"hw-chip hw-chip--opaque\">Opaque</span>\
<span class=\"hw-chip hw-chip--slow\">Slow Display</span>\
</div>\
<div class=\"ctl-lbl\"><span>Themes</span><strong class=\"pal-val\"></strong></div>\
<label class=\"seg-opt seg-opt--block\" for=\"pal-default\">Default (Pillar Accent)</label>\
<div class=\"pal-grid\" role=\"group\" aria-label=\"Community themes\">\
<label class=\"pal-opt\" for=\"pal-catppuccin\"><span class=\"pal-dot pal-dot--catppuccin\" aria-hidden=\"true\"></span>Catppuccin</label>\
<label class=\"pal-opt\" for=\"pal-nord\"><span class=\"pal-dot pal-dot--nord\" aria-hidden=\"true\"></span>Nord</label>\
<label class=\"pal-opt\" for=\"pal-ayu\"><span class=\"pal-dot pal-dot--ayu\" aria-hidden=\"true\"></span>Ayu</label>\
<label class=\"pal-opt\" for=\"pal-rosepine\"><span class=\"pal-dot pal-dot--rosepine\" aria-hidden=\"true\"></span>Rosé Pine</label>\
<label class=\"pal-opt\" for=\"pal-tokyonight\"><span class=\"pal-dot pal-dot--tokyonight\" aria-hidden=\"true\"></span>Tokyo Night</label>\
<label class=\"pal-opt\" for=\"pal-gruvbox\"><span class=\"pal-dot pal-dot--gruvbox\" aria-hidden=\"true\"></span>Gruvbox</label>\
<label class=\"pal-opt\" for=\"pal-everforest\"><span class=\"pal-dot pal-dot--everforest\" aria-hidden=\"true\"></span>Everforest</label>\
<label class=\"pal-opt\" for=\"pal-kanagawa\"><span class=\"pal-dot pal-dot--kanagawa\" aria-hidden=\"true\"></span>Kanagawa</label>\
<label class=\"pal-opt\" for=\"pal-dracula\"><span class=\"pal-dot pal-dot--dracula\" aria-hidden=\"true\"></span>Dracula</label>\
<label class=\"pal-opt\" for=\"pal-solarized\"><span class=\"pal-dot pal-dot--solarized\" aria-hidden=\"true\"></span>Solarized</label>\
<label class=\"pal-opt\" for=\"pal-github\"><span class=\"pal-dot pal-dot--github\" aria-hidden=\"true\"></span>GitHub</label>\
<label class=\"pal-opt\" for=\"pal-onedark\"><span class=\"pal-dot pal-dot--onedark\" aria-hidden=\"true\"></span>One Dark</label>\
</div>\
<div class=\"ctl-lbl\"><span>Accessibility</span></div>\
<label class=\"seg-opt seg-opt--block\" for=\"vision\">Color Vision Palette (Okabe-Ito)</label>";

/// Emits the native `#appearance-popover` dialog (`0 B` JS, Popover API).
#[must_use]
pub fn render_appearance_popover() -> String {
    format!(
        "<div id=\"appearance-popover\" class=\"appearance-pop\" popover=\"auto\" aria-label=\"Appearance settings\">\
<div class=\"pop-head\"><strong>Appearance</strong><button type=\"button\" class=\"pop-close\" popovertarget=\"appearance-popover\" popovertargetaction=\"hide\">Close</button></div>\
{SHARED_APPEARANCE_BODY}\
<p class=\"pop-note\">0 B JS &middot; adapts live via CSS media queries.</p>\
</div>\n"
    )
}

/// Emits Color Mode, Density, Hardware Morph, Themes, and Vision controls for `#mobile-nav`.
#[must_use]
pub fn render_mobile_appearance_controls() -> String {
    format!(
        "<div class=\"ctl-lbl\"><span>Color Mode</span></div>\
<div class=\"seg-row\" role=\"group\" aria-label=\"Mobile color mode\">\
<label class=\"seg-opt\" for=\"theme-light\">Light</label>\
<label class=\"seg-opt\" for=\"theme-auto\">System</label>\
<label class=\"seg-opt\" for=\"theme-dark\">Dark</label>\
</div>\
{SHARED_APPEARANCE_BODY}"
    )
}

/// Emits a zero-JS 4-tab Editorial Interactive Stage (`.ed-stage`).
#[must_use]
pub fn render_ed_stage(aria_label: &str, tag: &str, tabs: &[EdStageTab<'_>]) -> String {
    let mut out = format!(
        "<div class=\"ed-stage\" role=\"region\" aria-label=\"{}\">\n",
        esc(aria_label)
    );
    for (idx, _) in tabs.iter().take(4).enumerate() {
        let n = idx + 1;
        let chk = if idx == 0 { " checked" } else { "" };
        let _ = write!(
            out,
            "<input class=\"nx-sr-in ed-st-{n}\" type=\"radio\" name=\"ed-stage\" id=\"ed-st-{n}\"{chk}>"
        );
    }
    out.push_str("\n<div class=\"ed-stage-bar\"><div class=\"ed-stage-tabs\" role=\"group\">");
    for (idx, t) in tabs.iter().take(4).enumerate() {
        let n = idx + 1;
        let _ = write!(
            out,
            "<label class=\"ed-stage-tab ed-st-l{n}\" for=\"ed-st-{n}\">{}</label>",
            esc(t.tab_label)
        );
    }
    let _ = writeln!(
        out,
        "</div><span class=\"ed-stage-tag\">{}</span></div>",
        esc(tag)
    );
    for (idx, t) in tabs.iter().take(4).enumerate() {
        let n = idx + 1;
        let _ = write!(
            out,
            "<div class=\"ed-stage-pane ed-st-p{n}\"><div class=\"ed-stage-copy\"><h3>{}</h3><p>{}</p><div class=\"ed-stage-links\">",
            esc(t.title),
            esc(t.body)
        );
        for &(href, label) in t.links {
            let _ = write!(out, "<a href=\"{}\">{}</a>", safe_href(href), esc(label));
        }
        let _ = writeln!(
            out,
            "</div></div><pre class=\"ed-stage-code\"><code>{}</code></pre></div>",
            esc_code(t.code)
        );
    }
    out.push_str("</div>\n");
    out
}
