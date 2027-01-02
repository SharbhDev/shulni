//! Declarative engineering narratives and verified references for all 51 Shulni games.

use crate::error::SiteError;
use crate::markdown::html_escape;
use std::collections::BTreeSet;
use std::path::Path;

const MAX_CATALOG_BYTES: u64 = 4 * 1024 * 1024;
const GITHUB_BLOB_BASE: &str = "https://github.com/Tantrh/shulni/blob/main/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Flagship,
    Arcade,
}

#[derive(Debug, Clone, Copy)]
pub struct GameNarrativeRecord {
    pub slug: &'static str,
    pub kind: GameKind,
    pub domain_title: &'static str,
    pub subsystem: &'static str,
    pub summary: &'static str,
    pub principle_id: &'static str,
    pub principle_ref: &'static str,
    pub spec_ref: &'static str,
    pub adr_ref: &'static str,
    pub crate_anchor: &'static str,
    pub research_domain: &'static str,
    pub paper_url: &'static str,
    pub paper_label: &'static str,
    pub mechanic_map: [(&'static str, &'static str); 3],
    pub studio_cta_href: &'static str,
    pub studio_cta_label: &'static str,
    pub cli_proof_cmd: &'static str,
}

macro_rules! rec {
    (
        $slug:literal, $kind:ident, $title:literal, $sub:literal, $sum:literal,
        $pid:literal, $pref:literal, $sref:literal, $aref:literal, $canchor:literal,
        $rdom:literal, $url:literal, $plbl:literal,
        [($m1:literal, $i1:literal), ($m2:literal, $i2:literal), ($m3:literal, $i3:literal)],
        $chref:literal, $clbl:literal, $cmd:literal $(,)?
    ) => {
        GameNarrativeRecord {
            slug: $slug,
            kind: GameKind::$kind,
            domain_title: $title,
            subsystem: $sub,
            summary: $sum,
            principle_id: $pid,
            principle_ref: $pref,
            spec_ref: $sref,
            adr_ref: $aref,
            crate_anchor: $canchor,
            research_domain: $rdom,
            paper_url: $url,
            paper_label: $plbl,
            mechanic_map: [($m1, $i1), ($m2, $i2), ($m3, $i3)],
            studio_cta_href: $chref,
            studio_cta_label: $clbl,
            cli_proof_cmd: $cmd,
        }
    };
}

mod early;
mod recent;

pub const EXPECTED_FLAGSHIP_COUNT: usize = 52;
pub const EXPECTED_ARCADE_COUNT: usize = 6;

pub const ARCADE_NARRATIVES: &[GameNarrativeRecord] = &[
    rec!(
        "effects",
        Arcade,
        "Algebraic Effect Gate",
        "Effects and Dispatch",
        "Models row-polymorphic effect checks across pure and capability-bearing functions.",
        "SN-P09",
        "principles/effects.md",
        "specs/sn.md",
        "adr/0003-effects-dispatch.md",
        "crates/srx-sn/src/lib.rs",
        "effects",
        "https://doi.org/10.4204/EPTCS.153.8",
        "Koka Row Effects (2014)",
        [
            ("Deny action", "Reject undeclared effect leak"),
            ("Allow action", "Pass declared row set"),
            ("Cap action", "Bound single-shot handler")
        ],
        "/learn/studio/",
        "Test effect rows in Compiler Studio",
        "cargo xtask learn start 01-effect-leak"
    ),
    rec!(
        "arena",
        Arcade,
        "Three-Stratum Arena Floor",
        "Memory and Regions",
        "Models static arena ceilings that eliminate heap allocation on constrained targets.",
        "SN-P08",
        "principles/regions.md",
        "specs/memory.md",
        "adr/0002-memory-model.md",
        "crates/sn-base/src/lib.rs",
        "memory",
        "https://doi.org/10.1006/inco.1996.2613",
        "Tofte & Talpin (1997)",
        [
            ("Frame seal", "Reclaim region at scope exit"),
            ("SRAM gauge", "Hold usage under 256 KiB"),
            ("Heap ban", "Deny unbounded dynamic alloc")
        ],
        "/learn/studio/",
        "Inspect arenas in Compiler Studio",
        "cargo xtask learn start 04-arena-budget"
    ),
    rec!(
        "secrets",
        Arcade,
        "Secret Opacity Vault",
        "Security and Secrecy",
        "Models compile-time taint rules that block secret branches and timing leaks.",
        "SN-P02",
        "principles/secrecy.md",
        "specs/sn.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-verify/src/lib.rs",
        "security",
        "https://doi.org/10.1145/362375.362389",
        "Lampson (1973)",
        [
            ("ct_eq gate", "Require constant-time compare"),
            ("Leaf ban", "Reject secret branch in C11"),
            ("Zeroize drop", "Clear secret bytes on exit")
        ],
        "/learn/studio/",
        "Audit secrecy in Compiler Studio",
        "cargo xtask learn start 02-secret-opacity"
    ),
    rec!(
        "cas",
        Arcade,
        "Hash-Free Edit-CAS Lease",
        "Agentic Workflows",
        "Models epoch-checked function leases that prevent stale automated code edits.",
        "SN-P11",
        "principles/agentic.md",
        "specs/sn.md",
        "adr/0006-airgap-proximity.md",
        "crates/sn-lsp/src/lib.rs",
        "agents",
        "https://arxiv.org/abs/2510.12487",
        "Diff-XYZ (2025)",
        [
            ("Epoch check", "Reject stale digest with exit 2"),
            ("Scrub pass", "Remove leaked source markers"),
            ("Sorted hash", "Canonicalize effect signatures")
        ],
        "/learn/studio/",
        "Preview CAS edits in Compiler Studio",
        "cargo xtask learn start 05-edit-cas-lease"
    ),
    rec!(
        "ffi",
        Arcade,
        "Strict ISO C11 Seam",
        "ABI and Codegen",
        "Models pedantic C11 emission checks that block undefined behavior across ABI seams.",
        "SN-P10",
        "principles/seams.md",
        "specs/abi.md",
        "adr/0001-stage1-c11.md",
        "crates/srx-sn/src/lib.rs",
        "verification",
        "https://doi.org/10.1145/1538788.1538814",
        "CompCert (2009)",
        [
            ("Pedantic gate", "Pass -std=c11 -Werror"),
            ("Overflow ban", "Reject signed wraparound"),
            ("Golden header", "Match emitted ABI declarations")
        ],
        "/learn/studio/",
        "Emit C11 in Compiler Studio",
        "cargo xtask learn start 11-c11-ident-guard"
    ),
    rec!(
        "pqc",
        Arcade,
        "Post-Quantum Boundary Gate",
        "Security and Cryptography",
        "Models fail-closed validation rules for Ed25519 and hybrid post-quantum keys.",
        "SN-P03",
        "principles/authority.md",
        "specs/abi.md",
        "adr/0005-trinity-authority.md",
        "crates/sn-bridge/src/lib.rs",
        "security",
        "https://doi.org/10.1109/PROC.1975.9939",
        "Saltzer & Schroeder (1975)",
        [
            ("Torsion reject", "Block degenerate curve points"),
            ("Profile lock", "Enforce hybrid key policy"),
            ("Entropy gate", "Require verified CSPRNG source")
        ],
        "/learn/studio/",
        "Inspect key gates in Compiler Studio",
        "cargo xtask learn start 12-pqc-torsion-reject"
    ),
];

pub fn all_narratives() -> impl Iterator<Item = &'static GameNarrativeRecord> {
    ARCADE_NARRATIVES
        .iter()
        .chain(early::FLAGSHIP_EARLY.iter())
        .chain(recent::FLAGSHIP_RECENT.iter())
}

pub fn find_game_narrative(slug: &str) -> Option<&'static GameNarrativeRecord> {
    all_narratives().find(|r| r.slug == slug)
}

fn doc_route(md_rel_path: &str) -> String {
    let stem = md_rel_path.strip_suffix(".md").unwrap_or(md_rel_path);
    format!("/docs/{stem}/")
}

pub fn render_game_brief(rec: &GameNarrativeRecord, href: &dyn Fn(&str) -> String) -> String {
    let mut rows = String::new();
    for (mech, inv) in rec.mechanic_map {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td></tr>",
            html_escape(mech),
            html_escape(inv)
        ));
    }
    let principle_href = href(&doc_route(rec.principle_ref));
    let spec_href = href(&doc_route(rec.spec_ref));
    let adr_href = href(&doc_route(rec.adr_ref));
    let research_href = href(&format!("/docs/research/{}/", rec.research_domain));
    let crate_url = format!("{GITHUB_BLOB_BASE}{}", rec.crate_anchor);
    let cta_href = href(rec.studio_cta_href);
    format!(
        "<aside class=\"card game-brief\" aria-label=\"Engineering Brief\">\n\
<div class=\"eyebrow\">ENGINEERING BRIEF &middot; {}</div>\n\
<p><span class=\"status-pill status-pill--info\">Interactive Concept Trainer &middot; Not a Runtime Benchmark</span></p>\n\
<h2>{}</h2>\n\
<p>{}</p>\n\
<div class=\"table-scroll\"><table><thead><tr><th>Game Mechanic</th><th>Shulni Invariant</th></tr></thead><tbody>{rows}</tbody></table></div>\n\
<p class=\"muted\">Verified references: \
<a href=\"{}\">{}</a> &middot; \
<a href=\"{}\"><code>{}</code></a> &middot; \
<a href=\"{}\"><code>{}</code></a> &middot; \
<a href=\"{}\">Research: {}</a> &middot; \
<a href=\"{}\" rel=\"noopener noreferrer\">{}</a> &middot; \
<a href=\"{}\" rel=\"noopener noreferrer\"><code>{}</code></a>.</p>\n\
<div class=\"btn-row\"><a class=\"btn\" href=\"{}\">{}</a><span class=\"muted\">CLI check: <code>{}</code></span></div>\n\
</aside>\n",
        html_escape(rec.subsystem),
        html_escape(rec.domain_title),
        html_escape(rec.summary),
        html_escape(&principle_href),
        html_escape(rec.principle_id),
        html_escape(&spec_href),
        html_escape(rec.spec_ref),
        html_escape(&adr_href),
        html_escape(rec.adr_ref),
        html_escape(&research_href),
        html_escape(rec.research_domain),
        html_escape(rec.paper_url),
        html_escape(rec.paper_label),
        html_escape(&crate_url),
        html_escape(rec.crate_anchor),
        html_escape(&cta_href),
        html_escape(rec.studio_cta_label),
        html_escape(rec.cli_proof_cmd),
    )
}

pub fn validate_game_narratives(repo_root: &Path) -> Result<(), SiteError> {
    let catalog_path = repo_root.join("research/catalog.yaml");
    let catalog_bytes = crate::read_regular_capped(&catalog_path, MAX_CATALOG_BYTES)?;
    let catalog_lower = String::from_utf8(catalog_bytes)
        .map_err(|e| {
            SiteError::InvalidManifest(format!("research/catalog.yaml is not UTF-8: {e}"))
        })?
        .to_ascii_lowercase();

    let mut seen_slugs = BTreeSet::new();
    let mut flagship_count = 0usize;
    let mut arcade_count = 0usize;
    for rec in all_narratives() {
        if rec.slug.is_empty() || !seen_slugs.insert(rec.slug) {
            return Err(SiteError::InvalidManifest(format!(
                "Duplicate or empty game narrative slug '{}'.",
                rec.slug
            )));
        }
        match rec.kind {
            GameKind::Flagship => flagship_count += 1,
            GameKind::Arcade => arcade_count += 1,
        }
        if rec.domain_title.trim().is_empty()
            || rec.subsystem.trim().is_empty()
            || rec.summary.trim().is_empty()
            || rec.principle_id.trim().is_empty()
            || rec.paper_label.trim().is_empty()
            || rec.studio_cta_label.trim().is_empty()
            || rec.cli_proof_cmd.trim().is_empty()
        {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' contains an empty required field.",
                rec.slug
            )));
        }
        if !rec.studio_cta_href.starts_with('/') || !rec.studio_cta_href.ends_with('/') {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' studio_cta_href '{}' must start and end with '/'.",
                rec.slug, rec.studio_cta_href
            )));
        }
        for rel in [
            rec.principle_ref,
            rec.spec_ref,
            rec.adr_ref,
            rec.crate_anchor,
        ] {
            if !repo_root.join(rel).is_file() {
                return Err(SiteError::InvalidManifest(format!(
                    "Game narrative '{}' references missing file '{rel}'.",
                    rec.slug
                )));
            }
        }
        let research_rel = format!("research/{}.md", rec.research_domain);
        if !repo_root.join(&research_rel).is_file() {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' references missing research domain '{research_rel}'.",
                rec.slug
            )));
        }
        let url_lower = rec.paper_url.to_ascii_lowercase();
        let valid_scheme = url_lower.starts_with("https://doi.org/")
            || url_lower.starts_with("https://arxiv.org/abs/");
        if !valid_scheme || !catalog_lower.contains(&url_lower) {
            return Err(SiteError::InvalidManifest(format!(
                "Game narrative '{}' paper_url '{}' is invalid or absent from research/catalog.yaml.",
                rec.slug, rec.paper_url
            )));
        }
    }

    if flagship_count != EXPECTED_FLAGSHIP_COUNT || arcade_count != EXPECTED_ARCADE_COUNT {
        return Err(SiteError::InvalidManifest(format!(
            "Expected {EXPECTED_FLAGSHIP_COUNT} flagship and {EXPECTED_ARCADE_COUNT} arcade narratives, found {flagship_count} and {arcade_count}."
        )));
    }
    for slug in crate::verify::flagship_slugs() {
        if find_game_narrative(slug).is_none_or(|r| r.kind != GameKind::Flagship) {
            return Err(SiteError::InvalidManifest(format!(
                "Flagship route '{slug}' is missing a GameKind::Flagship narrative record."
            )));
        }
    }
    for slug in crate::verify::arcade_slugs() {
        if find_game_narrative(slug).is_none_or(|r| r.kind != GameKind::Arcade) {
            return Err(SiteError::InvalidManifest(format!(
                "Arcade route '{slug}' is missing a GameKind::Arcade narrative record."
            )));
        }
    }
    Ok(())
}

/// Renders the zero-JS flagship concept-trainer hub grouped by engineering track.
pub fn render_flagship_track_hub(href: &dyn Fn(&str) -> String) -> String {
    let flagships: Vec<&'static GameNarrativeRecord> = all_narratives()
        .filter(|r| r.kind == GameKind::Flagship)
        .collect();
    let mut tracks: Vec<&'static str> = Vec::new();
    for rec in &flagships {
        if !tracks.contains(&rec.subsystem) {
            tracks.push(rec.subsystem);
        }
    }
    tracks.sort_unstable();

    let mut sections = String::new();
    for track in tracks {
        let mut buttons = String::new();
        for rec in flagships.iter().filter(|r| r.subsystem == track) {
            if !buttons.is_empty() {
                buttons.push(' ');
            }
            let path = format!("/learn/{}/", rec.slug);
            buttons.push_str(&format!(
                "<a class=\"btn btn-primary\" href=\"{}\">{}</a>",
                html_escape(&href(&path)),
                html_escape(rec.domain_title),
            ));
        }
        if !buttons.is_empty() {
            sections.push_str(&format!(
                "<h3>{}</h3>\n<p class=\"btn-row\">{buttons}</p>\n",
                html_escape(track),
            ));
        }
    }

    format!(
        "<section class=\"section\" aria-label=\"3D Concept Trainers by Engineering Track\">\n\
<h2>3D Concept Trainers by Engineering Track ({} Flagship Labs)</h2>\n\
<p class=\"muted\">Each WebGL2 concept trainer runs inside a route-scoped CSP airlock with an Engineering Brief linking to Shulni specs, ADRs, principles, crates, and research papers.</p>\n\
{sections}\
</section>\n",
        flagships.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from("../.."))
    }

    #[test]
    fn all_51_game_narratives_resolve_against_repo() -> Result<(), SiteError> {
        validate_game_narratives(&repo_root())
    }

    #[test]
    fn render_game_brief_escapes_and_emits_required_elements() -> Result<(), String> {
        for slug in ["forge", "slagchef", "effects"] {
            let rec = find_game_narrative(slug)
                .ok_or_else(|| format!("missing narrative for '{slug}'"))?;
            let html = render_game_brief(rec, &|p| format!("/shulni{p}"));
            assert!(html.contains("class=\"card game-brief\""));
            assert!(html.contains("Interactive Concept Trainer"));
            assert!(html.contains("Not a Runtime Benchmark"));
            for (mech, inv) in rec.mechanic_map {
                assert!(html.contains(mech));
                assert!(html.contains(inv));
            }
            assert!(html.contains("href=\"/shulni/docs/principles/"));
            assert!(html.contains("href=\"/shulni/docs/specs/"));
            assert!(html.contains("href=\"/shulni/docs/adr/"));
            assert!(html.contains("href=\"/shulni/docs/research/"));
            assert!(html.contains(rec.paper_url));
            assert!(html.contains(GITHUB_BLOB_BASE));
            assert!(html.contains("href=\"/shulni/learn/studio/\""));
        }
        Ok(())
    }

    #[test]
    fn render_flagship_track_hub_groups_all_flagships_by_subsystem() {
        let html = render_flagship_track_hub(&|p| format!("/shulni{p}"));
        assert!(html.contains(&format!("({EXPECTED_FLAGSHIP_COUNT} Flagship Labs)")));
        assert!(html.contains("<h3>"));
        for rec in all_narratives().filter(|r| r.kind == GameKind::Flagship) {
            assert!(
                html.contains(&format!("/shulni/learn/{}/", rec.slug)),
                "missing flagship slug '{}'",
                rec.slug
            );
        }
        assert!(!html.contains("<script"));
    }
}
