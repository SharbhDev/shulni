use crate::diagrams::render_mermaid_flowchart_svg;
use crate::highlight::{highlight_code, parse_info_string};
use crate::theme::icon;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct TocItem {
    pub level: u8,
    pub slug: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct RenderedDoc {
    pub html: String,
    pub toc: Vec<TocItem>,
    pub read_minutes: usize,
}

pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_owned()
}

pub fn render_markdown_doc(
    md: &str,
    base_path: &str,
    source_dir: Option<&str>,
    route_map: &BTreeMap<String, String>,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> RenderedDoc {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(md, opts);
    let mut out = String::with_capacity(md.len().saturating_mul(2));
    let mut slug_counts: HashMap<String, usize> = HashMap::new();
    let mut toc: Vec<TocItem> = Vec::new();
    let mut word_count = 0usize;

    let mut in_heading: Option<HeadingLevel> = None;
    let mut heading_text = String::new();
    let mut heading_html = String::new();
    let mut in_table_head = false;
    let mut in_image = false;
    let mut img_url = String::new();
    let mut img_alt = String::new();
    let mut pending_blockquote = false;
    let mut blockquote_open = false;
    let mut in_link = false;
    let mut in_code_block = false;
    let mut code_info = String::new();
    let mut code_buf = String::new();

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                in_heading = Some(level);
                heading_text.clear();
                heading_html.clear();
            }
            Event::End(TagEnd::Heading(level)) => {
                let tag = heading_tag(level);
                let base_slug = slugify(&heading_text);
                let count = slug_counts.entry(base_slug.clone()).or_insert(0);
                let final_slug = if *count == 0 {
                    base_slug
                } else {
                    format!("{base_slug}-{}", *count)
                };
                *count += 1;
                if matches!(level, HeadingLevel::H2 | HeadingLevel::H3) && !heading_text.is_empty()
                {
                    toc.push(TocItem {
                        level: if level == HeadingLevel::H2 { 2 } else { 3 },
                        slug: final_slug.clone(),
                        text: heading_text.trim().to_owned(),
                    });
                }
                let anchor_link = if matches!(
                    level,
                    HeadingLevel::H2 | HeadingLevel::H3 | HeadingLevel::H4
                ) {
                    format!(
                        " <a class=\"h-anchor\" href=\"#{}\" aria-label=\"Permalink\">#</a>",
                        html_escape(&final_slug)
                    )
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "<{tag} id=\"{}\">{}{anchor_link}</{tag}>\n",
                    html_escape(&final_slug),
                    heading_html
                ));
                in_heading = None;
            }
            Event::Start(Tag::Table(_)) => {
                out.push_str("<div class=\"table-scroll\" tabindex=\"0\"><table>\n");
            }
            Event::End(TagEnd::Table) => {
                out.push_str("</table></div>\n");
            }
            Event::Start(Tag::TableHead) => {
                in_table_head = true;
                out.push_str("<thead><tr>");
            }
            Event::End(TagEnd::TableHead) => {
                in_table_head = false;
                out.push_str("</tr></thead>\n");
            }
            Event::Start(Tag::TableRow) => out.push_str("<tr>"),
            Event::End(TagEnd::TableRow) => out.push_str("</tr>\n"),
            Event::Start(Tag::TableCell) => {
                out.push_str(if in_table_head { "<th>" } else { "<td>" });
            }
            Event::End(TagEnd::TableCell) => {
                out.push_str(if in_table_head { "</th>" } else { "</td>" });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                pending_blockquote = true;
                blockquote_open = false;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                if pending_blockquote {
                    out.push_str("<blockquote></blockquote>\n");
                    pending_blockquote = false;
                } else if blockquote_open {
                    out.push_str("</div>\n");
                    blockquote_open = false;
                } else {
                    out.push_str("</blockquote>\n");
                }
            }
            Event::Start(Tag::Paragraph) => {
                if !pending_blockquote {
                    out.push_str("<p>");
                }
            }
            Event::End(TagEnd::Paragraph) => {
                if pending_blockquote {
                    pending_blockquote = false;
                    out.push_str("<blockquote><p></p>");
                } else {
                    out.push_str("</p>\n");
                }
            }
            Event::Start(Tag::List(Some(start))) => {
                out.push_str(&format!("<ol start=\"{start}\">\n"));
            }
            Event::Start(Tag::List(None)) => out.push_str("<ul>\n"),
            Event::End(TagEnd::List(true)) => out.push_str("</ol>\n"),
            Event::End(TagEnd::List(false)) => out.push_str("</ul>\n"),
            Event::Start(Tag::Item) => out.push_str("<li>"),
            Event::End(TagEnd::Item) => out.push_str("</li>\n"),
            Event::Start(Tag::Strong) => {
                push_target(&mut out, &mut heading_html, in_heading, "<strong>");
            }
            Event::End(TagEnd::Strong) => {
                push_target(&mut out, &mut heading_html, in_heading, "</strong>");
            }
            Event::Start(Tag::Emphasis) => {
                push_target(&mut out, &mut heading_html, in_heading, "<em>");
            }
            Event::End(TagEnd::Emphasis) => {
                push_target(&mut out, &mut heading_html, in_heading, "</em>");
            }
            Event::Start(Tag::Strikethrough) => {
                push_target(&mut out, &mut heading_html, in_heading, "<del>");
            }
            Event::End(TagEnd::Strikethrough) => {
                push_target(&mut out, &mut heading_html, in_heading, "</del>");
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code_block = true;
                code_buf.clear();
                code_info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let (lang, _) = parse_info_string(&code_info);
                if lang.eq_ignore_ascii_case("mermaid") {
                    if let Some(svg) = render_mermaid_flowchart_svg(&code_buf) {
                        out.push_str(&format!(
                            "<div class=\"diagram-wrap mermaid-svg\">{svg}</div>\n"
                        ));
                    } else {
                        out.push_str(&format!(
                            "<details class=\"mermaid-block\"><summary>{} Mermaid Diagram Source</summary><pre><code>{}</code></pre></details>\n",
                            icon("layers"),
                            html_escape(&code_buf)
                        ));
                    }
                } else {
                    out.push_str(&highlight_code(&code_info, &code_buf));
                }
                code_info.clear();
                code_buf.clear();
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                in_link = true;
                let safe = sanitize_href(&dest_url, source_dir, base_path, route_map);
                let rel_attr = if safe.starts_with("http://") || safe.starts_with("https://") {
                    " rel=\"noopener noreferrer\""
                } else {
                    ""
                };
                let chunk = format!("<a href=\"{}\"{rel_attr}>", html_escape(&safe));
                push_target(&mut out, &mut heading_html, in_heading, &chunk);
            }
            Event::End(TagEnd::Link) => {
                in_link = false;
                push_target(&mut out, &mut heading_html, in_heading, "</a>");
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                in_image = true;
                img_url = dest_url.to_string();
                img_alt.clear();
            }
            Event::End(TagEnd::Image) => {
                in_image = false;
                let rendered =
                    render_image(&img_url, &img_alt, base_path, asset_versions, brand_dims);
                push_target(&mut out, &mut heading_html, in_heading, &rendered);
            }
            Event::Code(code) => {
                if in_image {
                    img_alt.push_str(&code);
                } else {
                    if in_heading.is_some() {
                        heading_text.push_str(&code);
                    }
                    let chunk = if in_heading.is_none() && !in_link {
                        render_inline_code_or_chip(&code, base_path, route_map)
                    } else {
                        format!("<code>{}</code>", protect_emails(&html_escape(&code)))
                    };
                    push_target(&mut out, &mut heading_html, in_heading, &chunk);
                }
            }
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                    continue;
                }
                if in_image {
                    img_alt.push_str(&text);
                    continue;
                }
                if pending_blockquote {
                    pending_blockquote = false;
                    if let Some((cls, label, ic_name, rest)) = parse_gfm_alert(&text) {
                        blockquote_open = true;
                        out.push_str(&format!(
                            "<div class=\"alert alert-{cls}\"><span class=\"alert-head\">{} <strong>{label}:</strong></span> {}",
                            icon(ic_name),
                            protect_emails(&html_escape(rest))
                        ));
                        continue;
                    }
                    out.push_str("<blockquote><p>");
                }
                if in_heading.is_some() {
                    heading_text.push_str(&text);
                }
                word_count += text.split_whitespace().count();
                let esc = protect_emails(&html_escape(&text));
                push_target(&mut out, &mut heading_html, in_heading, &esc);
            }
            Event::Html(raw) | Event::InlineHtml(raw) => {
                let sanitized = sanitize_raw_html(
                    &raw,
                    source_dir,
                    base_path,
                    route_map,
                    asset_versions,
                    brand_dims,
                );
                push_target(&mut out, &mut heading_html, in_heading, &sanitized);
            }
            Event::SoftBreak => push_target(&mut out, &mut heading_html, in_heading, "\n"),
            Event::HardBreak => push_target(&mut out, &mut heading_html, in_heading, "<br>"),
            Event::Rule => out.push_str("<hr>\n"),
            Event::TaskListMarker(checked) => {
                out.push_str(if checked { "[x] " } else { "[ ] " });
            }
            _ => {}
        }
    }

    let read_minutes = (word_count / 220).max(1);
    RenderedDoc {
        html: out,
        toc,
        read_minutes,
    }
}

fn push_target(
    out: &mut String,
    heading_html: &mut String,
    in_heading: Option<HeadingLevel>,
    s: &str,
) {
    if in_heading.is_some() {
        heading_html.push_str(s);
    } else {
        out.push_str(s);
    }
}

fn heading_tag(level: HeadingLevel) -> &'static str {
    match level {
        HeadingLevel::H1 => "h1",
        HeadingLevel::H2 => "h2",
        HeadingLevel::H3 => "h3",
        HeadingLevel::H4 => "h4",
        HeadingLevel::H5 => "h5",
        HeadingLevel::H6 => "h6",
    }
}

fn render_inline_code_or_chip(
    code: &str,
    base_path: &str,
    route_map: &BTreeMap<String, String>,
) -> String {
    let trimmed = code.trim();
    let bp = base_path.trim_end_matches('/');
    let join_local = |route: &str| {
        if bp.is_empty() {
            route.to_owned()
        } else {
            format!("{bp}{route}")
        }
    };
    if let Some(rest) = trimmed.strip_prefix("ADR-")
        && rest.len() == 4
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        let needle = format!("adr/{rest}-");
        if let Some((_, local_route)) = route_map.iter().find(|(k, _)| k.starts_with(&needle)) {
            return format!(
                "<a class=\"sem-chip chip--adr\" href=\"{}\">{}</a>",
                html_escape(&join_local(local_route)),
                html_escape(trimmed)
            );
        }
        return format!(
            "<span class=\"sem-chip chip--adr\">{}</span>",
            html_escape(trimmed)
        );
    }
    if (trimmed.starts_with("SN-INV-") || trimmed.starts_with("SN_INV_")) && trimmed.len() <= 14 {
        return format!(
            "<span class=\"sem-chip chip--inv\">{}</span>",
            html_escape(trimmed)
        );
    }
    if (trimmed.starts_with("SN-IR-") || trimmed.starts_with("SN_IR_")) && trimmed.len() <= 12 {
        return format!(
            "<span class=\"sem-chip chip--gate\">{}</span>",
            html_escape(trimmed)
        );
    }
    format!("<code>{}</code>", protect_emails(&html_escape(code)))
}

/// Wraps `@`-containing strings in Cloudflare `<!--email_off-->` guards so Scrape Shield
/// never injects `email-decode.min.js` under `script-src 'none'`.
pub fn protect_emails(escaped: &str) -> String {
    if !escaped.contains('@') {
        return escaped.to_owned();
    }
    format!("<!--email_off-->{escaped}<!--/email_off-->")
}

fn parse_gfm_alert(text: &str) -> Option<(&'static str, &'static str, &'static str, &str)> {
    let trimmed = text.trim_start();
    for (marker, cls, label, ic) in [
        ("[!NOTE]", "note", "Note", "sparkles"),
        ("[!TIP]", "tip", "Tip", "check"),
        ("[!IMPORTANT]", "important", "Important", "zap"),
        ("[!WARNING]", "warning", "Warning", "shield-alert"),
        ("[!CAUTION]", "caution", "Caution", "shield-alert"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some((cls, label, ic, rest.trim_start()));
        }
    }
    None
}

fn is_bidi_override(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

fn is_url_ignorable(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || is_bidi_override(c)
        || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}')
}

fn has_non_empty_http_host(url_lower: &str) -> bool {
    let rest = url_lower
        .strip_prefix("https://")
        .or_else(|| url_lower.strip_prefix("http://"));
    let Some(after_scheme) = rest else {
        return false;
    };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
}

pub fn sanitize_href(
    raw: &str,
    source_dir: Option<&str>,
    base_path: &str,
    route_map: &BTreeMap<String, String>,
) -> String {
    // Reject ASCII/C1 control chars, whitespace, zero-width, and BiDi overrides inside URLs.
    let stripped: String = raw.chars().filter(|&c| !is_url_ignorable(c)).collect();
    let lower = stripped.to_ascii_lowercase();
    if stripped.contains('\\')
        || stripped.starts_with("//")
        || lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("blob:")
        || lower.starts_with("about:")
    {
        return "#".to_owned();
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return if has_non_empty_http_host(&lower) {
            stripped
        } else {
            "#".to_owned()
        };
    }
    if lower.starts_with("mailto:") || stripped.starts_with('#') {
        return stripped;
    }
    let before_delim = stripped.split(['/', '?', '#']).next().unwrap_or("");
    if before_delim.contains(':') {
        return "#".to_owned();
    }
    if let Some(dir) = source_dir {
        let (path_part, frag) = match stripped.split_once('#') {
            Some((p, f)) => (p, Some(f)),
            None => (stripped.as_str(), None),
        };
        let mut segments: Vec<&str> = dir
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        for seg in path_part.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                other => segments.push(other),
            }
        }
        let resolved = segments.join("/");
        if let Some(local_route) = route_map.get(&resolved) {
            let bp = base_path.trim_end_matches('/');
            let mut url = if bp.is_empty() {
                local_route.clone()
            } else {
                format!("{bp}{local_route}")
            };
            if let Some(f) = frag {
                url.push('#');
                url.push_str(f);
            }
            return url;
        }
        let mut url = format!("https://github.com/SharbhDev/shulni/blob/main/{resolved}");
        if let Some(f) = frag {
            url.push('#');
            url.push_str(f);
        }
        return url;
    }
    if stripped.contains(':') {
        return "#".to_owned();
    }
    stripped
}

fn rewrite_brand_asset(
    raw: &str,
    base_path: &str,
    asset_versions: &BTreeMap<String, String>,
) -> Option<(String, String)> {
    let clean = raw
        .trim()
        .trim_start_matches("./")
        .trim_start_matches("../");
    let file = clean
        .strip_prefix("brand/assets/")
        .or_else(|| clean.strip_prefix("assets/"))?;
    if file.contains("..") || file.contains('\\') || file.starts_with('/') || file.is_empty() {
        return None;
    }
    let ext_ok = [".svg", ".png", ".jpg", ".jpeg", ".webp", ".gif"]
        .iter()
        .any(|ext| file.to_ascii_lowercase().ends_with(ext));
    if !ext_ok {
        return None;
    }
    let bp = base_path.trim_end_matches('/');
    let mut url = if bp.is_empty() {
        format!("/assets/brand/{file}")
    } else {
        format!("{bp}/assets/brand/{file}")
    };
    let key = format!("brand/{file}");
    if let Some(ver) = asset_versions.get(&key) {
        url.push_str("?v=");
        url.push_str(ver);
    }
    Some((file.to_owned(), url))
}

fn render_image(
    url: &str,
    alt: &str,
    base_path: &str,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.contains("shields.io") || lower.starts_with("http://") || lower.starts_with("https://")
    {
        return format!("<span class=\"badge-pill\">{}</span>", html_escape(alt));
    }
    if let Some((file, local)) = rewrite_brand_asset(url, base_path, asset_versions) {
        let (w, h) = brand_dims.get(&file).copied().unwrap_or((1280, 720));
        return format!(
            "<img src=\"{}\" alt=\"{}\" width=\"{w}\" height=\"{h}\" loading=\"lazy\">",
            html_escape(&local),
            html_escape(alt)
        );
    }
    format!("<span class=\"muted\">{}</span>", html_escape(alt))
}

fn render_image_sized(
    url: &str,
    alt: &str,
    explicit_w: Option<u32>,
    base_path: &str,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.contains("shields.io") || lower.starts_with("http://") || lower.starts_with("https://")
    {
        return format!("<span class=\"badge-pill\">{}</span>", html_escape(alt));
    }
    if let Some((file, local)) = rewrite_brand_asset(url, base_path, asset_versions) {
        let (nat_w, nat_h) = brand_dims.get(&file).copied().unwrap_or((1280, 720));
        let (w, h, cls) = match explicit_w {
            Some(ew) if ew > 0 && ew <= nat_w => {
                let scaled_h =
                    ((u64::from(nat_h) * u64::from(ew)) / u64::from(nat_w.max(1))).max(1) as u32;
                let c = if ew <= 128 {
                    " class=\"md-icon-img\""
                } else {
                    ""
                };
                (ew, scaled_h, c)
            }
            _ => (nat_w, nat_h, ""),
        };
        return format!(
            "<img{cls} src=\"{}\" alt=\"{}\" width=\"{w}\" height=\"{h}\" loading=\"lazy\">",
            html_escape(&local),
            html_escape(alt)
        );
    }
    format!("<span class=\"muted\">{}</span>", html_escape(alt))
}

fn sanitize_raw_html(
    raw: &str,
    source_dir: Option<&str>,
    base_path: &str,
    route_map: &BTreeMap<String, String>,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('\n') {
        return trimmed
            .lines()
            .map(|line| {
                sanitize_raw_html_line(
                    line,
                    source_dir,
                    base_path,
                    route_map,
                    asset_versions,
                    brand_dims,
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    sanitize_raw_html_line(
        raw,
        source_dir,
        base_path,
        route_map,
        asset_versions,
        brand_dims,
    )
}

fn sanitize_raw_html_line(
    raw: &str,
    source_dir: Option<&str>,
    base_path: &str,
    route_map: &BTreeMap<String, String>,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    // Normalize `<p align="...">` from README.md so no raw HTML tags leak visually.
    if lower.starts_with("<p align=\"left\"") && lower.ends_with('>') {
        return "<div class=\"md-align-left\">".to_owned();
    }
    if lower.starts_with("<p align=\"center\"") && lower.ends_with('>') {
        return "<div class=\"md-align-center\">".to_owned();
    }
    if lower == "</p>" {
        return "</div>\n".to_owned();
    }
    if let Some(inner) = trimmed
        .strip_prefix("<h1 align=\"center\">")
        .and_then(|s| s.strip_suffix("</h1>"))
    {
        return format!(
            "<h1 class=\"md-align-center\">{}</h1>",
            html_escape(inner.trim())
        );
    }
    match lower.as_str() {
        "<picture>" | "</picture>" | "<details>" | "</details>" | "<summary>" | "</summary>"
        | "<sub>" | "</sub>" | "<br>" | "<br/>" | "<br />" => {
            return if lower.starts_with("<br") {
                "<br>".to_owned()
            } else {
                lower
            };
        }
        _ => {}
    }
    if lower.starts_with("<source ") && lower.ends_with('>') {
        if let Some(srcset) = extract_attr(trimmed, "srcset")
            && let Some((_, local)) = rewrite_brand_asset(&srcset, base_path, asset_versions)
        {
            let media = extract_attr(trimmed, "media")
                .map(|m| format!(" media=\"{}\"", html_escape(&m)))
                .unwrap_or_default();
            return format!("<source{media} srcset=\"{}\">", html_escape(&local));
        }
        return String::new();
    }
    if lower.starts_with("<img ") && lower.ends_with('>') {
        if let Some(src) = extract_attr(trimmed, "src") {
            let alt = extract_attr(trimmed, "alt").unwrap_or_default();
            let explicit_w = extract_attr(trimmed, "width")
                .and_then(|w| w.trim().trim_end_matches("px").parse::<u32>().ok());
            return render_image_sized(
                &src,
                &alt,
                explicit_w,
                base_path,
                asset_versions,
                brand_dims,
            );
        }
        return String::new();
    }
    if let Some(safe) = sanitize_inline_hero_line(
        trimmed,
        source_dir,
        base_path,
        route_map,
        asset_versions,
        brand_dims,
    ) {
        return safe;
    }
    html_escape(raw)
}

fn sanitize_inline_hero_line(
    trimmed: &str,
    source_dir: Option<&str>,
    base_path: &str,
    route_map: &BTreeMap<String, String>,
    asset_versions: &BTreeMap<String, String>,
    brand_dims: &BTreeMap<String, (u32, u32)>,
) -> Option<String> {
    if !trimmed.contains('<') {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    while let Some(lt) = rest.find('<') {
        let before = &rest[..lt];
        if !before.is_empty() {
            out.push_str(&before.replace("&nbsp;", "\u{00a0}"));
        }
        let after_lt = &rest[lt..];
        let gt = after_lt.find('>')?;
        let tag = &after_lt[..=gt];
        let tag_lower = tag.to_ascii_lowercase();
        match tag_lower.as_str() {
            "<strong>" | "</strong>" | "<em>" | "</em>" | "<code>" | "</code>" | "</a>"
            | "<sub>" | "</sub>" => {
                out.push_str(&tag_lower);
            }
            "<br>" | "<br/>" | "<br />" => {
                out.push_str("<br>");
            }
            _ if tag_lower.starts_with("<a ") => {
                let href = extract_attr(tag, "href")?;
                let safe_href = sanitize_href(&href, source_dir, base_path, route_map);
                out.push_str(&format!("<a href=\"{}\">", html_escape(&safe_href)));
            }
            _ if tag_lower.starts_with("<img ") => {
                let src = extract_attr(tag, "src")?;
                let alt = extract_attr(tag, "alt").unwrap_or_default();
                let explicit_w = extract_attr(tag, "width")
                    .and_then(|w| w.trim().trim_end_matches("px").parse::<u32>().ok());
                out.push_str(&render_image_sized(
                    &src,
                    &alt,
                    explicit_w,
                    base_path,
                    asset_versions,
                    brand_dims,
                ));
            }
            _ => return None,
        }
        rest = &after_lt[gt + 1..];
    }
    if !rest.is_empty() {
        out.push_str(&rest.replace("&nbsp;", "\u{00a0}"));
    }
    Some(out)
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(&needle) {
        let pos = search_from + rel;
        let preceded_by_ws = pos > 0 && bytes[pos - 1].is_ascii_whitespace();
        if preceded_by_ws {
            let start = pos + needle.len();
            let rest = &tag[start..];
            let end = rest.find('"')?;
            return Some(rest[..end].to_owned());
        }
        search_from = pos + needle.len();
    }
    None
}

#[cfg(test)]
mod href_hardening_tests {
    use super::{extract_attr, sanitize_href};
    use std::collections::BTreeMap;

    #[test]
    fn extract_attr_requires_whitespace_boundary() {
        assert_eq!(
            extract_attr(
                r#"<a data-href="javascript:alert(1)" href="/docs/">x</a>"#,
                "href"
            )
            .as_deref(),
            Some("/docs/")
        );
        assert_eq!(
            extract_attr(r#"<img data-src="evil.png" alt="ok">"#, "src"),
            None
        );
    }

    #[test]
    fn sanitize_href_blocks_backslash_bidi_unknown_schemes_and_empty_http_hosts() {
        let routes = BTreeMap::new();
        for bad in [
            "//evil.example/phish",
            "/\\evil.example/phish",
            "\\\\evil.example/phish",
            "about:blank",
            "custom-scheme:payload",
            "https://",
            "http:///path",
            "java\u{200b}script:alert(1)",
            "\u{202e}javascript:alert(1)",
        ] {
            assert_eq!(sanitize_href(bad, Some("docs"), "", &routes), "#", "{bad}");
            assert_eq!(sanitize_href(bad, None, "", &routes), "#", "{bad}");
        }
        assert_eq!(
            sanitize_href("https://shulni.dev/docs/", None, "", &routes),
            "https://shulni.dev/docs/"
        );
        assert_eq!(sanitize_href("#intro", None, "", &routes), "#intro");
    }
}
