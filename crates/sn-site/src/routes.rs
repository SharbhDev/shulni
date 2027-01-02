use crate::cli::{CANONICAL_ORIGIN, SiteTarget};
use crate::diagrams::render_compiler_pipeline_static_svg;
use crate::drills::{Drill, render_drill_page};
use crate::error::SiteError;
use crate::highlight::highlight_code;
use crate::ingest::{DocPage, SiteData};
use crate::markdown::{RenderedDoc, html_escape, render_markdown_doc};
use crate::theme::icon;
use crate::waves::{CompiledWaveModule, WaveBundle};
use std::collections::BTreeMap;
use std::path::Path;

const GH_PAGES_CSP: &str = "default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; media-src 'none'; font-src 'self'; connect-src 'none'; form-action 'none'; base-uri 'none'; object-src 'none'";
const WEBSITE_HEADERS: &str = "/*\n  Content-Security-Policy: default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; media-src 'none'; font-src 'self'; connect-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n  Cache-Control: no-cache, must-revalidate\n  X-Frame-Options: DENY\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n  Cross-Origin-Opener-Policy: same-origin\n  Strict-Transport-Security: max-age=31536000\n  Permissions-Policy: bluetooth=(), camera=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()\n\n/assets/*\n  ! Cache-Control\n  Cache-Control: public, max-age=300, must-revalidate\n\n/assets/fonts/*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/islands/*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/flagship/*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/site.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/studio.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/nx.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/interactive.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/arcade.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/assets/flagship.*\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable\n\n/build-manifest.json\n  ! Cache-Control\n  Cache-Control: no-cache, must-revalidate\n";
const WEBSITE_HEADERS_ARCADE_SECTION: &str = "\n/learn/effects/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/arena/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/secrets/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/cas/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/ffi/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/pqc/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n";
const WEBSITE_HEADERS_ISLAND_SECTION: &str = "\n/learn/studio/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n";
const WEBSITE_HEADERS_FLAGSHIP_SECTION: &str = "\n/learn/forge/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/crucible/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/anvil/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/citadel/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/piston/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/turbo/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/starforge/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagputt/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagcue/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagbowl/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaghockey/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagstack/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagmaze/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagcycle/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagroll/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagcross/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagtank/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaghop/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaginvade/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagbomber/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagmeteor/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagmissile/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaglander/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagviper/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagvortex/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdig/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdefend/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagjoust/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagclimb/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagblitz/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagslice/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagburst/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdash/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagslide/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagvial/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagraid/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaglode/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagrover/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagheli/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slaglift/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdive/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdome/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagfort/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagdisc/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagchef/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagserve/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagrally/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagpipe/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n\n/learn/slagsweep/*\n  ! Content-Security-Policy\n  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'\n";
const WEBSITE_REDIRECTS: &str = "/explorer /waves/ 301\n/explorer/* /waves/:splat 301\n/specs/sn /docs/specs/sn/ 301\n/adr/0001 /docs/adr/0001-stage1-c11/ 301\n/play/effects /learn/effects/ 301\n/play/effects/* /learn/effects/ 301\n/play/arena /learn/arena/ 301\n/play/arena/* /learn/arena/ 301\n/play/secrets /learn/secrets/ 301\n/play/secrets/* /learn/secrets/ 301\n/play/cas /learn/cas/ 301\n/play/cas/* /learn/cas/ 301\n/play/ffi /learn/ffi/ 301\n/play/ffi/* /learn/ffi/ 301\n/play/pqc /learn/pqc/ 301\n/play/pqc/* /learn/pqc/ 301\n/investors https://tantrh.com/investors/ 301\n/investors/* https://tantrh.com/investors/ 301\n";

#[derive(Debug, Clone)]
pub struct ArcadeAssets {
    pub wasm_sri: String,
    pub boot_sri: String,
    pub wasm_gzip_bytes: usize,
    pub boot_js_gzip_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct IslandAssets {
    pub wasm_rel: String,
    pub boot_rel: String,
    pub wasm_sri: String,
    pub boot_sri: String,
    pub wasm_gzip_bytes: usize,
    pub boot_js_gzip_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct FlagshipAssets {
    pub wasm_rel: String,
    pub boot_rel: String,
    pub wasm_sri: String,
    pub boot_sri: String,
    pub wasm_gzip_bytes: usize,
    pub boot_js_gzip_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct UrlResolver {
    pub origin: String,
    pub base_path: String,
    pub asset_versions: BTreeMap<String, String>,
    pub css_asset_names: BTreeMap<String, String>,
}

impl UrlResolver {
    pub fn new(origin: &str, base_path: &str) -> Self {
        let clean_origin = origin.trim_end_matches('/').to_owned();
        let trimmed = base_path.trim().trim_matches('/');
        let clean_base = if trimmed.is_empty() {
            String::new()
        } else {
            format!("/{trimmed}")
        };
        Self {
            origin: clean_origin,
            base_path: clean_base,
            asset_versions: BTreeMap::new(),
            css_asset_names: BTreeMap::new(),
        }
    }

    pub fn with_asset_versions(mut self, versions: BTreeMap<String, String>) -> Self {
        self.asset_versions = versions;
        self
    }

    pub fn with_css_asset_names(mut self, names: BTreeMap<String, String>) -> Self {
        self.css_asset_names = names;
        self
    }

    pub fn href(&self, route: &str) -> String {
        if route.starts_with("http://") || route.starts_with("https://") {
            return route.to_owned();
        }
        let path = if route.starts_with('/') {
            route.to_owned()
        } else {
            format!("/{route}")
        };
        if self.base_path.is_empty() {
            path
        } else {
            format!("{}{}", self.base_path, path)
        }
    }

    pub fn canonical(&self, route: &str) -> String {
        let path = if route.starts_with('/') {
            route.to_owned()
        } else {
            format!("/{route}")
        };
        format!("{CANONICAL_ORIGIN}{path}")
    }

    pub fn mirror_url(&self, route: &str) -> String {
        format!("{}{}", self.origin, self.href(route))
    }

    pub fn asset(&self, rel: &str) -> String {
        let clean = rel.trim_start_matches('/');
        if let Some(hashed) = self.css_asset_names.get(clean) {
            return self.href(&format!("/assets/{hashed}"));
        }
        if !clean.contains('/') && crate::theme::parse_hashed_css_name(clean).is_some() {
            return self.href(&format!("/assets/{clean}"));
        }
        let base = self.href(&format!("/assets/{clean}"));
        match self.asset_versions.get(clean) {
            Some(ver) => format!("{base}?v={ver}"),
            None => base,
        }
    }
}

struct ShellCtx<'a> {
    target: SiteTarget,
    resolver: &'a UrlResolver,
    version: &'a str,
    license_summary: &'a str,
    git_sha: &'a str,
    dark_theme_color: String,
    light_theme_color: String,
}

#[derive(Default, Clone, Copy)]
struct ShellMeta<'a> {
    og_image: Option<&'a str>,
    extra_head: &'a str,
    extra_script: &'a str,
    arcade_active: bool,
}

fn needs_studio_css(route: &str) -> bool {
    route == "/brand/"
        || route.starts_with("/brand/")
        || route == "/showcase/"
        || route.starts_with("/showcase/")
        || route == "/learn/studio/"
        || route.starts_with("/learn/studio/")
        || route == "/fonts/"
        || route.starts_with("/fonts/")
}

fn needs_interactive_css(route: &str) -> bool {
    route == "/learn/studio/" || route.starts_with("/learn/studio/")
}

fn page_shell(
    ctx: &ShellCtx<'_>,
    route: &str,
    title: &str,
    description: &str,
    body_html: &str,
    extra_script: &str,
    arcade_active: bool,
) -> String {
    page_shell_with_meta(
        ctx,
        route,
        title,
        description,
        body_html,
        ShellMeta {
            extra_script,
            arcade_active,
            ..ShellMeta::default()
        },
    )
}

fn page_shell_with_meta(
    ctx: &ShellCtx<'_>,
    route: &str,
    title: &str,
    description: &str,
    body_html: &str,
    meta: ShellMeta<'_>,
) -> String {
    let ShellMeta {
        og_image: og_rel,
        extra_head,
        extra_script,
        arcade_active,
    } = meta;
    let nav_items: &[(&str, &str)] = &[
        ("/docs/", "Docs"),
        ("/waves/", "Waves"),
        ("/docs/specs/sn/", "Specs"),
        ("/brand/", "Brand"),
        ("/learn/", "Learn"),
    ];
    let mut nav_links = String::new();
    let mut mobile_links = String::new();
    for (path, label) in nav_items {
        let current = if route == *path
            || (*path != "/docs/" && route.starts_with(path))
            || (*path == "/docs/"
                && route.starts_with("/docs/")
                && !route.starts_with("/docs/specs/sn/"))
        {
            " aria-current=\"page\""
        } else {
            ""
        };
        let url = html_escape(&ctx.resolver.href(path));
        nav_links.push_str(&format!("<a href=\"{url}\"{current}>{label}</a>"));
        mobile_links.push_str(&format!("<a href=\"{url}\"{current}>{label}</a>"));
    }
    mobile_links.push_str(
        "<a href=\"https://tantrh.com/\" rel=\"noopener noreferrer\">Tantrh</a>\
<a href=\"https://github.com/Tantrh/shulni\" rel=\"noopener noreferrer\">GitHub</a>",
    );

    let meta_extras = match ctx.target {
        SiteTarget::Website => {
            "<meta name=\"robots\" content=\"index,follow,max-image-preview:large,max-snippet:-1\">\n".to_owned()
        }
        SiteTarget::GhPages => format!(
            "<meta http-equiv=\"Content-Security-Policy\" content=\"{GH_PAGES_CSP}\">\n<meta name=\"robots\" content=\"noindex,follow\">\n"
        ),
    };
    let page_title = if route == "/" {
        title.to_owned()
    } else {
        format!("{title} — Shulni")
    };
    let short_sha: String = ctx.git_sha.chars().take(7).collect();
    let canonical = ctx.resolver.canonical(route);
    let runtime_label = if arcade_active {
        "Scoped WASM Sandbox"
    } else {
        "0 B JS &middot; script-src 'none'"
    };
    let (og_image, og_width, og_height) = match og_rel {
        Some(rel) => (
            format!("{CANONICAL_ORIGIN}{}", ctx.resolver.asset(rel)),
            "1200",
            "630",
        ),
        None => (
            match ctx.resolver.asset_versions.get("brand/social-preview.png") {
                Some(ver) => format!("{CANONICAL_ORIGIN}/assets/brand/social-preview.png?v={ver}"),
                None => format!("{CANONICAL_ORIGIN}/assets/brand/social-preview.png"),
            },
            "1280",
            "640",
        ),
    };

    let mut css_links = format!(
        "<link rel=\"stylesheet\" href=\"{}\">\n<link rel=\"stylesheet\" href=\"{}\">\n",
        html_escape(&ctx.resolver.asset("site.css")),
        html_escape(&ctx.resolver.asset("nx.css")),
    );
    if needs_interactive_css(route) {
        css_links.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            html_escape(&ctx.resolver.asset("interactive.css")),
        ));
    }
    if needs_studio_css(route) {
        css_links.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            html_escape(&ctx.resolver.asset("studio.css")),
        ));
    }

    let body_tag = if route == "/" {
        "<body class=\"page-home\">"
    } else {
        "<body>"
    };

    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<meta name=\"color-scheme\" content=\"light dark\">\n\
<meta name=\"theme-color\" media=\"(prefers-color-scheme: dark)\" content=\"{}\">\n\
<meta name=\"theme-color\" media=\"(prefers-color-scheme: light)\" content=\"{}\">\n\
{meta_extras}\
<title>{}</title>\n\
<meta name=\"description\" content=\"{}\">\n\
<link rel=\"canonical\" href=\"{}\">\n\
<meta property=\"og:site_name\" content=\"Shulni\">\n\
<meta property=\"og:locale\" content=\"en_US\">\n\
<meta property=\"og:title\" content=\"{}\">\n\
<meta property=\"og:description\" content=\"{}\">\n\
<meta property=\"og:url\" content=\"{}\">\n\
<meta property=\"og:type\" content=\"website\">\n\
<meta property=\"og:image\" content=\"{}\">\n\
<meta property=\"og:image:width\" content=\"{og_width}\">\n\
<meta property=\"og:image:height\" content=\"{og_height}\">\n\
<meta property=\"og:image:alt\" content=\"{}\">\n\
<meta name=\"twitter:card\" content=\"summary_large_image\">\n\
<meta name=\"twitter:title\" content=\"{}\">\n\
<meta name=\"twitter:description\" content=\"{}\">\n\
<meta name=\"twitter:image\" content=\"{}\">\n\
<link rel=\"alternate\" type=\"application/rss+xml\" title=\"Shulni Changelog\" href=\"{}\">\n\
<link rel=\"icon\" href=\"{}\" sizes=\"32x32\">\n\
<link rel=\"icon\" type=\"image/png\" sizes=\"32x32\" href=\"{}\">\n\
<link rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"{}\">\n\
{css_links}{extra_head}</head>\n{body_tag}\n\
{}\
<a class=\"skip-link\" href=\"#content\">Skip to content</a>\n\
<header class=\"site-header\"><div class=\"header-inner\">\n\
<div class=\"brand-group\">\
<a class=\"brand-parent\" href=\"https://tantrh.com/\" rel=\"noopener noreferrer\">TANTRH</a>\
<span class=\"brand-slash\" aria-hidden=\"true\">/</span>\
<a class=\"brand-link\" href=\"{}\">\
<img class=\"brand-mark svg-dark\" src=\"{}\" alt=\"\" width=\"24\" height=\"24\">\
<img class=\"brand-mark svg-light\" src=\"{}\" alt=\"\" width=\"24\" height=\"24\">\
<span>Shulni</span></a></div>\n\
<nav class=\"nav-primary\" aria-label=\"Primary\">{nav_links}</nav>\n\
<div class=\"nav-actions\">\
{}\
<button type=\"button\" class=\"mobile-menu-btn\" popovertarget=\"mobile-nav\" title=\"Menu\" aria-label=\"Open menu\"><svg class=\"icon\" width=\"16\" height=\"16\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M4 7h16M4 12h16M4 17h16\"/></svg><span class=\"sr-only\">Menu</span></button>\
</div></div></header>\n\
{}\
<nav id=\"mobile-nav\" class=\"mobile-nav\" popover=\"auto\" aria-label=\"Mobile\">\
<div class=\"pop-head\"><strong>Navigation</strong><button type=\"button\" class=\"pop-close\" popovertarget=\"mobile-nav\" popovertargetaction=\"hide\">Close</button></div>\
<div class=\"mobile-nav-list\">{mobile_links}</div>\
<div class=\"mobile-ctl-group\">{}</div>\
</nav>\n\
<main id=\"content\"><div class=\"container\">\n<!--email_off-->\n{body_html}\n<!--/email_off-->\n</div></main>\n\
<footer class=\"site-footer\"><!--email_off--><div class=\"footer-cols\">\
<div class=\"footer-col\"><h4>Shulni</h4><ul>\
<li><a href=\"{}\">Overview</a></li>\
<li><a href=\"{}\">Compiled Waves</a></li>\
<li><a href=\"{}\">Language Reference</a></li>\
<li><a href=\"{}\">Gates &amp; Budgets</a></li>\
</ul></div>\
<div class=\"footer-col\"><h4>Documentation</h4><ul>\
<li><a href=\"{}\">Docs Hub</a></li>\
<li><a href=\"{}\">Language Spec</a></li>\
<li><a href=\"{}\">Learn &amp; Labs</a></li>\
<li><a href=\"{}\">Brand &amp; Tokens</a></li>\
</ul></div>\
<div class=\"footer-col\"><h4>Machine Specs</h4><ul>\
<li><a href=\"{}\">llms.txt</a></li>\
<li><a href=\"{}\">stdlib-index.yaml</a></li>\
<li><a href=\"{}\">grammar.lark</a></li>\
<li><a href=\"{}\">build-manifest.json</a></li>\
<li><a href=\"{}\">rss.xml</a></li>\
</ul></div>\
<div class=\"footer-col\"><h4>Tantrh Suite</h4><ul>\
<li><a href=\"https://tantrh.com/\" rel=\"noopener noreferrer\">tantrh.com</a></li>\
<li><a href=\"https://sharbh.dev/\" rel=\"noopener noreferrer\">sharbh.dev</a></li>\
<li><a href=\"https://prangri.dev/\" rel=\"noopener noreferrer\">prangri.dev</a></li>\
<li><a href=\"https://shulni.dev/\" rel=\"noopener noreferrer\">shulni.dev</a></li>\
<li><a href=\"https://mandrh.dev/\" rel=\"noopener noreferrer\">mandrh.dev</a></li>\
<li><a href=\"https://tantrh.com/investors/\" rel=\"noopener noreferrer\">Investors</a></li>\
<li><a href=\"https://tantrh.com/security/\" rel=\"noopener noreferrer\">Security</a></li>\
</ul></div>\
</div><div class=\"footer-bottom\"><div class=\"footer-inner\">\
<span><strong>SHULNI</strong> v{} &middot; {} &middot; <a href=\"https://tantrh.com/\" rel=\"noopener noreferrer\">Tantrh</a></span>\
<span class=\"nowrap\">{runtime_label} &middot; <code>{}</code></span>\
</div></div><!--/email_off--></footer>\n{extra_script}</body>\n</html>\n",
        html_escape(&ctx.dark_theme_color),
        html_escape(&ctx.light_theme_color),
        html_escape(&page_title),
        html_escape(description),
        html_escape(&canonical),
        html_escape(&page_title),
        html_escape(description),
        html_escape(&canonical),
        html_escape(&og_image),
        html_escape(&page_title),
        html_escape(&page_title),
        html_escape(description),
        html_escape(&og_image),
        html_escape(&ctx.resolver.href("/rss.xml")),
        html_escape(&ctx.resolver.href("/favicon.ico")),
        html_escape(&ctx.resolver.asset("favicon-32x32.png")),
        html_escape(&ctx.resolver.asset("apple-touch-icon.png")),
        crate::nx::render_editorial_state_inputs(),
        html_escape(&ctx.resolver.href("/")),
        html_escape(&ctx.resolver.asset("print/mark-dark.svg")),
        html_escape(&ctx.resolver.asset("print/mark-light.svg")),
        crate::nx::render_editorial_header_controls(
            "https://github.com/Tantrh/shulni",
            "GitHub Repository",
        ),
        crate::nx::render_appearance_popover(),
        crate::nx::render_mobile_appearance_controls(),
        html_escape(&ctx.resolver.href("/")),
        html_escape(&ctx.resolver.href("/waves/")),
        html_escape(&ctx.resolver.href("/reference/")),
        html_escape(&ctx.resolver.href("/gates/")),
        html_escape(&ctx.resolver.href("/docs/")),
        html_escape(&ctx.resolver.href("/docs/specs/sn/")),
        html_escape(&ctx.resolver.href("/learn/")),
        html_escape(&ctx.resolver.href("/brand/")),
        html_escape(&ctx.resolver.href("/llms.txt")),
        html_escape(&ctx.resolver.href("/spec/stdlib-index.yaml")),
        html_escape(&ctx.resolver.href("/spec/grammar.lark")),
        html_escape(&ctx.resolver.href("/build-manifest.json")),
        html_escape(&ctx.resolver.href("/rss.xml")),
        html_escape(ctx.version),
        html_escape(ctx.license_summary),
        html_escape(&short_sha),
    )
}

fn build_route_map(docs: &[DocPage]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for d in docs {
        map.insert(d.rel_path.clone(), format!("/docs/{}/", d.slug));
    }
    map.entry("design/README.md".to_owned())
        .or_insert_with(|| "/docs/".to_owned());
    map.entry("specs/README.md".to_owned())
        .or_insert_with(|| "/docs/".to_owned());
    map.entry("adr/README.md".to_owned())
        .or_insert_with(|| "/docs/".to_owned());
    map.entry("features/README.md".to_owned())
        .or_insert_with(|| "/docs/features/freeze/".to_owned());
    map.insert("learn/README.md".to_owned(), "/learn/".to_owned());
    map.insert(
        "learn/quickstart.md".to_owned(),
        "/learn/quickstart/".to_owned(),
    );
    map.insert("learn/katas.yaml".to_owned(), "/learn/katas/".to_owned());
    map.entry("research/README.md".to_owned())
        .or_insert_with(|| "/docs/".to_owned());
    map.insert(".srx/gates.yaml".to_owned(), "/gates/".to_owned());
    map.insert(
        ".srx/c11-toolchains.yaml".to_owned(),
        "/reference/".to_owned(),
    );
    map.insert("bench/llm/tasks.yaml".to_owned(), "/gates/".to_owned());
    map
}

#[allow(clippy::too_many_arguments)]
pub fn emit_site(
    data: &SiteData,
    bundle: &WaveBundle,
    drills: &[Drill],
    target: SiteTarget,
    resolver: &UrlResolver,
    git_sha: &str,
    sitemap_lastmod: Option<&str>,
    arcade: Option<&ArcadeAssets>,
    island: Option<&IslandAssets>,
    flagship: Option<&FlagshipAssets>,
    out_dir: &Path,
) -> Result<usize, SiteError> {
    let mut pages: BTreeMap<String, String> = BTreeMap::new();
    let mut static_files: BTreeMap<String, String> = BTreeMap::new();
    let route_map = build_route_map(&data.docs);

    let dark_theme_color = "#0A0B0D".to_owned();
    let light_theme_color = "#FFFFFF".to_owned();

    let ctx = ShellCtx {
        target,
        resolver,
        version: &data.version,
        license_summary: &data.license_summary,
        git_sha,
        dark_theme_color,
        light_theme_color,
    };

    let mut pending_arcade_pages: Vec<(String, String)> = Vec::new();
    let mut insert = |route: &str, title: &str, desc: &str, body: &str| {
        pages.insert(
            route.to_owned(),
            page_shell(&ctx, route, title, desc, body, "", false),
        );
    };

    // Host adapter files.
    match target {
        SiteTarget::Website => {
            let mut headers = WEBSITE_HEADERS.to_owned();
            if arcade.is_some() {
                headers.push_str(WEBSITE_HEADERS_ARCADE_SECTION);
            }
            if island.is_some() {
                headers.push_str(WEBSITE_HEADERS_ISLAND_SECTION);
            }
            if flagship.is_some() {
                headers.push_str(WEBSITE_HEADERS_FLAGSHIP_SECTION);
            }
            static_files.insert("_headers".to_owned(), headers);
            static_files.insert("_redirects".to_owned(), WEBSITE_REDIRECTS.to_owned());
            static_files.insert(
                "robots.txt".to_owned(),
                format!(
                    "User-agent: *\nAllow: /\nSitemap: {}\n",
                    resolver.canonical("/sitemap.xml")
                ),
            );
        }
        SiteTarget::GhPages => {
            static_files.insert(".nojekyll".to_owned(), String::new());
            static_files.insert(
                "robots.txt".to_owned(),
                "User-agent: *\nAllow: /\n".to_owned(),
            );
        }
    }

    // Home page
    let arcade_enabled = arcade.is_some();
    let island_enabled = island.is_some() && target == SiteTarget::Website;
    let home = render_home(
        data,
        bundle,
        drills.len(),
        arcade_enabled,
        island_enabled,
        target,
        resolver,
    );
    let home_extra_head = render_home_json_ld(&data.version, &resolver.canonical("/"));
    pending_arcade_pages.push((
        "/".to_owned(),
        page_shell_with_meta(
            &ctx,
            "/",
            &data.messaging.title,
            &data.messaging.meta_description,
            &home,
            ShellMeta {
                extra_head: &home_extra_head,
                ..ShellMeta::default()
            },
        ),
    ));

    // Waves hub + 10 module pages + negative-invariant gallery
    pending_arcade_pages.push((
        "/waves/".to_owned(),
        page_shell_with_meta(
            &ctx,
            "/waves/",
            "Pre-Compiled Wave Gallery",
            "Build-time verified .sn to ISO C11 lowering across Waves 0, 1, 3, and 4.",
            &render_waves_hub(bundle, resolver),
            ShellMeta {
                og_image: Some("og/waves.png"),
                ..ShellMeta::default()
            },
        ),
    ));
    for m in &bundle.modules {
        insert(
            &format!("/waves/{}/", m.slug),
            &m.title,
            &m.summary,
            &render_wave_module_page(m, bundle, resolver),
        );
    }
    insert(
        "/waves/invariants/",
        "Negative-Invariant Rejection Proofs",
        "Build-time verified compiler rejections for EFF_LEAK, SN_IR_02, SN_INV_01, C11_NO_CRYPTO, and SN_NO_TRAP_VIOLATION.",
        &render_invariants_page(bundle, resolver),
    );

    // Reference page
    insert(
        "/reference/",
        "Grammar, Stdlib & Toolchains",
        "Live srx-sn llguidance EBNF, G15 compact stdlib index, crate summaries, C11 toolchains, and glossary.",
        &render_reference_page(data, resolver),
    );

    // Gates & G2 benchmarks page
    insert(
        "/gates/",
        "Gates & G2 Benchmarks",
        "Canonical G0-G17 gate ledger, G17 PQC sub-gates, and 30-task G2 LLM benchmark manifest.",
        &render_gates_page(data, resolver),
    );

    // Docs hub + rendered docs
    insert(
        "/docs/",
        "Documentation Hub",
        "Architecture, compiler specification, ADR-0001, governance rules, and changelog.",
        &render_docs_hub(data, resolver),
    );
    insert(
        "/docs/search/",
        "Search Directory",
        "Zero-JavaScript cross-corpus directory across docs, crates, gates, and G2 tasks.",
        &render_search_directory(data, resolver),
    );
    for (idx, doc) in data.docs.iter().enumerate() {
        let route = format!("/docs/{}/", doc.slug);
        let rendered = render_markdown_doc(
            &doc.body_md,
            &resolver.base_path,
            Some(&doc.source_dir),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_doc_article(data, idx, doc, &rendered, resolver);
        insert(&route, &doc.title, &doc.summary, &body);
    }

    // Learn hub + Quickstart (/learn/quickstart/) + Live Compiler Studio (/learn/studio/) + pure-CSS drill / scoped WebGL2 arcade routes
    let href_fn = |r: &str| resolver.href(r);
    insert(
        "/learn/",
        "Interactive Labs and Zero-JS Drills",
        "Five-minute onboarding quickstart, role guides, live Rust-WASM Shulni compiler studio, WebGL2 games, and pure-CSS drills.",
        &render_learn_hub(drills, arcade_enabled, island_enabled, resolver),
    );
    if let Some(quickstart_md) = &data.quickstart_md {
        let rendered = render_markdown_doc(
            quickstart_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_quickstart(&rendered, resolver);
        insert(
            "/learn/quickstart/",
            "Five-Minute Quickstart",
            "Check probes/blood/main.sn locally with stable Rust and zero external tools.",
            &body,
        );
    }
    if let Some(troubleshooting_md) = &data.troubleshooting_md {
        let rendered = render_markdown_doc(
            troubleshooting_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Troubleshooting",
            "learn/troubleshooting.md",
            "Troubleshooting",
            &rendered,
            resolver,
        );
        insert(
            "/learn/troubleshooting/",
            "Troubleshooting Guide",
            "Four-part cards for compiler diagnostics and DCO hook rejections.",
            &body,
        );
    }
    if let Some(cookbook_md) = &data.cookbook_check_md {
        let rendered = render_markdown_doc(
            cookbook_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Cookbook: Check",
            "learn/cookbook-check.md",
            "Cookbook",
            &rendered,
            resolver,
        );
        insert(
            "/learn/cookbook-check/",
            "Cookbook: Check and Emit",
            "Format, type-check, emit strict ISO C11, and validate docs offline.",
            &body,
        );
    }
    if let Some(cookbook_md) = &data.cookbook_c11_md {
        let rendered = render_markdown_doc(
            cookbook_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Cookbook: C11",
            "learn/cookbook-c11.md",
            "Cookbook",
            &rendered,
            resolver,
        );
        insert(
            "/learn/cookbook-c11/",
            "Cookbook: Emit Strict ISO C11",
            "Emit strict ISO C11 for rp2350, inspect ABI headers, and verify katas.",
            &body,
        );
    }
    if let Some(cookbook_md) = &data.cookbook_verify_md {
        let rendered = render_markdown_doc(
            cookbook_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Cookbook: Verify",
            "learn/cookbook-verify.md",
            "Cookbook",
            &rendered,
            resolver,
        );
        insert(
            "/learn/cookbook-verify/",
            "Cookbook: Verify Gates and Katas",
            "Validate gates, agent sync, docs checks, and all ten katas offline.",
            &body,
        );
    }
    if let Some(cookbook_md) = &data.cookbook_wasm_md {
        let rendered = render_markdown_doc(
            cookbook_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Cookbook: WASM",
            "learn/cookbook-wasm.md",
            "Cookbook",
            &rendered,
            resolver,
        );
        insert(
            "/learn/cookbook-wasm/",
            "Cookbook: Blood Probe and Site",
            "Check blood probe, static SRAM budgets, katas, and site outputs.",
            &body,
        );
    }
    if let Some(cookbook_md) = &data.cookbook_pr_md {
        let rendered = render_markdown_doc(
            cookbook_md,
            &resolver.base_path,
            Some("learn"),
            &route_map,
            &resolver.asset_versions,
            &data.brand_dims,
        );
        let body = render_learn_doc_page(
            "Cookbook: First PR",
            "learn/cookbook-pr.md",
            "Cookbook",
            &rendered,
            resolver,
        );
        insert(
            "/learn/cookbook-pr/",
            "Cookbook: Ship Your First Signed PR",
            "Install hooks, verify gates and twelve katas, and open a signed DCO PR.",
            &body,
        );
    }
    if !data.katas.is_empty() {
        insert(
            "/learn/katas/",
            "Onboarding Katas",
            "Offline srx-sn check exercises in a gitignored local scratch workspace.",
            &render_learn_katas(data, resolver),
        );
    }
    {
        let studio_body = render_studio_page(bundle, island.is_some(), resolver);
        if let Some(assets) = island
            && target == SiteTarget::Website
        {
            let script = format!(
                "<script type=\"module\" data-island=\"studio\" src=\"{}\" integrity=\"{}\" crossorigin=\"anonymous\" data-wasm-url=\"{}\" data-wasm-integrity=\"{}\"></script>\n",
                html_escape(&resolver.asset(&assets.boot_rel)),
                html_escape(&assets.boot_sri),
                html_escape(&resolver.asset(&assets.wasm_rel)),
                html_escape(&assets.wasm_sri),
            );
            pending_arcade_pages.push((
                "/learn/studio/".to_owned(),
                page_shell_with_meta(
                    &ctx,
                    "/learn/studio/",
                    "Live Shulni Compiler Studio",
                    "Event-driven pure-Rust srx-sn compiler studio emitting strict ISO C11, ABI headers, edit-CAS YAML, and diagnostics.",
                    &studio_body,
                    ShellMeta {
                        og_image: Some("og/studio.png"),
                        extra_script: &script,
                        arcade_active: true,
                        ..ShellMeta::default()
                    },
                ),
            ));
        } else {
            pending_arcade_pages.push((
                "/learn/studio/".to_owned(),
                page_shell_with_meta(
                    &ctx,
                    "/learn/studio/",
                    "Live Shulni Compiler Studio",
                    "Event-driven pure-Rust srx-sn compiler studio emitting strict ISO C11, ABI headers, edit-CAS YAML, and diagnostics.",
                    &studio_body,
                    ShellMeta {
                        og_image: Some("og/studio.png"),
                        ..ShellMeta::default()
                    },
                ),
            ));
        }
    }
    for &(slug, gid, title, desc) in &[
        (
            "forge",
            1u32,
            "FOUNDRY RAIL",
            "Tier-2 3-lane WebGL2 PBR endless runner for Shulni.",
        ),
        (
            "crucible",
            2u32,
            "ALLOY CRUCIBLE",
            "Tier-2 refractive 8x8 WebGL2 PBR match-3 for Shulni.",
        ),
        (
            "anvil",
            3u32,
            "FORGE ANVIL",
            "Tier-2 3D physics WebGL2 PBR brick-breaker for Shulni.",
        ),
        (
            "citadel",
            4u32,
            "ALLOY CITADEL",
            "Tier-2 3D Tactical Tower Defense with slag moat burn DPS for Shulni.",
        ),
        (
            "piston",
            5u32,
            "FORGE PISTON",
            "Tier-2 3D Tactical Pinball with Magma Boost overdrive for Shulni.",
        ),
        (
            "turbo",
            6u32,
            "FORGE TURBO",
            "Tier-2 3D isometric drift racer with Thermal Nitro afterburner for Shulni.",
        ),
        (
            "starforge",
            7u32,
            "FORGE NOVA",
            "Tier-2 3D space rail-shooter with Plasma Slag bolts for Shulni.",
        ),
        (
            "slagputt",
            8u32,
            "FORGE PUTT",
            "Tier-2 3D isometric mini-golf with MagmaBumper rebound hazards for Shulni.",
        ),
        (
            "slagcue",
            9u32,
            "FORGE CUE",
            "Tier-2 3D isometric billiards with PowerBreak high-energy breaks for Shulni.",
        ),
        (
            "slagbowl",
            10u32,
            "FORGE BOWL",
            "Tier-2 3D ten-pin bowling with Heavy Strike momentum physics for Shulni.",
        ),
        (
            "slaghockey",
            11u32,
            "FORGE RINK",
            "Tier-2 3D air hockey with Molten Slapshot bursts for Shulni.",
        ),
        (
            "slagstack",
            12u32,
            "FORGE STACK",
            "Tier-2 3D tetromino stacker with Molten Row bonus and melt purge for Shulni.",
        ),
        (
            "slagmaze",
            13u32,
            "FORGE MAZE",
            "Tier-2 3D neon maze with Power Cores, 4 AI Sentinels, and Molten Trail for Shulni.",
        ),
        (
            "slagcycle",
            14u32,
            "FORGE CYCLE",
            "Tier-2 3D neon light-cycles arena with 3 AI rivals and Slag Burn for Shulni.",
        ),
        (
            "slagroll",
            15u32,
            "FORGE ROLL",
            "Tier-2 3D neon marble sky-run with moving bridges, gems, and Slag Anchor for Shulni.",
        ),
        (
            "slagcross",
            16u32,
            "FORGE CROSS",
            "Tier-2 3D neon lane-hopper with hover-traffic, plasma river rafts, and Slag Bridge.",
        ),
        (
            "slagtank",
            17u32,
            "FORGE TANK",
            "Tier-2 3D neon tank arena with ricochet shells, cover monoliths, and Slag Mortar.",
        ),
        (
            "slaghop",
            18u32,
            "FORGE HOP",
            "Tier-2 3D neon iso-pyramid with Warp Discs, chasing orbs, and Slag Stamp.",
        ),
        (
            "slaginvade",
            19u32,
            "FORGE INVADE",
            "Tier-2 3D neon formation invaders with diving raiders, bunkers, and Slag Barrage.",
        ),
        (
            "slagbomber",
            20u32,
            "FORGE BOMBER",
            "Tier-2 3D neon grid bomber with chain blasts, hover-drones, and Slag Chain.",
        ),
        (
            "slagmeteor",
            21u32,
            "FORGE METEOR",
            "Tier-2 3D toroidal meteor field with 3-tier splits, saucers, and Slag Nova.",
        ),
        (
            "slagmissile",
            22u32,
            "FORGE MISSILE",
            "Tier-2 3D missile defense with 6 geodesic cities, MIRV splitters, and Slag Flak.",
        ),
        (
            "slaglander",
            23u32,
            "FORGE LANDER",
            "Tier-2 3D lunar descent with crosswind, finite fuel, 3 landing pads, and Slag Burn.",
        ),
        (
            "slagviper",
            24u32,
            "FORGE VIPER",
            "Tier-2 3D centipede shooter with splitting chains, fungal crystals, spider bonus, and Slag Pierce.",
        ),
        (
            "slagvortex",
            25u32,
            "FORGE VORTEX",
            "Tier-2 3D tube shooter with 12-lane web tunnels, Flippers, Tankers, Pulsars, and Slag Beam.",
        ),
        (
            "slagdig",
            26u32,
            "FORGE DIG",
            "Tier-2 3D subterranean tunneler with strata carving, harpoon inflation, falling boulders, and Slag Drill.",
        ),
        (
            "slagdefend",
            27u32,
            "FORGE DEFEND",
            "Tier-2 3D wrap-around planet defender with colonist rescue, Landers, Mutants, minimap radar, and Slag Beam.",
        ),
        (
            "slagjoust",
            28u32,
            "FORGE JOUST",
            "Tier-2 3D aerial lance dueler with suspended neon platforms, hatching eggs, rival knights, and Slag Thermal.",
        ),
        (
            "slagclimb",
            29u32,
            "FORGE CLIMB",
            "Tier-2 3D neon girder climber with sloped decks, plasma ladders, rolling energy barrels, Neon Hammer, and Slag Shield.",
        ),
        (
            "slagblitz",
            30u32,
            "FORGE BLITZ",
            "Tier-2 3D neon arena survivor with Grunt drones, knockback Hulks, Electrode pylons, ally rescue chains, and Slag Sweep.",
        ),
        (
            "slagslice",
            31u32,
            "FORGE SLICE",
            "Tier-2 3D neon territory slicer with perimeter Sparx drones, roaming Qix core, flood-fill claims, and Slag Shield.",
        ),
        (
            "slagburst",
            32u32,
            "FORGE BURST",
            "Tier-2 3D neon odd-r hex orb cannon with bank-shot aim guide, BFS cluster clear, ceiling anchor drops, and Slag Bomb.",
        ),
        (
            "slagdash",
            33u32,
            "FORGE DASH",
            "Tier-2 3D neon subterranean cavern digger with falling boulders, diagonal roll physics, firefly patrols, and Slag Blast.",
        ),
        (
            "slagslide",
            34u32,
            "FORGE SLIDE",
            "Tier-2 3D neon ice-block slider arena with kickable sliding blocks, drone crush chains, diamond triad bonus, and Slag Melt.",
        ),
        (
            "slagvial",
            35u32,
            "FORGE VIAL",
            "Tier-2 3D neon capsule-and-virus purge chamber with 4-cell run clears, floating-pill gravity cascades, and Slag Sterilize.",
        ),
        (
            "slagraid",
            36u32,
            "FORGE RAID",
            "Tier-2 3D vertical-scrolling canyon jet raid with banking channels, fuel depots, bridge runs, and Slag Napalm.",
        ),
        (
            "slaglode",
            37u32,
            "FORGE LODE",
            "Tier-2 3D neon dig-and-escape vault platformer with brick pits, patrolling sentries, gold exits, and Slag Cavity.",
        ),
        (
            "slagrover",
            38u32,
            "FORGE ROVER",
            "Tier-2 3D side-scrolling lunar patrol buggy with crater jumps, boulders, saucers, twin cannons, and Slag Turbo.",
        ),
        (
            "slagheli",
            39u32,
            "FORGE HELI",
            "Tier-2 3D side-view rescue helicopter with bunker cracking, hostage airlift, AA tanks, drones, and Slag Rotor.",
        ),
        (
            "slaglift",
            40u32,
            "FORGE LIFT",
            "Tier-2 3D multi-floor skyscraper spy heist with elevator shafts, red intel doors, guards, and Slag Drop.",
        ),
        (
            "slagdive",
            41u32,
            "FORGE DIVE",
            "Tier-2 3D deep-sea submarine rescue with oxygen gauge, divers, sharks, rival subs, torpedoes, and Slag Torpedo.",
        ),
        (
            "slagdome",
            42u32,
            "FORGE DOME",
            "Tier-2 3D orbital ring siege with 3 concentric counter-rotating shields, central plasma core, homing mines, and Slag Nova.",
        ),
        (
            "slagfort",
            43u32,
            "FORGE FORT",
            "Tier-2 3D isometric fortress trench assault with altitude shadow, barrier gates, fuel silos, turrets, and Slag Salvo.",
        ),
        (
            "slagdisc",
            44u32,
            "FORGE DISC",
            "Tier-2 3D dual-court light-disc duel with bank-shot ricochets, barrier shields, parry deflects, and Slag Split.",
        ),
        (
            "slagchef",
            45u32,
            "FORGE CHEF",
            "Tier-2 3D multi-floor girder kitchen slab-cascade platformer with ladders, pepper stuns, drones, and Slag Drop.",
        ),
        (
            "slagserve",
            46u32,
            "FORGE SERVE",
            "Tier-2 3D parallel-counter synth-bar arcade with advancing patrons, sliding energy mugs, returning empty catches, and Slag Pour.",
        ),
        (
            "slagrally",
            47u32,
            "FORGE RALLY",
            "Tier-2 3D maze-chase flag-rally arcade with fuel budgets, smoke screens, pursuing chasers, and Slag Turbo.",
        ),
        (
            "slagpipe",
            48u32,
            "FORGE PIPE",
            "Tier-2 3D conduit routing grid with plasma fluid flow, cross-pipe bonuses, preview queue, and Slag Cross.",
        ),
        (
            "slagsweep",
            49u32,
            "FORGE SWEEP",
            "Tier-2 3D hazard-grid minesweeper defusal arcade with flood reveal, flag chords, and Slag Scan.",
        ),
    ] {
        let route = format!("/learn/{slug}/");
        let fs_active = flagship.is_some() && target == SiteTarget::Website;
        let body = render_flagship_body(slug, fs_active, resolver);
        if let Some(assets) = flagship
            && target == SiteTarget::Website
        {
            let script = format!(
                "<script type=\"module\" src=\"{}\" integrity=\"{}\" crossorigin=\"anonymous\" data-game-id=\"{gid}\" data-grid=\"8\" data-wasm=\"{}\" data-wasm-sri=\"{}\"></script>\n",
                html_escape(&resolver.asset(&assets.boot_rel)),
                html_escape(&assets.boot_sri),
                html_escape(&resolver.asset(&assets.wasm_rel)),
                html_escape(&assets.wasm_sri),
            );
            let fcss = format!(
                "<link rel=\"stylesheet\" href=\"{}\">\n",
                html_escape(&resolver.asset("flagship.css"))
            );
            let h = page_shell_with_meta(
                &ctx,
                &route,
                title,
                desc,
                &body,
                ShellMeta {
                    extra_head: &fcss,
                    extra_script: &script,
                    arcade_active: true,
                    ..ShellMeta::default()
                },
            );
            pending_arcade_pages.push((route, h));
        } else {
            insert(&route, title, desc, &body);
        }
    }
    for d in drills {
        let route = format!("/learn/{}/", d.slug);
        let classic = render_drill_page(d, drills, &href_fn);
        let game_id = match d.slug.as_str() {
            "effects" => Some(1u32),
            "arena" => Some(2u32),
            "secrets" => Some(3u32),
            "cas" => Some(4u32),
            "ffi" => Some(5u32),
            "pqc" => Some(6u32),
            _ => None,
        };
        let brief = crate::narratives::find_game_narrative(&d.slug)
            .map(|r| crate::narratives::render_game_brief(r, &href_fn))
            .unwrap_or_default();
        if let Some(gid) = game_id
            && let Some(assets) = arcade
        {
            let body = render_arcade_body(&d.slug, &classic, &brief);
            let script = format!(
                "<script type=\"module\" src=\"{}\" integrity=\"{}\" crossorigin=\"anonymous\" data-game-id=\"{gid}\" data-wasm-url=\"{}\" data-wasm-integrity=\"{}\"></script>\n",
                html_escape(&resolver.asset("arcade/boot.js")),
                html_escape(&assets.boot_sri),
                html_escape(&resolver.asset("arcade/sn_arcade.wasm")),
                html_escape(&assets.wasm_sri),
            );
            let acss = format!(
                "<link rel=\"stylesheet\" href=\"{}\">\n",
                html_escape(&resolver.asset("arcade.css"))
            );
            pending_arcade_pages.push((
                route.clone(),
                page_shell_with_meta(
                    &ctx,
                    &route,
                    &d.title,
                    &d.subtitle,
                    &body,
                    ShellMeta {
                        extra_head: &acss,
                        extra_script: &script,
                        arcade_active: true,
                        ..ShellMeta::default()
                    },
                ),
            ));
        } else {
            insert(&route, &d.title, &d.subtitle, &format!("{classic}{brief}"));
        }
    }

    // Brand Kit
    insert(
        "/brand/",
        "Brand Kit & Theme Tokens",
        "Dynamic Shulni Dark, Light, and colorblind-safe (CVD) tokens from brand/themes/shulni.toml.",
        &render_brand_page(data, resolver, ctx.target),
    );

    // Morph Fidelity Showcase
    let showcase_html =
        crate::showcase::render_showcase_page(&resolver.href("/docs/"), &resolver.href("/gates/"));
    insert(
        "/showcase/",
        "Morph Fidelity Showcase",
        "Interactive zero-JS showcase of F0-F4 adaptive fidelity, Three-Zone Optical Graph, and uncapped VRR pacing.",
        &showcase_html,
    );

    // 404
    let not_found = format!(
        "<h1>404 &mdash; Page Not Found</h1>\n<p>Return to <a href=\"{}\">Home</a>, <a href=\"{}\">Wave Gallery</a>, <a href=\"{}\">Reference</a>, or <a href=\"{}\">Docs Hub</a>.</p>\n",
        resolver.href("/"),
        resolver.href("/waves/"),
        resolver.href("/reference/"),
        resolver.href("/docs/"),
    );
    insert("/404.html", "Not Found", "Page not found.", &not_found);
    drop(insert);
    for (route, html) in pending_arcade_pages {
        pages.insert(route, html);
    }

    // Machine endpoints
    static_files.insert(
        "spec/stdlib-index.yaml".to_owned(),
        data.stdlib_index_yaml.clone(),
    );
    static_files.insert("spec/grammar.lark".to_owned(), data.ebnf_grammar.clone());
    static_files.insert("llms.txt".to_owned(), build_llms_txt(data, resolver));
    static_files.insert("llms-full.txt".to_owned(), build_llms_full_txt(data));
    static_files.insert(
        "rss.xml".to_owned(),
        render_changelog_rss(&data.changelog_md, resolver, &data.version),
    );

    // Write pages + sitemap
    let mut sitemap_urls = Vec::new();
    for (route, html) in &pages {
        if route == "/404.html" {
            crate::manifest::write_regular_atomic(&out_dir.join("404.html"), html.as_bytes())?;
            continue;
        }
        let rel_dir = route.trim_matches('/');
        let dir = if rel_dir.is_empty() {
            out_dir.to_path_buf()
        } else {
            out_dir.join(rel_dir)
        };
        crate::manifest::ensure_real_dir(&dir)?;
        crate::manifest::write_regular_atomic(&dir.join("index.html"), html.as_bytes())?;
        sitemap_urls.push(match target {
            SiteTarget::Website => resolver.canonical(route),
            SiteTarget::GhPages => resolver.mirror_url(route),
        });
    }
    sitemap_urls.sort();
    let mut sitemap = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for u in &sitemap_urls {
        match sitemap_lastmod {
            Some(lastmod) => sitemap.push_str(&format!(
                "  <url><loc>{}</loc><lastmod>{}</lastmod></url>\n",
                html_escape(u),
                xml_escape(lastmod)
            )),
            None => sitemap.push_str(&format!("  <url><loc>{}</loc></url>\n", html_escape(u))),
        }
    }
    sitemap.push_str("</urlset>\n");
    static_files.insert("sitemap.xml".to_owned(), sitemap);

    for (rel, content) in &static_files {
        let dest = out_dir.join(rel);
        if let Some(parent) = dest.parent() {
            crate::manifest::ensure_real_dir(parent)?;
        }
        crate::manifest::write_regular_atomic(&dest, content.as_bytes())?;
    }

    Ok(pages.len())
}

fn render_arcade_body(slug: &str, classic_drill_html: &str, brief_html: &str) -> String {
    let mut switcher =
        String::from("<nav class=\"arcade-switcher\" aria-label=\"Switch arcade game\">");
    for (s, lbl) in [
        ("effects", "EFFECT: BREAKER"),
        ("arena", "ARENA: FLOOR"),
        ("secrets", "SECRET: OPAQUE"),
        ("cas", "CAS: LEASE"),
        ("ffi", "C11: STRICT"),
        ("pqc", "PQC: XWING"),
    ] {
        let cur = if s == slug {
            " aria-current=\"page\""
        } else {
            ""
        };
        switcher.push_str(&format!("<a href=\"/learn/{s}/\"{cur}>{lbl}</a>"));
    }
    switcher.push_str("</nav>\n");
    let (label, veil, start_note, start_btn, p0, p1, p2, rule_def) = match slug {
        "arena" => (
            "ARENA: FLOOR 3D WebGL2 Arcade",
            "SRAM ceiling pressure veil active. Press X or Dismiss Veil.",
            "Press Ignite Arena to start WebAudio cues and the daily UTC seed.",
            "Ignite Arena",
            "SealFrameArena",
            "BanHeapAlloc",
            "AutoReclaimRegion",
            "arena.check(sz) ! {} =&gt; sram &lt;= 256_KiB",
        ),
        "secrets" => (
            "SECRET: OPAQUE 3D WebGL2 Arcade",
            "Timing side-channel veil active. Press X or Dismiss Veil.",
            "Press Ignite Vault to start WebAudio cues and the daily UTC seed.",
            "Ignite Vault",
            "EnforceCtEq",
            "BanC11CryptoLeaf",
            "AutoZeroizeDrop",
            "sec.guard(s) ! {} =&gt; ct_eq &amp;&amp; zeroize",
        ),
        "cas" => (
            "CAS: LEASE 3D WebGL2 Arcade",
            "Stale epoch drift veil (exit 2) active. Press X or Dismiss Veil.",
            "Press Ignite Sidecar to start WebAudio cues and the daily UTC seed.",
            "Ignite Sidecar",
            "StrictEpochCheck",
            "ScrubSourceMap",
            "SortEffectSigHash",
            "cas.lease(h) ! {} =&gt; epoch_match &amp;&amp; k_inv_12",
        ),
        "ffi" => (
            "C11: STRICT 3D WebGL2 Arcade",
            "ABI header drift veil active. Press X or Dismiss Veil.",
            "Press Ignite C11 Gate to start WebAudio cues and the daily UTC seed.",
            "Ignite C11 Gate",
            "PedanticStrictC11",
            "DenySignedOverflow",
            "VerifyGoldenHeader",
            "emit.c11(ir) ! {} =&gt; pedantic &amp;&amp; zero_ub",
        ),
        "pqc" => (
            "PQC: XWING 3D WebGL2 Arcade",
            "Ciphertext malleability veil active. Press X or Dismiss Veil.",
            "Press Ignite X-Wing Vault to start WebAudio cues and the daily UTC seed.",
            "Ignite X-Wing Vault",
            "RequireHybridKem",
            "BanSecretBranch",
            "DenyHeapAlloc",
            "pqc.xwing(k) ! {} =&gt; fips202 &amp;&amp; ct_decap",
        ),
        _ => (
            "EFFECT: BREAKER 3D WebGL2 Arcade",
            "RCT/APT entropy drift veil active. Press X or Dismiss Veil.",
            "Press Ignite Forge to start WebAudio cues and the daily UTC seed.",
            "Ignite Forge",
            "DenyUnboundedAlloc",
            "EnforceAffineSecret",
            "GatePqcEntropy",
            "fn eval_row(ev) ! {Io} =&gt; sn.check(ev)",
        ),
    };
    format!(
        "<div id=\"arcade-root\" class=\"arcade-root\">\n\
<div class=\"arcade-stage\" aria-label=\"{label}\">\n\
<div class=\"arcade-canvas-wrap\" tabindex=\"0\">\n\
<canvas id=\"arcade-canvas\" class=\"arcade-canvas\" width=\"960\" height=\"540\" aria-label=\"{label} canvas\"></canvas>\n\
<div class=\"arcade-veil\" role=\"alert\">{veil}</div>\n\
<div class=\"arcade-result arcade-result--win\" role=\"status\">EFFECTS VERIFIED &mdash; Press R or Click to Replay or Copy Rank Summary</div>\n\
<div class=\"arcade-result arcade-result--over\" role=\"status\">ARENA BREACHED &mdash; Press R or Click to Retry Daily Seed</div>\n\
</div>\n\
<div class=\"arcade-hud\">\n\
<div class=\"arcade-hud-metrics\">\n\
<span>WAVE <strong id=\"arcade-wave\">1</strong>/4</span>\n\
<span>HP <strong id=\"arcade-hp\">100</strong></span>\n\
<span>SCORE <strong id=\"arcade-score\">0</strong></span>\n\
<span>FOCUS <strong id=\"arcade-focus\">50</strong>%</span>\n\
<span>SRAM <strong id=\"arcade-sram\">64</strong>/256 KiB</span>\n\
<span>STREAK <strong id=\"arcade-streak\">0</strong></span>\n\
<span>MULT <strong id=\"arcade-mult\">1x</strong></span>\n\
<span>GRADE <strong id=\"arcade-grade\">D</strong></span>\n\
</div>\n\
<span class=\"badge-pill\">Shulni .sn Policy Mirror (Wave-0 Static Rules)</span>\n\
</div>\n\
<p id=\"arcade-status\" class=\"arcade-status\" role=\"status\" aria-live=\"polite\">{start_note}</p>\n\
<div class=\"arcade-legend\" aria-label=\"3D shape legend\">\
<span><strong>Octahedron</strong> Deny (F/1)</span>\
<span><strong>Hex Prism</strong> Allow (P/2)</span>\
<span><strong>Double Torus</strong> Cap (E/3)</span>\
<span><strong>Gold Ring</strong> Perfect (+150/+250)</span>\
<span><strong>Click / Swipe</strong> Switch Lane</span>\
</div>\n\
<div class=\"arcade-controls\" role=\"group\" aria-label=\"Tactical actions\">\n\
<button type=\"button\" class=\"btn\" data-act=\"1\" aria-label=\"Lane left\">&larr; Lane</button>\n\
<button type=\"button\" class=\"btn\" data-act=\"4\">Deny (F)</button>\n\
<button type=\"button\" class=\"btn\" data-act=\"8\">Allow (P)</button>\n\
<button type=\"button\" class=\"btn\" data-act=\"16\">Cap (E)</button>\n\
<button type=\"button\" class=\"btn\" data-act=\"2\" aria-label=\"Lane right\">Lane &rarr;</button>\n\
<button type=\"button\" class=\"btn\" data-act=\"32\">Focus (Space)</button>\n\
<button type=\"button\" id=\"arcade-cvd\" class=\"btn\" aria-pressed=\"false\">CVD-Safe</button>\n\
<button type=\"button\" id=\"arcade-mute\" class=\"btn\" aria-pressed=\"false\">Mute (M)</button>\n\
</div>\n\
<div class=\"arcade-controls\">\n\
<button type=\"button\" id=\"arcade-start\" class=\"btn btn-primary\">{start_btn}</button>\n\
<button type=\"button\" id=\"arcade-xray-btn\" class=\"btn\">X-Ray Blueprint (X)</button>\n\
<button type=\"button\" id=\"arcade-copy\" class=\"btn\">Copy Rank Summary</button>\n\
<button type=\"button\" id=\"arcade-classic\" class=\"btn\">Classic Pure-CSS Drill</button>\n\
</div>\n\
<div class=\"arcade-presets\" role=\"group\" aria-label=\"Wave-4 edit-CAS .sn presets\">\n\
<button type=\"button\" class=\"btn\" data-preset=\"0\">[1] {p0}</button>\n\
<button type=\"button\" class=\"btn\" data-preset=\"1\">[2] {p1}</button>\n\
<button type=\"button\" class=\"btn\" data-preset=\"2\">[3] {p2}</button>\n\
</div>\n\
<aside class=\"arcade-xray\" aria-label=\"X-Ray Blueprint rule inspector\">\n\
<strong>Active Rule:</strong> <code id=\"arcade-rule\">{rule_def}</code>\n\
<p class=\"muted\">Controls: A/D or Arrows switch lanes &middot; F/1 Deny &middot; P/2 Allow &middot; E/3 Cap &middot; Space Focus &middot; X X-Ray &middot; Esc Dismiss.</p>\n\
</aside>\n\
{switcher}\
</div>\n\
<div class=\"arcade-classic-wrap\">\n\
{classic_drill_html}\n\
</div>\n\
{brief_html}\
<section class=\"trinity-arcades\">\n\
<div class=\"section-head\"><div><div class=\"eyebrow\">TANTRH ARCADES</div><h2>Play Across All Four Repositories</h2></div></div>\n\
<div class=\"grid grid-2\">\n\
<a class=\"card-link\" href=\"https://sharbh.dev/learn/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">SHARBH ADE &middot; sr / srx</div><h3>6 Sharbh ADE Games</h3><p class=\"muted\">Play CEDAR: BREACH, UNDO: REWIND, TOKENS: CRUSH, LATTICE: TRISHULA, SWARM: REFINERY, and VOICE: GUARD.</p></div><span class=\"card-foot\">sharbh.dev/learn/play/</span></a>\n\
<a class=\"card-link\" href=\"https://prangri.dev/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">PRANGRI TOOLKIT &middot; pn</div><h3>6 Prangri Toolkit Games</h3><p class=\"muted\">Play CAPSULE: OCCLUDE, TILE: PACER, PALETTE: G13, SEAM: FAILOVER, GLYPH: ATLAS, and FOCUS: LOCK.</p></div><span class=\"card-foot\">prangri.dev/play/</span></a>\n\
<a class=\"card-link\" href=\"https://mandrh.dev/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">MANDRH SUBSTRATE &middot; mn</div><h3>6 Mandrh OS Games</h3><p class=\"muted\">Play PCR-11: RATCHET, QUOTE: CUCKOO, BUDGET: 16GIB, IOMMU: RING0, CAP: ATTENUATE, and FORK: RESEED.</p></div><span class=\"card-foot\">mandrh.dev/play/</span></a>\n\
</div>\n\
</section>\n\
</div>\n"
    )
}

fn render_home(
    data: &SiteData,
    _bundle: &WaveBundle,
    _drill_count: usize,
    _arcade_enabled: bool,
    island_enabled: bool,
    _target: SiteTarget,
    resolver: &UrlResolver,
) -> String {
    let sn_sample = "pub fn log_sample(a: &mut Arena, v: U32) -> U32 ! {Io} {\n\
    let slot = a.push(v);\n\
    write_frame(slot)\n\
}";
    let c11_sample = "uint32_t sn_log_sample(SnArena *a, uint32_t v) {\n\
    uint32_t slot = sn_arena_push(a, v);\n\
    return sn_write_frame(slot); /* -std=c11 -Werror */\n\
}";
    let sn_html = highlight_code("sn", sn_sample);
    let c11_html = highlight_code("c11", c11_sample);

    let (secondary_href, secondary_label) = if island_enabled {
        (resolver.href("/learn/studio/"), "Open Compiler Studio")
    } else {
        (resolver.href("/waves/"), "Inspect Compiled Output")
    };
    let docs_href = html_escape(&resolver.href("/docs/"));
    let waves_href = html_escape(&resolver.href("/waves/"));
    let gates_href = html_escape(&resolver.href("/gates/"));
    let ref_href = html_escape(&resolver.href("/reference/"));
    let spec_href = html_escape(&resolver.href("/docs/specs/sn/"));
    let invariants_href = html_escape(&resolver.href("/waves/invariants/"));
    let secondary_href_esc = html_escape(&secondary_href);
    let crate_count = data.crates.len();

    let stage = crate::nx::render_ed_stage(
        "Shulni language guarantees",
        "sn · 0 B GC · 36.9 KiB SRAM",
        &[
            crate::nx::EdStageTab {
                tab_label: "Source & Lexical Arenas",
                title: "Scoped memory with zero lifetime annotations",
                body: "Frame arenas allocate sequentially and reclaim in constant time without garbage collection pauses or unsafe blocks.",
                code: "fn build_frame(arena: &Arena) -> Frame {\n  let buf = arena.alloc_slice::<u32>(256);\n  Frame { pixels: buf }\n}\n// 0 unsafe blocks · O(1) bulk arena reset",
                links: &[(&resolver.href("/docs/specs/sn/"), "Language Spec")],
            },
            crate::nx::EdStageTab {
                tab_label: "Strict ISO C11",
                title: "Zero-warning C11 emission with pinned ABI headers",
                body: "Every public function names its side effects. Undeclared I/O fails static checking before strict ISO C11 codegen runs.",
                code: "fn fetch(url: Str) ! {Io, Alloc} -> Bytes\n$ cc -std=c11 -pedantic-errors -Werror out.c\nOK  0 warnings · 0 implicit casts · 0 UB",
                links: &[(&resolver.href("/waves/invariants/"), "Rejection Proofs")],
            },
            crate::nx::EdStageTab {
                tab_label: "WASI 0.3 & RP2350",
                title: "Dual-target codegen verified on constrained silicon",
                body: "Compile identical trap-on-overflow semantics to sandboxed WASI 0.3 modules and bare-metal RP2350 boards.",
                code: "target: rp2350-none-eabihf  SRAM: 36.9 KiB\ntarget: wasm32-wasip3        p99: 55.5 ms\nOK  parity checked across C11 and WASI 0.3",
                links: &[(&resolver.href("/waves/"), "Compiled Gallery")],
            },
            crate::nx::EdStageTab {
                tab_label: "sn-verify Soundness",
                title: "Machine-checked safety before emission",
                body: "Anti-vacuous proofs verify bounds, overflow traps, and capability isolation offline with zero ambient timers.",
                code: "$ cargo test -p sn-verify\nOK  0 unsafe blocks · 0 hidden I/O\nOK  receipt SHA-256 hashed offline",
                links: &[(&resolver.href("/gates/"), "Gates & Budgets")],
            },
        ],
    );
    format!(
        "<section class=\"home-band hero-band\" data-band=\"1\">\n\
<div class=\"hero-grid\">\n\
<div class=\"hero-copy\">\n\
<span class=\"eyebrow\">Systems &amp; UI Language</span>\n\
<h1>Explicit effects. Deterministic C11 and WASI.</h1>\n\
<p class=\"lead\">Shulni compiles bounded-arena source code to strict ISO C11 and WASI 0.3 with zero hidden I/O, zero garbage collection, and compact machine-checkable diagnostics.</p>\n\
<div class=\"btn-row\">\n\
<a class=\"btn btn-primary\" href=\"{docs_href}\">Read Documentation</a>\n\
<a class=\"btn\" href=\"{secondary_href_esc}\">{secondary_label}</a>\n\
</div>\n\
<div class=\"hero-meta\"><span>Apache-2.0</span><span>0 B JS Tier-1</span><span><code>script-src 'none'</code></span></div>\n\
</div>\n\
<div class=\"diptych\" role=\"region\" aria-label=\"Shulni source compared with emitted ISO C11\">\n\
<div class=\"diptych-pane\">\n\
<div class=\"diptych-head\"><strong>Source (.sn)</strong><span class=\"diptych-tag\">! &#123;Io&#125; &middot; Arena</span></div>\n\
{sn_html}\n\
</div>\n\
<div class=\"diptych-pane\">\n\
<div class=\"diptych-head\"><strong>Emitted ISO C11</strong><span class=\"diptych-tag\">-std=c11 -Werror</span></div>\n\
{c11_html}\n\
</div>\n\
</div>\n\
</div>\n\
{stage}\
</section>\n\
<section class=\"home-band\" data-band=\"2\">\n\
<div class=\"section-head\"><div><span class=\"eyebrow\">Core Guarantees</span><h2>Designed for Constrained Hardware and Local Agents</h2></div><a class=\"btn btn-sm\" href=\"{ref_href}\">Language Reference</a></div>\n\
<div class=\"hairline-grid hairline-grid--3\">\n\
<div class=\"hairline-cell\"><h3>Explicit Effect Rows</h3><p>Every public function declares its exact I/O, allocation, and secret effects. Undeclared side effects fail static checking before code emission.</p><a class=\"cell-link\" href=\"{invariants_href}\">Rejection proofs &rarr;</a></div>\n\
<div class=\"hairline-cell\"><h3>Lexical Arenas</h3><p>Scoped arenas reclaim frame memory in constant time with zero garbage collection pauses and concise signatures without lifetime syntax.</p><a class=\"cell-link\" href=\"{spec_href}\">Language spec &rarr;</a></div>\n\
<div class=\"hairline-cell\"><h3>Dual Backends</h3><p>Emits strict ISO C11 with tracked ABI headers alongside WASI 0.3 modules, keeping the same semantics across edge boards and sandboxes.</p><a class=\"cell-link\" href=\"{waves_href}\">Compiled gallery &rarr;</a></div>\n\
</div>\n\
</section>\n\
<section class=\"home-band\" data-band=\"3\">\n\
<div class=\"section-head\"><div><span class=\"eyebrow\">Verified Receipts</span><h2>Measured Facts Linked to Ledgers</h2></div></div>\n\
<div class=\"receipt-strip\">\n\
<a class=\"receipt-item\" href=\"{gates_href}\"><span class=\"receipt-val\">0</span><span class=\"receipt-lbl\">Unsafe blocks in core crates</span><span class=\"receipt-ref\">/gates/ &rarr;</span></a>\n\
<a class=\"receipt-item\" href=\"{gates_href}\"><span class=\"receipt-val\">36.9 KiB</span><span class=\"receipt-lbl\">Measured RP2350 static SRAM</span><span class=\"receipt-ref\">256 KiB budget &rarr;</span></a>\n\
<a class=\"receipt-item\" href=\"{waves_href}\"><span class=\"receipt-val\">55.5 ms</span><span class=\"receipt-lbl\">Host check p99 latency</span><span class=\"receipt-ref\">ARM64 receipt &rarr;</span></a>\n\
<a class=\"receipt-item\" href=\"{ref_href}\"><span class=\"receipt-val\">{crate_count}</span><span class=\"receipt-lbl\">Compiler workspace crates</span><span class=\"receipt-ref\">/reference/ &rarr;</span></a>\n\
</div>\n\
</section>\n\
<section class=\"home-band\" data-band=\"4\">\n\
<div class=\"section-head\"><div><span class=\"eyebrow\">Compiler Pipeline</span><h2>One Typed Intermediate Graph, Two Targets</h2><p class=\"lead\">Every check runs before emission, producing deterministic ISO C11, WASI 0.3 modules, and compact diagnostics for local models.</p></div></div>\n\
<div class=\"arch-frame\">\n\
{}\n\
</div>\n\
</section>\n\
<section class=\"home-band\" data-band=\"5\">\n\
<div class=\"section-head\"><div><span class=\"eyebrow\">Status</span><h2>Built Today vs. Targets</h2></div><a class=\"btn btn-sm\" href=\"{gates_href}\">Open Gates</a></div>\n\
<div class=\"table-scroll\"><table>\n\
<thead><tr><th>Capability</th><th>Status</th><th>Detail</th></tr></thead>\n\
<tbody>\n\
<tr><td>Effect &amp; arena checker</td><td><span class=\"status-pill status-pill--ok\">Built</span></td><td>Fails closed on undeclared effects and non-proved no-trap paths.</td></tr>\n\
<tr><td>Strict ISO C11 backend</td><td><span class=\"status-pill status-pill--ok\">Built</span></td><td>Compiles under <code>-std=c11 -pedantic-errors -Werror</code> with ABI header parity.</td></tr>\n\
<tr><td>WASI 0.3 &amp; browser studio</td><td><span class=\"status-pill status-pill--ok\">Built</span></td><td>Isolated WebAssembly studio under <code>/learn/studio/</code> with SRI pinning.</td></tr>\n\
<tr><td>RP2350 SRAM budget</td><td><span class=\"status-pill status-pill--info\">Measured</span></td><td>36,972 / 262,144 B static SRAM with zero heap symbols.</td></tr>\n\
<tr><td>SBC idle memory ceiling</td><td><span class=\"status-pill status-pill--warn\">Target</span></td><td>&le; 32 MiB idle RSS ceiling tracked for constrained ARM boards.</td></tr>\n\
</tbody></table></div>\n\
</section>\n\
<section class=\"home-band\" data-band=\"6\">\n\
<div class=\"close-band\">\n\
<div><h2>Start With the Spec and Compiled Examples</h2><p>Every output on this site compiles directly from source during build.</p></div>\n\
<div class=\"btn-row\">\n\
<a class=\"btn btn-primary\" href=\"{docs_href}\">Read Docs</a>\n\
<a class=\"btn\" href=\"{waves_href}\">Browse Waves</a>\n\
</div>\n\
</div>\n\
</section>\n",
        render_compiler_pipeline_static_svg(),
    )
}

fn render_waves_hub(bundle: &WaveBundle, resolver: &UrlResolver) -> String {
    let flow_svg = crate::nx::render_flow(&crate::nx::NxFlow {
        id: "waves-flow",
        aria_label: "Shulni compiler pipeline",
        nodes: &[
            crate::nx::NxFlowNode {
                id: "w-f1",
                eyebrow: "1 · SOURCE",
                title: ".sn Modules",
                sub: "Waves 0, 1, 3, and 4",
                tone: crate::nx::NxTone::Info,
            },
            crate::nx::NxFlowNode {
                id: "w-f2",
                eyebrow: "2 · CHECK",
                title: "Effect & Trap Gate",
                sub: "Zero leaks, @no_trap",
                tone: crate::nx::NxTone::Warn,
            },
            crate::nx::NxFlowNode {
                id: "w-f3",
                eyebrow: "3 · IR",
                title: "Bounded Arena IR",
                sub: "Deterministic layout",
                tone: crate::nx::NxTone::Accent,
            },
            crate::nx::NxFlowNode {
                id: "w-f4",
                eyebrow: "4 · EMIT",
                title: "ISO C11 + WASM",
                sub: "Byte-parity abi/*.h",
                tone: crate::nx::NxTone::Ok,
            },
        ],
    });
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Waves</p>\n\
<div class=\"eyebrow\">{} BUILD-TIME COMPILED GALLERY &middot; 0 B JS SNAPSHOTS</div>\n\
<h1>Pre-Compiled .sn &rarr; ISO C11 Gallery</h1>\n\
<p class=\"lead\">Every module below compiles through <code>srx_sn::check_source</code> and <code>c11::emit_c11</code> during site generation. Tracked <code>abi/*.h</code> headers pass byte-for-byte parity checks.</p>\n\
<div class=\"alert alert-note\"><span class=\"alert-head\">{} <strong>Wave 2 Location:</strong></span> Wave 2 (<code>srx-sbc</code> KMS/DRM GUI) lives at <a href=\"https://prangri.dev/\" rel=\"noopener noreferrer\">prangri.dev</a> (<a href=\"https://github.com/Tantrh/prangri\" rel=\"noopener noreferrer\">Tantrh/prangri</a>). This gallery covers Waves 0, 1, 3, and 4 inside <code>Tantrh/shulni</code>, including Wave 4 verbatim self-compilation of <code>lex.sn</code>, <code>math.sn</code>, <code>cas.sn</code>, and <code>wave4/stage2/{{parser,emitter,checker}}.sn</code> (full 3-OS <code>Stage 2a == Stage 2b</code> remains <code>v0.4.0</code>).</div>\n\
{flow_svg}\
<div class=\"btn-row\"><a class=\"btn btn-primary\" href=\"{}\">{} Negative-Invariant Proofs ({}) {}</a></div>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Wave</th><th>Module</th><th>LOC</th><th>Fns</th><th>Effects</th><th>Max Frame</th><th>ABI Parity</th></tr></thead><tbody>\n",
        resolver.href("/"),
        icon("code"),
        icon("layers"),
        resolver.href("/waves/invariants/"),
        icon("shield-alert"),
        bundle.proofs.len(),
        icon("arrow-right"),
    );
    for m in &bundle.modules {
        let eff = if m.effects_used.is_empty() {
            "Pure".to_owned()
        } else {
            m.effects_used.join(", ")
        };
        let abi = match m.abi_parity {
            Some(true) => "<span class=\"status-pill status-pill--ok\">Exact Match</span>",
            Some(false) => "<span class=\"status-pill status-pill--danger\">Drift</span>",
            None => "<span class=\"badge-pill\">Probe</span>",
        };
        s.push_str(&format!(
            "<tr><td><strong>Wave {}</strong></td><td><a href=\"{}\"><strong>{}</strong></a><br><code class=\"muted\">{}</code></td><td>{}</td><td>{}</td><td><code>{}</code></td><td class=\"nowrap\">{} B</td><td>{abi}</td></tr>\n",
            html_escape(&m.wave),
            resolver.href(&format!("/waves/{}/", m.slug)),
            html_escape(&m.title),
            html_escape(&m.source_path),
            m.loc,
            m.fn_count,
            html_escape(&eff),
            m.max_frame_bytes,
        ));
    }
    s.push_str("</tbody></table></div>\n");
    s
}

fn render_wave_module_page(
    m: &CompiledWaveModule,
    bundle: &WaveBundle,
    resolver: &UrlResolver,
) -> String {
    let sn_html = highlight_code(&format!("sn title=\"{}\"", m.source_path), &m.sn_source);
    let c11_html = highlight_code("c11 title=\"emitted strict ISO C11\"", &m.c11_source);
    let h_title = m.abi_path.as_deref().unwrap_or("emitted ABI header");
    let h_html = highlight_code(&format!("h title=\"{h_title}\""), &m.header_source);
    let map_sidecar = format!(
        "# Scrubbed Source Map (K-INV-12 verified)\n{}\n# edit-CAS Sidecar (epoch 1)\n{}",
        m.source_map_yaml.trim(),
        m.sidecar_yaml.trim()
    );
    let map_html = highlight_code("yaml title=\"source map & sidecar\"", &map_sidecar);
    let eff = if m.effects_used.is_empty() {
        "Pure (! {})".to_owned()
    } else {
        m.effects_used.join(", ")
    };
    let abi_badge = match m.abi_parity {
        Some(true) => "<span class=\"status-pill status-pill--ok\">ABI Header Exact Match</span>",
        Some(false) => "<span class=\"status-pill status-pill--danger\">ABI Drift</span>",
        None => "<span class=\"badge-pill\">No Tracked ABI Header</span>",
    };

    let idx = bundle
        .modules
        .iter()
        .position(|x| x.slug == m.slug)
        .unwrap_or(0);
    let prev_link = if idx > 0 {
        let p = &bundle.modules[idx - 1];
        format!(
            "<a href=\"{}\"><span class=\"doc-pager-dir\">Previous</span><strong>{}</strong></a>",
            resolver.href(&format!("/waves/{}/", p.slug)),
            html_escape(&p.title)
        )
    } else {
        "<span></span>".to_owned()
    };
    let next_link = if idx + 1 < bundle.modules.len() {
        let n = &bundle.modules[idx + 1];
        format!(
            "<a class=\"doc-pager-next\" href=\"{}\"><span class=\"doc-pager-dir\">Next</span><strong>{}</strong></a>",
            resolver.href(&format!("/waves/{}/", n.slug)),
            html_escape(&n.title)
        )
    } else {
        "<span></span>".to_owned()
    };

    format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Waves</a> / {}</p>\n\
<div class=\"eyebrow\">WAVE {} &middot; {} &middot; PRE-COMPILED SNAPSHOT</div>\n\
<h1>{}</h1>\n\
<p class=\"lead\">{}</p>\n\
<div class=\"doc-meta-bar\">\
{abi_badge}\
<span>LOC: <strong>{}</strong></span>\
<span>Fns: <strong>{}</strong></span>\
<span>Structs/Enums: <strong>{}/{}</strong></span>\
<span>SCCs: <strong>{}</strong></span>\
<span>Max Frame: <strong>{} B</strong></span>\
<span>Effects: <code>{}</code></span>\
</div>\n\
<div class=\"stage-shell\">\
<input class=\"tab-radio\" type=\"radio\" name=\"wv\" id=\"wv-1\" checked>\
<input class=\"tab-radio\" type=\"radio\" name=\"wv\" id=\"wv-2\">\
<input class=\"tab-radio\" type=\"radio\" name=\"wv\" id=\"wv-3\">\
<input class=\"tab-radio\" type=\"radio\" name=\"wv\" id=\"wv-4\">\
<div class=\"stage-topbar\"><div class=\"stage-tabs\">\
<label class=\"stage-tab\" for=\"wv-1\">Shulni Source</label>\
<label class=\"stage-tab\" for=\"wv-2\">ISO C11 (.c)</label>\
<label class=\"stage-tab\" for=\"wv-3\">ABI Header (.h)</label>\
<label class=\"stage-tab\" for=\"wv-4\">Map &amp; Sidecar</label>\
</div><span class=\"muted\">SHA-256: <code>{}</code></span></div>\
<div class=\"stage-panes\">\
<div class=\"stage-pane stage-pane-1\">{sn_html}</div>\
<div class=\"stage-pane stage-pane-2\">{c11_html}</div>\
<div class=\"stage-pane stage-pane-3\">{h_html}</div>\
<div class=\"stage-pane stage-pane-4\">{map_html}</div>\
</div>\
</div>\n\
<nav class=\"doc-pager\" aria-label=\"Module pagination\">{prev_link}{next_link}</nav>\n",
        resolver.href("/"),
        resolver.href("/waves/"),
        html_escape(&m.title),
        html_escape(&m.wave),
        html_escape(&m.slug),
        html_escape(&m.title),
        html_escape(&m.summary),
        m.loc,
        m.fn_count,
        m.struct_count,
        m.enum_count,
        m.scc_count,
        m.max_frame_bytes,
        html_escape(&eff),
        html_escape(&m.source_sha256.chars().take(12).collect::<String>()),
    )
}

fn render_invariants_page(bundle: &WaveBundle, resolver: &UrlResolver) -> String {
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Waves</a> / Invariant Proofs</p>\n\
<div class=\"eyebrow\">{} BUILD-TIME NEGATIVE TESTS &middot; REAL srx-sn DIAGNOSTICS</div>\n\
<h1>Negative-Invariant Rejection Gallery</h1>\n\
<p class=\"lead\">Each snippet below fails closed inside <code>srx_sn</code> during website generation. If any check stops firing its expected code, the site build fails.</p>\n\
<div class=\"stack\">\n",
        resolver.href("/"),
        resolver.href("/waves/"),
        icon("shield-alert"),
    );
    for p in &bundle.proofs {
        s.push_str(&format!(
            "<article class=\"card\">\n\
<div class=\"doc-meta-bar\"><span class=\"status-pill status-pill--danger\">{}</span><span class=\"badge-pill\">{}</span><code>{}</code></div>\n\
<h2>{}</h2>\n\
{}\
{}\
<p><strong>Compiler message:</strong> {}</p>\n\
<p><strong>Fix:</strong> {}</p>\n\
</article>\n",
            html_escape(&p.expected_code),
            html_escape(&p.gate_ref),
            html_escape(&p.source_file),
            html_escape(&p.title),
            highlight_code(&format!("sn title=\"{}\"", p.source_file), &p.sn_source),
            highlight_code("json title=\"verbatim hash-free JSONL diagnostic\"", &p.diagnostic_jsonl),
            html_escape(&p.message),
            html_escape(&p.remediation),
        ));
    }
    s.push_str("</div>\n");
    s
}

fn render_reference_page(data: &SiteData, resolver: &UrlResolver) -> String {
    let pct = (data.stdlib_index_tokens.min(2000) * 100) / 2000;
    let bar_cls = if pct <= 50 {
        "bar-fill--ok"
    } else if pct <= 85 {
        "bar-fill--info"
    } else {
        "bar-fill--danger"
    };
    let bar_w_cls = if pct <= 25 {
        "bar-w-25"
    } else if pct <= 50 {
        "bar-w-42"
    } else {
        "bar-w-100"
    };

    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Reference</p>\n\
<div class=\"eyebrow\">{} LIVE EXPORTS FROM srx_sn::guide &amp; WORKSPACE CRATES</div>\n\
<h1>Grammar, Stdlib &amp; Toolchains</h1>\n\
<p class=\"lead\">Generated directly from <code>srx_sn::guide</code> and repository manifests at build time.</p>\n\
<div class=\"alert alert-warning\"><span class=\"alert-head\">{} <strong>Spec vs. Compiler Delta:</strong></span> The live <code>llguidance</code> EBNF export below includes <code>while</code> and <code>return</code>, while target <code>specs/sn.md</code> §2 specifies <code>loop</code> and <code>?</code>. The live export is authoritative for current Wave 0-4 tooling.</div>\n\
<h2>G15 Compact Stdlib Index ({} / 2,000 tokens)</h2>\n\
<p>Download raw YAML at <a href=\"{}\"><code>/spec/stdlib-index.yaml</code></a>.</p>\n\
<div class=\"bar-list\"><div class=\"bar-row\"><span>G15 Token Budget</span><div class=\"bar-track\"><div class=\"bar-fill {bar_cls} {bar_w_cls}\"></div></div><span class=\"bar-num\">{} / 2,000</span></div></div>\n\
{}\
<h2>G2 llguidance Lark EBNF ({} rules)</h2>\n\
<p>Download raw grammar at <a href=\"{}\"><code>/spec/grammar.lark</code></a>.</p>\n\
{}\
<h2>Zero-Dependency Workspace Crates</h2>\n\
<div class=\"grid grid-3\">\n",
        resolver.href("/"),
        icon("book-open"),
        icon("shield-alert"),
        data.stdlib_index_tokens,
        resolver.href("/spec/stdlib-index.yaml"),
        data.stdlib_index_tokens,
        highlight_code(
            "yaml title=\"srx_sn::guide::render_stdlib_index()\"",
            &data.stdlib_index_yaml
        ),
        data.ebnf_rule_count,
        resolver.href("/spec/grammar.lark"),
        highlight_code(
            "ebnf title=\"srx_sn::guide::render_llguidance_ebnf()\"",
            &data.ebnf_grammar
        ),
    );
    for c in &data.crates {
        let env_badge = if c.no_std {
            "<span class=\"status-pill status-pill--ok\">#![no_std]</span>"
        } else {
            "<span class=\"status-pill status-pill--info\">std</span>"
        };
        s.push_str(&format!(
            "<div class=\"card\"><div class=\"doc-meta-bar\"><strong>{}</strong>{env_badge}</div><p>{}</p><p class=\"muted\"><code>{}</code> &middot; Modules: <code>{}</code></p></div>\n",
            html_escape(&c.name),
            html_escape(&c.summary),
            html_escape(&c.path),
            html_escape(&c.modules.join(", ")),
        ));
    }
    s.push_str(&format!(
        "</div>\n<h2>Stage 1 ISO C11 Toolchains (<code>.srx/c11-toolchains.yaml</code>)</h2>\n\
<div class=\"alert alert-warning\"><span class=\"alert-head\">{} <strong>Digest Status:</strong></span> The manifest gives a reason when a runner receipt is pending or CI does not use a toolchain.</div>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Target</th><th>Compiler</th><th>Flags</th><th>Sanitizers</th><th>Digest Status</th></tr></thead><tbody>\n",
        icon("shield-alert")
    ));
    for tc in &data.toolchains {
        let status = if tc.is_pinned {
            "<span class=\"status-pill status-pill--ok\">Pinned</span>".to_owned()
        } else {
            "<span class=\"status-pill status-pill--warn\">No confirmed pin</span>".to_owned()
        };
        let sans = if tc.sanitizers.is_empty() {
            "none".to_owned()
        } else {
            tc.sanitizers.join(", ")
        };
        s.push_str(&format!(
            "<tr><td><code>{}</code></td><td><code>{}</code> &ge; {}</td><td><code>{}</code></td><td>{}</td><td>{status}</td></tr>\n",
            html_escape(&tc.target),
            html_escape(&tc.cc),
            html_escape(&tc.version_min),
            html_escape(&tc.flags.join(" ")),
            html_escape(&sans),
        ));
    }
    s.push_str("</tbody></table></div>\n<h2>Shulni Glossary &amp; Nomenclature</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Term</th><th>Plain-English Definition</th></tr></thead><tbody>\n\
<tr><td><strong>Shulni / Shulini</strong></td><td><code>Shulni</code> is the canonical product and repo name; historical Track B specs and <code>shulini_minimal</code> keep the Sanskrit transliteration <em>Shulini</em>.</td></tr>\n\
<tr><td><strong>Prangri / Pratyangira</strong></td><td><code>Prangri</code> is the sibling GUI wing repo (<code>Tantrh/prangri</code>); older docs write <em>Pratyangira</em>.</td></tr>\n\
<tr><td><strong>Misery Floor</strong></td><td>Target hardware ceiling: 512 MiB ARM SBC (&le; 32 MiB idle RSS) and no-MMU RP2350 (&le; 256 KiB static SRAM).</td></tr>\n\
<tr><td><strong>edit-CAS</strong></td><td>Ephemeral <code>@fn:k</code> function-handle patching for local 7B-14B models (not CPU compare-and-swap).</td></tr>\n\
<tr><td><strong>SN-INV-01</strong></td><td>Static secret-opacity invariant banning <code>Clone</code>, <code>Debug</code>, <code>Eq</code>, and indexing on <code>Secret&lt;T&gt;</code>.</td></tr>\n\
<tr><td><strong>Colorblind-safe (CVD)</strong></td><td>High-contrast status and diff hue remap toggle in the header (color vision deficiency overlay).</td></tr>\n\
</tbody></table></div>\n");
    if !data.ref_facts.cmds.is_empty()
        || !data.ref_facts.diags.is_empty()
        || !data.ref_facts.envs.is_empty()
    {
        let card_codes: &[&str] = &[
            "EFF_LEAK",
            "SN_IR_02",
            "SN_INV_01",
            "C11_NO_CRYPTO",
            "SN_NO_TRAP_VIOLATION",
            "CAS_EFFECT_LOCKED",
        ];
        s.push_str(
            "<h2>CLI Subcommands (<code>.srx/reference-facts.yaml</code>)</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Command</th><th>Flags</th><th>Summary</th></tr></thead><tbody>\n",
        );
        for c in &data.ref_facts.cmds {
            let flags = if c.flags.is_empty() {
                "none".to_owned()
            } else {
                c.flags.replace(',', " ")
            };
            s.push_str(&format!(
                "<tr id=\"cmd-{}\"><td><code>{} {}</code></td><td><code>{}</code></td><td>{}</td></tr>\n",
                html_escape(&c.anchor),
                html_escape(&c.binary),
                html_escape(&c.subcommand),
                html_escape(&flags),
                html_escape(&c.summary),
            ));
        }
        s.push_str(
            "</tbody></table></div>\n<h2>Compiler Diagnostics</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Code</th><th>Category</th><th>FixKind</th><th>Auto</th><th>Summary</th></tr></thead><tbody>\n",
        );
        for d in &data.ref_facts.diags {
            let code_cell = if card_codes.contains(&d.code.as_str()) {
                format!(
                    "<a href=\"{}#{}\"><code>{}</code></a>",
                    html_escape(&resolver.href("/learn/troubleshooting/")),
                    html_escape(&d.code),
                    html_escape(&d.code),
                )
            } else {
                format!("<code>{}</code>", html_escape(&d.code))
            };
            s.push_str(&format!(
                "<tr id=\"diag-{}\"><td>{code_cell}</td><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
                html_escape(&d.code),
                html_escape(&d.category),
                html_escape(&d.fix_kind),
                if d.auto_fix { "yes" } else { "no" },
                html_escape(&d.summary),
            ));
        }
        s.push_str(
            "</tbody></table></div>\n<h2>Environment Variables</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Variable</th><th>Status</th><th>Summary</th></tr></thead><tbody>\n",
        );
        for e in &data.ref_facts.envs {
            s.push_str(&format!(
                "<tr id=\"env-{}\"><td><code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
                html_escape(&e.name),
                html_escape(&e.name),
                html_escape(&e.maturity),
                html_escape(&e.summary),
            ));
        }
        s.push_str("</tbody></table></div>\n");
    }
    s.push_str(render_tantrh_cross_links());
    s
}

fn render_tantrh_cross_links() -> &'static str {
    "<section id=\"tantrh-portals\">\n\
<h2>Tantrh Reference and Search Portals</h2>\n\
<ul>\n\
<li><a href=\"https://sharbh.dev/reference/\" rel=\"noopener noreferrer\">Sharbh Reference</a> &middot; <a href=\"https://sharbh.dev/docs/search/\" rel=\"noopener noreferrer\">Sharbh Search</a></li>\n\
<li><a href=\"https://prangri.dev/reference/\" rel=\"noopener noreferrer\">Prangri Reference</a> &middot; <a href=\"https://prangri.dev/docs/search/\" rel=\"noopener noreferrer\">Prangri Search</a></li>\n\
<li><a href=\"https://mandrh.dev/reference/\" rel=\"noopener noreferrer\">Mandrh Reference</a> &middot; <a href=\"https://mandrh.dev/docs/search/\" rel=\"noopener noreferrer\">Mandrh Search</a></li>\n\
</ul>\n\
</section>\n"
}

fn render_gates_page(data: &SiteData, resolver: &UrlResolver) -> String {
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Gates</p>\n\
<div class=\"eyebrow\">{} CANONICAL LEDGER &middot; .srx/gates.yaml</div>\n\
<h1>Gates (G0&ndash;G17) &amp; G2 Benchmarks</h1>\n\
<p class=\"lead\">All {} primary gates and {} post-quantum sub-gates parsed directly from <code>.srx/gates.yaml</code>.</p>\n\
<h2>Primary Gates (G0&ndash;G17)</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Gate</th><th>Wave</th><th>Status</th><th>Threshold</th><th>Evidence</th></tr></thead><tbody>\n",
        resolver.href("/"),
        icon("shield"),
        data.gates.primary.len(),
        data.gates.pqc.len(),
    );
    for g in &data.gates.primary {
        s.push_str(&render_gate_row(g));
    }
    s.push_str("</tbody></table></div>\n<h2>G17 Post-Quantum Sub-Gates</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Sub-Gate</th><th>Wave</th><th>Status</th><th>Threshold</th><th>Evidence</th></tr></thead><tbody>\n");
    for g in &data.gates.pqc {
        s.push_str(&render_gate_row(g));
    }
    s.push_str(&format!(
        "</tbody></table></div>\n<h2>G2 Local LLM Benchmark Manifest ({} Tasks)</h2>\n\
<div class=\"alert alert-warning\"><span class=\"alert-head\">{} <strong>Spec / Harness Only &mdash; Not Yet Executed:</strong></span> <code>tasks.yaml</code> defines {} three-arm tasks (<code>{}</code>) with <code>min_runs: {}</code>. No pass@1 scores exist yet at <code>v{}</code>.</div>\n\
<div class=\"g2-stage\">\n\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-all\" checked>\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-data\">\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-effects\">\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-safety\">\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-interop\">\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-crypto\">\
<input class=\"filter-input\" type=\"radio\" name=\"g2cat\" id=\"g2-cas\">\
<div class=\"filter-bar\">\
<label class=\"filter-pill\" for=\"g2-all\">All ({})</label>\
<label class=\"filter-pill\" for=\"g2-data\">Data Layout</label>\
<label class=\"filter-pill\" for=\"g2-effects\">Effects &amp; State</label>\
<label class=\"filter-pill\" for=\"g2-safety\">Contracts &amp; Errors</label>\
<label class=\"filter-pill\" for=\"g2-interop\">ABI &amp; Framing</label>\
<label class=\"filter-pill\" for=\"g2-crypto\">PQC &amp; Opacity</label>\
<label class=\"filter-pill\" for=\"g2-cas\">Misery UI / MCU</label>\
</div>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>ID</th><th>Category</th><th>Task</th><th>Target LOC</th><th>Prompt Budget</th><th>Verifier</th></tr></thead><tbody>\n",
        data.g2.tasks.len(),
        icon("shield-alert"),
        data.g2.tasks.len(),
        html_escape(&data.g2.arms.join(", ")),
        data.g2.min_runs,
        html_escape(&data.version),
        data.g2.tasks.len(),
    ));
    for t in &data.g2.tasks {
        s.push_str(&format!(
            "<tr data-cat=\"{}\"><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>\n",
            html_escape(&t.category),
            html_escape(&t.id),
            html_escape(&t.category),
            html_escape(&t.title),
            t.target_loc,
            t.prompt_budget_tokens,
            html_escape(&t.verifier),
        ));
    }
    s.push_str("</tbody></table></div>\n</div>\n");
    s
}

#[cfg(test)]
#[test]
fn gate_row_renders_passed_status() -> Result<(), crate::SiteError> {
    let ledger = crate::ingest::parse_gates_yaml(
        "gates:\n  - id: G0\n    status: passed\n    evidence: bench/results.md\n",
    )?;
    let row = render_gate_row(&ledger.primary[0]);
    assert!(row.contains(">Passed</span>"));
    assert!(row.contains("bench/results.md"));
    Ok(())
}

fn render_gate_row(g: &crate::ingest::GateEntry) -> String {
    let (pill_cls, label) = match g.status.as_str() {
        "passed" => ("status-pill--ok", "Passed"),
        "harness_ready" => ("status-pill--ok", "Harness Ready"),
        "scaffold" => ("status-pill--warn", "Scaffold"),
        _ => ("status-pill--info", "Planned"),
    };
    let ev = if g.evidence.starts_with("https://") {
        format!(
            "<a href=\"{}\" rel=\"noopener noreferrer\">{}</a>",
            html_escape(&g.evidence),
            html_escape(&g.evidence.replace("https://github.com/", ""))
        )
    } else {
        format!("<code>{}</code>", html_escape(&g.evidence))
    };
    format!(
        "<tr><td><strong>{}</strong></td><td class=\"nowrap\">{}</td><td><span class=\"status-pill {pill_cls}\">{label}</span></td><td>{}</td><td>{ev}</td></tr>\n",
        html_escape(&g.id),
        html_escape(&g.wave),
        html_escape(&g.threshold),
    )
}

fn render_docs_hub(data: &SiteData, resolver: &UrlResolver) -> String {
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Docs</p>\n\
<div class=\"eyebrow\">{} FULL IN-SITE DOCUMENTATION &middot; {} DOCUMENTS</div>\n\
<h1>Shulni Documentation Hub</h1>\n\
<p class=\"lead\">Read core principles, vision, roadmap, GTM, dossiers, specs, ADRs, brand docs, and governance in-site with Mermaid SVGs and syntax highlighting.</p>\n\
<div class=\"btn-row docs-search-cta\"><a class=\"btn btn-primary\" href=\"{}\">Search All Corpora {}</a></div>\n\
<div class=\"alert alert-note\"><span class=\"alert-head\">{} <strong>Nomenclature Note:</strong></span> <strong>Shulni</strong> and <strong>Prangri</strong> are the canonical product names. Historical Track B docs keep the Sanskrit transliterations <em>Shulini</em> and <em>Pratyangira</em>.</div>\n\
<div class=\"grid grid-3\">\n",
        resolver.href("/"),
        icon("book-open"),
        data.docs.len(),
        resolver.href("/docs/search/"),
        icon("arrow-right"),
        icon("sparkles"),
    );
    for d in &data.docs {
        s.push_str(&format!(
            "<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">{}</div><h3>{}</h3><p class=\"muted\">{}</p></div><span class=\"card-foot\">Read Doc {}</span></a>\n",
            resolver.href(&format!("/docs/{}/", d.slug)),
            html_escape(&d.group),
            html_escape(&d.title),
            html_escape(&d.summary),
            icon("arrow-right"),
        ));
    }
    s.push_str("</div>\n");
    s
}

fn truncate_chars(raw: &str, max: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max {
        let mut out: String = trimmed.chars().take(max).collect();
        out.push_str("...");
        out
    } else {
        trimmed.to_owned()
    }
}

struct SearchEntry {
    kind_code: &'static str,
    kind_label: String,
    pill_class: &'static str,
    title: String,
    meta: String,
    href: String,
}

fn render_search_directory(data: &SiteData, resolver: &UrlResolver) -> String {
    let gate_count = data.gates.primary.len() + data.gates.pqc.len();
    let mut entries =
        Vec::with_capacity(data.docs.len() + data.crates.len() + gate_count + data.g2.tasks.len());

    for d in &data.docs {
        entries.push(SearchEntry {
            kind_code: "doc",
            kind_label: d.group.clone(),
            pill_class: "status-pill--info",
            title: d.title.clone(),
            meta: truncate_chars(&d.summary, 64),
            href: resolver.href(&format!("/docs/{}/", d.slug)),
        });
    }
    for c in &data.crates {
        entries.push(SearchEntry {
            kind_code: "crt",
            kind_label: "Crate".to_owned(),
            pill_class: "status-pill--accent",
            title: c.name.clone(),
            meta: truncate_chars(&c.summary, 64),
            href: resolver.href("/reference/"),
        });
    }
    for g in data.gates.primary.iter().chain(data.gates.pqc.iter()) {
        entries.push(SearchEntry {
            kind_code: "gat",
            kind_label: "Gate".to_owned(),
            pill_class: "status-pill--ok",
            title: format!("{} ({})", g.id, g.wave),
            meta: truncate_chars(&format!("{} · {}", g.status, g.threshold), 64),
            href: resolver.href("/gates/"),
        });
    }
    for t in &data.g2.tasks {
        entries.push(SearchEntry {
            kind_code: "g2",
            kind_label: "G2 Task".to_owned(),
            pill_class: "status-pill--warn",
            title: format!("{}: {}", t.id, t.title),
            meta: format!("{} · {} LOC", t.category, t.target_loc),
            href: resolver.href("/gates/"),
        });
    }
    for k in &data.katas {
        entries.push(SearchEntry {
            kind_code: "doc",
            kind_label: "Kata".to_owned(),
            pill_class: "status-pill--ok",
            title: format!("{}: {}", k.id, k.title),
            meta: truncate_chars(&format!("{} · {}", k.track, k.expected_fail_signature), 64),
            href: resolver.href("/learn/katas/"),
        });
    }

    entries.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.kind_code.cmp(b.kind_code))
            .then_with(|| a.href.cmp(&b.href))
    });

    let total = entries.len();
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Docs</a> / Search</p>\n\
<h1>Shulni Corpus Search Directory ({total} Items)</h1>\n\
<p class=\"lead\">Filter across documents, crates, gates, and G2 tasks with pure CSS and zero JavaScript. Use browser find (Ctrl+F or Cmd+F) for instant text search.</p>\n\
<div class=\"search-stage\">\n",
        resolver.href("/"),
        resolver.href("/docs/")
    );

    let filters: [(&str, &str, usize); 5] = [
        ("all", "All", total),
        ("doc", "Docs", data.docs.len()),
        ("crt", "Crates", data.crates.len()),
        ("gat", "Gates", gate_count),
        ("g2", "G2 Tasks", data.g2.tasks.len()),
    ];
    for (idx, (code, _, _)) in filters.iter().enumerate() {
        let checked = if idx == 0 { " checked" } else { "" };
        s.push_str(&format!(
            "<input class=\"filter-input\" type=\"radio\" name=\"sk\" id=\"sk-{code}\"{checked}>"
        ));
    }
    s.push_str("<div class=\"filter-bar\">");
    for (code, label, count) in filters {
        s.push_str(&format!(
            "<label class=\"filter-pill\" for=\"sk-{code}\">{label} ({count})</label>"
        ));
    }
    s.push_str("</div>\n<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Kind</th><th>Title</th><th>Summary</th></tr></thead><tbody>\n");

    let mut seen_letters = std::collections::BTreeSet::new();
    for e in &entries {
        let row_id = e
            .title
            .chars()
            .find(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| seen_letters.insert(*c))
            .map(|c| format!(" id=\"letter-{c}\""))
            .unwrap_or_default();
        s.push_str(&format!(
            "<tr{row_id} data-k=\"{}\"><td><span class=\"status-pill {}\">{}</span></td><td><a href=\"{}\">{}</a></td><td>{}</td></tr>\n",
            e.kind_code,
            e.pill_class,
            html_escape(&e.kind_label),
            html_escape(&e.href),
            html_escape(&e.title),
            html_escape(&e.meta)
        ));
    }
    s.push_str("</tbody></table></div>\n");
    s.push_str("<div class=\"search-match-bar\"><span>Showing <span class=\"search-match-val\"></span> items &middot; Press Ctrl+F or Cmd+F to filter</span><nav class=\"az-strip\" aria-label=\"Jump by letter\">");
    for ch in seen_letters {
        s.push_str(&format!(
            "<a class=\"az-link\" href=\"#letter-{ch}\">{}</a>",
            ch.to_ascii_uppercase()
        ));
    }
    s.push_str("</nav></div>\n</div>\n");
    if !data.ref_facts.cmds.is_empty()
        || !data.ref_facts.crates.is_empty()
        || !data.ref_facts.diags.is_empty()
        || !data.ref_facts.envs.is_empty()
    {
        let card_codes: &[&str] = &[
            "EFF_LEAK",
            "SN_IR_02",
            "SN_INV_01",
            "C11_NO_CRYPTO",
            "SN_NO_TRAP_VIOLATION",
            "CAS_EFFECT_LOCKED",
        ];
        s.push_str(
            "<h2>Reference Symbols (CLI, Crates, Diagnostics, Environment)</h2>\n\
<p class=\"muted\">Flat uncollapsed table for native browser find (Ctrl+F or Cmd+F) with JavaScript off.</p>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Kind</th><th>Symbol</th><th>Details</th></tr></thead><tbody>\n",
        );
        for c in &data.ref_facts.cmds {
            s.push_str(&format!(
                "<tr id=\"cmd-{}\"><td>cmd</td><td><a href=\"{}#cmd-{}\"><code>{} {}</code></a></td><td>{}</td></tr>\n",
                html_escape(&c.anchor),
                html_escape(&resolver.href("/reference/")),
                html_escape(&c.anchor),
                html_escape(&c.binary),
                html_escape(&c.subcommand),
                html_escape(&c.summary),
            ));
        }
        for cr in &data.ref_facts.crates {
            s.push_str(&format!(
                "<tr id=\"crate-{}\"><td>crate</td><td><a href=\"{}\"><code>{}</code></a></td><td>{}</td></tr>\n",
                html_escape(&cr.name),
                html_escape(&resolver.href("/reference/")),
                html_escape(&cr.name),
                html_escape(&cr.summary),
            ));
        }
        for d in &data.ref_facts.diags {
            let link = if card_codes.contains(&d.code.as_str()) {
                format!(
                    " &middot; <a href=\"{}#{}\">Troubleshooting card</a>",
                    html_escape(&resolver.href("/learn/troubleshooting/")),
                    html_escape(&d.code),
                )
            } else {
                String::new()
            };
            s.push_str(&format!(
                "<tr id=\"diag-{}\"><td>diag</td><td><a href=\"{}#diag-{}\"><code>{}</code></a></td><td><code>{}</code> (auto_fix={}) &middot; {}{}</td></tr>\n",
                html_escape(&d.code),
                html_escape(&resolver.href("/reference/")),
                html_escape(&d.code),
                html_escape(&d.code),
                html_escape(&d.fix_kind),
                d.auto_fix,
                html_escape(&d.summary),
                link,
            ));
        }
        for e in &data.ref_facts.envs {
            s.push_str(&format!(
                "<tr id=\"env-{}\"><td>env</td><td><a href=\"{}#env-{}\"><code>{}</code></a></td><td>{}</td></tr>\n",
                html_escape(&e.name),
                html_escape(&resolver.href("/reference/")),
                html_escape(&e.name),
                html_escape(&e.name),
                html_escape(&e.summary),
            ));
        }
        s.push_str("</tbody></table></div>\n");
    }
    s.push_str(render_tantrh_cross_links());
    s
}

fn render_doc_article(
    data: &SiteData,
    idx: usize,
    doc: &DocPage,
    rendered: &crate::markdown::RenderedDoc,
    resolver: &UrlResolver,
) -> String {
    let mut sidebar = String::from(
        "<aside class=\"doc-sidebar\" aria-label=\"Documentation\">\n<div class=\"sidebar-title\">Documents</div><ul class=\"doc-nav-list\">\n",
    );
    for d in &data.docs {
        let cur = if d.slug == doc.slug {
            " aria-current=\"page\""
        } else {
            ""
        };
        sidebar.push_str(&format!(
            "<li><a href=\"{}\"{cur}>{}</a></li>\n",
            resolver.href(&format!("/docs/{}/", d.slug)),
            html_escape(&d.title)
        ));
    }
    sidebar.push_str("</ul></aside>\n");

    let mut toc_html = String::new();
    if !rendered.toc.is_empty() {
        toc_html.push_str("<aside class=\"doc-toc\" aria-label=\"On this page\"><div class=\"sidebar-title\">On This Page</div><ul>\n");
        for item in &rendered.toc {
            let cls = if item.level == 3 {
                " class=\"toc-h3\""
            } else {
                ""
            };
            toc_html.push_str(&format!(
                "<li><a{cls} href=\"#{}\">{}</a></li>\n",
                html_escape(&item.slug),
                html_escape(&item.text)
            ));
        }
        toc_html.push_str("</ul></aside>\n");
    }

    let prev_link = if idx > 0 {
        let p = &data.docs[idx - 1];
        format!(
            "<a href=\"{}\"><span class=\"doc-pager-dir\">Previous</span><strong>{}</strong></a>",
            resolver.href(&format!("/docs/{}/", p.slug)),
            html_escape(&p.title)
        )
    } else {
        "<span></span>".to_owned()
    };
    let next_link = if idx + 1 < data.docs.len() {
        let n = &data.docs[idx + 1];
        format!(
            "<a class=\"doc-pager-next\" href=\"{}\"><span class=\"doc-pager-dir\">Next</span><strong>{}</strong></a>",
            resolver.href(&format!("/docs/{}/", n.slug)),
            html_escape(&n.title)
        )
    } else {
        "<span></span>".to_owned()
    };

    format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Docs</a> / {}</p>\n\
<div class=\"doc-layout\">{sidebar}<article class=\"doc-article\">\
<div class=\"doc-meta-bar\"><span class=\"status-pill status-pill--accent\">{}</span><span>{} min read</span><span>Source: <a href=\"https://github.com/Tantrh/shulni/blob/main/{}\" rel=\"noopener noreferrer\"><code>{}</code></a></span></div>\
{}\n<nav class=\"doc-pager\" aria-label=\"Document pagination\">{prev_link}{next_link}</nav>\
</article>{toc_html}</div>\n",
        resolver.href("/"),
        resolver.href("/docs/"),
        html_escape(&doc.title),
        html_escape(&doc.group),
        rendered.read_minutes,
        html_escape(&doc.rel_path),
        html_escape(&doc.rel_path),
        rendered.html,
    )
}

fn render_studio_page(bundle: &WaveBundle, island_enabled: bool, resolver: &UrlResolver) -> String {
    let default_src = "pub fn add_pair(a: I64, b: I64) -> I64 ! {} {\n    a + b\n}\n";
    let fallback_out = bundle
        .modules
        .first()
        .map(|m| m.c11_source.lines().take(24).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let initial_status = if island_enabled {
        "Initializing SRI-pinned sn-island WASM compiler studio (0 Hz idle)..."
    } else {
        "Static build (0 B JS / 0 B WASM). Showing build-time C11 excerpt from probes/blood/main.sn."
    };
    format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Learn</a> / Live Compiler Studio</p>\n\
<div class=\"eyebrow\">WAVE 2B &middot; EVENT-DRIVEN RUST-WASM ISLAND &middot; 0 HZ IDLE</div>\n\
<h1>Shulni Live Compiler Studio</h1>\n\
<p class=\"lead\">Runs the real pure-Rust <code>srx-sn</code> frontend, effect checker, and ISO C11 emitter inside a sandboxed WebAssembly island. Press Compile or Ctrl/Cmd+Enter.</p>\n\
<div id=\"studio-stage\" class=\"nx-island-stage\">\n\
<div class=\"sn-studio-grid\">\n\
<div class=\"sn-studio-bar\">\n\
<label class=\"sn-studio-field\" for=\"sn-preset\">Preset<select id=\"sn-preset\" class=\"sn-studio-select\">\
<option value=\"0\" data-sn=\"pub fn add_pair(a: I64, b: I64) -&gt; I64 ! &#123;&#125; &#123;&#10;    a + b&#10;&#125;&#10;\" selected>Pure Adder (! &#123;&#125;)</option>\
<option value=\"1\" data-sn=\"extern fn log_tick(v: I64) -&gt; I64 ! &#123; Io &#125;;&#10;&#10;pub fn step(v: I64) -&gt; I64 ! &#123; Io &#125; &#123;&#10;    log_tick(v)&#10;&#125;&#10;\">Effectful Io Probe</option>\
<option value=\"2\" data-sn=\"extern fn log_tick(v: I64) -&gt; I64 ! &#123; Io &#125;;&#10;&#10;pub fn leaky(v: I64) -&gt; I64 ! &#123;&#125; &#123;&#10;    log_tick(v)&#10;&#125;&#10;\">Reject: EFF_LEAK</option>\
<option value=\"3\" data-sn=\"@crypto_leaf&#10;pub fn kem_step() -&gt; U64 ! &#123;&#125; &#123;&#10;    0&#10;&#125;&#10;\">Reject: C11_NO_CRYPTO</option>\
<option value=\"4\" data-sn=\"@no_trap&#10;pub fn safe_div(n: U64, d: U64) -&gt; U64 ! &#123;&#125; requires d &gt; 0 else 0 &#123;&#10;    n / d&#10;&#125;&#10;\">Seam Contract (@no_trap)</option>\
<option value=\"5\" data-sn=\"@no_trap&#10;pub fn raw_div(n: U64, d: U64) -&gt; U64 ! &#123;&#125; &#123;&#10;    n / d&#10;&#125;&#10;\">Reject: SN_NO_TRAP_VIOLATION</option>\
<option value=\"6\" data-sn=\"@no_trap&#10;pub fn safe_step(x: U64) -&gt; U64 ! &#123;&#125; requires x &lt; 10 else 0 ensures result &gt; 0 &#123;&#10;    x + 1&#10;&#125;&#10;\">Contract: requires + ensures (@no_trap)</option>\
<option value=\"7\" data-sn=\"pub fn bump(x: U64) -&gt; U64 ! &#123;&#125; &#123;&#10;    let mut y: U64 = x;&#10;    y&#10;&#125;&#10;\">Mechanical Fix (let mut)</option>\
</select></label>\n\
<label class=\"sn-studio-field\" for=\"sn-mode\">Output Mode<select id=\"sn-mode\" class=\"sn-studio-select\">\
<option value=\"0\" selected>Strict ISO C11 (.c)</option>\
<option value=\"1\">ABI Header (.h)</option>\
<option value=\"2\">edit-CAS Sidecar (YAML)</option>\
<option value=\"3\">Summary (JSONL)</option>\
<option value=\"4\">LSP Fix Plan (JSON)</option>\
<option value=\"5\">Apply Mechanical Fixes (Shulni)</option>\
</select></label>\n\
<button type=\"button\" id=\"sn-run\" class=\"btn btn-primary\">Compile Shulni</button>\n\
</div>\n\
<label class=\"sn-studio-field\" for=\"sn-src\">Shulni Source (<code>studio.sn</code>)<textarea id=\"sn-src\" class=\"sn-studio-editor\" rows=\"11\" spellcheck=\"false\">{}</textarea></label>\n\
</div>\n\
<div class=\"nx-island-controls\">\n\
<div class=\"nx-studio-actions\"><button type=\"button\" class=\"btn nx-studio-btn\" id=\"studio-copy\">Copy Permalink</button><button type=\"button\" class=\"btn nx-studio-btn\" id=\"studio-reset\">Reset Defaults</button></div>\n\
<output id=\"studio-status\" class=\"nx-studio-banner\" data-state=\"ok\" aria-live=\"polite\">{initial_status}</output>\n\
{flow_svg}\
<pre id=\"studio-out\" class=\"sn-studio-out\"><code>{}</code></pre>\n\
<a class=\"btn\" href=\"{}\">Back to Learn Hub</a>\n\
</div>\n</div>\n\
<section class=\"reveal-card\" aria-label=\"Compiler proof cards\">\n\
<div class=\"eyebrow\"><span class=\"status-pill status-pill--info\">Real Compiler Front-End &middot; SMT Proof Runs Locally</span> &middot; 0 B JS Proof Card</div>\n\
<h2>Self-Compile, G15 Auto-Fix, and PQC Exclusion</h2>\n\
<p class=\"muted\">Browser studio runs the pure-Rust <code>srx-sn</code> front-end and C11 emitter directly. Full formal proofs run locally through <code>cargo xtask</code> and <code>srx-sn</code>.</p>\n\
<div class=\"table-scroll\"><table><thead><tr><th>Proof Track</th><th>Contract</th><th>Local Command / Rule</th></tr></thead><tbody>\
<tr><td>Self-Compile Determinism</td><td><code>stage1 == stage2</code> verified in Wave 4</td><td>Strict ISO C11 bootstrap parity check</td></tr>\
<tr><td><code>G15</code> Mechanical Auto-Fix</td><td>Modes 4&ndash;5 run <code>srx-sn::inspect::build_preparse_mechanical_repairs</code> and <code>FixKind</code> repair plans live in WASM (<code>1/7</code> <code>FixKind</code> auto-fixes; <code>6/7</code> require human review)</td><td><code>srx-sn fix</code> repairs <code>let mut</code> and <code>-&gt; ()</code></td></tr>\
<tr><td><code>?</code> <code>Err</code>-Exit Postconditions</td><td><code>ensures</code> checked on <code>Err</code> return paths</td><td><code>cargo xtask verify stdlib --summary</code> (optional <code>cvc5</code> Lane V2)</td></tr>\
<tr><td>PQC Zeroization Boundary</td><td><code>G17.3</code> blocks <code>zeroize</code> / <code>@crypto_leaf</code> in C11</td><td>Emits <code>C11_NO_CRYPTO</code> fail-closed diagnostic</td></tr>\
</tbody></table></div>\n\
</section>\n",
        resolver.href("/"),
        resolver.href("/learn/"),
        html_escape(default_src),
        html_escape(&fallback_out),
        resolver.href("/learn/"),
        flow_svg = crate::nx::render_flow(&crate::nx::NxFlow {
            id: "sn-flow",
            aria_label: "Shulni compiler lowering pipeline",
            nodes: &[
                crate::nx::NxFlowNode {
                    id: "sn-f1",
                    eyebrow: "01 Frontend",
                    title: "Lexer & AST",
                    sub: "studio.sn",
                    tone: crate::nx::NxTone::Info,
                },
                crate::nx::NxFlowNode {
                    id: "sn-f2",
                    eyebrow: "02 Checker",
                    title: "Effect & Safety",
                    sub: "Effect / Safety OK",
                    tone: crate::nx::NxTone::Ok,
                },
                crate::nx::NxFlowNode {
                    id: "sn-f3",
                    eyebrow: "03 Memory",
                    title: "Arena Frame",
                    sub: "Bounded Frame",
                    tone: crate::nx::NxTone::Info,
                },
                crate::nx::NxFlowNode {
                    id: "sn-f4",
                    eyebrow: "04 Emitter",
                    title: "Target Output",
                    sub: "Strict ISO C11 (.c)",
                    tone: crate::nx::NxTone::Ok,
                },
            ],
        }),
    )
}

fn render_flagship_body(slug: &str, enabled: bool, resolver: &UrlResolver) -> String {
    let (title, lead, genre_tag, start_lbl, controls_note, ma_l, mb_l, alts) = match slug {
        "crucible" => (
            "FOUNDRY: ALLOY CRUCIBLE",
            "Refractive crystal Match-3 with brass conveyor row, falling alloy ingots, and special combo chains.",
            "Match-3 (8x8)",
            "Ignite Crucible",
            "Drag or tap two adjacent alloys. Clear seals and reach the crucible score target.",
            "Moves",
            "Seals",
            [
                ("forge", "FOUNDRY RAIL"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "anvil" => (
            "FORGE ANVIL",
            "3D physics Brick-Breaker with molten slag armor, twin laser bolts, and refractive alloy crystals.",
            "Brick-Breaker (3D)",
            "Ignite Anvil",
            "Arrows/A/D or move pointer to steer paddle. Space launches ball or fires lasers.",
            "Lives",
            "Bricks",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "citadel" => (
            "ALLOY CITADEL",
            "3D Tactical Tower Defense with heated slag moat burn DPS, Relay beacons, and 8 enemy waves.",
            "Tower Defense (3D)",
            "Deploy Citadel",
            "Click pad or Arrows/WASD + Space to build/upgrade. B or 1-4 selects tower.",
            "Wave",
            "Credits",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "piston" => (
            "FORGE PISTON",
            "3D Tactical Pinball with Magma Boost 6s overdrive (+45% bumper score), drop targets, and neon slingshots.",
            "Pinball (3D)",
            "Launch Piston",
            "Space/Down launches plunger. Left/Right (A/D or Z//) flip; B nudges.",
            "Balls",
            "Mult",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "turbo" => (
            "FORGE TURBO",
            "3D isometric drift racer with Thermal Nitro afterburner (+28% top speed) and ghost pace craft.",
            "Drift Racer (3D)",
            "Start Turbo",
            "Up/W accelerates, Left/Right steer, Space drifts, B fires Nitro.",
            "Lap",
            "Nitro",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "starforge" => (
            "FORGE NOVA",
            "3D space rail-shooter with Plasma Slag piercing bolts, tumbling asteroids, and Dreadnought cores.",
            "Rail-Shooter (3D)",
            "Launch Nova",
            "Arrows/WASD fly, Space fires twin plasma bolts, B triggers Nova Roll.",
            "Hull",
            "Energy",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagputt" => (
            "FORGE PUTT",
            "3D isometric mini-golf with MagmaBumper rebound hazards, moving sweeper gates, and 3 multi-stage holes.",
            "Mini-Golf (3D)",
            "Tee Off",
            "Arrows/A/D aim, Up/Down power, Space putts (or aim/click canvas).",
            "Hole",
            "Strokes",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagcue" => (
            "FORGE CUE",
            "3D isometric billiards with PowerBreak high-energy breaks, double-pot bonus, and 3 multi-stage racks.",
            "Billiards (3D)",
            "Break Rack",
            "Arrows/A/D aim, Up/Down power, Space shoots (or aim/click canvas). B toggles Fine Aim.",
            "Left",
            "Shots",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagbowl" => (
            "FORGE BOWL",
            "3D ten-pin bowling with Heavy Strike molten momentum physics and domino pin scatter.",
            "Bowling (3D)",
            "Roll Frame",
            "Arrows/A/D aim and spin, Up/Down power, Space bowls (or aim/click canvas). B toggles Heavy Strike.",
            "Frame",
            "Pins",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slaghockey" => (
            "FORGE RINK",
            "3D air hockey with Molten Slapshot power bursts and first-to-7 arena matches.",
            "Air Hockey (3D)",
            "Drop Puck",
            "Mouse or WASD/Arrows steer mallet, Space/click arms Molten Slapshot, B toggles guide. First to 7.",
            "YOU",
            "CPU",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagstack" => (
            "FORGE STACK",
            "3D tetromino stacker with Molten Row bonus clears and melt row purge.",
            "Stacker (3D)",
            "Start Stack",
            "A/D shift, W/Up rotate, S/Down soft drop, Space hard drop, B Molten Row melt. 40 lines.",
            "Lines",
            "Level",
            [
                ("forge", "FOUNDRY RAIL"),
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagmaze" => (
            "FORGE MAZE",
            "3D neon corridor maze with wraparound tunnels, Power Cores, 4 AI Sentinels, and Molten Trail.",
            "Neon Maze (3D)",
            "Start Maze",
            "WASD/Arrows move, collect Power Cores to stun Sentinels, B Molten Trail. Clear the maze.",
            "Pellets",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
            ],
        ),
        "slagcycle" => (
            "FORGE CYCLE",
            "3D neon light-cycles arena with solid light-ribbons, 3 AI rivals, turbo boost, and Slag Burn.",
            "Light-Cycles (3D)",
            "Start Cycle",
            "A/D or Left/Right steer 90 deg, W/Up turbo, Space/B Slag Burn melts enemy ribbons.",
            "Rivals",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
        "slagroll" => (
            "FORGE ROLL",
            "3D neon marble sky-run with moving bridges, bumpers, boost pads, data-gems, and Slag Anchor.",
            "Marble Sky-Run (3D)",
            "Start Roll",
            "WASD/Arrows tilt marble, Space/B activates Slag Anchor molten grip. Reach the goal vortex.",
            "Gems",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagcycle", "FORGE CYCLE"),
            ],
        ),
        "slagcross" => (
            "FORGE CROSS",
            "3D neon lane-hopper with hover-traffic, plasma river rafts, laser rail, and Slag Bridge.",
            "Neon Lane-Hopper (3D)",
            "Start Cross",
            "WASD/Arrows hop lanes, Space/B deploys Slag Bridge over plasma river. Reach sanctuary.",
            "Row",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagroll", "FORGE ROLL"),
            ],
        ),
        "slagtank" => (
            "FORGE TANK",
            "3D neon tank arena with ricochet shells, cover monoliths, patrol tanks, and Slag Mortar.",
            "Neon Tank Arena (3D)",
            "Start Tank",
            "Arrows/WASD drive and steer, Space/click fires shell, B fires Slag Mortar volley.",
            "Foes",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagcross", "FORGE CROSS"),
            ],
        ),
        "slaghop" => (
            "FORGE HOP",
            "3D neon iso-pyramid with stepped cubes, Warp Discs, chasing orbs, and Slag Stamp.",
            "Neon Iso-Pyramid (3D)",
            "Start Hop",
            "WASD/Arrows hop diagonals across the pyramid, Space/B triggers Slag Stamp.",
            "Lit",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagtank", "FORGE TANK"),
            ],
        ),
        "slaginvade" => (
            "FORGE INVADE",
            "3D neon formation defender with 40 sculpted invaders, diving raiders, bunkers, and Slag Barrage.",
            "Neon Formation Invaders (3D)",
            "Start Invade",
            "Arrows/AD strafe, Space/click fires plasma, B triggers Slag Barrage.",
            "Wave",
            "Left",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slaghop", "FORGE HOP"),
            ],
        ),
        "slagbomber" => (
            "FORGE BOMBER",
            "3D neon grid bomber with destructible crates, chain blasts, hover-drones, and Slag Chain.",
            "Neon Grid Bomber (3D)",
            "Start Bomber",
            "WASD/Arrows move, Space/click drops bomb, B detonates Slag Chain.",
            "Sector",
            "Drones",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slaginvade", "FORGE INVADE"),
            ],
        ),
        "slagmissile" => (
            "FORGE MISSILE",
            "3D ballistic missile defense with 6 geodesic cities, MIRV splitters, and Slag Flak.",
            "Neon Sky Shield (3D)",
            "Launch Shield",
            "Mouse or WASD/Arrows aim reticle, Space/click launches interceptor, B arms Slag Flak.",
            "Wave",
            "Cities",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagmeteor", "FORGE METEOR"),
            ],
        ),
        "slaglander" => (
            "FORGE LANDER",
            "3D lunar descent with crosswind, finite fuel, 3 landing pads, and Slag Burn.",
            "Neon Lunar Lander (3D)",
            "Begin Descent",
            "A/D tilt, Space/W thrusts, S levels, B fires Slag Burn.",
            "Sector",
            "Fuel",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagmissile", "FORGE MISSILE"),
            ],
        ),
        "slagviper" => (
            "FORGE VIPER",
            "3D centipede shooter with splitting viper chains, fungal crystal columns, spider bonus, and Slag Pierce.",
            "Neon Fungal Viper (3D)",
            "Start Hunt",
            "Mouse or WASD/Arrows move turret, Space/click fires, B activates Slag Pierce.",
            "Sector",
            "Segs",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slaglander", "FORGE LANDER"),
            ],
        ),
        "slagvortex" => (
            "FORGE VORTEX",
            "3D geometric tube shooter with 12-lane web tunnels, Flippers, Tankers, Pulsars, and Slag Beam.",
            "Neon Web Vortex (3D)",
            "Enter Vortex",
            "A/D or mouse orbits rim, Space/click fires, B triggers Slag Beam.",
            "Sector",
            "Left",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagviper", "FORGE VIPER"),
            ],
        ),
        "slagdig" => (
            "FORGE DIG",
            "3D subterranean tunneler with mineral strata, inflation harpoon, falling boulders, and Slag Drill.",
            "Neon Subterranean Dig (3D)",
            "Start Dig",
            "WASD/Arrows tunnel, Space/click pumps harpoon, B triggers Slag Drill.",
            "Sector",
            "Foes",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagvortex", "FORGE VORTEX"),
            ],
        ),
        "slagdefend" => (
            "FORGE DEFEND",
            "3D wrap-around horizon planet defender with colonist rescue, Landers, Mutants, minimap radar, and Slag Beam.",
            "Neon Horizon Defender (3D)",
            "Start Defend",
            "A/D thrust, W/S altitude, Space/click fires plasma, B activates Slag Beam.",
            "Hulls",
            "Colonists",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdig", "FORGE DIG"),
            ],
        ),
        "slagjoust" => (
            "FORGE JOUST",
            "3D wrap-around aerial lance dueler with suspended neon platforms, hatching eggs, rival knights, and Slag Thermal.",
            "Neon Sky Joust (3D)",
            "Start Joust",
            "A/D steer, Space/W flaps wings, S dives, B triggers Slag Thermal.",
            "Lives",
            "Foes",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdefend", "FORGE DEFEND"),
            ],
        ),
        "slagclimb" => (
            "FORGE CLIMB",
            "3D industrial neon girder climber with sloped decks, plasma ladders, rolling energy barrels, Neon Hammer, and Slag Shield.",
            "Neon Girder Climb (3D)",
            "Start Climb",
            "A/D run girders, W/S climb ladders, Space jumps barrels, B fires Slag Shield.",
            "Lives",
            "Barrels",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagjoust", "FORGE JOUST"),
            ],
        ),
        "slagblitz" => (
            "FORGE BLITZ",
            "3D neon arena survivor with Grunt drones, knockback Hulks, Electrode pylons, ally rescue chains, and Slag Sweep.",
            "Neon Arena Blitz (3D)",
            "Enter Arena",
            "WASD/Arrows move and aim, Space/click fires plasma, B triggers Slag Sweep.",
            "Lives",
            "Grunts",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagclimb", "FORGE CLIMB"),
            ],
        ),
        "slagslice" => (
            "FORGE SLICE",
            "3D neon territory slicer with perimeter Sparx drones, roaming Qix core, flood-fill claims, and Slag Shield.",
            "Neon Territory Slice (3D)",
            "Carve Grid",
            "WASD/Arrows move, Space+direction carves territory, Shift/B activates Slag Shield.",
            "Lives",
            "Claimed",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagblitz", "FORGE BLITZ"),
            ],
        ),
        "slagburst" => (
            "FORGE BURST",
            "3D neon odd-r hex orb cannon with bank-shot aim guide, BFS cluster clear, ceiling anchor drops, and Slag Bomb.",
            "Neon Orb Burst (3D)",
            "Fire Cannon",
            "A/D or Arrows aim cannon, Space fires orb, B arms Slag Bomb blast.",
            "Lives",
            "Orbs",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagslice", "FORGE SLICE"),
            ],
        ),
        "slagdash" => (
            "FORGE DASH",
            "3D neon subterranean cavern digger with falling boulders, diagonal roll physics, firefly patrols, and Slag Blast.",
            "Neon Gem Dash (3D)",
            "Start Dash",
            "WASD/Arrows dig caverns, push boulders, gather gems; B triggers Slag Blast.",
            "Lives",
            "Gems",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagburst", "FORGE BURST"),
            ],
        ),
        "slagslide" => (
            "FORGE SLIDE",
            "3D neon ice-block slider arena with kickable sliding blocks, drone crush chains, diamond triad bonus, and Slag Melt.",
            "Neon Ice Slide (3D)",
            "Start Slide",
            "WASD/Arrows move, Space kicks or shatters ice blocks, B triggers Slag Melt.",
            "Lives",
            "Drones",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdash", "FORGE DASH"),
            ],
        ),
        "slagvial" => (
            "FORGE VIAL",
            "3D neon capsule-and-virus purge chamber with 4-cell run clears, floating-pill gravity cascades, and Slag Sterilize.",
            "Neon Vial Purge (3D)",
            "Start Vial",
            "A/D move capsule, Space rotates, S soft-drops, W hard-drops, B triggers Slag Sterilize.",
            "Viruses",
            "Chain",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagslide", "FORGE SLIDE"),
            ],
        ),
        "slagraid" => (
            "FORGE RAID",
            "3D vertical-scrolling canyon jet raid with banking channels, fuel depots, bridge runs, and Slag Napalm.",
            "Neon Canyon Raid (3D)",
            "Start Raid",
            "A/D bank jet, W/S throttle, Space fires plasma, B triggers Slag Napalm.",
            "Fuel",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagvial", "FORGE VIAL"),
            ],
        ),
        "slaglode" => (
            "FORGE LODE",
            "3D neon dig-and-escape vault platformer with brick pits, patrolling sentries, gold exits, and Slag Cavity.",
            "Neon Lode Run (3D)",
            "Start Lode",
            "A/D move, W/S climb, Space digs ahead, B triggers Slag Cavity.",
            "Gold",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagraid", "FORGE RAID"),
            ],
        ),
        "slagrover" => (
            "FORGE ROVER",
            "3D side-scrolling lunar patrol buggy with crater jumps, boulders, saucers, twin cannons, and Slag Turbo.",
            "Neon Lunar Patrol (3D)",
            "Start Rover",
            "A/D speed, W/Up jumps craters, Space fires dual plasma, B triggers Slag Turbo.",
            "Dist",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slaglode", "FORGE LODE"),
            ],
        ),
        "slagheli" => (
            "FORGE HELI",
            "3D side-view rescue helicopter with bunker cracking, hostage airlift, AA tanks, drones, and Slag Rotor.",
            "Neon Choplifter (3D)",
            "Start Heli",
            "A/D fly, W/S climb or descend, Space fires cannon, B triggers Slag Rotor.",
            "Saved",
            "Cabin",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagrover", "FORGE ROVER"),
            ],
        ),
        "slaglift" => (
            "FORGE LIFT",
            "3D multi-floor skyscraper spy heist with elevator shafts, red intel doors, guards, and Slag Drop.",
            "Neon Elevator Action (3D)",
            "Start Lift",
            "A/D move, W/S ride lifts or duck, Space fires pulse, B triggers Slag Drop.",
            "Intel",
            "Floor",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagheli", "FORGE HELI"),
            ],
        ),
        "slagdive" => (
            "FORGE DIVE",
            "3D deep-sea submarine rescue with oxygen gauge, divers, sharks, rival subs, torpedoes, and Slag Torpedo.",
            "Neon Abyss Rescue (3D)",
            "Start Dive",
            "A/D swim, W/S surface or dive, Space fires torpedo, B triggers Slag Torpedo.",
            "O2",
            "Crew",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slaglift", "FORGE LIFT"),
            ],
        ),
        "slagdome" => (
            "FORGE DOME",
            "3D orbital ring siege with 3 concentric counter-rotating shields, central plasma core, homing mines, and Slag Nova.",
            "Neon Star Castle (3D)",
            "Launch Siege",
            "A/D rotate, W/Up thrust, Space fires plasma, B triggers Slag Nova.",
            "Segs",
            "Lives",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdive", "FORGE DIVE"),
            ],
        ),
        "slagfort" => (
            "FORGE FORT",
            "3D isometric fortress trench assault with altitude shadow, barrier gates, fuel silos, turrets, and Slag Salvo.",
            "Neon Fortress (3D)",
            "Launch Assault",
            "A/D bank, W/Up climb altitude, Space fires plasma, B triggers Slag Salvo.",
            "Fuel",
            "Alt",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdome", "FORGE DOME"),
            ],
        ),
        "slagdisc" => (
            "FORGE DISC",
            "3D dual-court light-disc duel with bank-shot ricochets, shatterable barrier shields, parry deflects, and Slag Split.",
            "Neon Disc (3D)",
            "Launch Duel",
            "A/D move deck, Space throws disc, S parries, B triggers Slag Split.",
            "Shields",
            "Parries",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagfort", "FORGE FORT"),
            ],
        ),
        "slagchef" => (
            "FORGE CHEF",
            "3D multi-floor girder kitchen slab-cascade platformer with ladders, pepper cloud stuns, chasing drones, and Slag Drop.",
            "Neon Chef (3D)",
            "Open Kitchen",
            "A/D walk, W/S ladders, E pepper cloud, B triggers Slag Drop.",
            "Seated",
            "Pepper",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagdisc", "FORGE DISC"),
            ],
        ),
        "slagserve" => (
            "FORGE SERVE",
            "3D parallel-counter synth-bar arcade with advancing patrons, sliding energy mugs, returning empty catches, and Slag Pour.",
            "Neon Serve (3D)",
            "Synth Bar",
            "W/S switch bars, A/D slide, E pours mug, B triggers Slag Pour.",
            "Served",
            "Caught",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagchef", "FORGE CHEF"),
            ],
        ),
        "slagrally" => (
            "FORGE RALLY",
            "3D maze-chase flag-rally arcade with fuel budgets, smoke screens, pursuing chasers, and Slag Turbo.",
            "Neon Rally (3D)",
            "Neon Circuit",
            "WASD drive, E smoke screen, B triggers Slag Turbo.",
            "Flags",
            "Fuel",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagserve", "FORGE SERVE"),
            ],
        ),
        "slagpipe" => (
            "FORGE PIPE",
            "3D conduit routing grid with plasma fluid flow, cross-pipe bonuses, preview queue, and Slag Cross.",
            "Neon Pipe (3D)",
            "Conduit Grid",
            "WASD move cursor, E places pipe, B triggers Slag Cross.",
            "Flow",
            "Goal",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagrally", "FORGE RALLY"),
            ],
        ),
        "slagsweep" => (
            "FORGE SWEEP",
            "3D hazard-grid minesweeper defusal arcade with flood reveal, flag chords, and Slag Scan.",
            "Neon Sweep (3D)",
            "Hazard Grid",
            "A/D move X, Down moves Y, Space reveals, E flags, B triggers Slag Scan.",
            "Safe",
            "Goal",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagpipe", "FORGE PIPE"),
            ],
        ),
        "slagmeteor" => (
            "FORGE METEOR",
            "3D toroidal meteor field with 3-tier splitting polyhedra, saucers, and Slag Nova.",
            "Neon Vector Meteor Field (3D)",
            "Start Meteor",
            "A/D rotate, W/Up thrust, Space/click fires plasma, B triggers Slag Nova.",
            "Field",
            "Rocks",
            [
                ("forge", "FORGE RUNNER"),
                ("crucible", "CRUCIBLE MATCH"),
                ("anvil", "ANVIL BREAKER"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagbomber", "FORGE BOMBER"),
            ],
        ),
        _ => (
            "FOUNDRY RAIL",
            "3-lane WebGL2 PBR endless runner with thermal updrafts, swinging crane ladles, and 12-bone rig.",
            "Endless Runner",
            "Ignite Rail",
            "Arrows/WASD or swipe lanes. Space jumps, Down rolls, B activates Hoverboard.",
            "Dist",
            "Orbs",
            [
                ("crucible", "ALLOY CRUCIBLE"),
                ("anvil", "FORGE ANVIL"),
                ("citadel", "ALLOY CITADEL"),
                ("piston", "FORGE PISTON"),
                ("turbo", "FORGE TURBO"),
                ("starforge", "FORGE NOVA"),
                ("slagputt", "FORGE PUTT"),
                ("slagcue", "FORGE CUE"),
                ("slagbowl", "FORGE BOWL"),
                ("slaghockey", "FORGE RINK"),
                ("slagstack", "FORGE STACK"),
                ("slagmaze", "FORGE MAZE"),
            ],
        ),
    };
    let mut alt_links = String::new();
    for (s, lbl) in alts {
        alt_links.push_str(&format!(
            " <a class=\"btn\" href=\"{}\">Switch to {lbl} {}</a>",
            resolver.href(&format!("/learn/{s}/")),
            icon("arrow-right"),
        ));
    }
    let pills = if enabled {
        "<span class=\"status-pill status-pill--accent\">WebGL2 PBR WASM</span> <span class=\"status-pill status-pill--info\">SHA-256 SRI</span>"
    } else {
        "<span class=\"status-pill status-pill--accent\">0 B JS Preview</span> <span class=\"status-pill status-pill--info\">Build with --flagship-dir</span>"
    };
    let (kata_id, kata_title) = match slug {
        "crucible" => ("02-secret-opacity", "Compare Secrets in Constant Time"),
        "anvil" => ("03-yield-lock", "Avoid Holding Locks Across Yield"),
        "citadel" => ("04-arena-budget", "Enforce RP2350 SRAM Arena Budget"),
        "piston" => ("05-edit-cas-lease", "Verify edit-CAS Function Lease"),
        "turbo" => ("06-ct-zeroize", "Zeroize Secret Buffers"),
        "starforge" => ("07-wasm-pool", "Reuse WASM Scratch Locals"),
        "slagputt" => ("08-enum-exhaust", "Verify Exhaustive Enum Match"),
        "slagcue" => ("09-borrow-yield", "Block Mutable Borrow Across Yield"),
        "slagbowl" => ("10-smt-timeout", "Clamp SMT Timeout Fail-Closed"),
        "slaghockey" => ("11-c11-ident-guard", "Guard Emitted C11 Identifiers"),
        "slagstack" => ("12-pqc-torsion-reject", "Reject Degenerate Ed25519 Keys"),
        "slagmaze" => ("13-wasm-table-cap", "Cap WASM Table Growth Fail-Closed"),
        "slagcycle" => ("14-arena-ring-cap", "Guard Ring Buffer Capacity"),
        "slagroll" => ("15-fixed-slope-clamp", "Clamp Fixed-Point Slope Bounds"),
        "slagcross" => ("16-bridge-ttl-cap", "Enforce Molten Bridge TTL Bounds"),
        "slagtank" => (
            "17-mortar-spread-clamp",
            "Clamp Slag Mortar Spread and Heat",
        ),
        "slaghop" => ("18-tile-flip-saturation", "Saturate Pyramid Tile Flip"),
        "slaginvade" => (
            "19-bunker-cell-erosion",
            "Saturate Bunker Damage and Repair",
        ),
        "slagbomber" => ("20-chain-detonation-bfs", "Chain Bomb Detonations with BFS"),
        "slagmeteor" => (
            "21-meteor-split-budget",
            "Cap Meteor Splits by Tier and Budget",
        ),
        "slagmissile" => ("22-silo-ammo-dispatch", "Dispatch Nearest Loaded Silo"),
        "slaglander" => ("23-fuel-burn-saturating", "Burn Fuel With Saturating Math"),
        "slagviper" => ("24-crystal-node-decay", "Decay Fungal Crystal Node"),
        "slagvortex" => ("25-tanker-lane-split", "Split Tanker Into Adjacent Lanes"),
        "slagdig" => ("26-pump-inflate-pop", "Inflate And Pop Harpoon Target"),
        "slagdefend" => ("27-colonist-drop-bonus", "Compute Colonist Rescue Bonus"),
        "slagjoust" => ("28-egg-pickup-streak", "Score Egg Pickup Streak"),
        "slagclimb" => ("29-barrel-jump-bonus", "Score Barrel Jump Combo"),
        "slagblitz" => ("30-hulk-knockback-clamp", "Apply Clamped Hulk Knockback"),
        "slagslice" => ("31-perimeter-walk-step", "Wrap Perimeter Walk Index"),
        "slagburst" => ("32-wall-bounce-x", "Reflect Shot X Between Side Walls"),
        "slagdash" => ("33-push-boulder-rule", "Validate Horizontal Boulder Push"),
        "slagslide" => ("34-diamond-line-check", "Check Contiguous Diamond Triad"),
        "slagvial" => ("35-capsule-rotate-fit", "Rotate Capsule Second Cell"),
        "slagraid" => ("36-fuel-burn-step", "Step Fuel Drain and Depot Refill"),
        "slaglode" => ("37-pit-refill-timer", "Step Pit Refill Timers"),
        "slagrover" => ("38-crater-span-check", "Compute Clamped Crater Span"),
        "slagheli" => (
            "39-landing-speed-check",
            "Check Safe Heli Touchdown Velocity",
        ),
        "slaglift" => ("40-intel-door-quota", "Check Intel Door Extraction Quota"),
        "slagdive" => ("41-crew-manifest-cap", "Cap Rescued Diver Boarding"),
        "slagdome" => ("42-ring-regen-check", "Check Defense Ring Regeneration"),
        "slagfort" => ("43-silo-fuel-refill", "Cap Fuel Silo Refill"),
        "slagdisc" => ("44-parry-window-boost", "Boost Parry Counter Speed"),
        "slagchef" => ("45-pepper-charge-use", "Spend Pepper Cloud Charge"),
        "slagserve" => ("46-mug-catch-window", "Check Returning Mug Catch Window"),
        "slagrally" => ("47-flag-combo-bonus", "Score Rally Flag Combo Bonus"),
        "slagpipe" => ("48-conduit-step-grid", "Step Conduit Grid Fail-Closed"),
        "slagsweep" => ("49-safe-cell-quota", "Compute Remaining Safe Cell Quota"),
        _ => ("01-effect-leak", "Declare Function Effects"),
    };
    let uth_links = format!(
        "<p class=\"muted\">Under the Hood: <a href=\"{}\">Five-Minute Quickstart</a> &middot; <a href=\"{}#kata-{kata_id}\">Kata: {kata_title}</a> (<code>cargo xtask learn start {kata_id}</code>) &middot; <a href=\"{}\">Reference</a>.</p>\n",
        html_escape(&resolver.href("/learn/quickstart/")),
        html_escape(&resolver.href("/learn/katas/")),
        html_escape(&resolver.href("/reference/")),
    );
    let body = if enabled {
        format!(
            "<div id=\"fs-root\" class=\"fs-root\">\n\
<section class=\"fs-stage\" aria-label=\"{title} Flagship Stage\">\n\
<div class=\"fs-canvas-wrap\"><canvas id=\"fs-canvas\" class=\"fs-canvas\" width=\"960\" height=\"540\"></canvas>\n\
<div class=\"fs-result fs-result--win\" role=\"status\">STAGE CLEARED &mdash; Next Stage or Copy Share Card</div>\n\
<div class=\"fs-result fs-result--over\" role=\"status\">RUN ENDED &mdash; Press R or Restart</div></div>\n\
<div class=\"fs-hud\" aria-live=\"polite\"><div class=\"fs-metrics\">\
<span>Score <strong id=\"fs-score\">0</strong></span>\
<span><span id=\"fs-ma-l\">{ma_l}</span> <strong id=\"fs-ma\">0</strong></span>\
<span><span id=\"fs-mb-l\">{mb_l}</span> <strong id=\"fs-mb\">0</strong></span>\
</div><span class=\"status-pill status-pill--warn\">Daily Seed (UTC)</span></div>\n\
<p id=\"fs-status\" class=\"fs-status\" aria-live=\"polite\">{controls_note}</p>\n\
<div class=\"fs-controls\">\
<button type=\"button\" id=\"fs-start\" class=\"btn btn-primary\">{start_lbl}</button>\
<button type=\"button\" id=\"fs-mute\" class=\"btn\" aria-pressed=\"false\">Mute (M)</button>\
<button type=\"button\" id=\"fs-cvd\" class=\"btn\" aria-pressed=\"false\">CVD-Safe</button>\
<button type=\"button\" id=\"fs-restart\" class=\"btn\">Restart (R)</button>\
<button type=\"button\" id=\"fs-next\" class=\"btn\">Next Stage</button>\
<button type=\"button\" id=\"fs-share\" class=\"btn\">Copy Share Card</button>\
</div></section>\n\
<details class=\"fs-drawer\"><summary>Under the Hood &mdash; Live WebGL2 PBR Telemetry</summary>\n\
<dl class=\"fs-telemetry\">\
<div><dt>Instanced Draws</dt><dd id=\"fs-tel-draws\">&mdash;</dd></div>\
<div><dt>Startup Bake</dt><dd id=\"fs-tel-bake\">&mdash;</dd></div>\
<div><dt>Frame p90</dt><dd id=\"fs-tel-p90\">&mdash;</dd></div>\
<div><dt>Active DPR</dt><dd id=\"fs-tel-dpr\">&mdash;</dd></div>\
<div><dt>Shadow Map</dt><dd id=\"fs-tel-sh\">&mdash;</dd></div>\
<div><dt>HDR Format</dt><dd id=\"fs-tel-fmt\">&mdash;</dd></div>\
</dl>\n\
<p class=\"muted\">Pure-Rust zero-dependency <code>sn-flagship</code> engine (<code>Apache-2.0</code>). Source: <a href=\"https://github.com/Tantrh/shulni\" rel=\"noopener noreferrer\">Tantrh/shulni</a>.</p>\n\
{uth_links}\
</details></div>\n"
        )
    } else {
        format!(
            "<section class=\"card\"><p>{controls_note}</p><p class=\"muted\">Static zero-JS preview mode. Pass <code>--flagship-dir target/flagship</code> to <code>sn-site build</code> to enable the airlocked WebGL2 PBR runtime.</p>{uth_links}</section>\n"
        )
    };
    let tier_label = match slug {
        "citadel" => "TANTRH TD TRIAD",
        "piston" => "TANTRH PINBALL TRIAD",
        _ => "3D LAB",
    };
    let brief = crate::narratives::find_game_narrative(slug)
        .map(|r| crate::narratives::render_game_brief(r, &|p| resolver.href(p)))
        .unwrap_or_default();
    format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Learn</a> / {title}</p>\n\
<div class=\"eyebrow\">{} {tier_label} &middot; {genre_tag}</div>\n\
<h1>{title}</h1>\n\
<p class=\"lead\">{lead}</p>\n\
<div class=\"game-meta\">{pills}</div>\n\
{body}\
{brief}\
<p class=\"btn-row\"><a class=\"btn\" href=\"{}\">Learn Hub</a>{alt_links}</p>\n",
        resolver.href("/"),
        resolver.href("/learn/"),
        icon("zap"),
        resolver.href("/learn/"),
    )
}

fn render_learn_hub(
    drills: &[Drill],
    arcade_enabled: bool,
    island_enabled: bool,
    resolver: &UrlResolver,
) -> String {
    let total_rounds: usize = drills.iter().map(|d| d.rounds.len()).sum();
    let count = drills.len();
    let lead = if arcade_enabled {
        format!(
            "{count} interactive labs backed by real <code>srx-sn</code> diagnostics. Open any title below for the scoped WebGL2 3D arcade on <code>shulni.dev</code> featuring the M20 3D runway, lane portals, focus ring, clutch parry, shader dither, and instant <code>R</code> restart, with pure-HTML/CSS fallback on every route."
        )
    } else {
        format!(
            "{count} interactive labs backed by real <code>srx-sn</code> diagnostics. M20 WebGL2 arcades add a 3D runway, lane portals, focus ring, clutch parry, shader dither, and instant <code>R</code> restart; this build ships pure-HTML/CSS self-checks with 0 B JS and 0 B WASM."
        )
    };
    let studio_card = if island_enabled {
        format!(
            "<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">SANDBOXED WASM &middot; SN-ISLAND</div><h3>Live Shulni Compiler Studio</h3><p class=\"muted\">Edit <code>.sn</code> source and emit strict ISO C11, ABI headers, edit-CAS YAML, or JSONL diagnostics inside a 0 Hz event-driven WASM studio.</p></div><span class=\"card-foot\">Launch Live Compiler Studio</span></a>\n",
            resolver.href("/learn/studio/"),
        )
    } else {
        format!(
            "<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">0 B JS &middot; COMPILE-TIME PROOFS</div><h3>Negative-Invariant Rejection Proofs</h3><p class=\"muted\">Inspect verified compiler rejections for <code>EFF_LEAK</code>, <code>SN_IR_02</code>, <code>SN_INV_01</code>, and <code>SN_NO_TRAP_VIOLATION</code> with zero JavaScript.</p></div><span class=\"card-foot\">Inspect Compile-Time Proofs</span></a>\n",
            resolver.href("/waves/invariants/"),
        )
    };
    let flagship_cards = format!(
        "<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">3D LAB &middot; RUNNER</div><h3>FOUNDRY RAIL</h3><p class=\"muted\">3-lane WebGL2 PBR endless runner with thermal updrafts, swinging crane ladles, and 12-bone rig.</p></div><span class=\"card-foot\">Open FOUNDRY RAIL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">3D LAB &middot; MATCH-3 (8x8)</div><h3>ALLOY CRUCIBLE</h3><p class=\"muted\">Refractive 8x8 WebGL2 PBR match-3 with brass conveyor row, falling alloy ingots, and special combo chains.</p></div><span class=\"card-foot\">Open ALLOY CRUCIBLE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">3D LAB &middot; BRICK-BREAKER (3D)</div><h3>FORGE ANVIL</h3><p class=\"muted\">3D physics WebGL2 PBR brick-breaker with molten slag armor, twin laser bolts, and refractive alloy crystals.</p></div><span class=\"card-foot\">Open FORGE ANVIL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH TD TRIAD &middot; TOWER DEFENSE (3D)</div><h3>ALLOY CITADEL</h3><p class=\"muted\">3D Tactical Tower Defense with heated slag moat burn DPS, Relay beacons, and 8 enemy waves.</p></div><span class=\"card-foot\">Open ALLOY CITADEL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH PINBALL TRIAD &middot; PINBALL (3D)</div><h3>FORGE PISTON</h3><p class=\"muted\">3D Tactical Pinball with Magma Boost 6s overdrive (+45% bumper score), drop targets, and neon slingshots.</p></div><span class=\"card-foot\">Open FORGE PISTON {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH DRIFT TRIAD &middot; DRIFT RACER (3D)</div><h3>FORGE TURBO</h3><p class=\"muted\">3D isometric drift racer with Thermal Nitro afterburner (+28% top speed) and ghost pace craft.</p></div><span class=\"card-foot\">Open FORGE TURBO {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH STAR TRIAD &middot; RAIL-SHOOTER (3D)</div><h3>FORGE NOVA</h3><p class=\"muted\">3D space rail-shooter with Plasma Slag piercing bolts, asteroids, and Dreadnought cores.</p></div><span class=\"card-foot\">Open FORGE NOVA {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH GOLF TRIAD &middot; MINI-GOLF (3D)</div><h3>FORGE PUTT</h3><p class=\"muted\">3D isometric mini-golf with MagmaBumper rebound hazards and 3 multi-stage holes.</p></div><span class=\"card-foot\">Open FORGE PUTT {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH CUE TRIAD &middot; BILLIARDS (3D)</div><h3>FORGE CUE</h3><p class=\"muted\">3D isometric billiards with PowerBreak high-energy breaks and 3 multi-stage racks.</p></div><span class=\"card-foot\">Open FORGE CUE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH BOWL QUARTET &middot; BOWLING (3D)</div><h3>FORGE BOWL</h3><p class=\"muted\">3D ten-pin bowling with Heavy Strike momentum physics and domino pin scatter.</p></div><span class=\"card-foot\">Open FORGE BOWL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH HOCKEY QUARTET &middot; AIR HOCKEY (3D)</div><h3>FORGE RINK</h3><p class=\"muted\">3D air hockey with Molten Slapshot bursts and first-to-7 arena matches.</p></div><span class=\"card-foot\">Open FORGE RINK {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH STACKER QUARTET &middot; STACKER (3D)</div><h3>FORGE STACK</h3><p class=\"muted\">3D tetromino stacker with Molten Row bonus clears and melt row purge.</p></div><span class=\"card-foot\">Open FORGE STACK {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH MAZE QUARTET &middot; NEON MAZE (3D)</div><h3>FORGE MAZE</h3><p class=\"muted\">3D neon corridor maze with Power Cores, 4 AI Sentinels, and Molten Trail.</p></div><span class=\"card-foot\">Open FORGE MAZE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH CYCLES QUARTET &middot; LIGHT-CYCLES (3D)</div><h3>FORGE CYCLE</h3><p class=\"muted\">3D neon light-cycles arena with solid light-ribbons, 3 AI rivals, and Slag Burn.</p></div><span class=\"card-foot\">Open FORGE CYCLE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH SKY-RUN QUARTET &middot; MARBLE SKY-RUN (3D)</div><h3>FORGE ROLL</h3><p class=\"muted\">3D neon marble sky-run with moving bridges, bumpers, data-gems, and Slag Anchor.</p></div><span class=\"card-foot\">Open FORGE ROLL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH LANE-HOPPER QUARTET &middot; LANE-HOPPER (3D)</div><h3>FORGE CROSS</h3><p class=\"muted\">3D neon lane-hopper with hover-traffic, plasma river rafts, and Slag Bridge.</p></div><span class=\"card-foot\">Open FORGE CROSS {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH TANK QUARTET &middot; TANK ARENA (3D)</div><h3>FORGE TANK</h3><p class=\"muted\">3D neon tank arena with ricochet shells, cover monoliths, and Slag Mortar.</p></div><span class=\"card-foot\">Open FORGE TANK {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ISO-PYRAMID QUARTET &middot; ISO-PYRAMID (3D)</div><h3>FORGE HOP</h3><p class=\"muted\">3D neon iso-pyramid with Warp Discs, chasing orbs, and Slag Stamp.</p></div><span class=\"card-foot\">Open FORGE HOP {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH INVADERS QUARTET &middot; FORMATION INVADERS (3D)</div><h3>FORGE INVADE</h3><p class=\"muted\">3D neon formation invaders with diving raiders, bunkers, and Slag Barrage.</p></div><span class=\"card-foot\">Open FORGE INVADE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH BOMBER QUARTET &middot; GRID BOMBER (3D)</div><h3>FORGE BOMBER</h3><p class=\"muted\">3D neon grid bomber with chain blasts, hover-drones, and Slag Chain.</p></div><span class=\"card-foot\">Open FORGE BOMBER {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH METEOR QUARTET &middot; VECTOR METEOR FIELD (3D)</div><h3>FORGE METEOR</h3><p class=\"muted\">3D toroidal meteor field with 3-tier splits, saucers, and Slag Nova.</p></div><span class=\"card-foot\">Open FORGE METEOR {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH SKY SHIELD QUARTET &middot; SKY SHIELD (3D)</div><h3>FORGE MISSILE</h3><p class=\"muted\">3D missile defense with 6 geodesic cities, MIRV splitters, and Slag Flak.</p></div><span class=\"card-foot\">Open FORGE MISSILE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH LUNAR LANDER QUARTET &middot; LUNAR LANDER (3D)</div><h3>FORGE LANDER</h3><p class=\"muted\">3D lunar descent with crosswind, finite fuel, 3 landing pads, and Slag Burn.</p></div><span class=\"card-foot\">Open FORGE LANDER {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH FUNGAL VIPER QUARTET &middot; FUNGAL VIPER (3D)</div><h3>FORGE VIPER</h3><p class=\"muted\">3D centipede shooter with splitting viper chains, fungal crystals, spider bonus, and Slag Pierce.</p></div><span class=\"card-foot\">Open FORGE VIPER {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH WEB VORTEX QUARTET &middot; WEB VORTEX (3D)</div><h3>FORGE VORTEX</h3><p class=\"muted\">3D geometric tube shooter with 12-lane web tunnels, Flippers, Tankers, Pulsars, and Slag Beam.</p></div><span class=\"card-foot\">Open FORGE VORTEX {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH SUBTERRANEAN DIG QUARTET &middot; SUBTERRANEAN DIG (3D)</div><h3>FORGE DIG</h3><p class=\"muted\">3D subterranean tunneler with mineral strata, harpoon inflation, falling boulders, and Slag Drill.</p></div><span class=\"card-foot\">Open FORGE DIG {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH HORIZON DEFENDER QUARTET &middot; HORIZON DEFENDER (3D)</div><h3>FORGE DEFEND</h3><p class=\"muted\">3D wrap-around planet defender with colonist rescue, Landers, Mutants, minimap radar, and Slag Beam.</p></div><span class=\"card-foot\">Open FORGE DEFEND {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH SKY JOUST QUARTET &middot; SKY JOUST (3D)</div><h3>FORGE JOUST</h3><p class=\"muted\">3D aerial lance dueler with suspended neon platforms, hatching eggs, rival knights, and Slag Thermal.</p></div><span class=\"card-foot\">Open FORGE JOUST {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH GIRDER CLIMB QUARTET &middot; GIRDER CLIMB (3D)</div><h3>FORGE CLIMB</h3><p class=\"muted\">3D neon girder climber with sloped decks, plasma ladders, rolling energy barrels, Neon Hammer, and Slag Shield.</p></div><span class=\"card-foot\">Open FORGE CLIMB {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ARENA BLITZ QUARTET &middot; ARENA BLITZ (3D)</div><h3>FORGE BLITZ</h3><p class=\"muted\">3D neon arena survivor with Grunt drones, knockback Hulks, Electrode pylons, ally rescue chains, and Slag Sweep.</p></div><span class=\"card-foot\">Open FORGE BLITZ {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH TERRITORY SLICE QUARTET &middot; TERRITORY SLICE (3D)</div><h3>FORGE SLICE</h3><p class=\"muted\">3D neon territory slicer with perimeter Sparx drones, roaming Qix core, flood-fill claims, and Slag Shield.</p></div><span class=\"card-foot\">Open FORGE SLICE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ORB BURST QUARTET &middot; ORB BURST (3D)</div><h3>FORGE BURST</h3><p class=\"muted\">3D neon odd-r hex orb cannon with bank-shot aim guide, BFS cluster clear, ceiling anchor drops, and Slag Bomb.</p></div><span class=\"card-foot\">Open FORGE BURST {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH GEM DASH QUARTET &middot; GEM DASH (3D)</div><h3>FORGE DASH</h3><p class=\"muted\">3D neon subterranean cavern digger with falling boulders, diagonal roll physics, firefly patrols, and Slag Blast.</p></div><span class=\"card-foot\">Open FORGE DASH {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ICE SLIDE QUARTET &middot; ICE SLIDE (3D)</div><h3>FORGE SLIDE</h3><p class=\"muted\">3D neon ice-block slider arena with kickable sliding blocks, drone crush chains, diamond triad bonus, and Slag Melt.</p></div><span class=\"card-foot\">Open FORGE SLIDE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH VIAL PURGE QUARTET &middot; VIAL PURGE (3D)</div><h3>FORGE VIAL</h3><p class=\"muted\">3D neon capsule-and-virus purge chamber with 4-cell run clears, floating-pill gravity cascades, and Slag Sterilize.</p></div><span class=\"card-foot\">Open FORGE VIAL {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH CANYON RAID QUARTET &middot; CANYON RAID (3D)</div><h3>FORGE RAID</h3><p class=\"muted\">3D vertical-scrolling canyon jet raid with banking channels, fuel depots, bridge runs, and Slag Napalm.</p></div><span class=\"card-foot\">Open FORGE RAID {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH LODE RUN QUARTET &middot; LODE RUN (3D)</div><h3>FORGE LODE</h3><p class=\"muted\">3D neon dig-and-escape vault platformer with brick pits, patrolling sentries, gold exits, and Slag Cavity.</p></div><span class=\"card-foot\">Open FORGE LODE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH LUNAR PATROL QUARTET &middot; LUNAR PATROL (3D)</div><h3>FORGE ROVER</h3><p class=\"muted\">3D side-scrolling lunar patrol buggy with crater jumps, boulders, saucers, twin cannons, and Slag Turbo.</p></div><span class=\"card-foot\">Open FORGE ROVER {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH CHOPLIFTER QUARTET &middot; CHOPLIFTER (3D)</div><h3>FORGE HELI</h3><p class=\"muted\">3D side-view rescue helicopter with bunker cracking, hostage airlift, AA tanks, drones, and Slag Rotor.</p></div><span class=\"card-foot\">Open FORGE HELI {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ELEVATOR ACTION QUARTET &middot; ELEVATOR ACTION (3D)</div><h3>FORGE LIFT</h3><p class=\"muted\">3D multi-floor skyscraper spy heist with elevator shafts, red intel doors, guards, and Slag Drop.</p></div><span class=\"card-foot\">Open FORGE LIFT {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH ABYSS RESCUE QUARTET &middot; ABYSS RESCUE (3D)</div><h3>FORGE DIVE</h3><p class=\"muted\">3D deep-sea submarine rescue with oxygen gauge, divers, sharks, rival subs, torpedoes, and Slag Torpedo.</p></div><span class=\"card-foot\">Open FORGE DIVE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH STAR CASTLE QUARTET &middot; STAR CASTLE (3D)</div><h3>FORGE DOME</h3><p class=\"muted\">3D orbital ring siege with 3 concentric counter-rotating shields, central plasma core, homing mines, and Slag Nova.</p></div><span class=\"card-foot\">Open FORGE DOME {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON FORTRESS QUARTET &middot; NEON FORTRESS (3D)</div><h3>FORGE FORT</h3><p class=\"muted\">3D isometric fortress trench assault with altitude shadow, barrier gates, fuel silos, turrets, and Slag Salvo.</p></div><span class=\"card-foot\">Open FORGE FORT {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON DISC QUARTET &middot; NEON DISC (3D)</div><h3>FORGE DISC</h3><p class=\"muted\">3D dual-court light-disc duel with bank-shot ricochets, shatterable barrier shields, parry deflects, and Slag Split.</p></div><span class=\"card-foot\">Open FORGE DISC {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON CHEF QUARTET &middot; NEON CHEF (3D)</div><h3>FORGE CHEF</h3><p class=\"muted\">3D multi-floor girder kitchen slab-cascade platformer with ladders, pepper cloud stuns, chasing drones, and Slag Drop.</p></div><span class=\"card-foot\">Open FORGE CHEF {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON SERVE QUARTET &middot; NEON SERVE (3D)</div><h3>FORGE SERVE</h3><p class=\"muted\">3D parallel-counter synth-bar arcade with advancing patrons, sliding energy mugs, returning empty catches, and Slag Pour.</p></div><span class=\"card-foot\">Open FORGE SERVE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON RALLY QUARTET &middot; NEON RALLY (3D)</div><h3>FORGE RALLY</h3><p class=\"muted\">3D maze-chase flag-rally arcade with fuel budgets, smoke screens, pursuing chasers, and Slag Turbo.</p></div><span class=\"card-foot\">Open FORGE RALLY {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON PIPE QUARTET &middot; NEON PIPE (3D)</div><h3>FORGE PIPE</h3><p class=\"muted\">3D conduit routing grid with plasma fluid flow, cross-pipe bonuses, preview queue, and Slag Cross.</p></div><span class=\"card-foot\">Open FORGE PIPE {}</span></a>\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">TANTRH NEON SWEEP QUARTET &middot; NEON SWEEP (3D)</div><h3>FORGE SWEEP</h3><p class=\"muted\">3D hazard-grid minesweeper defusal arcade with flood reveal, flag chords, and Slag Scan.</p></div><span class=\"card-foot\">Open FORGE SWEEP {}</span></a>\n",
        resolver.href("/learn/forge/"),
        icon("arrow-right"),
        resolver.href("/learn/crucible/"),
        icon("arrow-right"),
        resolver.href("/learn/anvil/"),
        icon("arrow-right"),
        resolver.href("/learn/citadel/"),
        icon("arrow-right"),
        resolver.href("/learn/piston/"),
        icon("arrow-right"),
        resolver.href("/learn/turbo/"),
        icon("arrow-right"),
        resolver.href("/learn/starforge/"),
        icon("arrow-right"),
        resolver.href("/learn/slagputt/"),
        icon("arrow-right"),
        resolver.href("/learn/slagcue/"),
        icon("arrow-right"),
        resolver.href("/learn/slagbowl/"),
        icon("arrow-right"),
        resolver.href("/learn/slaghockey/"),
        icon("arrow-right"),
        resolver.href("/learn/slagstack/"),
        icon("arrow-right"),
        resolver.href("/learn/slagmaze/"),
        icon("arrow-right"),
        resolver.href("/learn/slagcycle/"),
        icon("arrow-right"),
        resolver.href("/learn/slagroll/"),
        icon("arrow-right"),
        resolver.href("/learn/slagcross/"),
        icon("arrow-right"),
        resolver.href("/learn/slagtank/"),
        icon("arrow-right"),
        resolver.href("/learn/slaghop/"),
        icon("arrow-right"),
        resolver.href("/learn/slaginvade/"),
        icon("arrow-right"),
        resolver.href("/learn/slagbomber/"),
        icon("arrow-right"),
        resolver.href("/learn/slagmeteor/"),
        icon("arrow-right"),
        resolver.href("/learn/slagmissile/"),
        icon("arrow-right"),
        resolver.href("/learn/slaglander/"),
        icon("arrow-right"),
        resolver.href("/learn/slagviper/"),
        icon("arrow-right"),
        resolver.href("/learn/slagvortex/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdig/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdefend/"),
        icon("arrow-right"),
        resolver.href("/learn/slagjoust/"),
        icon("arrow-right"),
        resolver.href("/learn/slagclimb/"),
        icon("arrow-right"),
        resolver.href("/learn/slagblitz/"),
        icon("arrow-right"),
        resolver.href("/learn/slagslice/"),
        icon("arrow-right"),
        resolver.href("/learn/slagburst/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdash/"),
        icon("arrow-right"),
        resolver.href("/learn/slagslide/"),
        icon("arrow-right"),
        resolver.href("/learn/slagvial/"),
        icon("arrow-right"),
        resolver.href("/learn/slagraid/"),
        icon("arrow-right"),
        resolver.href("/learn/slaglode/"),
        icon("arrow-right"),
        resolver.href("/learn/slagrover/"),
        icon("arrow-right"),
        resolver.href("/learn/slagheli/"),
        icon("arrow-right"),
        resolver.href("/learn/slaglift/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdive/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdome/"),
        icon("arrow-right"),
        resolver.href("/learn/slagfort/"),
        icon("arrow-right"),
        resolver.href("/learn/slagdisc/"),
        icon("arrow-right"),
        resolver.href("/learn/slagchef/"),
        icon("arrow-right"),
        resolver.href("/learn/slagserve/"),
        icon("arrow-right"),
        resolver.href("/learn/slagrally/"),
        icon("arrow-right"),
        resolver.href("/learn/slagpipe/"),
        icon("arrow-right"),
        resolver.href("/learn/slagsweep/"),
        icon("arrow-right"),
    );
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Learn</p>\n\
<div class=\"eyebrow\">{} {count} SHULNI INTERACTIVE LABS &middot; {total_rounds} ROUNDS</div>\n\
<h1>Learn Shulni by Compiler Rule</h1>\n\
<p class=\"lead\">{lead}</p>\n\
<section class=\"onboarding-doors\">\n\
<div class=\"section-head\"><div><div class=\"eyebrow\">FIVE-MINUTE ONBOARDING &middot; 0 B JS</div><h2>Three Entry Doors</h2></div></div>\n\
<div class=\"grid grid-2\">\n\
<a class=\"card-link\" href=\"{}\"><div><div class=\"eyebrow\">DOOR 1 &middot; FIRST RUN</div><h3>Five-Minute Quickstart</h3><p class=\"muted\">Run <code>srx-sn check</code> on the blood probe, stdlib verifier, and tests with zero external tools.</p></div><span class=\"card-foot\">/learn/quickstart/</span></a>\n\
<a class=\"card-link\" href=\"https://github.com/Tantrh/shulni/blob/main/.agents/doors/start.md\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">DOOR 2 &middot; START WORK</div><h3>/start Front-Door</h3><p class=\"muted\">Open a fork branch or portable worktree, install local hooks, and run baseline checks.</p></div><span class=\"card-foot\">.agents/doors/start.md</span></a>\n\
<a class=\"card-link\" href=\"https://github.com/Tantrh/shulni/blob/main/.agents/doors/land.md\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">DOOR 3 &middot; LAND WORK</div><h3>/land Front-Door</h3><p class=\"muted\">Run path-scoped checks, add a DCO 1.1 trailer, rebase onto origin/main, and push cleanly.</p></div><span class=\"card-foot\">.agents/doors/land.md</span></a>\n\
<a class=\"card-link\" href=\"https://github.com/Tantrh/shulni/blob/main/CONTRIBUTING.md\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">CONTRIBUTING</div><h3>Fork &amp; Signing Policy</h3><p class=\"muted\">DCO 1.1 trailers, optional fork SSH signing, and maintainer enforcement on main.</p></div><span class=\"card-foot\">CONTRIBUTING.md</span></a>\n\
</div>\n\
<p class=\"muted\">Guides: <a href=\"{}\">Onboarding Katas</a> &middot; <a href=\"{}\">Cookbook: Check</a> &middot; <a href=\"{}\">C11</a> &middot; <a href=\"{}\">Verify</a> &middot; <a href=\"{}\">WASM</a> &middot; <a href=\"{}\">First PR</a> &middot; <a href=\"{}\">Troubleshooting</a> &middot; Role guides: <a href=\"{}\">Intern</a> &middot; <a href=\"{}\">Developer</a> &middot; <a href=\"{}\">Architect</a> &middot; <a href=\"{}\">Manager</a></p>\n\
</section>\n\
<div class=\"grid grid-2\">\n\
{studio_card}{flagship_cards}",
        resolver.href("/"),
        icon("compass"),
        resolver.href("/learn/quickstart/"),
        resolver.href("/learn/katas/"),
        resolver.href("/learn/cookbook-check/"),
        resolver.href("/learn/cookbook-c11/"),
        resolver.href("/learn/cookbook-verify/"),
        resolver.href("/learn/cookbook-wasm/"),
        resolver.href("/learn/cookbook-pr/"),
        resolver.href("/learn/troubleshooting/"),
        resolver.href("/docs/learn/intern/"),
        resolver.href("/docs/learn/developer/"),
        resolver.href("/docs/learn/architect/"),
        resolver.href("/docs/learn/manager/"),
    );
    for d in drills {
        let foot = match d.slug.as_str() {
            "effects" => "Open EFFECT: BREAKER".to_owned(),
            "arena" => "Open ARENA: FLOOR".to_owned(),
            "secrets" => "Open SECRET: OPAQUE".to_owned(),
            "cas" => "Open CAS: LEASE".to_owned(),
            "ffi" => "Open C11: STRICT".to_owned(),
            "pqc" => "Open PQC: XWING".to_owned(),
            _ => format!("Start {} Rounds", d.rounds.len()),
        };
        s.push_str(&format!(
            "<a class=\"card-link\" href=\"{}\"><div><div class=\"icon-chip\">{}</div><div class=\"eyebrow\">{}</div><h3>{}</h3><p class=\"muted\">{}</p></div><span class=\"card-foot\">{foot} {}</span></a>\n",
            resolver.href(&format!("/learn/{}/", d.slug)),
            icon("shield"),
            html_escape(&d.gate_ref),
            html_escape(&d.title),
            html_escape(&d.subtitle),
            icon("arrow-right"),
        ));
    }
    let forge_href = resolver.href("/learn/forge/");
    let crucible_href = resolver.href("/learn/crucible/");
    let anvil_href = resolver.href("/learn/anvil/");
    let citadel_href = resolver.href("/learn/citadel/");
    let piston_href = resolver.href("/learn/piston/");
    let turbo_href = resolver.href("/learn/turbo/");
    let starforge_href = resolver.href("/learn/starforge/");
    let slagputt_href = resolver.href("/learn/slagputt/");
    let slagcue_href = resolver.href("/learn/slagcue/");
    let slagbowl_href = resolver.href("/learn/slagbowl/");
    let slaghockey_href = resolver.href("/learn/slaghockey/");
    let slagstack_href = resolver.href("/learn/slagstack/");
    let slagmaze_href = resolver.href("/learn/slagmaze/");
    let slagcycle_href = resolver.href("/learn/slagcycle/");
    let slagroll_href = resolver.href("/learn/slagroll/");
    let slagcross_href = resolver.href("/learn/slagcross/");
    let slagtank_href = resolver.href("/learn/slagtank/");
    let slaghop_href = resolver.href("/learn/slaghop/");
    let slaginvade_href = resolver.href("/learn/slaginvade/");
    let slagbomber_href = resolver.href("/learn/slagbomber/");
    let slagmeteor_href = resolver.href("/learn/slagmeteor/");
    let slagmissile_href = resolver.href("/learn/slagmissile/");
    let slaglander_href = resolver.href("/learn/slaglander/");
    let slagviper_href = resolver.href("/learn/slagviper/");
    let slagvortex_href = resolver.href("/learn/slagvortex/");
    let slagdig_href = resolver.href("/learn/slagdig/");
    let slagdefend_href = resolver.href("/learn/slagdefend/");
    let slagjoust_href = resolver.href("/learn/slagjoust/");
    let slagclimb_href = resolver.href("/learn/slagclimb/");
    let slagblitz_href = resolver.href("/learn/slagblitz/");
    let slagslice_href = resolver.href("/learn/slagslice/");
    let slagburst_href = resolver.href("/learn/slagburst/");
    let slagdash_href = resolver.href("/learn/slagdash/");
    let slagslide_href = resolver.href("/learn/slagslide/");
    let slagvial_href = resolver.href("/learn/slagvial/");
    let slagraid_href = resolver.href("/learn/slagraid/");
    let slaglode_href = resolver.href("/learn/slaglode/");
    let slagrover_href = resolver.href("/learn/slagrover/");
    let slagheli_href = resolver.href("/learn/slagheli/");
    let slaglift_href = resolver.href("/learn/slaglift/");
    let slagdive_href = resolver.href("/learn/slagdive/");
    let slagdome_href = resolver.href("/learn/slagdome/");
    let slagfort_href = resolver.href("/learn/slagfort/");
    let slagdisc_href = resolver.href("/learn/slagdisc/");
    let slagchef_href = resolver.href("/learn/slagchef/");
    let slagserve_href = resolver.href("/learn/slagserve/");
    let slagrally_href = resolver.href("/learn/slagrally/");
    let slagpipe_href = resolver.href("/learn/slagpipe/");
    let slagsweep_href = resolver.href("/learn/slagsweep/");
    s.push_str(&format!(
        "</div>\n\
<section class=\"wave-f-proofs\" aria-label=\"Compiler Proof Receipts\">\n\
<div class=\"section-head\"><div><div class=\"eyebrow\">0 B JS &middot; COMMIT-VERIFIED PROOFS</div><h2>Stage 2 Self-Host, WASM, and LSP Proof Receipts</h2></div></div>\n\
<div class=\"grid grid-2\">\n\
<div class=\"card\"><div class=\"eyebrow\">SELF-HOST PARITY &middot; ZERO WASM DELTA</div><h3>Stage 2 Self-Host, Monomorphization, and Tagged Enums</h3>\
<p class=\"muted\">Generic monomorphization and <code>100%</code> <code>stdlib</code>/<code>sn-base</code> parity landed in <code>1f18619</code>. Compiler hints landed in <code>c762258</code>. Stage 2 covers <code>256</code> functions with <code>ensures</code> and <code>Secret&lt;T&gt;</code> in <code>10c6387</code>. Tagged enum payloads and destructure match landed in <code>4dbac724</code>. <code>211/219</code> Stage 2 interface helpers are proved in <code>de5962f</code>. Bounded generic interfaces and <code>SN-MEM-02</code> yield-borrow checks landed in <code>5eedb2b</code>. <code>SN-MEM-01/03/04</code> checks, <code>Str</code> slices, and <code>F32</code>/<code>F64</code> landed in <code>2d819a4</code>. Closed static <code>interface</code>, <code>impl</code>, and method dispatch landed in <code>ed5a300c</code>. <code>Yield</code> state-machine lowering and <code>put_bytes_u64</code> compaction landed in <code>0ce6ddd</code>. GBNF <code>let-mut</code> fusion guard, surface-format IR types, and contract hints landed in <code>663894b</code>.</p>\
<span class=\"status-pill status-pill--ok\">Static Proof Card &middot; Zero WASM or boot.js Delta</span></div>\n\
<div class=\"card\"><div class=\"eyebrow\">WASM, LSP &amp; HARDENING &middot; ZERO WASM DELTA</div><h3>WASM Codegen, sn-lsp/sn-reg Hardening, and Onboarding</h3>\
<p class=\"muted\">Scratch local pooling, native <code>i32</code> bounds/assigns, and composite <code>let</code> copy elision landed in <code>2aa5f6f4</code>. The DWARF feature gate keeps <code>sn_island.wasm</code> under <code>200 KiB</code> in <code>1cd3e278</code>. <code>sn-lsp</code> and <code>sn-reg</code> hardening landed in <code>d660b1be</code> and <code>d8f4b6b</code>&ndash;<code>1eb7d3e</code>. <code>sn-xtask</code> release/DSSE/SHA256SUMS, strict <code>verify</code> flags, DCO invisible-char guards, iterative plan DAG checks, and Windows clippy landed in <code>2fea8e0</code>, <code>cbfd709</code>, <code>94a3064</code>, <code>f374fcf</code>, and <code>1846e0d</code>. The 4-commit <code>sn-verify</code> hardening wave (<code>cvc5</code> timeout/SMT-LIB 2.6, symlink-ancestor guards, SARIF/JSONL stripping, strict CLI validation) landed in <code>64fcf29</code>&ndash;<code>1809298</code>. The 6-commit <code>sn-bridge</code> and <code>sn-lsp</code> hardening wave (unified invisible/BiDi classifier, symlink-ancestor and Windows-reserved codegen guards, RFC 8446 ClientHello compression/<code>key_share</code> and canary scrubbing, envelope/route/CLI control guards, fail-closed <code>didChange</code>/URI checks) landed in <code>a3e3d9d</code>&ndash;<code>b74b899</code>. Katas 04&ndash;05 and the C11 cookbook landed in <code>f0768d5</code>. Phase 3 visual craft landed in <code>27c63c0</code>. 48-state Vyuha parity and <code>Tantrh</code> org migration landed in <code>81bcf24</code> and <code>a31a63a</code>. 3D <code>Forge Cue</code> billiards with <code>PowerBreak</code> landed in <code>a7f7921</code>. <code>Sharbh Nerd Font</code> primary sans and Phase 0 CSS parity landed in <code>8fc51e0</code> and <code>b939928</code>. Vyuha Quartet 3D flagship links landed in <code>92f336d</code>. <code>Tantrh</code> LinkedIn <code>VOICE.md</code> alignment landed in <code>6cbfad6</code>. Wave S adds <code>sn-verify</code> <code>ForRange</code> mut/shadow, match handle isolation, refute attribution, and <code>Expr::Try</code> SMT sort (<code>sn-verify-v1.23/v2.20</code>, <code>90</code> soundness case kinds, <code>672270a7</code>), context-aware <code>sn-lsp</code> completion, declaration, and <code>workspaceFolders</code> (<code>a34dd5d</code>), <code>Forge Bowl</code> 3D bowling and 40-game Vyuha directory (<code>b0f0add</code>), <code>/investors</code> 301 redirect to <code>tantrh.com</code> (<code>7a606ab</code>), and icon-only header utility controls (<code>1aefa0c</code>). Wave T adds <code>10</code> katas and <code>4</code> cookbooks with 1:1 game links (<code>44106db71</code>), <code>sn-lsp</code> <code>semanticTokens/full/delta</code>, <code>completionItem/resolve</code>, and multi-root <code>workspaceFolders</code> (<code>f5d1f0171</code>), <code>srx-sn</code> module exports/variants listing and <code>effect</code>/<code>no_trap</code>/<code>try</code>/<code>interface</code> hints (<code>be9b5ecbf</code>), <code>sn-sys</code> all-zero X-Wing and <code>X25519MLKEM768</code> key/share rejection (<code>feaf9a7ce</code>), flagship PBR v2 shaders, sculpted meshes, volumetric VFX, and <code>bowl.rs</code> <code>ParticleDraw::streak</code> (<code>475bc219b</code>, <code>899013562</code>), <code>250 KiB</code> island WASM cap (<code>b88936362</code>), and <code>TOKEN_DIFF_WASHOUT</code> diff tokens (<code>4faf3eceb</code>). Wave U adds <code>Forge Rink</code> 3D air hockey and 44-game Vyuha directory (<code>91020939f</code>) and unified <code>#morph-popover</code> density, 44 px mobile targets, <code>mark.svg</code>/icons, neutral light theme, and mobile tabs (<code>b39a1b89a</code>, <code>95dbdb69d</code>). Wave V adds <code>Forge Stack</code> (48-game Vyuha directory), bowl PBR v2, and katas 11&ndash;12 (<code>8dcf80c29</code>), expanded blueprint grid and ambient backdrop (<code>a4d0a7fdb</code>), and neutral <code>shulni-light</code> palette aligned to G13-passing canonical tokens (<code>d2d9b2937</code>). Wave W hardens <code>srx-sn</code> MCP ancestor symlinks, JSON-RPC validation, escaping, and typed args (<code>835bc9594</code>), rejects all-zero vault secrets, combiner inputs, and DTN open seeds in <code>sn-sys</code> (<code>1749941ad</code>), adds the first-PR cookbook and flagship core SLOC cleanup (<code>7fd774f8c</code>), restores standalone <code>#density-popover</code> with unified pill spacing (<code>dd1acbdba</code>), and promotes <code>.page-backdrop</code> with body stacking context (<code>e58503abb</code>). Wave X adds the <code>Forge Maze</code> 3D neon maze (52-game, 13-genre Vyuha directory, <code>23b4e9f87</code>), applies the unified canonical navbar spec (<code>f4dc83a99</code>), and runs <code>sn-reg</code> CLI on a 64 MiB worker stack with sanitized terminal and secret stderr (<code>b4bbad55b</code>). Wave Y wipes entropy state on fault and hardens DTN tombstone/epoch checks in <code>sn-sys</code> (<code>cde977485</code>), blocks const capture and wrap-unsafe return summaries in <code>sn-verify</code> (<code>b3a9470ea</code>), blocks GBNF <code>Unit</code>/<code>Handle</code> imports and <code>letmut</code> value expressions (<code>50ae9d995</code>), records Run 17 G2 14B/7B receipts (<code>908b41157</code>), hardens <code>sn-xtask</code> and air-gap <code>depot</code> symlinks/manifest parsing (<code>2082707ef</code>, <code>6e0c234d2</code>), adds <code>sn-lsp</code> <code>organizeImports</code>, <code>onTypeFormatting</code>, and <code>executeCommand</code> (<code>b66f9f0d5</code>), and ships unified PBR v3 core plus Kata 13 (52 Vyuha katas, <code>18e056296</code>). Wave Z adds Stage 2 self-host contract validation parity, trap-mode <code>requires</code> lowering, and secret mutation checks (<code>7885fb562</code>) and ships <code>Forge Cycle</code> 3D neon light-cycles (56-game, 14-genre Vyuha directory, <code>5c3fb6440</code>). Wave AA hardens DWARF v5 bounds, backend ancestor symlinks, and trap scrubbing (<code>a5902edce</code>), records the <code>ADR-0009</code> Rust-oracle-to-Shulni retirement contract (<code>0f6408a3c</code>), fixes the GBNF mod-path <code>Handle</code> trap and identifier bounds in <code>srx-sn</code> (<code>5450be0af</code>), and hardens CAS ancestor symlinks, YAML escaping, and strict sidecar parsing (<code>63039e82c</code>). Wave AB hardens <code>sn-flagship</code> bounds, input mailbox, nofollow, and <code>0600</code> temp files (<code>24bec2354</code>&ndash;<code>7013d706c</code>), adds <code>sn-lsp</code> resolve, <code>fileOperations</code>, <code>willRenameFiles</code>, and moniker (<code>f0018359e</code>, <code>3870d19b7</code>), adds multi-record TLS 1.3 ClientHello framing in <code>sn-bridge</code> (<code>b616822ba</code>), fixes GBNF <code>use</code>/<code>extern</code> statement separators (<code>cc3639cda</code>), shrinks <code>sn-sys</code>/<code>sn-bridge</code> leaves (<code>3c4151c21</code>), hardens <code>repomap</code> symlinks/JSON (<code>72f42020f</code>), polishes PBR v3.1 (<code>7579fcfd9</code>), and ships <code>Forge Cross</code> 3D neon lane-hopper with Kata 16 (<code>d4c4acc63</code>, 64-game, 16-kata Vyuha suite). Wave AC enforces C11/C23 keyword escaping and consolidates <code>CcDriver</code> (<code>ac11af84e</code>), adds the non-blocking Linux C23 CI job and <code>ADR-0010</code> (<code>2cda9695e</code>), hardens <code>sn-bridge</code> CLI arg bounds, non-UTF-8 handling, and stderr sanitization (<code>57a5105cf</code>), records Run 18 <code>G2</code> 14B, 7B, and <code>edit-xyz</code> receipt (<code>ef93e12fb</code>), aligns pill CTA buttons and un-dims dark foundry backdrop (<code>8944e4789</code>), adds the <code>#![no_std]</code> zero-alloc DTN envelope padding codec in <code>sn-sys</code> (<code>70d098e21</code>), and adds the matching zero-dep proximity envelope padding codec in <code>srx-sn</code> (<code>b91d8ca31</code>). Wave AD hardens vault allocation, error-path wiping, and SLH-DSA checks in <code>sn-sys</code> (<code>535af3e66</code>), relocates canonical assets out of <code>srx-sn</code> with a CLI gate harness (<code>t-v04-oracle-assets</code>, <code>3b61795c6</code>), hardens <code>sn-verify</code> coercion, bare-return, contract-mutation, V2 vacuity, and CLI bounds checks (<code>4809eeb96</code>, <code>d25e562d0</code>), adds <code>srx-sn</code> CLI, inspect JSON, source-map YAML, and secret-scrubbing hardening plus stdlib, <code>SN_MEM_02</code>, effect-ident, and <code>::new</code> hints (<code>e6c45702d</code>, <code>370584e09</code>, <code>c10c5573a</code>, <code>555f373cc</code>), adds <code>sn-lsp</code> <code>willSaveWaitUntil</code> (<code>02af68b90</code>), records Run 19 <code>G2</code> 14B, 7B, and <code>edit-xyz</code> receipt (<code>078f1c3fc</code>), decouples <code>sn-site</code>, <code>sn-reg</code>, and <code>sn-lsp</code> via <code>srx-sn</code> <code>guide</code>/<code>inspect-wave</code>, <code>pkg-check</code>, and 3-op <code>worker --stdio</code> circuit-breaker CLIs (<code>t-v04-oracle-decouple</code>, <code>0be7ad4e7</code>, <code>a4b31bcf5</code>, <code>1c9a4a50b</code>, <code>465d85853</code>), ships <code>Forge Tank</code> and Kata 17 (<code>c96be8fdf</code>, 68-game, 17-kata Vyuha suite), aligns <code>ADR-0009</code> with <code>ADR-0010</code> 3-CC DDC and Stage 2 C23 driver sharing (<code>cbfdc5e47</code>, <code>e80e79f89</code>), hardens <code>sn-site</code> CLI bounds and navbar sync (<code>3be216b0e</code>, <code>546730f10</code>), and adds zero-dep DTN telemetry and <code>HaveSummary</code> binary wire codecs (<code>09bc4a902</code>). Wave AE adds zero-dep <code>33</code>-byte beacon and <code>137</code>-byte tombstone binary wire codecs in <code>srx-sn</code> (<code>f5876bd5e</code>) and shows the foundry backdrop with centered popovers in system light mode (<code>d4d8e15bf</code>). Wave AF adds PBR v4 hero realism, grounded shadows, and shockwave FX for 6 genres (<code>43b4b079d</code>), enriches <code>base</code>, <code>slice</code>, and <code>crypto</code> guide cards with a <code>Bool</code> literal hint in <code>srx-sn</code> (<code>ca4625298</code>), and hardens <code>sn-reg</code> against escape-split secret reassembly, C1 escapes, arg overflow, and non-UTF-8 panics (<code>d1c3a0187</code>). Wave AG adds <code>Forge Hop</code> 3D iso-pyramid and Kata 18 (<code>ac22df377</code>, 72-game, 72-kata suite), adds <code>SN-INV-01</code>, <code>SN-MEM-01</code>, and typo hints in <code>srx-sn</code> (<code>494d24fad</code>), hardens the <code>sn-site</code> compiler bridge, RFC 8259 JSON parsing, and Pages deploy validation (<code>56f1b5c49</code>), projects native Grok files and trunk worktree rules (<code>3b890f67b</code>, <code>067289c14</code>), adds the out-of-band FTLC Track 1 <code>c11-devloop</code> benchmark (<code>15691d3c8</code>), and hardens <code>sn-xtask</code> CLI bounds, non-UTF-8 handling, and stderr sanitization (<code>b2c3ec732</code>). Wave AH adds the pure-CSS 12-theme picker (<code>3b8a7a0d3</code>), aligns optical QR V40-L 2850-byte chunking with zero-dep <code>SyncFrontierWaterline</code> and zero-alloc <code>#![no_std]</code> optical QR slicer (<code>4a7ef6673</code>, <code>b740daea6</code>, <code>1104a3706</code>), decouples <code>sn-verify</code> (<code>925dd6108</code>), enables PBR v4.1 refractive gems (<code>befc247b9</code>), defaults MCP writes to preview-and-copy reviewed digest with search/execute facade (<code>e76261828</code>), and ships <code>Forge Invade</code> 3D formation defender with Kata 19 (<code>aa19e9c12</code>, 76-game, 76-kata suite). Wave AI adds <code>ADR-0011</code> C11/C23/C++23 polyglot headers, TUs, ABI guards, and <code>cc-driver</code> routing (<code>b4a8a1a05</code>, <code>de6167d85</code>, <code>99d0f8286</code>), decouples canonical <code>compiler/srx-sn</code> from <code>sn-island-boot</code> with IR DCE export-roots and <code>SRX_BACKEND_SN_VERIFY=sn</code> (<code>41164c19f</code>, <code>b2f39f642</code>, <code>73a56a7de</code>), ships v0.1.0 agent edit-loop Run 23 receipts (<code>df22898f6</code>), and upgrades <code>Tank</code>/<code>Hop</code>/<code>Invade</code> to PBR v5 hero rigs (<code>dc0680921</code>). Wave AJ adds <code>Forge Bomber</code> 3D grid arena and Kata 20 (<code>fce51ce3d</code>, 80-game, 80-kata suite), ships 6 strict ISO C11/C23 compiler <code>libFuzzer</code> and UBSan smoke harnesses (<code>t-v04-oracle-retire</code>, <code>62f9d4bfc</code>), delegates <code>sn-lsp</code> <code>references</code>, <code>signatureHelp</code>, <code>completion</code>, and <code>codeAction</code> to the worker with bounded response/depot hardening (<code>t-v04-oracle-decouple</code>, <code>afb4bc977</code>, <code>1a3690fa5</code>, <code>76784809e</code>), and hardens <code>sn-verify</code> post-mut <code>requires</code> and shadowed handle <code>try</code> guards (<code>3644ffcc5</code>). Wave AK adds <code>sn-sys</code> spool wire emitters and waterline summary line (<code>77a046797</code>) and ships the light-mode hero-mark emblem variant (<code>06ab86570</code>). Wave AL ships <code>Forge Meteor</code> 3D vector field and Kata 21 (<code>3d27d66d0</code>, 84-game, 84-kata quartet parity), gates <code>srx-sn</code> in <code>sn-lsp</code> behind optional <code>in-process-oracle</code> (<code>8510a0c3d</code>), hardens <code>sn-sys</code> QR headers, Base45 bounds, and spool clocks (<code>839113498</code>), hardens <code>sn-verify</code> const-shadow and fallthrough scopes (<code>93cd54237</code>), and retries live font header checks (<code>e70f0155b</code>). Wave AM ships <code>Forge Missile</code> 3D sky shield and Kata 22 (<code>f99a2456f</code>, 88-game, 88-kata quartet parity), upgrades runner, match3, breaker, and drift to PBR v7 (<code>428819c1b</code>), delegates <code>documentHighlight</code>, <code>foldingRange</code>, <code>linkedEditingRange</code>, <code>rename</code>, and <code>willSaveWaitUntil</code> to the worker (<code>t-v04-oracle-decouple</code>, <code>0dfa1c5db</code>), removes redundant AST clones and preallocates lexer tokens (<code>a28105fd6</code>), hardens IR DCE and MCP frontier parity (<code>198adf341</code>, <code>22bb95d0e</code>), rejects symlinked ancestors in <code>sn-bridge</code> codegen (<code>52b955a67</code>), and hardens <code>sn-reg</code> <code>pkg_local</code> escapes and YAML caps (<code>4bc338d34</code>). Wave AN ships <code>Forge Lander</code> 3D lunar descent and Kata 23 (<code>0f2d05686</code>, 92-game, 92-kata quartet parity), upgrades tower, pinball, and star to PBR v8 (<code>527efeb6c</code>), delegates <code>semanticTokens</code>, <code>inlayHint</code>, <code>codeLens</code>, <code>moniker</code>, and <code>typeHierarchy</code> to the worker (<code>cd49aa21d</code>), computes <code>code_lens</code> function references in a single <code>O(N)</code> pass (<code>6767fa34e</code>), adds <code>#![no_std]</code> rotating beacon wire helpers (<code>ce1f4c248</code>), adds multi-CC DDC harness and PR seed guard (<code>90652c3e2</code>), publishes preventive compiler and verifier assurance <code>SN-ASSURE-01..06</code> (<code>9b4ea29c6</code>), and hardens <code>sn-verify</code> <code>cvc5</code> soundness, conditional mut-borrow forwarding, and C11 const evaluation (<code>d97217150</code>, <code>137185929</code>). Wave AO delegates the remaining <code>sn-lsp</code> workspace, document-link, formatting, command, and resolve handlers to the worker (<code>t-v04-oracle-decouple</code>, <code>8cf014db2</code>). Wave AP ships <code>Forge Viper</code> 3D centipede shooter and Kata 24 (<code>e810a2d6a</code>), adds zero-alloc <code>#![no_std]</code> DTN telemetry summary badge writer (<code>2b672e0df</code>), hardens <code>srx-sn</code> <code>K-INV-12</code> control scrubbing and stdio frame caps (<code>b36d5f9c0</code>), and hardens the <code>ADR-0009</code> seed-poisoning guard and multi-CC DDC harness (<code>e5d266b7d</code>). Wave AQ adds <code>SN-ASSURE-01</code> and <code>SN-ASSURE-03</code> ingress Unicode guard and strict depot caps (<code>80f5d3d83</code>), upgrades flagship rendering to PBR v10 linear HDR/FXAA/2048px shadows (<code>4d04e67ab</code>) and PBR v11 skyline horizon/AgX rolloff/swept wings (<code>7e7adb59c</code>), emits 8 flat <code>studio-wasm</code> exports via <code>--strip-export-prefix</code> (<code>4dcdb522a</code>, <code>e6f613bc3</code>), upgrades bootstrap receipts to v2 with 3-CC parity and C23 DDC (<code>71c47a30c</code>), adds <code>flake.nix</code> and multi-arch OCI (<code>b7a425506</code>), enforces <code>1 MiB</code> L2CAP CoC cap in <code>SnDtnSpoolRing</code> (<code>03c39df3f</code>), hardens <code>sn-verify</code> v1.32/v2.29 match-handle and mutating-requires checks (<code>d453653e7</code>), and publishes the <code>sn-asset-gen</code> RFC Goldfish review (<code>633979946</code>). Wave AR adds <code>Forge Vortex</code> 3D tube shooter and Kata 25 (100-game, 100-kata quartet parity), closes symmetric <code>mut</code>/<code>imm</code> borrow aliases and emits <code>ref let</code> SMT sorts in <code>sn-verify</code> v1.33/v2.30 (<code>943aa5fec</code>), repairs <code>T-24</code>/<code>E-10</code> guide cards and records <code>G2</code> Run 24 (<code>de170fff1</code>), hardens <code>sn-lsp</code> transport headers, worker symlinks, and depot/manifest parsing (<code>9ec57d7bb</code>), aligns MCP <code>shulni_frontier_decode</code> with CLI (<code>842483c6b</code>), adds <code>cargo-binstall</code> metadata (<code>af20e51c7</code>), updates <code>115</code>-diagnostic manifest parity (<code>4f4e1c361</code>), and derives 3D Foundry favicons, <code>icon.jpg</code> marks, and unified <code>foundry-hero</code> backdrop (<code>8ea556aed</code>). Wave AS adds <code>Forge Dig</code> 3D subterranean tunneler and Kata 26 (<code>fa32f5505</code>, 104-game, 104-kata quartet parity) and rejects TOML leading-zero integers in <code>SnSyncFrontierWaterline</code> (<code>e1e267e40</code>). Wave AT adds <code>Forge Defend</code> and Kata 27 (<code>d46e51af6</code>), PBR v11.1 grounded nocturnal skyline, Nyquist 3D AA, brushed titanium, and spinning drift tires (<code>6935dfddb</code>), Shulni S3 attested SARIF and verifier liveness (<code>SN-ASSURE-04</code>/<code>06</code>, <code>f26cc7430</code>) plus <code>SN-ASSURE-01</code> Variation Selector parity (<code>6ecf81dba</code>), zero-oracle <code>solve-smt2</code>, pure-Shulni <code>studio_wasm</code> gate, C23 fuzz harnesses, and decoupled leaf fuzz targets (<code>c60678dd4</code>, <code>003347b49</code>, <code>e9424aacf</code>), <code>sn-verify</code> v1.34/v2.31 shadowed-outer havoc and match/result SMT sorts (<code>7ea53ff9f</code>), <code>M1</code> minifier, immutable SHA-256 CSS, dynamic scan, and manifest v2 (<code>6e8fa7e16</code>), and <code>sn-sys</code>/<code>sn-xtask</code>/<code>sn-site</code> hardening (<code>60576e1a4</code>, <code>3aa03469f</code>, <code>4f8140688</code>, <code>0f5280892</code>, <code>a8fe77b86</code>, <code>17b85fa63</code>, <code>34ae4c23e</code>, <code>e4d599730</code>, <code>30f5cc1c8</code>). Wave AU adds <code>sn-verify</code> v1.35/v2.32 ref-alias and non-path field fixes (<code>612132cad</code>) plus v1.36/v2.33 contract-fallback alias scan (<code>6903c8209</code>), deduplicated <code>solve-smt2</code> model keys (<code>0ef78cf7e</code>), <code>OQ-5</code> Phase 0 <code>T_link</code> floor receipt (<code>76b38db5e</code>), <code>pn-web</code> zero-JS website components (<code>269508695</code>), <code>SN-ASSURE-06</code> liveness gate (<code>cfeaa7ca9</code>), post-retirement <code>srx-sn</code> lookup (<code>72e07a263</code>), and atomic I/O, interlinear format, Bearer scrubbing, CSS stem, and SVG cleanup (<code>01e453143</code>, <code>944af9b12</code>, <code>db61f1227</code>, <code>2b721c151</code>, <code>42dc56175</code>). Wave AV adds <code>Forge Joust</code> and Kata 28 (<code>28-egg-pickup-streak</code>, <code>6f6eacb2d</code>), <code>ADR-0009</code> zero-oracle soak checks, OCI binary smoke tests, and repo-aware SBOM (<code>8e5796291</code>), <code>OQ-5</code> Phase 0 decomposition and <code>macos-aarch64</code> receipt (<code>6ddec6715</code>), Sharbh <code>in-toto v1</code> attested SARIF (<code>c87ec2e09</code>), <code>sn-verify</code> exit-0 trailing-error, cache verdict, <code>no_trap</code>, SARIF URI, and ECMA-48 nF hardening (<code>fa5797079</code>, <code>b0636d957</code>, <code>45eba74c2</code>, <code>ecbb7db68</code>, <code>d5e121996</code>), unified Unicode <code>Cf</code> and malformed CSI/nF/ST escape parser parity across <code>srx-sn</code>, <code>sn-lsp</code>, <code>sn-reg</code>, and <code>sn-verify</code> (<code>9e7bbae09</code>, <code>abba61393</code>, <code>c5ba8050a</code>, <code>0adaf652c</code>, <code>e01a74ce6</code>), embedded <code>sn.toml</code>/<code>sn.lock</code> resolver binding (<code>99f347f27</code>, <code>f02c4e44b</code>), and <code>sn-site</code> favicon and <code>ensure_real_dir</code> hardening (<code>b5c5e63bf</code>). Wave AW adds <code>G2</code> <code>T-23</code>/<code>E-10</code> (<code>0d1817966</code>), <code>G10</code> WASM export cap (<code>d43a858f7</code>), <code>M3</code> <code>0 B</code> JS <code>script-src 'none'</code> (<code>c2ead12c1</code>, <code>288b8c508</code>), <code>stage0_min.c</code> and 4-module dual-CC seed DDC (<code>166fc1825</code>, <code>c15db1495</code>), 7-crate CSI/ESC/Bearer/<code>Cf</code> escape-parser hardening (<code>e3743aa84</code>&ndash;<code>a2e2da1c1</code>, <code>5d7bc5d</code>), Tier 1 crypto wall (<code>538d3a769</code>), <code>60/60</code> self-compile (<code>46d62717d</code>), frontier waterline (<code>aa7177341</code>), <code>PBR v14</code> crimson-forge optics (<code>207bb6084</code>), <code>sn-verify</code> v1.37/v2.34 (<code>802319691</code>), <code>M4</code> hero fold (<code>914a0715e</code>), <code>emit-c11</code> and <code>linux-aarch64</code> <code>OQ-5</code> bench (<code>35fffc56f</code>), and <code>@allow_secret</code> inline externs (<code>6115dc080</code>). Wave AX adds <code>Forge Climb</code> Kata 29 (<code>6d7c23c44</code>, 116-game, 116-kata quartet parity), <code>PBR v15</code> TRON Ares look-dev (<code>bf19c2e4e</code>), <code>100%</code> (<code>67/67</code>) <code>.sn</code> self-host kata completeness guard (<code>bfc017b25</code>), <code>sn-verify</code> v1.38/v2.35 (<code>f45936cd3</code>), <code>G2</code> Run 26 (<code>68.89%</code> pass@repair, <code>a58461ad3</code>, <code>8254b4833</code>), bundled <code>compiler/srx-sn</code> DDC verification (<code>4dcb4a244</code>), Tantrh naming sync and canonical <code>400/500/700</code> CSS font weights (<code>95b84f150</code>, <code>258f04e0c</code>), and 7-commit Bearer, pkg, IPv6, HTML, <code>AtomicSpscRing</code>, depot, and C11 crypto-wall hardening (<code>cce732675</code>, <code>d587288b5</code>, <code>67063e8f4</code>, <code>99532cf90</code>, <code>1bc6d3078</code>, <code>89fb8b0a9</code>, <code>3c3398af5</code>). Wave AY adds <code>Forge Blitz</code> Kata 30 (<code>e998a648c</code>, 120-game, 120-kata quartet parity), <code>PBR v17</code> Wave 3 TRON cinema optics (<code>bb23c56af</code>), self-hosted <code>Stage 2b==2c</code> seed and zero-Cargo <code>sn-verify</code>/<code>sn-bridge</code> bootstrap (<code>b1f09c412</code>, <code>17bf5223e</code>, <code>1d2b71fee</code>), <code>SN-SEM-01</code> checked div/rem/shift and integer-overflow traps with normative integer semantics (<code>aaa7337d9</code>, <code>90d04ac53</code>, <code>6b554b990</code>), zero-oracle stdio JSON <code>sn-verify</code> worker and <code>v1.40/v2.37</code> (<code>2585ab35c</code>, <code>cd0977782</code>), <code>G2</code> Run 27 14B/7B/<code>edit-xyz</code> receipt (<code>71f884488</code>), <code>sn-asset-gen</code> CI and hardening (<code>5c85ce25e</code>, <code>855ee9e83</code>), Tantrh UI headings (<code>f16e664e8</code>), and 7-crate chained Bearer/PEM and <code>sn-lsp</code> nofollow hardening (<code>5e1fc61bd</code>, <code>6767c773b</code>, <code>f9042a894</code>, <code>65a8e4730</code>, <code>7067180f6</code>, <code>2eead0d04</code>, <code>42a1e2505</code>). Wave AZ adds <code>Forge Slice</code> Kata 31 (<code>ba0d54f7d</code>, 124-game, 124-kata quartet parity), <code>PBR v18</code> Wave 4 TRON table and arena cinema optics (<code>a32289de5</code>), UB-free <code>wrap_*</code> and 18 integer conversion builtins (<code>28d4fdb10</code>), <code>LockGuard</code>/<code>staticmut</code>/<code>IR_INT_NARROW</code> hints and <code>guide:math</code> in 400 BPE (<code>4ee11278b</code>), <code>shulni</code> flow manifest and <code>srx-flow</code> delegator (<code>b86a44211</code>), <code>Rust 1.101</code> clippy and MSVC/GCC parity (<code>6cdb4fe3e</code>), and 12-commit <code>sn-bridge</code>/<code>sn-asset-gen</code>/<code>sn-verify</code>/<code>srx-sn</code>/<code>sn-reg</code> hardening (<code>6fbdc3044</code>, <code>f6b62f4b4</code>, <code>064b204fc</code>, <code>8afba742c</code>, <code>276e855ef</code>, <code>da191ee20</code>, <code>cf0c1052a</code>, <code>9799477b3</code>, <code>a0dcad09b</code>, <code>ebe149b79</code>, <code>8d2abeb5f</code>, <code>878b260c7</code>, <code>658f0bda7</code>, <code>698c17f58</code>). Wave BA adds <code>Forge Burst</code> Kata 32 (<code>429f61f11</code>, 128-game, 128-kata quartet parity), prebuilt <code>tools-target</code> hook and build routing (<code>560df4ff3</code>), and fail-closed <code>pkg-check</code> CLI flag and path guards (<code>921b48432</code>). Wave BB adds Wave 27 <code>Forge Dash</code> Kata 33 (<code>315ec3cd8</code>, 132-game, 132-kata quartet parity). Wave BC adds Architectural Editorial redesign and <code>nx.css</code> v2 (<code>d0e2f5ec0</code>), Wave 28 <code>Forge Slide</code> Kata 34 (<code>49c4b3e04</code>, 136-game, 136-kata quartet parity), Wave 29 <code>Forge Vial</code> Kata 35 (<code>e0388ac9c</code>), Pi Zero 2 W and RP2350 probes (<code>f1e8e14ed</code>, <code>61c49b734</code>), frozen <code>G2</code> split metrics and Phase 1.5 <code>sn-asset-gen</code> receipts (<code>9ed23931f</code>, <code>121635917</code>), compiler arithmetic-shift, narrowing, and arm-scope fixes (<code>4f97a207d</code>&ndash;<code>3921ac9e0</code>), and workspace <code>sn-reg</code>/<code>sn-site</code>/<code>sn-xtask</code>/<code>srx-sn</code> symlink, PEM, and CLI path hardening (<code>49ec9bac1</code>&ndash;<code>058b20e8a</code>). Wave BD adds Wave 30 <code>Forge Raid</code> Kata 36 (<code>913ef4c48</code>), <code>sn-verify</code> <code>v1.44/v2.41</code> trap-on-overflow semantics and anti-vacuous proofs (<code>ddbd633f2</code>), self-host <code>srx_sn_</code> helper prefix, arithmetic <code>&gt;&gt;</code>, and <code>platform_trap</code> (<code>0e56f226e</code>), <code>G2</code> Run 29 tuning receipt (<code>5aed3fa56</code>), 3-commit <code>sn-lsp</code> formatting, imports, and workspace lifecycle hardening (<code>b4a27e4d0</code>, <code>c240d41c5</code>, <code>7e2ec69fb</code>), and <code>sn-xtask</code>/<code>sn-reg</code>/<code>srx-sn</code> argv, path, and <code>sram_receipt</code> hardening (<code>e24532153</code>&ndash;<code>1a4ecfb0f</code>). Wave BE adds canonical pure-<code>.sn</code> <code>sn-verify</code> stdio JSON worker (<code>ADR-0009</code>, <code>f178d53b2</code>), self-host trapping integer <code>+</code>, <code>-</code>, <code>*</code>, and unary <code>-</code> helpers (<code>af892dc84</code>), <code>guide:base</code> <code>FnMut</code>/return/primitive hints (<code>59ba858f0</code>), post-G8 Phase 2A <code>sn-asset-gen</code> RFC (<code>606da067a</code>), Trinity <code>emit_sparks</code> and runtime-option sync (<code>d36b29054</code>), and 5-commit <code>sn-xtask</code>/<code>sn-lsp</code> nofollow, symlink, argv, and <code>g2</code> temp-I/O hardening (<code>481a6294c</code>&ndash;<code>9e6746d82</code>). Wave BF adds Wave 31 <code>Forge Lode</code> Kata 37 (<code>bf41a0892</code>, 148-game, 148-kata quartet parity), Wave 32 <code>Forge Rover</code> Kata 38 (<code>45f341b53</code>), hardware-adaptive morphing <code>nx.css</code> v3 (<code>c9091e982</code>), pure-<code>.sn</code> <code>studio_wasm</code> site island cutover (<code>df1c97306</code>, <code>fa54d4c8f</code>), <code>sn-verify</code> <code>v1.46/v2.43</code> and <code>v1.47/v2.44</code> div/rem/shift traps and split requires (<code>86409ce57</code>, <code>b2f66c1e8</code>), <code>strict_caps</code> defaults (<code>33415444c</code>), UB-free signed <code>&lt;&lt;</code> and checked array indexing (<code>aae207f2e</code>), 3-OS <code>sn-asset-gen</code> Phase 1.5 receipts (<code>d614bb368</code>), and workspace Windows reparse-point and <code>K-INV-12</code> escape-swallow hardening (<code>b672c87a2</code>, <code>3c30d784e</code>, <code>6068dd864</code>, <code>b07d0f919</code>&ndash;<code>b79f23e30</code>). Wave BG adds 152-game, 152-kata Wave 32 <code>Rover</code> quartet parity (<code>Forge Rover</code> Kata 38), native <code>pkg-lock</code> and cryptographic <code>--locked</code> SHA-256 verification (<code>ff2893471</code>), shared checked array-index helpers saving 33.6 KiB in <code>stage2_core.wasm</code> (<code>a595c6308</code>), 10k LOC check AST-clone speedup (<code>09300c346</code>), <code>sn-verify</code> <code>v1.49/v2.46</code> (<code>41a5e4119</code>), <code>&amp;mut Self</code> interface in-place borrow (<code>781b4ac2e</code>), topological C11 composite typedefs (<code>23963e4dc</code>), v2 brand assets (<code>faad7eedf</code>), Vx dossier (<code>2bb136fb9</code>), and multi-crate <code>K-INV-12</code> and Windows reparse-point hardening (<code>21e9f5392</code>&ndash;<code>7ebaafba5</code>). Wave BH adds Wave 33 <code>Forge Heli</code> Kata 39 (<code>8278dbcb8</code>, 156-game, 156-kata quartet parity), native <code>--depot</code> <code>SN-BUNDLE-V1</code> verification and <code>--strict-caps</code> (<code>d9cf24946</code>), <code>nx.css</code> v3.2 (<code>06de2cb6a</code>), self-hosted topological C11 typedefs, integer narrowing, large match arms, aggregate types, and <code>srx-sn</code> repair hints (<code>abc4236a2</code>, <code>763e1ffaa</code>, <code>5eb3974de</code>, <code>6c7edc6db</code>, <code>a7fa7e6f9</code>, <code>087b06253</code>), Run 31 <code>G2</code> 14B receipt (<code>1adcb1338</code>&ndash;<code>fa232faa9</code>), and multi-crate <code>K-INV-12</code> scrub hardening (<code>a212361de</code>, <code>9da4e81ed</code>, <code>a045ee694</code>). Wave BI adds Wave 34 <code>Forge Lift</code> Kata 40 (<code>e765d98da</code>, 160-game, 160-kata quartet parity), brand v3 emblem cutouts and bold lockups (<code>044356fe7</code>), three-OS bootstrap receipts (<code>47bb4774b</code>), 1 MiB host buffers and <code>G17.4</code> <code>PQC_PROFILE</code> (<code>cc3e0fe61</code>), <code>sn-verify</code> <code>v1.51/v2.48</code> (<code>2b67e55d0</code>), shared WASM <code>MemZero</code>/<code>MemCpy</code>/<code>MemFillI32</code>/<code>Shift</code> helpers saving 12.0 KiB in <code>stage2</code> (<code>bbed280c0</code>), self-hosted indexed struct, enum, and interface array fields (<code>910d3dab4</code>), contract-heavy compiler speedup (<code>787b3fc3b</code>), and multi-crate <code>K-INV-12</code>, CLI, and <code>sn-asset-gen</code> hardening (<code>71ea43b40</code>&ndash;<code>8c4950475</code>). Wave BJ adds Wave 35 <code>Forge Dive</code> Kata 41 (<code>ecbf85e1b</code>, 164-game, 164-kata quartet parity), <code>nx.css</code> v3.3 (<code>f0b2e932b</code>), brand v4 Trio shields (<code>ab3727a3e</code>), 47 grounded game narratives (<code>bce332740</code>), <code>sn-shader</code> Phase 1 bounded WGSL verifier and offline <code>naga --stdio</code> filter (<code>48d5367bc</code>, <code>3dc1b7384</code>, <code>f5332a9c6</code>), WASM -22.9 KiB <code>stage2</code> helper specialization (<code>d968f2701</code>), native self-hosted <code>guide</code>/<code>stdlib-index</code>/<code>grammar-ebnf</code> CLI parity (<code>f37114c0c</code>), 65535 sentinels and 4-deep nested struct and match support (<code>adea876c6</code>, <code>21cf2339f</code>, <code>5b432f38d</code>), <code>sn-verify</code> <code>v1.52/v2.49</code> (<code>197b2495c</code>), and <code>K-INV-12</code> nF-escape and CLI path hardening (<code>d58220b9a</code>&ndash;<code>604077e22</code>). Wave BK tracks Wave 36 <code>Forge Dome</code> Kata 42 (<code>8ed73ed09</code>, 168-game, 168-kata quartet parity), self-hosted <code>inspect-wave --json</code> and ABI header parity (<code>a042bb518</code>), <code>sn-shader</code> invisible checks and <code>emit_naga</code> file labels (<code>36f8a92a8</code>), <code>cfg(miri)</code> 8 MiB MCP bounds (<code>d70c23a3a</code>), and <code>sn-site</code>, <code>sn-verify</code>, and <code>sn-xtask</code> CLI path hardening (<code>5daa1b1a6</code>, <code>92e15c81b</code>). Wave BL tracks Wave 37 <code>Forge Fort</code> Kata 43 (<code>f2685b9b5</code>, 172-game, 172-kata quartet parity), accepted <code>ADR-0013</code> <code>RFC-H4</code> semantic graph, <code>ProofCertificateV1</code> depot receipts, and WASI 0.3 <code>SN-INV-01</code> hardening (<code>73c329c11</code>&ndash;<code>66a7b83a7</code>), <code>sn-shader</code> <code>SRXSPK01</code> multi-target pack with <code>ADR-0014</code> and <code>SN-FF-033</code> (<code>063853eea</code>, <code>c55552810</code>), self-hosted <code>map-trap</code> and 4-deep nested match expressions (<code>f35bd4081</code>, <code>24ad68508</code>), and depot/CLI error scrubbing (<code>52ead25e4</code>, <code>b756bb5a9</code>, <code>b2e6a1fec</code>). Wave BM tracks Wave 38 <code>Forge Disc</code> Kata 44 (<code>ccd744212</code>, 176-game, 176-kata quartet parity), <code>nx.css</code> v3.4 borderless tables and diptychs (<code>cc32bbec1</code>), Backend Tier 1 compiler identities CI (<code>d9f4d07a6</code>), Proposed <code>ADR-0015</code> gated desktop launcher seam (<code>fc9b70be3</code>), <code>HudSnapshot</code> 4 KiB prealloc cap (<code>d892741fc</code>), and native self-hosted <code>cas-index</code> and <code>cas-patch</code> CLI parity (<code>1c9cc00aa</code>). Wave BN tracks Wave 39 <code>Forge Chef</code> Kata 45 (<code>41b0c0fac</code>, 180-game quartet parity), native self-hosted <code>budget</code> CLI parity and Tarjan stack closure (<code>e3b318e07</code>), <code>srx-sn</code> graph shard and bundle metadata hardening (<code>8ace04218</code>, <code>1a280a167</code>), and <code>sn-shader</code> <code>--out</code> <code>O_NOFOLLOW</code> atomic write TOCTOU and <code>SRXSPK01</code> SPIR-V framing guards (<code>2612aa844</code>, <code>01c502023</code>). Wave BO tracks Wave 40 <code>Forge Serve</code> Kata 46 (<code>832ac6742</code>, 184-game quartet parity) and Wave 41 <code>Forge Rally</code> Kata 47 (<code>a7b7e9e</code>, 188 games), detached Ed25519 pack attestation and Phase-2 <code>.sn</code> frontend in <code>sn-shader</code> (<code>509b583d4</code>), Run 33 G2 receipt (<code>2f0f23388</code>), <code>O_NOFOLLOW</code> and <code>sn-reg</code> error-scrubbing guards (<code>1f8224e19</code>, <code>f8cb93879</code>), and <code>Handle</code>/<code>IR_INT_NARROW</code> repair hints (<code>998e181ce</code>). Wave BP tracks <code>sn-lsp</code> <code>graphSummary</code> payload validation, error scrubbing, and relative path normalization (<code>f02b4f9b4</code>), and bounded excess graph-node decode tests under <code>cfg(miri)</code> (<code>c34379cdb</code>). Wave BQ tracks extended native worker <code>lsp_query</code> parity for zero-oracle <code>sn-lsp</code> (<code>ADR-0009</code>, <code>265521291</code>), and widened worker detail buffer for GCC C23 with bounded Miri cap tests (<code>fdda3c467</code>). Wave BR tracks Wave 42 <code>Forge Pipe</code> Kata 48 (<code>2b63dc75e</code>, 192-game quartet parity), native <code>frontier-encode</code>/<code>decode</code> and <code>fmt</code>/<code>fix</code>/<code>repo-map</code> CLI parity (<code>92e3a223d</code>, <code>89cdeb195</code>), G5 RP2350 SRAM receipt (<code>3693536f6</code>), Run 33 G2 at <code>e386ccae</code> (<code>74f4c8837</code>), <code>sn-verify</code> <code>v1.54</code>/<code>v2.51</code> (<code>9933d72cb</code>), and <code>sn-site</code>/<code>sn-shader</code>/<code>srx-sn</code> hardening (<code>641788bea</code>, <code>c45353fe0</code>).</p>\
<span class=\"status-pill status-pill--ok\">Static Proof Card &middot; Zero WASM or boot.js Delta</span></div>\n\
</div>\n\
</section>\n\
<section class=\"trinity-arcades\">\n\
<div class=\"section-head\"><div><div class=\"eyebrow\">TANTRH ARCADES</div><h2>Play Across All Four Repositories</h2></div></div>\n\
<div class=\"grid grid-2\">\n\
<a class=\"card-link\" href=\"https://sharbh.dev/learn/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">SHARBH ADE &middot; sr / srx</div><h3>6 Sharbh ADE Games</h3><p class=\"muted\">Play CEDAR: BREACH, UNDO: REWIND, TOKENS: CRUSH, LATTICE: TRISHULA, SWARM: REFINERY, and VOICE: GUARD.</p></div><span class=\"card-foot\">sharbh.dev/learn/play/</span></a>\n\
<a class=\"card-link\" href=\"https://prangri.dev/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">PRANGRI TOOLKIT &middot; pn</div><h3>6 Prangri Toolkit Games</h3><p class=\"muted\">Play CAPSULE: OCCLUDE, TILE: PACER, PALETTE: G13, SEAM: FAILOVER, GLYPH: ATLAS, and FOCUS: LOCK.</p></div><span class=\"card-foot\">prangri.dev/play/</span></a>\n\
<a class=\"card-link\" href=\"https://mandrh.dev/play/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">MANDRH SUBSTRATE &middot; mn</div><h3>6 Mandrh OS Games</h3><p class=\"muted\">Play PCR-11: RATCHET, QUOTE: CUCKOO, BUDGET: 16GIB, IOMMU: RING0, CAP: ATTENUATE, and FORK: RESEED.</p></div><span class=\"card-foot\">mandrh.dev/play/</span></a>\n\
<a class=\"card-link\" href=\"https://sharbh.dev/learn/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">SHARBH LEARN HUB &middot; sr / srx</div><h3>Sharbh Onboarding Hub</h3><p class=\"muted\">Five-minute quickstart, role guides, and contributor workflow for the ADE.</p></div><span class=\"card-foot\">sharbh.dev/learn/</span></a>\n\
<a class=\"card-link\" href=\"https://prangri.dev/learn/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">PRANGRI LEARN HUB &middot; pn</div><h3>Prangri Onboarding Hub</h3><p class=\"muted\">Five-minute quickstart, role guides, and contributor workflow for the UI toolkit.</p></div><span class=\"card-foot\">prangri.dev/learn/</span></a>\n\
<a class=\"card-link\" href=\"https://mandrh.dev/learn/\" rel=\"noopener noreferrer\"><div><div class=\"eyebrow\">MANDRH LEARN HUB &middot; mn</div><h3>Mandrh Onboarding Hub</h3><p class=\"muted\">Five-minute quickstart, role guides, katas, and contributor workflow for the OS substrate.</p></div><span class=\"card-foot\">mandrh.dev/learn/</span></a>\n\
</div>\n\
<div class=\"card\"><div class=\"eyebrow\">TANTRH 3D RUNNER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/metro/\" rel=\"noopener noreferrer\">Metro Rail (Sharbh)</a> &middot; <a href=\"{forge_href}\">Forge Runner (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/skyrail/\" rel=\"noopener noreferrer\">Skyrail (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/ridge/\" rel=\"noopener noreferrer\">Summit Ridge (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D MATCH-3 QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/vault/\" rel=\"noopener noreferrer\">Obsidian Vault (Sharbh)</a> &middot; <a href=\"{crucible_href}\">Crucible Match (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prism/\" rel=\"noopener noreferrer\">Prism Match (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/vault/\" rel=\"noopener noreferrer\">Summit Vault (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D BRICK-BREAKER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/breaker/\" rel=\"noopener noreferrer\">Vault Breaker (Sharbh)</a> &middot; <a href=\"{anvil_href}\">Anvil Breaker (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/shatter/\" rel=\"noopener noreferrer\">Prism Shatter (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/breaker/\" rel=\"noopener noreferrer\">Summit Breaker (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D TOWER DEFENSE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/bastion/\" rel=\"noopener noreferrer\">Cyber Bastion (Sharbh)</a> &middot; <a href=\"{citadel_href}\">Alloy Citadel (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/beacon/\" rel=\"noopener noreferrer\">Prism Beacon (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/summit/\" rel=\"noopener noreferrer\">Summit Bastion (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D TACTICAL PINBALL QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/pinball/\" rel=\"noopener noreferrer\">Cyber Pinball (Sharbh)</a> &middot; <a href=\"{piston_href}\">Forge Piston (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/ricochet/\" rel=\"noopener noreferrer\">Prism Ricochet (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/latch/\" rel=\"noopener noreferrer\">Summit Latch (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D DRIFT RACER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/drift/\" rel=\"noopener noreferrer\">Cyber Drift (Sharbh)</a> &middot; <a href=\"{turbo_href}\">Forge Turbo (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/apex/\" rel=\"noopener noreferrer\">Prism Apex (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/vector/\" rel=\"noopener noreferrer\">Summit Vector (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D SPACE RAIL-SHOOTER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/vanguard/\" rel=\"noopener noreferrer\">Cyber Vanguard (Sharbh)</a> &middot; <a href=\"{starforge_href}\">Forge Nova (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/pulsar/\" rel=\"noopener noreferrer\">Prism Pulsar (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/sentinel/\" rel=\"noopener noreferrer\">Summit Sentinel (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D MINI-GOLF QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/green/\" rel=\"noopener noreferrer\">Cyber Green (Sharbh)</a> &middot; <a href=\"{slagputt_href}\">Forge Putt (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismputt/\" rel=\"noopener noreferrer\">Prism Putt (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/green/\" rel=\"noopener noreferrer\">Summit Green (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D BILLIARDS QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/billiards/\" rel=\"noopener noreferrer\">Cyber Cue (Sharbh)</a> &middot; <a href=\"{slagcue_href}\">Forge Cue (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismcue/\" rel=\"noopener noreferrer\">Prism Cue (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/cue/\" rel=\"noopener noreferrer\">Summit Cue (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D BOWLING QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/bowling/\" rel=\"noopener noreferrer\">Cyber Bowl (Sharbh)</a> &middot; <a href=\"{slagbowl_href}\">Forge Bowl (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismbowl/\" rel=\"noopener noreferrer\">Prism Bowl (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/bowl/\" rel=\"noopener noreferrer\">Summit Bowl (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D AIR HOCKEY QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/hockey/\" rel=\"noopener noreferrer\">Cyber Rink (Sharbh)</a> &middot; <a href=\"{slaghockey_href}\">Forge Rink (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismrink/\" rel=\"noopener noreferrer\">Prism Rink (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/rink/\" rel=\"noopener noreferrer\">Summit Rink (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D BLOCK-STACKER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/stack/\" rel=\"noopener noreferrer\">Cyber Stack (Sharbh)</a> &middot; <a href=\"{slagstack_href}\">Forge Stack (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismstack/\" rel=\"noopener noreferrer\">Prism Stack (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/stack/\" rel=\"noopener noreferrer\">Summit Stack (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON MAZE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/maze/\" rel=\"noopener noreferrer\">Cyber Maze (Sharbh)</a> &middot; <a href=\"{slagmaze_href}\">Forge Maze (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismmaze/\" rel=\"noopener noreferrer\">Prism Maze (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/maze/\" rel=\"noopener noreferrer\">Summit Maze (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D LIGHT-CYCLES QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/cycle/\" rel=\"noopener noreferrer\">Cyber Cycle (Sharbh)</a> &middot; <a href=\"{slagcycle_href}\">Forge Cycle (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismcycle/\" rel=\"noopener noreferrer\">Prism Cycle (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/cycle/\" rel=\"noopener noreferrer\">Summit Cycle (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D MARBLE SKY-RUN QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/roll/\" rel=\"noopener noreferrer\">Cyber Roll (Sharbh)</a> &middot; <a href=\"{slagroll_href}\">Forge Roll (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismroll/\" rel=\"noopener noreferrer\">Prism Roll (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/roll/\" rel=\"noopener noreferrer\">Summit Roll (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON LANE-HOPPER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/cross/\" rel=\"noopener noreferrer\">Cyber Cross (Sharbh)</a> &middot; <a href=\"{slagcross_href}\">Forge Cross (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismcross/\" rel=\"noopener noreferrer\">Prism Cross (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/cross/\" rel=\"noopener noreferrer\">Summit Cross (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON TANK ARENA QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/tank/\" rel=\"noopener noreferrer\">Cyber Tank (Sharbh)</a> &middot; <a href=\"{slagtank_href}\">Forge Tank (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismtank/\" rel=\"noopener noreferrer\">Prism Tank (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/tank/\" rel=\"noopener noreferrer\">Summit Tank (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON ISO-PYRAMID QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/hop/\" rel=\"noopener noreferrer\">Cyber Hop (Sharbh)</a> &middot; <a href=\"{slaghop_href}\">Forge Hop (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismhop/\" rel=\"noopener noreferrer\">Prism Hop (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/hop/\" rel=\"noopener noreferrer\">Summit Hop (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D FORMATION INVADERS QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/invade/\" rel=\"noopener noreferrer\">Cyber Invade (Sharbh)</a> &middot; <a href=\"{slaginvade_href}\">Forge Invade (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prisminvade/\" rel=\"noopener noreferrer\">Prism Invade (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/invade/\" rel=\"noopener noreferrer\">Summit Invade (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D GRID BOMBER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/bomber/\" rel=\"noopener noreferrer\">Cyber Bomber (Sharbh)</a> &middot; <a href=\"{slagbomber_href}\">Forge Bomber (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismbomber/\" rel=\"noopener noreferrer\">Prism Bomber (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/bomber/\" rel=\"noopener noreferrer\">Summit Bomber (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D METEOR FIELD QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/meteor/\" rel=\"noopener noreferrer\">Cyber Meteor (Sharbh)</a> &middot; <a href=\"{slagmeteor_href}\">Forge Meteor (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismmeteor/\" rel=\"noopener noreferrer\">Prism Meteor (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/meteor/\" rel=\"noopener noreferrer\">Summit Meteor (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D SKY SHIELD QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/missile/\" rel=\"noopener noreferrer\">Cyber Missile (Sharbh)</a> &middot; <a href=\"{slagmissile_href}\">Forge Missile (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismmissile/\" rel=\"noopener noreferrer\">Prism Missile (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/missile/\" rel=\"noopener noreferrer\">Summit Missile (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D LUNAR LANDER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/lander/\" rel=\"noopener noreferrer\">Cyber Lander (Sharbh)</a> &middot; <a href=\"{slaglander_href}\">Forge Lander (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismlander/\" rel=\"noopener noreferrer\">Prism Lander (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/lander/\" rel=\"noopener noreferrer\">Summit Lander (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D FUNGAL VIPER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/viper/\" rel=\"noopener noreferrer\">Cyber Viper (Sharbh)</a> &middot; <a href=\"{slagviper_href}\">Forge Viper (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismviper/\" rel=\"noopener noreferrer\">Prism Viper (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/viper/\" rel=\"noopener noreferrer\">Summit Viper (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D WEB VORTEX QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/vortex/\" rel=\"noopener noreferrer\">Cyber Vortex (Sharbh)</a> &middot; <a href=\"{slagvortex_href}\">Forge Vortex (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismvortex/\" rel=\"noopener noreferrer\">Prism Vortex (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/vortex/\" rel=\"noopener noreferrer\">Summit Vortex (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D SUBTERRANEAN DIG QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/dig/\" rel=\"noopener noreferrer\">Cyber Dig (Sharbh)</a> &middot; <a href=\"{slagdig_href}\">Forge Dig (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdig/\" rel=\"noopener noreferrer\">Prism Dig (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/dig/\" rel=\"noopener noreferrer\">Summit Dig (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D HORIZON DEFENDER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/defend/\" rel=\"noopener noreferrer\">Cyber Defend (Sharbh)</a> &middot; <a href=\"{slagdefend_href}\">Forge Defend (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdefend/\" rel=\"noopener noreferrer\">Prism Defend (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/defend/\" rel=\"noopener noreferrer\">Summit Defend (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D SKY JOUST QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/joust/\" rel=\"noopener noreferrer\">Cyber Joust (Sharbh)</a> &middot; <a href=\"{slagjoust_href}\">Forge Joust (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismjoust/\" rel=\"noopener noreferrer\">Prism Joust (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/joust/\" rel=\"noopener noreferrer\">Summit Joust (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D GIRDER CLIMB QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/climb/\" rel=\"noopener noreferrer\">Cyber Climb (Sharbh)</a> &middot; <a href=\"{slagclimb_href}\">Forge Climb (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismclimb/\" rel=\"noopener noreferrer\">Prism Climb (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/climb/\" rel=\"noopener noreferrer\">Summit Climb (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D ARENA BLITZ QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/blitz/\" rel=\"noopener noreferrer\">Cyber Blitz (Sharbh)</a> &middot; <a href=\"{slagblitz_href}\">Forge Blitz (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismblitz/\" rel=\"noopener noreferrer\">Prism Blitz (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/blitz/\" rel=\"noopener noreferrer\">Summit Blitz (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D TERRITORY SLICE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/slice/\" rel=\"noopener noreferrer\">Cyber Slice (Sharbh)</a> &middot; <a href=\"{slagslice_href}\">Forge Slice (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismslice/\" rel=\"noopener noreferrer\">Prism Slice (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/slice/\" rel=\"noopener noreferrer\">Summit Slice (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D ORB BURST QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/burst/\" rel=\"noopener noreferrer\">Cyber Burst (Sharbh)</a> &middot; <a href=\"{slagburst_href}\">Forge Burst (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismburst/\" rel=\"noopener noreferrer\">Prism Burst (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/burst/\" rel=\"noopener noreferrer\">Summit Burst (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D GEM DASH QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/dash/\" rel=\"noopener noreferrer\">Cyber Dash (Sharbh)</a> &middot; <a href=\"{slagdash_href}\">Forge Dash (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdash/\" rel=\"noopener noreferrer\">Prism Dash (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/dash/\" rel=\"noopener noreferrer\">Summit Dash (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D ICE SLIDE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/slide/\" rel=\"noopener noreferrer\">Cyber Slide (Sharbh)</a> &middot; <a href=\"{slagslide_href}\">Forge Slide (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismslide/\" rel=\"noopener noreferrer\">Prism Slide (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/slide/\" rel=\"noopener noreferrer\">Summit Slide (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D VIAL PURGE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/vial/\" rel=\"noopener noreferrer\">Cyber Vial (Sharbh)</a> &middot; <a href=\"{slagvial_href}\">Forge Vial (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismvial/\" rel=\"noopener noreferrer\">Prism Vial (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/vial/\" rel=\"noopener noreferrer\">Summit Vial (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D CANYON RAID QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/raid/\" rel=\"noopener noreferrer\">Cyber Raid (Sharbh)</a> &middot; <a href=\"{slagraid_href}\">Forge Raid (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismraid/\" rel=\"noopener noreferrer\">Prism Raid (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/raid/\" rel=\"noopener noreferrer\">Summit Raid (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D LODE RUN QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/lode/\" rel=\"noopener noreferrer\">Cyber Lode (Sharbh)</a> &middot; <a href=\"{slaglode_href}\">Forge Lode (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismlode/\" rel=\"noopener noreferrer\">Prism Lode (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/lode/\" rel=\"noopener noreferrer\">Summit Lode (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D LUNAR PATROL QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/rover/\" rel=\"noopener noreferrer\">Cyber Rover (Sharbh)</a> &middot; <a href=\"{slagrover_href}\">Forge Rover (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismrover/\" rel=\"noopener noreferrer\">Prism Rover (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/rover/\" rel=\"noopener noreferrer\">Summit Rover (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D CHOPLIFTER QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/heli/\" rel=\"noopener noreferrer\">Cyber Heli (Sharbh)</a> &middot; <a href=\"{slagheli_href}\">Forge Heli (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismheli/\" rel=\"noopener noreferrer\">Prism Heli (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/heli/\" rel=\"noopener noreferrer\">Summit Heli (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D ELEVATOR ACTION QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/lift/\" rel=\"noopener noreferrer\">Cyber Lift (Sharbh)</a> &middot; <a href=\"{slaglift_href}\">Forge Lift (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismlift/\" rel=\"noopener noreferrer\">Prism Lift (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/lift/\" rel=\"noopener noreferrer\">Summit Lift (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D ABYSS RESCUE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/dive/\" rel=\"noopener noreferrer\">Cyber Dive (Sharbh)</a> &middot; <a href=\"{slagdive_href}\">Forge Dive (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdive/\" rel=\"noopener noreferrer\">Prism Dive (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/dive/\" rel=\"noopener noreferrer\">Summit Dive (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D STAR CASTLE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/dome/\" rel=\"noopener noreferrer\">Cyber Dome (Sharbh)</a> &middot; <a href=\"{slagdome_href}\">Forge Dome (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdome/\" rel=\"noopener noreferrer\">Prism Dome (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/dome/\" rel=\"noopener noreferrer\">Summit Dome (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON FORTRESS QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/fort/\" rel=\"noopener noreferrer\">Cyber Fort (Sharbh)</a> &middot; <a href=\"{slagfort_href}\">Forge Fort (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismfort/\" rel=\"noopener noreferrer\">Prism Fort (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/fort/\" rel=\"noopener noreferrer\">Summit Fort (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON DISC QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/disc/\" rel=\"noopener noreferrer\">Cyber Disc (Sharbh)</a> &middot; <a href=\"{slagdisc_href}\">Forge Disc (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismdisc/\" rel=\"noopener noreferrer\">Prism Disc (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/disc/\" rel=\"noopener noreferrer\">Summit Disc (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON CHEF QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/chef/\" rel=\"noopener noreferrer\">Cyber Chef (Sharbh)</a> &middot; <a href=\"{slagchef_href}\">Forge Chef (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismchef/\" rel=\"noopener noreferrer\">Prism Chef (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/chef/\" rel=\"noopener noreferrer\">Summit Chef (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON SERVE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/serve/\" rel=\"noopener noreferrer\">Cyber Serve (Sharbh)</a> &middot; <a href=\"{slagserve_href}\">Forge Serve (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismserve/\" rel=\"noopener noreferrer\">Prism Serve (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/serve/\" rel=\"noopener noreferrer\">Summit Serve (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON RALLY QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/rally/\" rel=\"noopener noreferrer\">Cyber Rally (Sharbh)</a> &middot; <a href=\"{slagrally_href}\">Forge Rally (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismrally/\" rel=\"noopener noreferrer\">Prism Rally (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/rally/\" rel=\"noopener noreferrer\">Summit Rally (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON PIPE QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/pipe/\" rel=\"noopener noreferrer\">Cyber Pipe (Sharbh)</a> &middot; <a href=\"{slagpipe_href}\">Forge Pipe (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismpipe/\" rel=\"noopener noreferrer\">Prism Pipe (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/pipe/\" rel=\"noopener noreferrer\">Summit Pipe (Mandrh)</a></p>\
<div class=\"eyebrow\">TANTRH 3D NEON SWEEP QUARTET</div>\
<p class=\"muted\"><a href=\"https://sharbh.dev/learn/play/sweep/\" rel=\"noopener noreferrer\">Cyber Sweep (Sharbh)</a> &middot; <a href=\"{slagsweep_href}\">Forge Sweep (Shulni)</a> &middot; <a href=\"https://prangri.dev/play/prismsweep/\" rel=\"noopener noreferrer\">Prism Sweep (Prangri)</a> &middot; <a href=\"https://mandrh.dev/play/sweep/\" rel=\"noopener noreferrer\">Summit Sweep (Mandrh)</a></p></div>\n\
</section>\n",
    ));
    s
}

fn render_learn_quickstart(rendered: &RenderedDoc, resolver: &UrlResolver) -> String {
    render_learn_doc_page(
        "Quickstart",
        "learn/quickstart.md",
        "Onboarding",
        rendered,
        resolver,
    )
}

fn render_learn_doc_page(
    crumb: &str,
    rel_path: &str,
    badge: &str,
    rendered: &RenderedDoc,
    resolver: &UrlResolver,
) -> String {
    format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / <a href=\"{}\">Learn</a> / {}</p>\n\
<article class=\"doc-article\">\n\
<div class=\"doc-meta-bar\">\
<span class=\"status-pill status-pill--accent\">{}</span>\
<span>Source: <a href=\"https://github.com/Tantrh/shulni/blob/main/{}\" rel=\"noopener noreferrer\"><code>{}</code></a></span>\
</div>\n{}\n</article>\n",
        html_escape(&resolver.href("/")),
        html_escape(&resolver.href("/learn/")),
        html_escape(crumb),
        html_escape(badge),
        html_escape(rel_path),
        html_escape(rel_path),
        rendered.html,
    )
}

fn render_brand_page(data: &SiteData, resolver: &UrlResolver, target: SiteTarget) -> String {
    let rows: &[(&str, &str, &str)] = &[
        (
            "bg_canvas",
            "--sn-bg",
            "Emerald-Obsidian Canvas / Mint-Emerald Frost Canvas",
        ),
        ("bg_recessed", "--sn-band", "Recessed Code & Footer Surface"),
        ("bg_elevated", "--sn-panel", "Card & Reader Surface"),
        (
            "accent_primary",
            "--sn-accent",
            "Shulni Emerald / Forest Emerald Primary Accent",
        ),
        (
            "accent_on_primary",
            "--sn-accent-ink",
            "Text On Primary Accent",
        ),
        ("fg_primary", "--sn-ink", "Primary Headline Ink"),
        ("fg_secondary", "--sn-prose", "Body Prose Ink"),
        ("fg_muted", "--sn-muted", "Secondary Caption Ink"),
        ("focus_ring", "--sn-focus", "Keyboard Focus Ring"),
        ("status_pass", "--sn-ok", "Pass / Exact Match"),
        ("status_warn", "--sn-warn", "Warning / Scaffold / Unpinned"),
        ("status_fail", "--sn-danger", "Fail / Rejection / SN-INV-01"),
        ("status_info", "--sn-info", "Info / Planned / Links"),
    ];
    let mut s = format!(
        "<p class=\"breadcrumb\"><a href=\"{}\">Home</a> / Brand</p>\n\
<div class=\"eyebrow\">{} GENERATED FROM brand/themes/shulni.toml</div>\n\
<h1>Shulni Brand Kit &amp; Theme Tokens</h1>\n\
<p class=\"lead\">Every color on this site compiles directly from <code>brand/themes/shulni.toml</code> (hex source values for dark, light, and colorblind-safe CVD overlays).</p>\n\
<input class=\"filter-input\" type=\"checkbox\" id=\"brand-preview-light\">\
<label class=\"btn\" for=\"brand-preview-light\">Toggle Light / Dark Preview Card</label>\
<div class=\"brand-preview-box\"><div><strong>Shulni Emerald Obsidian &amp; Mint</strong><p class=\"muted\">Manual header mode and CVD toggles apply to the current page only.</p></div><span class=\"preview-cta\">Explore Waves</span></div>\n\
<h2>Semantic Chrome Tokens</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>TOML Key</th><th>CSS Variable</th><th>Dark</th><th>Light</th><th>Role</th></tr></thead><tbody>\n",
        resolver.href("/"),
        icon("palette"),
    );
    for (key, var, role) in rows {
        let d = data
            .theme
            .dark
            .chrome
            .get(*key)
            .map(|c| c.to_hex())
            .unwrap_or_default();
        let l = data
            .theme
            .light
            .chrome
            .get(*key)
            .map(|c| c.to_hex())
            .unwrap_or_default();
        let cls = key.replace('_', "-");
        s.push_str(&format!(
            "<tr><td><code>{key}</code></td><td><code>{var}</code></td><td><span class=\"swatch sw-dark-{cls}\" aria-hidden=\"true\"></span><code>{d}</code></td><td><span class=\"swatch sw-light-{cls}\" aria-hidden=\"true\"></span><code>{l}</code></td><td>{role}</td></tr>\n"
        ));
    }
    s.push_str("</tbody></table></div>\n<h2>Colorblind-Safe (CVD) Remap</h2>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>TOML Key</th><th>Dark CVD</th><th>Light CVD</th></tr></thead><tbody>\n");
    for key in [
        "status_pass",
        "status_warn",
        "status_fail",
        "status_info",
        "diff_add_fg",
        "diff_del_fg",
    ] {
        let d = data
            .theme
            .dark
            .cvd
            .get(key)
            .map(|c| c.to_hex())
            .unwrap_or_default();
        let l = data
            .theme
            .light
            .cvd
            .get(key)
            .map(|c| c.to_hex())
            .unwrap_or_default();
        let cls = key.replace('_', "-");
        s.push_str(&format!(
            "<tr><td><code>{key}</code></td><td><span class=\"swatch sw-cvd-dark-{cls}\" aria-hidden=\"true\"></span><code>{d}</code></td><td><span class=\"swatch sw-cvd-light-{cls}\" aria-hidden=\"true\"></span><code>{l}</code></td></tr>\n"
        ));
    }
    s.push_str(&format!(
        "</tbody></table></div>\n\
<h2>Typography &amp; Sharbh Nerd Font Suite</h2>\n\
<p class=\"muted\"><code>shulni.dev</code> serves self-hosted, subsetted <code>Apache-2.0</code> WOFF 1.0 webfonts built automatically from <code>Tantrh/sharbh</code> (<code>0 B</code> font binaries in Git, <code>font-src 'self'</code>). Body prose promotes <code>&quot;Sharbh Nerd Font&quot;</code> via <code>--sn-font-sans</code>, while code blocks and diagnostics promote <code>&quot;Sharbh Mono Nerd Font&quot;</code> and <code>&quot;Sharbh Symbols Nerd Font&quot;</code> via <code>--sn-font-mono</code>.</p>\n\
<p><a class=\"btn btn-primary\" href=\"https://sharbh.dev/fonts/\" rel=\"noopener noreferrer\">Open Sharbh Live Font Specimen {}</a></p>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>CSS Token</th><th>Family Stack</th><th>License</th><th>Role</th></tr></thead><tbody>\n\
<tr><td><code>--sn-font-mono</code></td><td><code>&quot;Sharbh Mono Nerd Font&quot;, &quot;Sharbh Symbols Nerd Font&quot;, ui-monospace</code></td><td><code>Apache-2.0</code></td><td>Code blocks, <code>.sn</code> listings, compiler diagnostics, and PUA icons</td></tr>\n\
<tr><td><code>--sn-font-sans</code></td><td><code>&quot;Sharbh Nerd Font&quot;, &quot;SF Pro Display&quot;, system-ui</code></td><td><code>Apache-2.0</code></td><td>Documentation prose and editorial UI</td></tr>\n\
</tbody></table></div>\n\
<div class=\"card prose\"><pre><code>pub fn verify_seal(a: U64, b: U64) -&gt; Bool {{\n    a != b &amp;&amp; a &gt;= 1\n}}</code></pre>\n\
<p class=\"muted\">Install the full 14-variant desktop suite locally by running <code>cargo xtask font install</code> inside <code>Tantrh/sharbh</code>.</p></div>\n\
<h2>Brand Asset Gallery</h2>\n\
<section class=\"brand-carousel\" aria-roledescription=\"carousel\" aria-label=\"Brand Asset Gallery\">\n\
<input class=\"carousel-radio\" type=\"checkbox\" id=\"art-manual\">\n\
<div class=\"carousel-toolbar\"><span class=\"carousel-hint\">Scroll-snap rail (0 Hz idle) &middot; Hover to zoom</span><label class=\"carousel-toggle\" for=\"art-manual\"><span class=\"carousel-dot-live\" aria-hidden=\"true\"></span> Auto-glide</label></div>\n\
<div class=\"carousel-viewport\" tabindex=\"0\">\n\
<div class=\"carousel-track\">\n",
        icon("arrow-right"),
    ));
    let wide_items: &[(&str, &str, &str, bool, bool)] = &[
        (
            "trinity-banner.jpg",
            "Tantrh Banner",
            "gallery-img--wide",
            true,
            false,
        ),
        (
            "foundry-hero.jpg",
            "Emerald Foundry — Hybrid Wave 5 + Cobra",
            "gallery-img--wide",
            false,
            false,
        ),
        (
            "social-preview.png",
            "GitHub Social Preview",
            "gallery-img--banner",
            false,
            true,
        ),
        ("hero.jpg", "Shulni Hero", "gallery-img--wide", false, false),
        (
            "social-banner.jpg",
            "Social Banner",
            "gallery-img--wide",
            false,
            false,
        ),
    ];
    let wide_len = wide_items.len();
    let mut wide_primary = String::new();
    let mut wide_clone = String::new();
    let mut wide_dots = String::new();
    for (idx, (file, label, cls, full_width, contain)) in wide_items.iter().enumerate() {
        let prev = (idx + wide_len - 1) % wide_len;
        let next = (idx + 1) % wide_len;
        let url = resolver.asset(&format!("brand/{file}"));
        let (w, h) = data.brand_dims.get(*file).copied().unwrap_or((1024, 1024));
        let media_cls = if *contain {
            "carousel-media carousel-media--contain"
        } else {
            "carousel-media"
        };
        let badge = format!("{w}&times;{h}");
        let card_cls = if *full_width {
            "carousel-slide gallery-card gallery-card--full"
        } else {
            "carousel-slide gallery-card"
        };
        wide_primary.push_str(&format!(
            "<figure id=\"brand-art-{idx}\" class=\"{card_cls}\"><div class=\"{media_cls}\"><span class=\"carousel-badge\">{badge}</span><img class=\"{cls}\" src=\"{url}\" alt=\"{label}\" width=\"{w}\" height=\"{h}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{url}\">{file}</a><a class=\"carousel-btn\" href=\"#brand-art-{prev}\" aria-label=\"Previous slide\">&larr;</a><a class=\"carousel-btn\" href=\"#brand-art-{next}\" aria-label=\"Next slide\">&rarr;</a></span></figcaption></figure>\n"
        ));
        wide_clone.push_str(&format!(
            "<figure class=\"carousel-slide gallery-card\"><div class=\"{media_cls}\"><span class=\"carousel-badge\">{badge}</span><img class=\"{cls}\" src=\"{url}\" alt=\"\" width=\"{w}\" height=\"{h}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" tabindex=\"-1\" href=\"{url}\">{file}</a></span></figcaption></figure>\n"
        ));
        wide_dots.push_str(&format!(
            "<a class=\"carousel-dot\" href=\"#brand-art-{idx}\">{label}</a>"
        ));
    }
    s.push_str(&format!(
        "<div class=\"carousel-group\">\n{wide_primary}</div>\n<div class=\"carousel-group carousel-group--clone\" aria-hidden=\"true\">\n{wide_clone}</div>\n</div>\n</div>\n<nav class=\"carousel-dots\" aria-label=\"Brand artwork slides\">{wide_dots}</nav>\n</section>\n<h3>Emblems &amp; Marks</h3>\n\
<section class=\"brand-carousel\" aria-roledescription=\"carousel\" aria-label=\"Emblems and Marks\">\n\
<input class=\"carousel-radio\" type=\"checkbox\" id=\"mark-manual\">\n\
<div class=\"carousel-toolbar\"><span class=\"carousel-hint\">Scroll-snap rail (0 Hz idle) &middot; Hover to zoom</span><label class=\"carousel-toggle\" for=\"mark-manual\"><span class=\"carousel-dot-live\" aria-hidden=\"true\"></span> Auto-glide</label></div>\n\
<div class=\"carousel-viewport\" tabindex=\"0\">\n\
<div class=\"carousel-track carousel-track--marks\">\n"
    ));
    let mark_items: &[(&str, &str, &str, &str)] = &[
        ("face.jpg", "Shulni Face Card", "gallery-img--square", ""),
        ("emblem.jpg", "Shulni Emblem", "gallery-img--square", ""),
        ("icon.jpg", "Shulni App Icon", "gallery-img--square", ""),
        (
            "mark.svg",
            "Geometric Mark (SVG)",
            "gallery-img--square",
            " carousel-media--contain",
        ),
        (
            "mono.svg",
            "Monochrome Mark (SVG)",
            "gallery-img--mono",
            " carousel-media--contain carousel-media--mono",
        ),
    ];
    let mark_len = mark_items.len();
    let mut mark_primary = String::new();
    let mut mark_clone = String::new();
    let mut mark_dots = String::new();
    for (idx, (file, label, cls, extra_media)) in mark_items.iter().enumerate() {
        let prev = (idx + mark_len - 1) % mark_len;
        let next = (idx + 1) % mark_len;
        let url = resolver.asset(&format!("brand/{file}"));
        let (w, h) = data.brand_dims.get(*file).copied().unwrap_or((1024, 1024));
        let badge = format!("{w}&times;{h}");
        mark_primary.push_str(&format!(
            "<figure id=\"brand-mark-{idx}\" class=\"carousel-slide carousel-slide--compact gallery-card\"><div class=\"carousel-media carousel-media--square{extra_media}\"><span class=\"carousel-badge\">{badge}</span><img class=\"{cls}\" src=\"{url}\" alt=\"{label}\" width=\"{w}\" height=\"{h}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{url}\">{file}</a><a class=\"carousel-btn\" href=\"#brand-mark-{prev}\" aria-label=\"Previous slide\">&larr;</a><a class=\"carousel-btn\" href=\"#brand-mark-{next}\" aria-label=\"Next slide\">&rarr;</a></span></figcaption></figure>\n"
        ));
        mark_clone.push_str(&format!(
            "<figure class=\"carousel-slide carousel-slide--compact gallery-card\"><div class=\"carousel-media carousel-media--square{extra_media}\"><span class=\"carousel-badge\">{badge}</span><img class=\"{cls}\" src=\"{url}\" alt=\"\" width=\"{w}\" height=\"{h}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" tabindex=\"-1\" href=\"{url}\">{file}</a></span></figcaption></figure>\n"
        ));
        mark_dots.push_str(&format!(
            "<a class=\"carousel-dot\" href=\"#brand-mark-{idx}\">{label}</a>"
        ));
    }
    s.push_str(&format!(
        "<div class=\"carousel-group\">\n{mark_primary}</div>\n<div class=\"carousel-group carousel-group--clone\" aria-hidden=\"true\">\n{mark_clone}</div>\n</div>\n</div>\n<nav class=\"carousel-dots\" aria-label=\"Emblems and marks slides\">{mark_dots}</nav>\n</section>\n<h3>Wallpapers</h3>\n"
    ));
    let wp_total = data.wallpapers.len();
    let wp_desktop = data
        .wallpapers
        .iter()
        .filter(|w| w.device_kind == "desktop")
        .count();
    let wp_ultrawide = data
        .wallpapers
        .iter()
        .filter(|w| w.device_kind == "ultrawide")
        .count();
    let wp_mobile = data
        .wallpapers
        .iter()
        .filter(|w| w.device_kind == "mobile")
        .count();
    s.push_str(&format!(
        "<div class=\"wp-stage\">\n\
<input class=\"carousel-radio\" type=\"radio\" name=\"wp-filter\" id=\"wp-all\" checked>\
<input class=\"carousel-radio\" type=\"radio\" name=\"wp-filter\" id=\"wp-desktop\">\
<input class=\"carousel-radio\" type=\"radio\" name=\"wp-filter\" id=\"wp-ultrawide\">\
<input class=\"carousel-radio\" type=\"radio\" name=\"wp-filter\" id=\"wp-mobile\">\n\
<div class=\"wp-filter-bar\" role=\"group\" aria-label=\"Filter wallpapers by device\">\
<label class=\"wp-filter-pill\" for=\"wp-all\">All ({wp_total})</label>\
<label class=\"wp-filter-pill\" for=\"wp-desktop\">Desktop 16:9 ({wp_desktop})</label>\
<label class=\"wp-filter-pill\" for=\"wp-ultrawide\">Ultrawide 21:9 ({wp_ultrawide})</label>\
<label class=\"wp-filter-pill\" for=\"wp-mobile\">Mobile 9:19.5 ({wp_mobile})</label>\
</div>\n\
<section class=\"brand-carousel\" aria-roledescription=\"carousel\" aria-label=\"Wallpapers\">\n\
<input class=\"carousel-radio\" type=\"checkbox\" id=\"wp-manual\">\n\
<div class=\"carousel-toolbar\"><span class=\"carousel-hint\">Scroll-snap rail (0 Hz idle) &middot; Hover to zoom</span><label class=\"carousel-toggle\" for=\"wp-manual\"><span class=\"carousel-dot-live\" aria-hidden=\"true\"></span> Auto-glide</label></div>\n\
<div class=\"carousel-viewport\" tabindex=\"0\">\n\
<div class=\"carousel-track carousel-track--wallpapers\">\n"
    ));
    let mut wp_primary = String::new();
    let mut wp_clone = String::new();
    let mut wp_dots = String::new();
    let mut wp_rows = String::new();
    for (idx, wp) in data.wallpapers.iter().enumerate() {
        let prev = if wp_total == 0 {
            0
        } else {
            (idx + wp_total - 1) % wp_total
        };
        let next = if wp_total == 0 {
            0
        } else {
            (idx + 1) % wp_total
        };
        let file = html_escape(&wp.filename);
        let label = html_escape(&wp.label);
        let device = html_escape(&wp.device_label);
        let res = html_escape(&wp.resolution);
        let kind = html_escape(&wp.device_kind);
        match target {
            SiteTarget::Website => {
                let url = html_escape(&resolver.asset(&format!("wallpapers/{}", wp.filename)));
                wp_primary.push_str(&format!(
                    "<figure id=\"wp-slide-{idx}\" data-wp=\"{kind}\" class=\"carousel-slide gallery-card\"><div class=\"carousel-media\"><span class=\"carousel-badge\">{device} &middot; {res}</span><img src=\"{url}\" alt=\"{label} — {device} ({res})\" width=\"{}\" height=\"{}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{url}\" download=\"{file}\">Download</a><a class=\"carousel-btn\" href=\"#wp-slide-{prev}\" aria-label=\"Previous slide\">&larr;</a><a class=\"carousel-btn\" href=\"#wp-slide-{next}\" aria-label=\"Next slide\">&rarr;</a></span></figcaption></figure>\n",
                    wp.width, wp.height
                ));
                wp_clone.push_str(&format!(
                    "<figure data-wp=\"{kind}\" class=\"carousel-slide gallery-card\"><div class=\"carousel-media\"><span class=\"carousel-badge\">{device} &middot; {res}</span><img src=\"{url}\" alt=\"\" width=\"{}\" height=\"{}\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>{label}</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" tabindex=\"-1\" href=\"{url}\" download=\"{file}\">Download</a></span></figcaption></figure>\n",
                    wp.width, wp.height
                ));
                wp_rows.push_str(&format!(
                    "<tr data-wp=\"{kind}\"><td>{device}</td><td class=\"nowrap\"><code>{res}</code></td><td>{label}</td><td><a href=\"{url}\" download=\"{file}\">{file}</a></td></tr>\n"
                ));
            }
            SiteTarget::GhPages => {
                let url = format!("{CANONICAL_ORIGIN}/assets/wallpapers/{file}");
                wp_primary.push_str(&format!(
                    "<figure id=\"wp-slide-{idx}\" data-wp=\"{kind}\" class=\"carousel-slide gallery-card\"><div class=\"carousel-media carousel-media--gh\"><span class=\"status-pill status-pill--accent\">{device}</span><h3>{label}</h3><p class=\"muted\"><code>{res}</code></p></div><figcaption class=\"gallery-label\"><a href=\"{url}\" rel=\"noopener noreferrer\">{file}</a><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"#wp-slide-{prev}\" aria-label=\"Previous slide\">&larr;</a><a class=\"carousel-btn\" href=\"#wp-slide-{next}\" aria-label=\"Next slide\">&rarr;</a></span></figcaption></figure>\n"
                ));
                wp_clone.push_str(&format!(
                    "<figure data-wp=\"{kind}\" class=\"carousel-slide gallery-card\"><div class=\"carousel-media carousel-media--gh\"><span class=\"status-pill status-pill--accent\">{device}</span><h3>{label}</h3><p class=\"muted\"><code>{res}</code></p></div><figcaption class=\"gallery-label\"><a tabindex=\"-1\" href=\"{url}\" rel=\"noopener noreferrer\">{file}</a></figcaption></figure>\n"
                ));
                wp_rows.push_str(&format!(
                    "<tr data-wp=\"{kind}\"><td>{device}</td><td class=\"nowrap\"><code>{res}</code></td><td>{label}</td><td><a href=\"{url}\" rel=\"noopener noreferrer\">{file}</a></td></tr>\n"
                ));
            }
        }
        wp_dots.push_str(&format!(
            "<a class=\"carousel-dot\" data-wp=\"{kind}\" href=\"#wp-slide-{idx}\">{label}</a>"
        ));
    }
    let print_dark_url = html_escape(&resolver.asset("print/mark-dark.svg"));
    let print_light_url = html_escape(&resolver.asset("print/mark-light.svg"));
    let print_sticker_url = html_escape(&resolver.asset("print/sticker-diecut.svg"));
    let lockup_dark_url = html_escape(&resolver.asset("brand/lockup-dark.svg"));
    let lockup_light_url = html_escape(&resolver.asset("brand/lockup-light.svg"));
    s.push_str(&format!(
        "<div class=\"carousel-group\">\n{wp_primary}</div>\n<div class=\"carousel-group carousel-group--clone\" aria-hidden=\"true\">\n{wp_clone}</div>\n</div>\n</div>\n<nav class=\"carousel-dots\" aria-label=\"Wallpaper slides\">{wp_dots}</nav>\n</section>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Device</th><th>Resolution</th><th>Artwork</th><th>Download</th></tr></thead><tbody>\n{wp_rows}</tbody></table></div>\n</div>\n\
<h3 id=\"print-pack\">Print &amp; Sticker Vector Pack</h3>\n\
<p class=\"muted\">Print-flattened Register A vector masters for personal laptop stickers and free non-profit meetup giveaways under <a href=\"https://github.com/Tantrh/shulni/blob/main/TRADEMARKS.md\" rel=\"noopener noreferrer\">TRADEMARKS.md</a>.</p>\n\
<div class=\"grid-3 print-pack-grid\">\n\
<figure class=\"gallery-card\"><div class=\"carousel-media carousel-media--square carousel-media--contain print-media--dark\"><span class=\"carousel-badge\">256&times;256 &middot; SVG</span><img src=\"{print_dark_url}\" alt=\"Shulni dark-substrate print mark\" width=\"256\" height=\"256\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>Dark Substrate Mark</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{print_dark_url}\" download=\"shulni-mark-dark.svg\">Download</a></span></figcaption></figure>\n\
<figure class=\"gallery-card\"><div class=\"carousel-media carousel-media--square carousel-media--contain print-media--light\"><span class=\"carousel-badge\">256&times;256 &middot; SVG</span><img src=\"{print_light_url}\" alt=\"Shulni light-substrate print mark\" width=\"256\" height=\"256\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>Light Substrate Mark</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{print_light_url}\" download=\"shulni-mark-light.svg\">Download</a></span></figcaption></figure>\n\
<figure class=\"gallery-card\"><div class=\"carousel-media carousel-media--square carousel-media--contain print-media--dark\"><span class=\"carousel-badge\">300&times;300 &middot; SVG</span><img src=\"{print_sticker_url}\" alt=\"Shulni die-cut sticker artwork with bleed and cut contour\" width=\"300\" height=\"300\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>Die-Cut Sticker</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{print_sticker_url}\" download=\"shulni-sticker-diecut.svg\">Download</a></span></figcaption></figure>\n\
</div>\n\
<h2 id=\"lockups\">Wordmark Lockups &amp; Guardrails</h2>\n\
<p class=\"muted\">Official horizontal SVG lockups pairing the geometric mark with the <code>SHOOL-nee</code> wordmark. Use on headers, slides, and docs with at least 20% clear space.</p>\n\
<div class=\"lockup-grid\">\n\
<figure class=\"gallery-card\"><div class=\"lockup-stage lockup-stage--dark\"><img src=\"{lockup_dark_url}\" alt=\"Shulni horizontal wordmark lockup for dark backgrounds\" width=\"520\" height=\"128\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>Dark Background Lockup</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{lockup_dark_url}\" download=\"shulni-lockup-dark.svg\">Download SVG</a></span></figcaption></figure>\n\
<figure class=\"gallery-card\"><div class=\"lockup-stage lockup-stage--light\"><img src=\"{lockup_light_url}\" alt=\"Shulni horizontal wordmark lockup for light backgrounds\" width=\"520\" height=\"128\" loading=\"lazy\"></div><figcaption class=\"gallery-label\"><span>Light Background Lockup</span><span class=\"carousel-actions\"><a class=\"carousel-btn\" href=\"{lockup_light_url}\" download=\"shulni-lockup-light.svg\">Download SVG</a></span></figcaption></figure>\n\
</div>\n\
<div class=\"guardrail-grid\">\n\
<div class=\"guardrail-card guardrail-card--do\"><h4>Do</h4><ul><li>Spell <strong>Shulni</strong> and pronounce <strong>SHOOL-nee</strong>.</li><li>Use extension <code>.sn</code> and license <code>Apache-2.0</code>.</li><li>Keep the silver crescent moon upright with horns pointing up.</li><li>Preserve at least 20% empty clear space around the outer tile.</li></ul></div>\n\
<div class=\"guardrail-card guardrail-card--dont\"><h4>Do Not</h4><ul><li>Do not spell Shulini or Shoolini in product or brand copy.</li><li>Do not rotate, stretch, or add drop shadows to SVG marks.</li><li>Do not place text or UI badges inside raster artwork.</li><li>Do not ship <code>brand/drafts/</code> or <code>brand/social/</code> in public sites.</li></ul></div>\n\
</div>\n\
<h2 id=\"origin\">Why the Name Shulni?</h2>\n\
<div class=\"card prose\"><p><strong>Shulni</strong> (<code>SHOOL-nee</code>) derives from a classical root of focused discipline. In Tantrh, Shulni is the viewer-left emerald wing: strict ISO C11 output, bounded arenas, and deterministic compilation across every target.</p>\
<p class=\"muted\">Brand kits: <a href=\"https://sharbh.dev/brand/\" rel=\"noopener noreferrer\">sharbh.dev/brand/</a> &middot; <a href=\"https://prangri.dev/brand/\" rel=\"noopener noreferrer\">prangri.dev/brand/</a> &middot; <a href=\"https://mandrh.dev/brand/\" rel=\"noopener noreferrer\">mandrh.dev/brand/</a>. Exploration drafts and social media packs are excluded from public site builds.</p></div>\n"
    ));
    s
}

fn render_learn_katas(data: &SiteData, resolver: &UrlResolver) -> String {
    let home = html_escape(&resolver.href("/"));
    let learn = html_escape(&resolver.href("/learn/"));
    let mut s = format!(
        "<!--email_off-->\n<p class=\"breadcrumb\"><a href=\"{home}\">Home</a> / <a href=\"{learn}\">Learn</a> / Katas</p>\n\
<h1>Shulni Onboarding Katas</h1>\n\
<p class=\"lead\">Practice compiler rules locally with <code>cargo xtask learn</code>. Edits live in gitignored <code>.srx/learn-scratch/&lt;id&gt;/</code> to keep <code>git status</code> clean (not an OS security sandbox).</p>\n\
<pre><code>cargo xtask learn list\ncargo xtask learn next\ncargo xtask learn check --all</code></pre>\n\
<div class=\"table-scroll\" tabindex=\"0\"><table><thead><tr><th>Kata</th><th>Track</th><th>Verifier</th><th>Expected Fail</th><th>Summary &amp; Hint</th><th>Commands</th></tr></thead><tbody>\n"
    );
    for k in &data.katas {
        s.push_str(&format!(
            "<tr id=\"kata-{}\"><td><code>{}</code><br>{}</td><td>{}<br><span class=\"muted\">{}</span></td><td><code>{}</code></td><td><code>{}</code></td><td>{}<br><span class=\"muted\">Hint: {}</span></td><td><code>cargo xtask learn start {}</code><br><code>cargo xtask learn check {}</code></td></tr>\n",
            html_escape(&k.id),
            html_escape(&k.id),
            html_escape(&k.title),
            html_escape(&k.track),
            html_escape(&k.difficulty),
            html_escape(&k.verifier),
            html_escape(&k.expected_fail_signature),
            html_escape(&k.summary),
            html_escape(&k.hint),
            html_escape(&k.id),
            html_escape(&k.id),
        ));
    }
    s.push_str(&format!(
        "</tbody></table></div>\n<p class=\"muted\">Practice concepts interactively in the <a href=\"{learn}\">Shulni 3D Labs Hub</a>.</p>\n<!--/email_off-->\n"
    ));
    s
}

fn build_llms_txt(data: &SiteData, resolver: &UrlResolver) -> String {
    let m = &data.messaging;
    let mut s = format!(
        "# Shulni\n\n> {} Version: {}. Status: {}. License: {}.\n\n## Operator Procedure\nCanonical `.sn` source is the authority. Do not edit emitted C11 bytes.\n\n1. Check one probe: `srx-sn check probes/blood/main.sn`.\n2. Index leases: `srx-sn cas-index --cache-dir target/sn-cache --epoch 0 probes/blood/main.sn`.\n3. Call MCP `search`, then `execute` on one of the six live `shulni_*` tools.\n4. Preview writes with default MCP `shulni_cas_patch` or `shulni_fix`. Copy `preview_source` and `reviewed_digest`.\n5. Commit only when `commit:true` and `reviewed_digest` match the preview.\n6. Check the same probe again. Keep the original file intact until the digest matches.\n7. Run the 60-second repair demo: `cargo xtask demo agent-edit`.\n\n## Runtime\nDocumentation and core routes run under script-src 'none' (0 B JS · 0 B telemetry · 0 B third-party JS). /learn/studio/ and six arcade routes under /learn/ load SRI-pinned WASM on shulni.dev.\n\n## Machine Specs\n- [stdlib-index.yaml]({})\n- [grammar.lark]({})\n- [build-manifest.json]({})\n\n## Primary Pages\n- [Home]({})\n- [Compiled Examples]({})\n- [Compile-Fail Tests]({})\n- [Reference]({})\n- [Gates & G2 Tasks]({})\n- [Interactive Labs]({})\n- [Five-Minute Quickstart]({})\n- [Onboarding Katas]({})\n- [Cookbook: Check and Emit]({})
- [Cookbook: Emit Strict ISO C11]({})\n- [Cookbook: Verify Gates and Katas]({})\n- [Cookbook: Blood Probe and Site]({})\n- [Cookbook: Ship Your First Signed PR]({})\n- [Troubleshooting Guide]({})\n- [Live Compiler Studio (WASM)]({})\n- [Morph Fidelity Showcase]({})\n- [Docs Hub]({})\n",
        m.meta_description,
        data.version,
        m.maturity,
        data.license_summary,
        resolver.canonical("/spec/stdlib-index.yaml"),
        resolver.canonical("/spec/grammar.lark"),
        resolver.canonical("/build-manifest.json"),
        resolver.canonical("/"),
        resolver.canonical("/waves/"),
        resolver.canonical("/waves/invariants/"),
        resolver.canonical("/reference/"),
        resolver.canonical("/gates/"),
        resolver.canonical("/learn/"),
        resolver.canonical("/learn/quickstart/"),
        resolver.canonical("/learn/katas/"),
        resolver.canonical("/learn/cookbook-check/"),
        resolver.canonical("/learn/cookbook-c11/"),
        resolver.canonical("/learn/cookbook-verify/"),
        resolver.canonical("/learn/cookbook-wasm/"),
        resolver.canonical("/learn/cookbook-pr/"),
        resolver.canonical("/learn/troubleshooting/"),
        resolver.canonical("/learn/studio/"),
        resolver.canonical("/showcase/"),
        resolver.canonical("/docs/"),
    );
    s.push_str(&format!(
        "\n## Tantrh\n\
- [Tantrh (tantrh.com)](https://tantrh.com/): Company hub ([llms.txt](https://tantrh.com/llms.txt))\n\
- [Sharbh (sharbh.dev)](https://sharbh.dev/): {}\n\
- [Sharbh Hub (hub.sharbh.dev)](https://hub.sharbh.dev/)\n\
- [Sharbh Marketplace (market.sharbh.dev)](https://market.sharbh.dev/)\n\
- [Shulni (shulni.dev)](https://shulni.dev/): {}\n\
- [Shulni Hub (hub.shulni.dev)](https://hub.shulni.dev/)\n\
- [Shulni Marketplace (market.shulni.dev)](https://market.shulni.dev/)\n\
- [Prangri (prangri.dev)](https://prangri.dev/): {}\n\
- [Prangri Hub (hub.prangri.dev)](https://hub.prangri.dev/)\n\
- [Prangri Marketplace (market.prangri.dev)](https://market.prangri.dev/)\n\
- [Mandrh (mandrh.dev)](https://mandrh.dev/): {}\n",
        m.trinity_sharbh, m.trinity_shulni, m.trinity_prangri, m.trinity_mandrh
    ));
    s.push_str("\n## Documentation\n");
    for d in &data.docs {
        s.push_str(&format!(
            "- [{}]({})\n",
            d.title,
            resolver.canonical(&format!("/docs/{}/", d.slug))
        ));
    }
    s
}

fn build_llms_full_txt(data: &SiteData) -> String {
    let mut s = format!(
        "# Shulni Normative Corpus (v{})\n\n> Compact stdlib index, llguidance grammar, and core repository documentation (generated C11 excluded).\n\n## G15 Stdlib Index\n\n```yaml\n{}\n```\n\n## G2 llguidance Lark EBNF\n\n```ebnf\n{}\n```\n",
        data.version,
        data.stdlib_index_yaml.trim(),
        data.ebnf_grammar.trim(),
    );
    for d in &data.docs {
        if matches!(
            d.slug.as_str(),
            "specs/sn" | "adr/0001-stage1-c11" | "principles/index" | "agents"
        ) {
            s.push_str(&format!(
                "\n---\n\n<!-- source: {} -->\n{}\n",
                d.rel_path,
                d.body_md.trim()
            ));
        }
    }
    s
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn json_ld_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn render_home_json_ld(version: &str, canonical_home: &str) -> String {
    let description = "Shulni is a programming language with explicit effects and lexical arenas that compiles to strict ISO C11 and WASI 0.3 for constrained boards, MCUs, Prangri UIs, and local AI.";
    let compiler_desc = "Shulni compiler emits strict ISO C11 and WASI 0.3 artifacts with static effect and arena checks.";
    let base = canonical_home.trim_end_matches('/');
    let lang_id = format!("{base}/#lang");
    let compiler_id = format!("{base}/#compiler");
    format!(
        "<script type=\"application/ld+json\">{{\"@context\":\"https://schema.org\",\"@graph\":[{{\"@type\":\"Organization\",\"@id\":\"https://tantrh.com/#org\",\"name\":\"Tantrh\",\"url\":\"https://tantrh.com/\"}},{{\"@type\":\"ProgrammingLanguage\",\"@id\":\"{}\",\"name\":\"Shulni\",\"url\":\"{}\",\"description\":\"{}\"}},{{\"@type\":\"SoftwareApplication\",\"@id\":\"{}\",\"name\":\"Shulni Compiler\",\"applicationCategory\":\"DeveloperApplication\",\"softwareVersion\":\"{}\",\"license\":\"https://www.apache.org/licenses/LICENSE-2.0\",\"url\":\"{}\",\"codeRepository\":\"https://github.com/Tantrh/shulni\",\"publisher\":{{\"@id\":\"https://tantrh.com/#org\"}},\"programmingLanguage\":{{\"@id\":\"{}\"}},\"author\":{{\"@type\":\"Person\",\"name\":\"Sarvex Jatasra\"}},\"description\":\"{}\"}}]}}</script>\n",
        json_ld_escape(&lang_id),
        json_ld_escape(canonical_home),
        json_ld_escape(description),
        json_ld_escape(&compiler_id),
        json_ld_escape(version),
        json_ld_escape(canonical_home),
        json_ld_escape(&lang_id),
        json_ld_escape(compiler_desc),
    )
}

fn rfc2822_date(iso: &str) -> Option<String> {
    let mut parts = iso.trim().split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: usize = parts.next()?.parse().ok()?;
    let day: i32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let dow = ((y + y / 4 - y / 100 + y / 400 + OFFSETS[month - 1] + day).rem_euclid(7)) as usize;
    Some(format!(
        "{}, {:02} {} {:04} 00:00:00 +0000",
        DAYS[dow],
        day,
        MONTHS[month - 1],
        year
    ))
}

fn render_changelog_rss(changelog_md: &str, resolver: &UrlResolver, version: &str) -> String {
    let mut items: Vec<(String, Option<String>, String)> = Vec::new();
    let mut cur_title: Option<String> = None;
    let mut cur_date: Option<String> = None;
    let mut cur_body = String::new();
    for line in changelog_md.lines() {
        if let Some(heading) = line.strip_prefix("## [") {
            if let Some(t) = cur_title.take() {
                items.push((t, cur_date.take(), std::mem::take(&mut cur_body)));
            }
            let title = format!("[{heading}");
            let date = heading
                .split_once("] - ")
                .map(|(_, d)| d.trim().to_owned())
                .filter(|d| d.len() == 10);
            cur_title = Some(title);
            cur_date = date;
        } else if let Some(heading) = line.strip_prefix("## ") {
            if let Some(t) = cur_title.take() {
                items.push((t, cur_date.take(), std::mem::take(&mut cur_body)));
            }
            cur_title = Some(heading.trim().to_owned());
            cur_date = None;
        } else if cur_title.is_some() {
            cur_body.push_str(line);
            cur_body.push('\n');
        }
    }
    if let Some(t) = cur_title {
        items.push((t, cur_date, cur_body));
    }

    let site_url = resolver.canonical("/");
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<rss version=\"2.0\">\n\
  <channel>\n\
    <title>Shulni Changelog (v{})</title>\n\
    <link>{}</link>\n\
    <description>Shulni releases and compiler changes.</description>\n",
        xml_escape(version),
        xml_escape(&site_url)
    );
    for (idx, (title, date_opt, body)) in items.iter().enumerate() {
        let trimmed = body.trim();
        let desc: String = if trimmed.chars().count() > 1200 {
            let prefix: String = trimmed.chars().take(1197).collect();
            format!("{prefix}...")
        } else {
            trimmed.to_owned()
        };
        let guid = format!("shulni-changelog-{idx}-{}", title.replace(' ', "-"));
        xml.push_str("    <item>\n");
        xml.push_str(&format!("      <title>{}</title>\n", xml_escape(title)));
        xml.push_str(
            "      <link>https://github.com/Tantrh/shulni/blob/main/CHANGELOG.md</link>\n",
        );
        xml.push_str(&format!(
            "      <guid isPermaLink=\"false\">{}</guid>\n",
            xml_escape(&guid)
        ));
        if let Some(d) = date_opt.as_deref().and_then(rfc2822_date) {
            xml.push_str(&format!("      <pubDate>{d}</pubDate>\n"));
        }
        xml.push_str(&format!(
            "      <description>{}</description>\n",
            xml_escape(&desc)
        ));
        xml.push_str("    </item>\n");
    }
    xml.push_str("  </channel>\n</rss>\n");
    xml
}

#[cfg(test)]
mod feed_tests {
    use super::*;

    #[test]
    fn changelog_rss_truncates_at_1200_chars_and_emits_rfc2822_pubdate() {
        let long_body = "x".repeat(1500);
        let md = format!("## [0.0.1] - 2026-12-25\n{long_body}\n");
        let resolver = UrlResolver {
            origin: "https://shulni.dev".to_owned(),
            base_path: "/".to_owned(),
            asset_versions: BTreeMap::new(),
            css_asset_names: BTreeMap::new(),
        };
        let xml = render_changelog_rss(&md, &resolver, "0.0.1");
        assert!(xml.contains("<pubDate>Fri, 25 Dec 2026 00:00:00 +0000</pubDate>"));
        assert!(xml.contains("shulni-changelog-0-[0.0.1]---2026-12-25"));
        let start = xml.rfind("<description>").map(|i| i + 13).unwrap_or(0);
        let end = xml[start..].find("</description>").unwrap_or(0);
        assert_eq!(xml[start..start + end].chars().count(), 1200);
        assert!(xml[start..start + end].ends_with("..."));
    }

    #[test]
    fn home_json_ld_escapes_script_breakers_cleanly() {
        let tag = render_home_json_ld("0.0.1", "https://shulni.dev/");
        assert!(tag.starts_with("<script type=\"application/ld+json\">"));
        assert!(tag.trim_end().ends_with("</script>"));
        assert!(tag.contains("\"@id\":\"https://tantrh.com/#org\""));
        assert!(
            tag.contains("\"@type\":\"ProgrammingLanguage\",\"@id\":\"https://shulni.dev/#lang\"")
        );
        assert!(tag.contains(
            "\"@type\":\"SoftwareApplication\",\"@id\":\"https://shulni.dev/#compiler\""
        ));
        assert!(tag.contains("\"codeRepository\":\"https://github.com/Tantrh/shulni\""));
        assert!(tag.contains("\"author\":{\"@type\":\"Person\",\"name\":\"Sarvex Jatasra\"}"));
    }

    #[test]
    fn url_resolver_emits_hashed_css_without_query_and_keeps_query_for_non_css() {
        let mut versions = BTreeMap::new();
        versions.insert("arcade/boot.js".to_owned(), "deadbeef1234".to_owned());
        versions.insert(
            "site.0123456789ab.css".to_owned(),
            "0123456789ab".to_owned(),
        );
        let mut css_names = BTreeMap::new();
        css_names.insert("site.css".to_owned(), "site.0123456789ab.css".to_owned());
        let resolver = UrlResolver::new("https://shulni.dev", "/shulni")
            .with_asset_versions(versions)
            .with_css_asset_names(css_names);
        assert_eq!(
            resolver.asset("site.css"),
            "/shulni/assets/site.0123456789ab.css"
        );
        assert_eq!(
            resolver.asset("site.0123456789ab.css"),
            "/shulni/assets/site.0123456789ab.css"
        );
        assert_eq!(
            resolver.asset("arcade/boot.js"),
            "/shulni/assets/arcade/boot.js?v=deadbeef1234"
        );
    }

    #[test]
    fn website_headers_mark_hashed_css_stems_immutable() {
        for stem in [
            "/assets/site.*",
            "/assets/studio.*",
            "/assets/nx.*",
            "/assets/interactive.*",
            "/assets/arcade.*",
            "/assets/flagship.*",
        ] {
            let block = format!(
                "{stem}\n  ! Cache-Control\n  Cache-Control: public, max-age=31536000, immutable"
            );
            assert!(
                WEBSITE_HEADERS.contains(&block),
                "missing immutable header rule for {stem}"
            );
        }
    }
}
