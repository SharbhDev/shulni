//! Zero-JS interactive `/showcase/` Morph Fidelity playground and Three-Zone Optical Graph demo.

use crate::markdown::html_escape;

fn is_forbidden_url_char(c: char) -> bool {
    c.is_control() || c.is_whitespace() || crate::is_bidi_or_invisible(c)
}

fn is_valid_http_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let valid_port = |port: &str| {
        (1..=5).contains(&port.len())
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0)
    };
    let valid_host = |host: &str| {
        !host.is_empty()
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.starts_with('-')
            && !host.ends_with('-')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    };
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, rest)) = after_open.split_once(']') else {
            return false;
        };
        if ipv6.is_empty()
            || !ipv6
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return false;
        }
        rest.is_empty() || rest.strip_prefix(':').is_some_and(valid_port)
    } else {
        match authority.split_once(':') {
            Some((host, port)) => !port.contains(':') && valid_port(port) && valid_host(host),
            None => valid_host(authority),
        }
    }
}

fn sanitize_href(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.contains('\\')
        || trimmed.chars().any(is_forbidden_url_char)
    {
        return html_escape(fallback);
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = if trimmed.starts_with('/')
        || trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed.starts_with('#')
    {
        true
    } else if let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        is_valid_http_authority(authority)
    } else {
        let first_delim = trimmed.find(['/', '?', '#']).unwrap_or(trimmed.len());
        !trimmed[..first_delim].contains(':')
    };
    if allowed {
        html_escape(trimmed)
    } else {
        html_escape(fallback)
    }
}

/// Renders the `/showcase/` page demonstrating `F0`–`F5`, Three-Zone contrast locks, and VRR pacing.
pub fn render_showcase_page(docs_href: &str, gates_href: &str) -> String {
    let docs = sanitize_href(docs_href, "/docs/");
    let gates = sanitize_href(gates_href, "/gates/");
    format!(
        "<section class=\"section\">\n\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-auto\" checked>\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f0\">\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f1\">\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f2\">\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f3\">\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f4\">\
<input class=\"morph-radio\" type=\"radio\" name=\"sn-morph\" id=\"morph-f5\">\n\
<span class=\"status-pill status-pill--accent\">Auto Default &middot; 6 Tiers &middot; This page only</span>\n\
<h1>Morph Fidelity Showcase</h1>\n\
<p class=\"lead\">Select a tier below to transform this page live from <code>F0</code> Plain wireframe terminals to <code>F5</code> Optical specular glass with radiant glow. Defaults to <code>Auto</code>.</p>\n\
<p class=\"muted\">This page only &mdash; 0 B JS &middot; 0 B telemetry &middot; 0 B third-party JS (<code>script-src 'none'</code>).</p>\n\
<div class=\"morph-auto-row showcase-auto-row\">\n\
<label class=\"morph-auto-pill\" for=\"morph-auto\" title=\"Auto adaptive fidelity\">Auto</label>\n\
<span class=\"morph-auto-meta\">Active: <strong class=\"morph-trigger-val\"></strong></span>\n\
</div>\n\
<div class=\"showcase-bar\" role=\"group\" aria-label=\"Showcase morph fidelity level\">\n\
<span class=\"morph-thumb\" aria-hidden=\"true\"></span>\n\
<label class=\"morph-opt\" for=\"morph-f0\" title=\"F0 Plain\">F0</label>\n\
<label class=\"morph-opt\" for=\"morph-f1\" title=\"F1 Solid\">F1</label>\n\
<label class=\"morph-opt\" for=\"morph-f2\" title=\"F2 Flat\">F2</label>\n\
<label class=\"morph-opt\" for=\"morph-f3\" title=\"F3 Balanced\">F3</label>\n\
<label class=\"morph-opt\" for=\"morph-f4\" title=\"F4 Layered\">F4</label>\n\
<label class=\"morph-opt\" for=\"morph-f5\" title=\"F5 Optical\">F5</label>\n\
</div>\n\
<p class=\"morph-caption\">\n\
<span class=\"morph-cap morph-cap--auto\">Auto (default) adapts to system motion, contrast, color gamut, and display capabilities.</span>\n\
<span class=\"morph-cap morph-cap--f0\">F0 Plain switches to monospace wireframe with 0 px corners, dashed borders, and zero motion.</span>\n\
<span class=\"morph-cap morph-cap--f1\">F1 Solid keeps static flat panels for low-power devices.</span>\n\
<span class=\"morph-cap morph-cap--f2\">F2 Flat disables shadows and glass blur for sharp contrast.</span>\n\
<span class=\"morph-cap morph-cap--f3\">F3 Balanced keeps subtle depth with static borders.</span>\n\
<span class=\"morph-cap morph-cap--f4\">F4 Layered unlocks frosted glass cards, Display-P3 accents, and a finite 280 ms settle pass.</span>\n\
<span class=\"morph-cap morph-cap--f5\">F5 Optical unlocks specular glass, HDR/P3 highlights, radiant auras, and full visual fidelity.</span>\n\
</p>\n\
</section>\n\
<section class=\"section\">\n\
<h2>Three-Zone Optical Graph</h2>\n\
<p class=\"muted\">Every frame separates ambient effects from contrast-locked scrims and sealed safety chrome.</p>\n\
<div class=\"forge-beam showcase-stage\">\n\
<div class=\"showcase-zones\">\n\
<article class=\"card zone-card zone-2-demo\">\n\
<span class=\"status-pill status-pill--info\">Zone 2 &middot; Ambient</span>\n\
<h3>Adaptive Backdrop</h3>\n\
<p>Scales from dashed <code>0 px</code> wireframe in <code>F0</code> to frosted specular glass and a finite <code>280 ms</code> settle pass in <code>F5</code>.</p>\n\
</article>\n\
<article class=\"card zone-card zone-1-demo\">\n\
<span class=\"status-pill status-pill--warn\">Zone 1 &middot; Scrim</span>\n\
<h3>Linear-Light Contrast Floor</h3>\n\
<p>Computes <code>zone1_scrim_alpha_min</code> in linear sRGB. Any required alpha at or above <code>0.92</code> snaps to <code>1.0</code>. High-contrast themes force <code>1.0</code>.</p>\n\
</article>\n\
<article class=\"card zone-card zone-0-demo\">\n\
<span class=\"status-pill status-pill--danger\">Zone 0 &middot; Sealed</span>\n\
<h3>SafetyCapsule Approval</h3>\n\
<p>Always opaque (<code>alpha = 1.0</code>), zero blur, zero readback. Worst-case contrast stays locked even under <code>F5</code>.</p>\n\
<div class=\"zone-swatches\">\n\
<span class=\"zone-swatch zone-swatch--white\">#FFFFFF</span>\n\
<span class=\"zone-swatch zone-swatch--magenta\">#FF00FF</span>\n\
</div>\n\
</article>\n\
</div>\n\
</div>\n\
</section>\n\
<section class=\"section\">\n\
<h2>Uncapped Display-Native VRR Pacing</h2>\n\
<p class=\"muted\"><code>PacingTier::InteractiveNative</code> paces active frames from the monitor refresh rate with zero <code>120 Hz</code> ceiling, then pauses at <code>Dormant0Hz</code> when idle. <code>AccessKit</code> streams at <code>10–15 Hz</code>.</p>\n\
<div class=\"table-scroll\"><table>\n\
<thead><tr><th>Refresh</th><th>Frame Budget</th><th><code>BackdropMode::Auto</code></th><th>Idle Policy</th></tr></thead>\n\
<tbody>\n\
<tr><td><code>60 Hz</code></td><td><code>16.67 ms</code></td><td>Vibrancy (<code>F4</code>)</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>120 Hz</code></td><td><code>8.33 ms</code></td><td>Vibrancy (<code>F4</code>)</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>144 Hz</code></td><td><code>6.94 ms</code></td><td>Vibrancy (<code>F4</code>)</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>240 Hz</code></td><td><code>4.17 ms</code></td><td>Opaque Direct-to-Display</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>360 Hz</code></td><td><code>2.78 ms</code></td><td>Opaque Direct-to-Display</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>480 Hz</code></td><td><code>2.08 ms</code></td><td>Opaque Direct-to-Display</td><td><code>Dormant0Hz</code></td></tr>\n\
<tr><td><code>540 Hz</code></td><td><code>1.85 ms</code></td><td>Opaque Direct-to-Display</td><td><code>Dormant0Hz</code></td></tr>\n\
</tbody></table></div>\n\
</section>\n\
<section class=\"section\">\n\
<h2>Tantrh Portal Parity &amp; References</h2>\n\
<div class=\"btn-row\">\n\
<a class=\"btn btn-primary\" href=\"{docs}\">Shulni Docs Hub</a>\n\
<a class=\"btn\" href=\"{gates}\">Gates &amp; G2 Tasks</a>\n\
</div>\n\
<p class=\"muted\">Shared <code>F0</code>–<code>F5</code> morph engine across <a href=\"https://sharbh.dev/showcase/\" rel=\"noopener noreferrer\">sharbh.dev/showcase/</a>, <a href=\"https://shulni.dev/\">shulni.dev</a>, and <a href=\"https://prangri.dev/showcase/\" rel=\"noopener noreferrer\">prangri.dev/showcase/</a>.</p>\n\
</section>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::render_showcase_page;

    #[test]
    fn showcase_blocks_unsafe_href_schemes_and_protocol_relative_urls() {
        let html = render_showcase_page("javascript:alert(1)", "//evil.example/phish");
        assert!(html.contains("href=\"/docs/\""));
        assert!(html.contains("href=\"/gates/\""));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("evil.example"));

        let data_html = render_showcase_page("DATA:text/html,<script>", "vbscript:msgbox(1)");
        assert!(data_html.contains("href=\"/docs/\""));
        assert!(data_html.contains("href=\"/gates/\""));

        let valid = render_showcase_page("../docs/", "https://shulni.dev/gates/");
        assert!(valid.contains("href=\"../docs/\""));
        assert!(valid.contains("href=\"https://shulni.dev/gates/\""));
        assert!(
            render_showcase_page("https://shulni.dev:443/gates/", "/gates/")
                .contains("href=\"https://shulni.dev:443/gates/\"")
        );
        assert!(
            render_showcase_page("https://[2001:db8::1]:8443/docs/", "/gates/")
                .contains("href=\"https://[2001:db8::1]:8443/docs/\"")
        );

        for bad in [
            "https://@",
            "https://:80",
            "https://user@shulni.dev/",
            "HTTPS://",
            "https://example.com:abc/",
            "https://example.com:99999/",
            "https://example.com:0/",
            "https://[2001:db8::1]extra/",
            "https://[::1]:bad/",
            "/docs/\u{202E}evil",
            "/docs/\u{3164}evil",
        ] {
            let out = render_showcase_page(bad, "/gates/");
            assert!(
                out.contains("href=\"/docs/\""),
                "showcase must reject bad href {bad:?}"
            );
        }
    }
}
