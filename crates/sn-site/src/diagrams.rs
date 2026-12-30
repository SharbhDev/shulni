use crate::markdown::html_escape;

/// Minimal inline geometric Shulni crest (flame wing blades, right-biased Trishula, upright crescent).
pub fn render_shulni_crest_svg() -> &'static str {
    r#"<svg class="hero-crest" viewBox="0 0 120 120" width="60" height="60" role="img" aria-label="Shulni geometric crest">
  <rect class="crest-tile" x="8" y="8" width="104" height="104" rx="24" fill="none" stroke-width="1.6"/>
  <path class="crest-stroke crest-wing" d="M60 66 C48 56 36 44 26 30 C32 50 44 64 56 74" fill="none" stroke-width="2.4" stroke-linecap="round" pathLength="100"/>
  <path class="crest-stroke crest-wing" d="M58 78 C46 70 36 62 30 52 C36 66 46 78 58 84" fill="none" stroke-width="2.1" stroke-linecap="round" pathLength="100"/>
  <path class="crest-stroke crest-steel" d="M70 18 L70 100" fill="none" stroke-width="2.8" stroke-linecap="round" pathLength="100"/>
  <path class="crest-stroke crest-steel" d="M70 54 C80 54 88 46 89 32 L89 24" fill="none" stroke-width="2.4" stroke-linecap="round" pathLength="100"/>
  <path class="crest-stroke crest-moon" d="M54 64 C57 76 63 82 70 82 C77 82 83 76 86 64" fill="none" stroke-width="2.4" stroke-linecap="round" pathLength="100"/>
</svg>"#
}

/// Static architectural 4-stage Shulni compiler pipeline SVG (<= 8 KiB, zero style=, rx="4").
pub fn render_compiler_pipeline_static_svg() -> &'static str {
    r#"<svg class="pipe-svg" viewBox="0 0 920 190" width="920" height="190" role="img" aria-label="Shulni four-stage compiler pipeline from source to ISO C11 and WASI 0.3">
  <path class="pipe-wire" d="M204 95 H242" fill="none"/>
  <polygon class="pipe-arrow" points="242,95 234,90 234,100"/>
  <path class="pipe-wire" d="M442 95 H480" fill="none"/>
  <polygon class="pipe-arrow" points="480,95 472,90 472,100"/>
  <path class="pipe-wire" d="M680 64 H718" fill="none"/>
  <polygon class="pipe-arrow" points="718,64 710,59 710,69"/>
  <path class="pipe-wire" d="M680 126 H718" fill="none"/>
  <polygon class="pipe-arrow" points="718,126 710,121 710,131"/>
  <g class="pipe-node">
    <rect x="12" y="38" width="192" height="114" rx="4"/>
    <text x="28" y="68" class="pipe-tag">STAGE 1</text>
    <text x="28" y="94" class="pipe-title">Source &amp; Effects</text>
    <text x="28" y="116" class="pipe-sub">Lexical arenas</text>
    <text x="28" y="134" class="pipe-sub">Explicit ! {Effects}</text>
  </g>
  <g class="pipe-node">
    <rect x="246" y="38" width="196" height="114" rx="4"/>
    <text x="262" y="68" class="pipe-tag">STAGE 2</text>
    <text x="262" y="94" class="pipe-title">Static Check &amp; IR</text>
    <text x="262" y="116" class="pipe-sub">Typed SSA graph</text>
    <text x="262" y="134" class="pipe-sub">No hidden IO or heap</text>
  </g>
  <g class="pipe-node">
    <rect x="484" y="20" width="196" height="72" rx="4"/>
    <text x="500" y="46" class="pipe-tag">BACKEND A</text>
    <text x="500" y="68" class="pipe-title">Strict ISO C11</text>
    <text x="500" y="84" class="pipe-sub">-std=c11 -Werror + ABI .h</text>
  </g>
  <g class="pipe-node">
    <rect x="484" y="102" width="196" height="72" rx="4"/>
    <text x="500" y="128" class="pipe-tag">BACKEND B</text>
    <text x="500" y="150" class="pipe-title">WASI 0.3 &amp; Leases</text>
    <text x="500" y="166" class="pipe-sub">Function-scoped patches</text>
  </g>
  <g class="pipe-node">
    <rect x="722" y="20" width="186" height="72" rx="4"/>
    <text x="738" y="46" class="pipe-tag">EDGE</text>
    <text x="738" y="68" class="pipe-title">MCUs &amp; SBCs</text>
    <text x="738" y="84" class="pipe-sub">256 KiB SRAM ceiling</text>
  </g>
  <g class="pipe-node">
    <rect x="722" y="102" width="186" height="72" rx="4"/>
    <text x="738" y="128" class="pipe-tag">AGENTS</text>
    <text x="738" y="150" class="pipe-title">Local 7B-14B</text>
    <text x="738" y="166" class="pipe-sub">Compact JSONL diags</text>
  </g>
</svg>"#
}

/// Interactive 4-stage Shulni compiler pipeline SVG (`0 B JS`, CSS `:has()` conduit spotlighting).
pub fn render_compiler_pipeline_svg() -> &'static str {
    r#"<svg class="pipe-svg" viewBox="0 0 960 270" width="960" height="270" role="img" aria-label="Shulni four-stage compiler pipeline">
  <path class="pipe-wire pw-1" d="M196 105 H254" fill="none" stroke-width="2"/>
  <path class="pipe-pkt pp-accent pw-1" pathLength="100" d="M196 105 H254" fill="none" stroke-width="3"/>
  <path class="pipe-wire pw-2" d="M466 76 H526" fill="none" stroke-width="2"/>
  <path class="pipe-pkt pp-info pw-2" pathLength="100" d="M466 76 H526" fill="none" stroke-width="3"/>
  <path class="pipe-wire pw-3" d="M466 136 C496 136 496 188 526 188" fill="none" stroke-width="2"/>
  <path class="pipe-pkt pp-warn pw-3" pathLength="100" d="M466 136 C496 136 496 188 526 188" fill="none" stroke-width="3"/>
  <path class="pipe-wire pw-4" d="M726 76 H774" fill="none" stroke-width="2"/>
  <path class="pipe-pkt pp-ok pw-4" pathLength="100" d="M726 76 H774" fill="none" stroke-width="3"/>
  <path class="pipe-wire pw-5" d="M726 188 H774" fill="none" stroke-width="2"/>
  <path class="pipe-pkt pp-accent pw-5" pathLength="100" d="M726 188 H774" fill="none" stroke-width="3"/>

  <g class="pipe-node pn-src">
    <rect x="20" y="52" width="176" height="106" rx="12"/>
    <text x="108" y="84" text-anchor="middle" class="pipe-tag">STAGE 0 · INPUT</text>
    <text x="108" y="108" text-anchor="middle" class="pipe-title">.sn Source</text>
    <text x="108" y="130" text-anchor="middle" class="pipe-sub">No lifetimes · No macros</text>
    <text x="108" y="146" text-anchor="middle" class="pipe-sub">Explicit ! {Effects}</text>
  </g>
  <g class="pipe-node pn-ir">
    <rect x="254" y="42" width="212" height="126" rx="12"/>
    <text x="360" y="72" text-anchor="middle" class="pipe-tag">STAGE 1 · TIER 0 CHECK</text>
    <text x="360" y="96" text-anchor="middle" class="pipe-title">frontend.rs + ir.rs</text>
    <text x="360" y="118" text-anchor="middle" class="pipe-sub">SN-IR-01..05 · SN-INV-01</text>
    <text x="360" y="136" text-anchor="middle" class="pipe-sub">SCC Memo · Zero SMT</text>
    <text x="360" y="154" text-anchor="middle" class="pipe-badge">p99 &lt;= 100 ms target</text>
  </g>
  <g class="pipe-node pn-c11">
    <rect x="526" y="28" width="200" height="96" rx="12"/>
    <text x="626" y="56" text-anchor="middle" class="pipe-tag">EMITTER · sn-emit-core</text>
    <text x="626" y="80" text-anchor="middle" class="pipe-title">c11.rs (ISO C11)</text>
    <text x="626" y="102" text-anchor="middle" class="pipe-sub">-std=c11 -Werror + abi/*.h</text>
  </g>
  <g class="pipe-node pn-cas">
    <rect x="526" y="140" width="200" height="96" rx="12"/>
    <text x="626" y="168" text-anchor="middle" class="pipe-tag">HARNESS · edit-CAS</text>
    <text x="626" y="192" text-anchor="middle" class="pipe-title">cas.rs (Sidecar)</text>
    <text x="626" y="214" text-anchor="middle" class="pipe-sub">@fn:k leases · JSONL errors</text>
  </g>
  <g class="pipe-node pn-tgt">
    <rect x="774" y="28" width="166" height="96" rx="12"/>
    <text x="857" y="56" text-anchor="middle" class="pipe-tag">MISERY FLOOR</text>
    <text x="857" y="80" text-anchor="middle" class="pipe-title">SBC &amp; RP2350</text>
    <text x="857" y="102" text-anchor="middle" class="pipe-sub">32 MiB · 256 KiB SRAM</text>
  </g>
  <g class="pipe-node pn-agent">
    <rect x="774" y="140" width="166" height="96" rx="12"/>
    <text x="857" y="168" text-anchor="middle" class="pipe-tag">LOCAL MODELS</text>
    <text x="857" y="192" text-anchor="middle" class="pipe-title">7B-14B Agents</text>
    <text x="857" y="214" text-anchor="middle" class="pipe-sub">Hash-free · K &lt;= 4</text>
  </g>
</svg>"#
}

pub const MAX_MERMAID_NODES: usize = 250;
pub const MAX_MERMAID_EDGES: usize = 1_024;
pub const MAX_MERMAID_BYTES: usize = 32 * 1024;
pub const MAX_MERMAID_SUBGRAPHS: usize = 64;
const MAX_MERMAID_SUBGRAPH_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

pub fn rects_overlap(a: LayoutRect, b: LayoutRect) -> bool {
    a.x < b.x.saturating_add(b.w)
        && a.x.saturating_add(a.w) > b.x
        && a.y < b.y.saturating_add(b.h)
        && a.y.saturating_add(a.h) > b.y
}

pub fn sanitize_mermaid_block(raw: &str) -> Option<String> {
    if raw.len() > MAX_MERMAID_BYTES {
        return None;
    }
    let mut kept = Vec::new();
    for line in raw.lines() {
        if line
            .chars()
            .any(|c| (c.is_control() && c != '\t') || crate::is_bidi_or_invisible(c))
        {
            continue;
        }
        let trimmed = line.trim();
        let blocked = is_dangerous_mermaid_segment(trimmed)
            || trimmed
                .split(';')
                .any(|seg| is_dangerous_mermaid_segment(seg.trim()));
        if blocked {
            continue;
        }
        kept.push(line);
    }
    Some(kept.join("\n"))
}

fn is_dangerous_mermaid_segment(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    let stripped_arrows = segment
        .replace(".->", "")
        .replace("-.->", "")
        .replace("-->", "")
        .replace("==>", "")
        .replace("->", "");
    lower == "click"
        || lower.starts_with("click ")
        || lower.starts_with("click\t")
        || lower.starts_with("%%{")
        || lower.contains("href")
        || lower.contains("javascript:")
        || lower.contains("vbscript:")
        || lower.contains("data:")
        || lower.contains("url(")
        || lower.contains("callback")
        || lower.contains("&#")
        || ((lower.starts_with("classdef")
            || lower.starts_with("style")
            || lower.starts_with("linkstyle"))
            && (lower.contains("http") || lower.contains("url(")))
        || segment.contains('<')
        || stripped_arrows.contains('>')
}

#[derive(Debug, Clone)]
struct FlowEdge {
    from: usize,
    to: usize,
    dashed: bool,
    cycle: bool,
}

#[derive(Debug, Clone)]
struct FlowSubgraph {
    label: String,
    members: Vec<usize>,
}

/// Pure-Rust Sugiyama layered DAG compiler for Mermaid flowcharts.
/// Supports dotted labeled edges `A -. "label" .-> B` (used in `design/shulni.md`).
pub fn compile_mermaid_layout(src: &str) -> Option<(Vec<LayoutRect>, String)> {
    let clean = sanitize_mermaid_block(src)?;
    let mut lines = clean
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));
    let header = lines.next()?;
    let h_upper = header.to_ascii_uppercase();
    let is_lr = if h_upper.starts_with("FLOWCHART LR")
        || h_upper.starts_with("FLOWCHART RL")
        || h_upper.starts_with("GRAPH LR")
        || h_upper.starts_with("GRAPH RL")
    {
        true
    } else if h_upper.starts_with("FLOWCHART TD")
        || h_upper.starts_with("FLOWCHART TB")
        || h_upper.starts_with("GRAPH TD")
        || h_upper.starts_with("GRAPH TB")
    {
        false
    } else {
        return None;
    };

    let mut nodes: Vec<(String, String)> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut subgraphs: Vec<FlowSubgraph> = Vec::new();
    let mut sg_stack: Vec<usize> = Vec::new();

    for line in lines {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("classdef ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("class ")
            || lower.starts_with("direction ")
        {
            continue;
        }
        if lower.starts_with("subgraph ") {
            if subgraphs.len() >= MAX_MERMAID_SUBGRAPHS
                || sg_stack.len() >= MAX_MERMAID_SUBGRAPH_DEPTH
            {
                return None;
            }
            let rest = line[9..].trim();
            let (_id, lbl) = parse_node_token(rest);
            let idx = subgraphs.len();
            subgraphs.push(FlowSubgraph {
                label: lbl,
                members: Vec::new(),
            });
            sg_stack.push(idx);
            continue;
        }
        if lower == "end" {
            sg_stack.pop();
            continue;
        }

        let segments = split_edge_segments(line);
        if segments.len() == 1 {
            for part in split_fanout(segments[0].1) {
                let _ = upsert_node_tracked(&mut nodes, part, &mut subgraphs, &sg_stack);
            }
            continue;
        }

        let mut prev_group: Vec<usize> = Vec::new();
        for (i, (dashed, raw_part)) in segments.iter().enumerate() {
            let cleaned = strip_edge_label(raw_part);
            let mut cur_group = Vec::new();
            for part in split_fanout(cleaned) {
                if let Some(id) = upsert_node_tracked(&mut nodes, part, &mut subgraphs, &sg_stack) {
                    cur_group.push(id);
                }
            }
            if i > 0 {
                for &from in &prev_group {
                    for &to in &cur_group {
                        if edges.len() >= MAX_MERMAID_EDGES {
                            return None;
                        }
                        edges.push(FlowEdge {
                            from,
                            to,
                            dashed: *dashed,
                            cycle: false,
                        });
                    }
                }
            }
            prev_group = cur_group;
        }
    }

    let n = nodes.len();
    if n == 0 || n > MAX_MERMAID_NODES {
        return None;
    }

    let mut layer = vec![0usize; n];
    let max_iters = n.clamp(1, MAX_MERMAID_NODES);
    for _ in 0..max_iters {
        let mut changed = false;
        for e in &edges {
            let cand = layer[e.from] + 1;
            if cand > layer[e.to] && cand <= max_iters {
                layer[e.to] = cand;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for e in &mut edges {
        if layer[e.to] <= layer[e.from] {
            e.cycle = true;
        }
    }
    let max_layer = layer.iter().copied().max().unwrap_or(0);
    let mut by_layer: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (idx, &l) in layer.iter().enumerate() {
        by_layer[l].push(idx);
    }
    by_layer.retain(|g| !g.is_empty());

    let gap_x = 34usize;
    let gap_y = 42usize;
    let pad = 28usize;
    let max_line_chars = if is_lr { 26 } else { 32 };
    let wrapped_labels: Vec<Vec<String>> = nodes
        .iter()
        .map(|(_, lbl)| wrap_node_label(lbl, max_line_chars, 4))
        .collect();
    let heights: Vec<usize> = wrapped_labels
        .iter()
        .map(|lines| (24 + lines.len() * 16).max(44))
        .collect();
    let max_w = if is_lr { 300 } else { 340 };
    let widths: Vec<usize> = wrapped_labels
        .iter()
        .map(|lines| {
            let longest = lines.iter().map(|s| s.chars().count()).max().unwrap_or(0);
            (longest * 8 + 32).clamp(112, max_w)
        })
        .collect();

    let mut rects = vec![
        LayoutRect {
            x: 0,
            y: 0,
            w: 120,
            h: 44,
        };
        n
    ];

    let (svg_w, svg_h) = if is_lr {
        let mut x = pad;
        let mut max_h = 0usize;
        for row in &by_layer {
            let col_w = row.iter().map(|&id| widths[id]).max().unwrap_or(120);
            let mut y = pad;
            for &id in row {
                rects[id] = LayoutRect {
                    x,
                    y,
                    w: widths[id],
                    h: heights[id],
                };
                y += heights[id] + gap_y;
            }
            if y > max_h {
                max_h = y;
            }
            x += col_w + gap_x + 18;
        }
        (x + pad, max_h + pad)
    } else {
        let mut y = pad;
        let mut max_w = 0usize;
        for row in &by_layer {
            let row_h = row.iter().map(|&id| heights[id]).max().unwrap_or(44);
            let mut x = pad;
            for &id in row {
                let ny = y + (row_h - heights[id]) / 2;
                rects[id] = LayoutRect {
                    x,
                    y: ny,
                    w: widths[id],
                    h: heights[id],
                };
                x += widths[id] + gap_x;
            }
            if x > max_w {
                max_w = x;
            }
            y += row_h + gap_y + 14;
        }
        (max_w + pad, y + pad)
    };

    let svg_cls = if svg_w > 780 {
        "mmd-svg mmd-svg--scroll"
    } else {
        "mmd-svg"
    };
    let mut svg = format!(
        "<svg class=\"{svg_cls}\" viewBox=\"0 0 {svg_w} {svg_h}\" width=\"{svg_w}\" height=\"{svg_h}\" role=\"img\" aria-label=\"Architecture flowchart\">\n"
    );
    for sg in &subgraphs {
        if sg.members.is_empty() {
            continue;
        }
        let min_x = sg.members.iter().map(|&m| rects[m].x).min().unwrap_or(0);
        let min_y = sg.members.iter().map(|&m| rects[m].y).min().unwrap_or(0);
        let max_x = sg
            .members
            .iter()
            .map(|&m| rects[m].x + rects[m].w)
            .max()
            .unwrap_or(0);
        let max_y = sg
            .members
            .iter()
            .map(|&m| rects[m].y + rects[m].h)
            .max()
            .unwrap_or(0);
        let gx = min_x.saturating_sub(14);
        let gy = min_y.saturating_sub(24);
        let gw = max_x.saturating_sub(gx) + 14;
        let gh = max_y.saturating_sub(gy) + 14;
        svg.push_str(&format!(
            "  <g class=\"mmd-group\"><rect x=\"{gx}\" y=\"{gy}\" width=\"{gw}\" height=\"{gh}\" rx=\"10\"/><text x=\"{}\" y=\"{}\">{}</text></g>\n",
            gx + 10,
            gy + 14,
            html_escape(&truncate_label(&sg.label, 52))
        ));
    }
    for e in &edges {
        let a = rects[e.from];
        let b = rects[e.to];
        let cls = if e.dashed || e.cycle {
            "mmd-edge mmd-edge--dashed"
        } else {
            "mmd-edge"
        };
        let acls = if e.dashed || e.cycle {
            "mmd-arrow mmd-arrow--dashed"
        } else {
            "mmd-arrow"
        };
        if is_lr {
            let x1 = a.x + a.w;
            let y1 = a.y + a.h / 2;
            let x2 = b.x;
            let y2 = b.y + b.h / 2;
            let mx = (x1 + x2) / 2;
            svg.push_str(&format!(
                "  <path class=\"{cls}\" d=\"M{x1} {y1} C{mx} {y1} {mx} {y2} {x2} {y2}\"/>\n\
  <polygon class=\"{acls}\" points=\"{x2},{y2} {},{} {},{}\"/>\n",
                x2.saturating_sub(7),
                y2.saturating_sub(4),
                x2.saturating_sub(7),
                y2 + 4
            ));
        } else {
            let x1 = a.x + a.w / 2;
            let y1 = a.y + a.h;
            let x2 = b.x + b.w / 2;
            let y2 = b.y;
            let my = (y1 + y2) / 2;
            svg.push_str(&format!(
                "  <path class=\"{cls}\" d=\"M{x1} {y1} C{x1} {my} {x2} {my} {x2} {y2}\"/>\n\
  <polygon class=\"{acls}\" points=\"{x2},{y2} {},{} {},{}\"/>\n",
                x2.saturating_sub(4),
                y2.saturating_sub(7),
                x2 + 4,
                y2.saturating_sub(7)
            ));
        }
    }
    for (idx, lines) in wrapped_labels.iter().enumerate() {
        let r = rects[idx];
        let cx = r.x + r.w / 2;
        let text_svg = if lines.len() <= 1 {
            let line = lines.first().map(String::as_str).unwrap_or("");
            format!(
                "<text x=\"{cx}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
                r.y + r.h / 2 + 4,
                html_escape(line)
            )
        } else {
            let line_h = 15usize;
            let total_text_h = (lines.len() - 1) * line_h;
            let first_y = r.y + (r.h.saturating_sub(total_text_h)) / 2 + 4;
            let mut tspans = String::new();
            for (li, line) in lines.iter().enumerate() {
                let dy = if li == 0 { 0 } else { line_h };
                tspans.push_str(&format!(
                    "<tspan x=\"{cx}\" dy=\"{dy}\">{}</tspan>",
                    html_escape(line)
                ));
            }
            format!("<text x=\"{cx}\" y=\"{first_y}\" text-anchor=\"middle\">{tspans}</text>")
        };
        svg.push_str(&format!(
            "  <g class=\"mmd-node\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\"/>{text_svg}</g>\n",
            r.x, r.y, r.w, r.h,
        ));
    }
    svg.push_str("</svg>\n");
    Some((rects, svg))
}

pub fn render_mermaid_flowchart_svg(src: &str) -> Option<String> {
    compile_mermaid_layout(src).map(|(_, svg)| svg)
}

fn split_edge_segments(line: &str) -> Vec<(bool, &str)> {
    let mut parts: Vec<(bool, &str)> = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut next_dashed = false;
    let mut in_quote = false;
    let bytes = line.as_bytes();

    while i < bytes.len() {
        let ch = line[i..].chars().next().unwrap_or('\0');
        if ch == '"' {
            in_quote = !in_quote;
            i += 1;
            continue;
        }
        if !in_quote {
            // Dotted labeled edge: `-. "label" .->` or `-. label .->`
            if line[i..].starts_with("-.")
                && !line[i..].starts_with("-.->")
                && let Some(end_rel) = line[i + 2..].find(".->")
            {
                let lhs = line[start..i].trim();
                if !lhs.is_empty() {
                    parts.push((next_dashed, lhs));
                }
                next_dashed = true;
                i += 2 + end_rel + 3;
                start = i;
                continue;
            }
            let mut matched = false;
            for (tok, dashed) in [
                ("-.->", true),
                ("==>", false),
                ("-->", false),
                ("---", false),
            ] {
                if line[i..].starts_with(tok) {
                    let lhs = line[start..i].trim();
                    if !lhs.is_empty() {
                        parts.push((next_dashed, lhs));
                    }
                    next_dashed = dashed;
                    i += tok.len();
                    start = i;
                    matched = true;
                    break;
                }
            }
            if matched {
                continue;
            }
        }
        i += ch.len_utf8();
    }
    let tail = line[start..].trim();
    if !tail.is_empty() {
        parts.push((next_dashed, tail));
    }
    parts
}

fn split_fanout(seg: &str) -> Vec<&str> {
    seg.split('&')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn strip_edge_label(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('|')
        && let Some(end) = rest.find('|')
    {
        return rest[end + 1..].trim();
    }
    trimmed
}

fn parse_node_token(raw: &str) -> (String, String) {
    let t = raw.trim();
    for (open, close) in [('[', ']'), ('(', ')'), ('{', '}')] {
        if let Some(pos) = t.find(open) {
            let id = t[..pos].trim();
            let rest = &t[pos + 1..];
            let lbl = rest
                .rsplit_once(close)
                .map_or(rest, |(l, _)| l)
                .trim()
                .trim_matches('"');
            return (id.to_owned(), lbl.to_owned());
        }
    }
    let clean = t.trim_matches('"');
    (clean.to_owned(), clean.to_owned())
}

fn upsert_node_tracked(
    nodes: &mut Vec<(String, String)>,
    token: &str,
    subgraphs: &mut [FlowSubgraph],
    sg_stack: &[usize],
) -> Option<usize> {
    let (id, lbl) = parse_node_token(token);
    if id.is_empty() {
        return None;
    }
    let idx = if let Some(existing) = nodes.iter().position(|(k, _)| k == &id) {
        if lbl != id && nodes[existing].1 == nodes[existing].0 {
            nodes[existing].1 = lbl;
        }
        existing
    } else {
        if nodes.len() >= MAX_MERMAID_NODES {
            return None;
        }
        let idx = nodes.len();
        nodes.push((id, lbl));
        idx
    };
    if let Some(&sg_idx) = sg_stack.last()
        && let Some(sg) = subgraphs.get_mut(sg_idx)
        && !sg.members.contains(&idx)
    {
        sg.members.push(idx);
    }
    Some(idx)
}

fn wrap_node_label(s: &str, max_line_chars: usize, max_lines: usize) -> Vec<String> {
    if max_line_chars == 0 || max_lines == 0 {
        return vec![String::new()];
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut wi = 0usize;
    while wi < words.len() {
        let word = words[wi];
        if lines.len() + 1 == max_lines {
            let mut rest = String::new();
            if !current.is_empty() {
                rest.push_str(&current);
                rest.push(' ');
            }
            rest.push_str(&words[wi..].join(" "));
            lines.push(truncate_label(&rest, max_line_chars));
            return lines;
        }
        let word_len = word.chars().count();
        if current.is_empty() {
            if word_len <= max_line_chars {
                current.push_str(word);
                wi += 1;
            } else {
                let mut chars = word.chars();
                let chunk: String = chars.by_ref().take(max_line_chars).collect();
                let rem: String = chars.collect();
                lines.push(chunk);
                if rem.is_empty() {
                    wi += 1;
                } else {
                    let mut rest_words = vec![rem.as_str()];
                    rest_words.extend_from_slice(&words[wi + 1..]);
                    let mut next = wrap_node_label(
                        &rest_words.join(" "),
                        max_line_chars,
                        max_lines.saturating_sub(lines.len()),
                    );
                    lines.append(&mut next);
                    return lines;
                }
            }
        } else if current.chars().count() + 1 + word_len <= max_line_chars {
            current.push(' ');
            current.push_str(word);
            wi += 1;
        } else {
            lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod bidi_control_tests {
    use super::{compile_mermaid_layout, sanitize_mermaid_block};

    #[test]
    fn cyclic_lr_compacts_empty_layers_to_pad() {
        let src = "flowchart LR\nA[Start] --> B[Middle]\nB --> C[End]\nC --> A\n";
        let Some((rects, _svg)) = compile_mermaid_layout(src) else {
            panic!("should compile cyclic LR flowchart");
        };
        let min_x = rects.iter().map(|r| r.x).min().unwrap_or(usize::MAX);
        assert_eq!(
            min_x, 28,
            "leftmost node must sit at pad=28 with no empty columns"
        );
    }

    #[test]
    fn sanitize_mermaid_block_strips_bidi_bom_and_c1_control_lines() {
        let input = "flowchart TD\nA[Safe] --> B[Ok]\nC[\u{202e}spoof] --> D\nE[\u{0085}c1] --> F\n\u{feff}G --> H\ncli\u{200b}ck A \"java\u{200b}script:alert(1)\"\nZ[\u{E0001}tag] --> Y";
        let out = sanitize_mermaid_block(input).unwrap_or_default();
        assert!(out.contains("A[Safe] --> B[Ok]"));
        assert!(!out.contains("spoof"));
        assert!(!out.contains("c1"));
        assert!(!out.contains("G --> H"));
        assert!(!out.contains("script"));
        assert!(!out.contains("tag"));
    }

    #[test]
    fn multibyte_utf8_labels_do_not_panic_and_fanout_edges_are_capped() {
        let utf8_src = "flowchart LR\nA[Stage · Alpha — C11] --> B[Target → WASM]\n";
        let Some((rects, svg)) = compile_mermaid_layout(utf8_src) else {
            panic!("multi-byte UTF-8 flowchart must compile cleanly");
        };
        assert_eq!(rects.len(), 2);
        assert!(svg.contains("Alpha"));

        let lhs = (0..40)
            .map(|i| format!("L{i}"))
            .collect::<Vec<_>>()
            .join(" & ");
        let rhs = (0..40)
            .map(|i| format!("R{i}"))
            .collect::<Vec<_>>()
            .join(" & ");
        let huge = format!("flowchart TD\n{lhs} --> {rhs}\n");
        assert!(
            compile_mermaid_layout(&huge).is_none(),
            "quadratic fanout exceeding MAX_MERMAID_EDGES must be rejected"
        );
    }

    #[test]
    fn sanitize_strips_interlinear_annotations_and_layout_caps_subgraphs() {
        for ch in ['\u{FFF9}', '\u{FFFA}', '\u{FFFB}'] {
            let src = format!("flowchart TD\nA --> B\nX[{ch}bad] --> Y\n");
            let out = sanitize_mermaid_block(&src).unwrap_or_default();
            assert!(out.contains("A --> B"));
            assert!(!out.contains("bad"));
        }

        let mut deep = String::from("flowchart TD\n");
        for i in 0..=super::MAX_MERMAID_SUBGRAPH_DEPTH {
            deep.push_str(&format!("subgraph G{i}\n"));
        }
        deep.push_str("A --> B\n");
        for _ in 0..=super::MAX_MERMAID_SUBGRAPH_DEPTH {
            deep.push_str("end\n");
        }
        assert!(compile_mermaid_layout(&deep).is_none());

        let mut many = String::from("flowchart TD\n");
        for i in 0..=super::MAX_MERMAID_SUBGRAPHS {
            many.push_str(&format!("subgraph S{i}\nA --> B\nend\n"));
        }
        assert!(compile_mermaid_layout(&many).is_none());
    }
}
