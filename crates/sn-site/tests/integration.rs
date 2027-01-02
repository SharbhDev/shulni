use sn_site::build_site;
use sn_site::cli::{BuildOptions, CANONICAL_ORIGIN, SiteTarget};
use sn_site::diagrams::{compile_mermaid_layout, rects_overlap};
use sn_site::ingest::ingest_repo;
use sn_site::theme::parse_shulni_toml;
use sn_site::verify::verify_site;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("../.."))
}

fn temp_out(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("sn-site-test-{label}-{nanos}"))
}

fn read_hashed_css(out: &std::path::Path, stem: &str) -> Result<(String, String), String> {
    let assets = out.join("assets");
    assert!(
        !assets.join(format!("{stem}.css")).exists(),
        "unhashed assets/{stem}.css must not exist"
    );
    let mut matches = Vec::new();
    for entry in fs::read_dir(&assets).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix(&format!("{stem}."))
            && let Some(hash) = rest.strip_suffix(".css")
            && hash.len() == 12
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            matches.push(name);
        }
    }
    if matches.len() != 1 {
        return Err(format!(
            "expected exactly 1 immutable {stem}.<sha12>.css in assets/, found {matches:?}"
        ));
    }
    let name = matches.remove(0);
    let content = fs::read_to_string(assets.join(&name)).map_err(|e| e.to_string())?;
    Ok((name, content))
}

#[test]
fn website_target_builds_and_verifies_all_invariants() -> Result<(), String> {
    let repo = repo_root();
    let out = temp_out("website");
    let manifest = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo,
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;

    assert_eq!(manifest.js_file_count, 0);
    assert_eq!(manifest.wasm_file_count, 0);
    assert_eq!(manifest.broken_link_count, 0);
    assert_eq!(manifest.security_header_mode, "http_headers");
    assert_eq!(manifest.gate_count, 25);
    assert_eq!(manifest.g2_task_count, 30);
    assert_eq!(manifest.toolchain_target_count, 6);
    assert_eq!(manifest.sn_modules.len(), 10);
    assert!(manifest.max_page_gzip_bytes <= 153_600);
    assert!(out.join("_headers").is_file());
    assert!(out.join("_redirects").is_file());
    assert!(!out.join("investors/index.html").exists());
    let (site_css_name, site_css) = read_hashed_css(&out, "site")?;
    let (studio_css_name, studio_css) = read_hashed_css(&out, "studio")?;
    let (interactive_css_name, _interactive_css) = read_hashed_css(&out, "interactive")?;
    assert!(
        site_css.contains(".site-header { position: sticky; top: 0; z-index: 100; height: 58px;"),
        "assets/{site_css_name} missing canonical 58px sticky header"
    );
    assert!(
        !site_css.contains("/*"),
        "assets/{site_css_name} must strip CSS comments"
    );
    assert!(
        site_css.lines().all(|l| !l.trim().is_empty()),
        "assets/{site_css_name} must strip blank lines"
    );
    assert!(
        !site_css.contains("Sharbh Mono Nerd Font") && !site_css.contains("Sharbh Nerd Font"),
        "Tier-1 site CSS must not reference Go Mono / Sharbh Nerd Font"
    );
    assert!(
        !site_css.contains("backdrop-filter") && !site_css.contains("border-radius: 999px"),
        "Tier-1 site CSS must not use backdrop-filter or 999px pill radii"
    );
    assert!(
        studio_css.contains(".brand-carousel"),
        "assets/{studio_css_name} must hold /brand/ carousel rules"
    );
    assert!(
        !out.join("assets")
            .read_dir()
            .map_err(|e| e.to_string())?
            .any(|e| {
                e.ok()
                    .and_then(|x| x.file_name().to_str().map(str::to_owned))
                    .is_some_and(|n| n.starts_with("themes."))
            })
    );
    let manifest_raw =
        fs::read_to_string(out.join("build-manifest.json")).map_err(|e| e.to_string())?;
    assert!(manifest_raw.contains("\"schema_version\": 2"));
    assert!(manifest_raw.contains("\"design_system_version\": \"editorial-v3\""));
    assert!(manifest_raw.contains("\"webfont_mode\": \"editorial-system\""));
    assert!(manifest_raw.contains("\"webfont_total_bytes\": 0"));
    assert!(manifest_raw.contains(&format!(
        "\"nx_css_sha256\": \"{}\"",
        sn_site::sha256::sha256_hex(sn_site::theme::NX_CSS.as_bytes())
    )));
    assert!(manifest_raw.contains("\"tier1_js_bytes\": 0"));
    assert!(manifest_raw.contains(&format!("\"path\": \"assets/{site_css_name}\"")));
    assert!(manifest_raw.contains(&format!("\"path\": \"assets/{studio_css_name}\"")));
    assert!(manifest_raw.contains(&format!("\"path\": \"assets/{interactive_css_name}\"")));
    let (nx_css_name, nx_css_body) = read_hashed_css(&out, "nx")?;
    assert_eq!(nx_css_body, sn_site::theme::NX_CSS);
    assert_eq!(
        sn_site::sha256::sha256_hex(nx_css_body.as_bytes()),
        sn_site::verify::EXPECTED_NX_CSS_SHA256
    );
    assert!(manifest_raw.contains(&format!("\"path\": \"assets/{nx_css_name}\"")));
    let css_paths: Vec<&str> = manifest
        .css_assets
        .iter()
        .map(|c| c.path.as_str())
        .collect();
    let mut sorted_css_paths = css_paths.clone();
    sorted_css_paths.sort();
    assert_eq!(css_paths, sorted_css_paths);
    assert!(
        css_paths.contains(&format!("assets/{nx_css_name}").as_str()),
        "manifest must list nx.<sha12>.css"
    );
    assert!(
        !css_paths.iter().any(|p| p.contains("/themes.")),
        "manifest must not emit themes.<sha12>.css"
    );
    assert_eq!(
        manifest.nx_css_sha256,
        sn_site::sha256::sha256_hex(sn_site::theme::NX_CSS.as_bytes())
    );
    assert_eq!(manifest.tier1_js_bytes, 0);
    let contracts_html =
        fs::read_to_string(out.join("learn/contracts/index.html")).map_err(|e| e.to_string())?;
    assert!(
        contracts_html.contains("SN_NO_TRAP_VIOLATION"),
        "learn/contracts/index.html missing SN_NO_TRAP_VIOLATION"
    );
    assert!(
        contracts_html.contains("--trap-sink=platform"),
        "learn/contracts/index.html missing --trap-sink=platform"
    );
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("learn/contracts/index.html"),
            &contracts_html
        )
        .is_ok(),
        "learn/contracts/index.html must only allow inert JSON-LD inside <head>"
    );
    let headers = fs::read_to_string(out.join("_headers")).map_err(|e| e.to_string())?;
    assert!(headers.contains("script-src 'none'"));
    assert!(!headers.contains("script-src 'self'"));
    assert!(headers.contains("Cache-Control: no-cache, must-revalidate"));
    assert!(headers.contains(
        "/assets/*\n  ! Cache-Control\n  Cache-Control: public, max-age=300, must-revalidate"
    ));
    assert!(!headers.contains("https://sharbh.dev"));
    assert!(headers.contains("media-src 'none'"));
    assert!(headers.contains("Cross-Origin-Opener-Policy: same-origin"));
    assert!(headers.contains("Strict-Transport-Security: max-age=31536000"));
    assert!(headers.contains("bluetooth=()"));
    let redirects = fs::read_to_string(out.join("_redirects")).map_err(|e| e.to_string())?;
    assert!(redirects.contains("/investors https://tantrh.com/investors/ 301"));
    assert!(redirects.contains("/investors/* https://tantrh.com/investors/ 301"));
    let sitemap = fs::read_to_string(out.join("sitemap.xml")).map_err(|e| e.to_string())?;
    assert!(!sitemap.contains("/investors/"));
    assert!(out.join("spec/stdlib-index.yaml").is_file());
    assert!(out.join("spec/grammar.lark").is_file());

    // README raw HTML normalization: no escaped `<p align=` leakage.
    let readme_html =
        fs::read_to_string(out.join("docs/readme/index.html")).map_err(|e| e.to_string())?;
    assert!(!readme_html.contains("&lt;p align="));
    assert!(readme_html.contains("<!--email_off-->"));

    // Relative links fall back to Tantrh/shulni, not Tantrh/sharbh.
    assert!(!readme_html.contains("github.com/Tantrh/sharbh/blob/main/CONDUCT.md"));

    // Negative-invariant gallery emits real compiler error codes.
    let inv_html =
        fs::read_to_string(out.join("waves/invariants/index.html")).map_err(|e| e.to_string())?;
    for code in [
        "EFF_LEAK",
        "SN_IR_02",
        "SN_INV_01",
        "C11_NO_CRYPTO",
        "SN_NO_TRAP_VIOLATION",
    ] {
        assert!(inv_html.contains(code), "missing diagnostic {code}");
    }

    // All Wave 1, 3, and 4 modules verify exact ABI header parity.
    for m in &manifest.sn_modules {
        if m.wave != "0" {
            assert_eq!(m.abi_parity, Some(true), "ABI drift in {}", m.slug);
        }
    }

    // Editorial-v2 homepage contract (6 bands, OS polarity, zero clutter).
    let home_html = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
    for band in 1..=6 {
        assert!(
            home_html.contains(&format!("data-band=\"{band}\"")),
            "index.html missing home-band data-band=\"{band}\""
        );
    }
    let main_start = home_html.find("<main").ok_or("missing <main")?;
    let main_end = home_html[main_start..]
        .find("</main>")
        .ok_or("missing </main>")?;
    let main_slice = &home_html[main_start..main_start + main_end];
    assert_eq!(
        main_slice.matches("class=\"home-band\"").count()
            + main_slice.matches("class=\"home-band ").count(),
        6,
        "index.html must contain exactly 6 top-level home-band <section> elements inside <main>"
    );
    assert!(
        home_html.contains("<meta name=\"color-scheme\" content=\"light dark\">"),
        "index.html must declare light dark color-scheme meta tag"
    );
    assert!(
        home_html.contains(
            "<meta name=\"theme-color\" media=\"(prefers-color-scheme: dark)\" content=\"#0A0B0D\">"
        ),
        "index.html missing dark editorial theme-color meta tag"
    );
    assert!(
        home_html.contains(
            "<meta name=\"theme-color\" media=\"(prefers-color-scheme: light)\" content=\"#FFFFFF\">"
        ),
        "index.html missing light editorial theme-color meta tag"
    );
    assert!(
        home_html.contains("assets/print/mark-dark.svg")
            && home_html.contains("assets/print/mark-light.svg"),
        "index.html must use transparent print/mark-{{dark,light}}.svg in header"
    );
    assert!(
        home_html.contains("appearance-popover")
            && home_html.contains("id=\"morph-auto\" checked")
            && home_html.contains("class=\"ed-stage\"")
            && !home_html.contains("themes.")
            && !home_html.contains("studio.")
            && !home_html.contains("interactive.")
            && !home_html.contains("foundry-hero.jpg")
            && !home_html.contains("icon.jpg"),
        "index.html must include editorial-v3 controls and stay clean of legacy assets"
    );
    let nav_start = home_html
        .find("<nav class=\"nav-primary\" aria-label=\"Primary\">")
        .ok_or("missing primary nav")?;
    let nav_end = home_html[nav_start..]
        .find("</nav>")
        .ok_or("unclosed primary nav")?;
    let nav_slice = &home_html[nav_start..nav_start + nav_end];
    for link in [
        ">Docs</a>",
        ">Waves</a>",
        ">Specs</a>",
        ">Brand</a>",
        ">Learn</a>",
    ] {
        assert!(nav_slice.contains(link), "primary nav missing {link}");
    }
    assert!(
        home_html.contains(
            "<meta property=\"og:image\" content=\"https://shulni.dev/assets/brand/social-preview.png?v="
        ),
        "index.html missing cache-busted og:image URL"
    );
    assert!(
        home_html.contains("Explicit effects. Deterministic C11 and WASI."),
        "index.html missing editorial hero H1"
    );
    assert!(
        home_html.contains("Apache-2.0"),
        "index.html missing Apache-2.0 license summary"
    );
    assert!(
        home_html.contains("Tantrh"),
        "index.html missing Tantrh branding"
    );
    assert!(
        !home_html.to_ascii_lowercase().contains("trika"),
        "index.html must not contain stale trika reference"
    );
    let llms_txt = fs::read_to_string(out.join("llms.txt")).map_err(|e| e.to_string())?;
    assert!(llms_txt.contains("## Operator Procedure"));
    assert!(llms_txt.contains("srx-sn check probes/blood/main.sn"));
    assert!(llms_txt.contains("reviewed_digest"));
    assert!(llms_txt.contains("cargo xtask demo agent-edit"));
    assert!(llms_txt.contains("## Tantrh"));
    assert!(!llms_txt.contains("Sharbh Trika"));
    assert!(!llms_txt.contains("Sharbh Trinity"));
    for line in llms_txt.lines() {
        if !line.contains("/docs/adr/0008-testing/") {
            assert!(
                !line.to_ascii_lowercase().contains("trika"),
                "llms.txt must not contain stale trika reference: {line}"
            );
        }
    }
    for url in [
        "https://sharbh.dev/",
        "https://prangri.dev/",
        "https://mandrh.dev/",
        "https://tantrh.com/",
    ] {
        assert!(home_html.contains(url), "index.html missing {url}");
        assert!(llms_txt.contains(url), "llms.txt missing {url}");
    }
    assert!(
        llms_txt.contains("https://tantrh.com/llms.txt"),
        "llms.txt missing Tantrh hub link"
    );
    assert!(
        home_html.contains("href=\"https://tantrh.com/investors/\" rel=\"noopener noreferrer\"")
    );
    assert!(!home_html.contains("href=\"/investors/\""));
    assert!(home_html.contains("og:locale\" content=\"en_US\""));
    assert!(home_html.contains("name=\"twitter:title\""));
    assert!(home_html.contains("name=\"twitter:description\""));
    assert!(home_html.contains(
        "name=\"robots\" content=\"index,follow,max-image-preview:large,max-snippet:-1\""
    ));
    assert!(home_html.contains("https://tantrh.com/#org"));
    assert!(home_html.contains("https://shulni.dev/#lang"));
    assert!(home_html.contains("https://shulni.dev/#compiler"));
    assert!(!home_html.contains("FAQPage"));
    let sitemap_xml = fs::read_to_string(out.join("sitemap.xml")).map_err(|e| e.to_string())?;
    assert!(sitemap_xml.contains("<lastmod>"));
    assert!(!out.join("assets/prefs.js").exists());
    assert!(
        home_html.contains(&format!("href=\"/assets/{site_css_name}\"")),
        "index.html missing immutable {site_css_name} link without ?v="
    );
    assert!(
        !home_html.contains(&format!("{site_css_name}?v=")),
        "immutable CSS must not append ?v="
    );
    for line in site_css.lines() {
        if line.contains("--sn-header-bg:") {
            assert!(
                !line.contains("rgba("),
                "sticky header bg must be opaque hex: {line}"
            );
        }
    }
    assert!(
        site_css.contains(".mmd-svg { display: block; max-width: 100%;"),
        "Mermaid SVG must be constrained to reading column width"
    );
    let brand_html = fs::read_to_string(out.join("brand/index.html")).map_err(|e| e.to_string())?;
    assert!(
        brand_html.contains(&format!("href=\"/assets/{studio_css_name}\"")),
        "brand/index.html must link route-scoped {studio_css_name}"
    );
    assert!(
        brand_html.contains("Emblems &amp; Marks"),
        "brand/index.html missing symmetric Emblems & Marks section"
    );
    for needle in [
        "Typography &amp; Sharbh Nerd Font Suite",
        "Sharbh Nerd Font",
        "Sharbh Mono Nerd Font",
        "Sharbh Symbols Nerd Font",
        "--sn-font-sans",
        "--sn-font-mono",
        "https://sharbh.dev/fonts/",
    ] {
        assert!(
            brand_html.contains(needle),
            "brand/index.html missing typography reference '{needle}'"
        );
    }

    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn gh_pages_target_rewrites_base_path_and_keeps_canonical_origin() -> Result<(), String> {
    let repo = repo_root();
    let out = temp_out("gh-pages");
    let manifest = build_site(&BuildOptions {
        target: SiteTarget::GhPages,
        repo,
        out: out.clone(),
        origin: "https://tantrh.github.io".to_owned(),
        base_path: "/shulni".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;

    assert_eq!(manifest.security_header_mode, "meta_csp_only");
    assert_eq!(manifest.broken_link_count, 0);
    assert!(out.join(".nojekyll").is_file());
    assert!(!out.join("_headers").exists());
    assert!(!out.join("investors/index.html").exists());

    let home = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
    assert!(home.contains("href=\"/shulni/waves/\""));
    assert!(home.contains(&format!(
        "<link rel=\"canonical\" href=\"{CANONICAL_ORIGIN}/\">"
    )));
    assert!(home.contains("<meta name=\"robots\" content=\"noindex,follow\">"));
    assert!(home.contains("<meta http-equiv=\"Content-Security-Policy\""));

    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn shulni_toml_rejects_missing_sections() {
    let bad = "[themes.shulni-dark]\npolarity = \"dark\"\n";
    assert!(parse_shulni_toml(bad).is_err());
}

#[test]
fn mermaid_compiler_parses_dotted_labeled_edges_without_overlap() -> Result<(), String> {
    let src = "\
flowchart TD
    A[\"Node A\"] --> B[\"Node B\"]
    B -. \"SRX_GUI_BACKEND=srx-sbc or gpui\" .-> C[\"Node C\"]
";
    let (rects, svg) =
        compile_mermaid_layout(src).ok_or_else(|| "failed to compile mermaid".to_owned())?;
    assert_eq!(rects.len(), 3);
    assert!(svg.contains("mmd-edge--dashed"));
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            assert!(!rects_overlap(rects[i], rects[j]));
        }
    }
    Ok(())
}

#[test]
fn ingest_validates_expected_counts() -> Result<(), String> {
    let data = ingest_repo(&repo_root()).map_err(|e| e.to_string())?;
    assert_eq!(data.crates.len(), 6);
    assert_eq!(data.gates.primary.len(), 18);
    assert_eq!(data.gates.pqc.len(), 7);
    assert_eq!(data.g2.tasks.len(), 30);
    assert_eq!(data.toolchains.len(), 6);
    assert!(data.stdlib_index_tokens <= 2000);
    Ok(())
}

#[test]
fn verify_rejects_inline_style_and_duplicate_id() -> Result<(), String> {
    let repo = repo_root();
    let dir = temp_out("bad-verify");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(
        dir.join("_headers"),
        "/*\n  Content-Security-Policy: script-src 'none'; frame-ancestors 'none'; form-action 'none'\n  X-Frame-Options: DENY\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("index.html"),
        "<html><head><title>A</title></head><body><!--email_off--><div style=\"color:red\">x</div><!--/email_off--></body></html>",
    )
    .map_err(|e| e.to_string())?;
    assert!(verify_site(&repo, &dir, SiteTarget::Website, "/").is_err());

    fs::write(
        dir.join("index.html"),
        "<html><head><title>A</title></head><body><!--email_off--><div id=\"dup\"></div><div id=\"dup\"></div><!--/email_off--></body></html>",
    )
    .map_err(|e| e.to_string())?;
    assert!(verify_site(&repo, &dir, SiteTarget::Website, "/").is_err());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn arcade_airlock_pins_sri_and_blocks_tampering() -> Result<(), String> {
    use sn_site::verify::verify_site_with_arcade;

    let repo = repo_root();
    let stage = temp_out("arcade-stage");
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    fs::write(stage.join("sn_arcade.wasm"), b"\x00asm\x01\x00\x00\x00")
        .map_err(|e| e.to_string())?;
    fs::write(stage.join("boot.js"), b"console.log('ok');\n").map_err(|e| e.to_string())?;

    // gh-pages ignores --arcade-dir and remains 0 B JS / 0 B WASM.
    let gh_out = temp_out("arcade-gh");
    let gh_manifest = build_site(&BuildOptions {
        target: SiteTarget::GhPages,
        repo: repo.clone(),
        out: gh_out.clone(),
        origin: "https://tantrh.github.io".to_owned(),
        base_path: "/shulni".to_owned(),
        arcade_dir: Some(stage.clone()),
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(gh_manifest.js_file_count, 0);
    assert_eq!(gh_manifest.wasm_file_count, 0);
    let _ = fs::remove_dir_all(&gh_out);

    // website with --arcade-dir pins SRI strictly on /learn/effects/.
    let web_out = temp_out("arcade-web");
    let manifest = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo: repo.clone(),
        out: web_out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: Some(stage.clone()),
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(manifest.js_file_count, 1);
    assert_eq!(manifest.wasm_file_count, 1);
    assert!(manifest.arcade_wasm_gzip_bytes.is_some());
    assert!(manifest.arcade_boot_js_gzip_bytes.is_some());
    let (arcade_css_name, _) = read_hashed_css(&web_out, "arcade")?;

    for (rel, gid) in [
        ("learn/effects/index.html", "1"),
        ("learn/arena/index.html", "2"),
        ("learn/secrets/index.html", "3"),
        ("learn/cas/index.html", "4"),
        ("learn/ffi/index.html", "5"),
        ("learn/pqc/index.html", "6"),
    ] {
        let html = fs::read_to_string(web_out.join(rel)).map_err(|e| e.to_string())?;
        assert!(
            html.contains(&format!("href=\"/assets/{arcade_css_name}\"")),
            "{rel} missing immutable {arcade_css_name} link"
        );
        assert!(html.contains("data-wasm-integrity=\"sha256-"), "{rel}");
        assert!(html.contains("integrity=\"sha256-"), "{rel}");
        assert!(html.contains(&format!("data-game-id=\"{gid}\"")), "{rel}");
        assert!(!html.contains("<noscript"), "{rel}");
        for url in [
            "https://sharbh.dev/learn/play/",
            "https://prangri.dev/play/",
            "https://mandrh.dev/play/",
        ] {
            assert!(html.contains(url), "{rel} missing {url}");
        }
    }
    let learn_html =
        fs::read_to_string(web_out.join("learn/index.html")).map_err(|e| e.to_string())?;
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("learn/index.html"),
            &learn_html
        )
        .is_ok()
    );
    for url in [
        "https://sharbh.dev/learn/play/",
        "https://prangri.dev/play/",
        "https://mandrh.dev/play/",
        "https://mandrh.dev/learn/",
    ] {
        assert!(learn_html.contains(url), "learn hub missing {url}");
    }

    // Negative 1: tampered WASM file breaks SRI.
    let wasm_path = web_out.join("assets/arcade/sn_arcade.wasm");
    let orig_wasm = fs::read(&wasm_path).map_err(|e| e.to_string())?;
    fs::write(&wasm_path, b"\x00asm\x01\x00\x00\x01").map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());
    fs::write(&wasm_path, &orig_wasm).map_err(|e| e.to_string())?;

    // Negative 2: tampered boot.js breaks SRI.
    let boot_path = web_out.join("assets/arcade/boot.js");
    let orig_boot = fs::read(&boot_path).map_err(|e| e.to_string())?;
    fs::write(&boot_path, b"console.log('tampered');\n").map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());
    fs::write(&boot_path, &orig_boot).map_err(|e| e.to_string())?;

    // Negative 3: extra <script> on zero-JS /learn/index.html rejected.
    let learn_path = web_out.join("learn/index.html");
    let orig_learn = fs::read_to_string(&learn_path).map_err(|e| e.to_string())?;
    fs::write(
        &learn_path,
        orig_learn.replace("</body>", "<script></script></body>"),
    )
    .map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());
    fs::write(&learn_path, &orig_learn).map_err(|e| e.to_string())?;

    // Negative 4: missing ! Content-Security-Policy detach rejected.
    let headers_path = web_out.join("_headers");
    let orig_headers = fs::read_to_string(&headers_path).map_err(|e| e.to_string())?;
    fs::write(
        &headers_path,
        orig_headers.replace("  ! Content-Security-Policy\n", ""),
    )
    .map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());

    // Negative 5: blob: in CSP rejected.
    fs::write(
        &headers_path,
        orig_headers.replace("connect-src 'self'", "connect-src 'self' blob:"),
    )
    .map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());
    fs::write(&headers_path, &orig_headers).map_err(|e| e.to_string())?;

    // Negative 6: unexpected .js file rejected.
    let rogue = web_out.join("assets/rogue.js");
    fs::write(&rogue, b"x").map_err(|e| e.to_string())?;
    assert!(verify_site_with_arcade(&repo, &web_out, SiteTarget::Website, "/", true).is_err());
    let _ = fs::remove_file(&rogue);

    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&web_out);
    Ok(())
}

#[test]
fn pages_deploy_dry_run_builds_valid_manifest_without_edge_configs() -> Result<(), String> {
    use sn_site::deploy_site;
    use sn_site::pages_deploy::{DeployOptions, collect_deploy_bundle};

    let out = temp_out("deploy-dry");
    fs::create_dir_all(out.join("assets")).map_err(|e| e.to_string())?;
    fs::write(
        out.join("index.html"),
        b"<!doctype html><title>Shulni</title>",
    )
    .map_err(|e| e.to_string())?;
    fs::write(out.join("assets/app.css"), b"body { color: #111; }").map_err(|e| e.to_string())?;
    fs::write(out.join("_headers"), b"/*\n  X-Frame-Options: DENY\n").map_err(|e| e.to_string())?;
    fs::write(out.join("_redirects"), b"/old /new 301\n").map_err(|e| e.to_string())?;

    let bundle = collect_deploy_bundle(&out).map_err(|e| e.to_string())?;
    assert!(bundle.headers_path.is_some());
    assert!(bundle.redirects_path.is_some());
    let keys: Vec<&str> = bundle.manifest.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["/assets/app.css", "/index.html"]);
    assert!(!bundle.manifest.contains_key("/_headers"));
    assert!(!bundle.manifest.contains_key("/_redirects"));

    let report = deploy_site(&DeployOptions {
        dir: out.clone(),
        project: "shulni-web".to_owned(),
        branch: "main".to_owned(),
        account_id: None,
        commit_hash: Some("0123456789abcdef".to_owned()),
        dry_run: true,
    })
    .map_err(|e| e.to_string())?;

    assert!(report.dry_run);
    assert_eq!(report.total_files, 2);
    assert_eq!(report.unique_assets, 2);
    assert_eq!(report.uploaded_assets, 0);
    assert!(report.has_headers);
    assert!(report.has_redirects);
    assert!(report.deployment_id.is_none());

    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn dual_targets_surface_wallpapers_appropriately() -> Result<(), String> {
    let repo = repo_root();

    let web_out = temp_out("wallpapers-website");
    build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo: repo.clone(),
        out: web_out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert!(
        web_out
            .join("assets/wallpapers/desktop-shulni-2560x1440.jpg")
            .is_file()
    );
    assert!(
        web_out
            .join("assets/wallpapers/desktop-shulni-spear-plant-2560x1440.jpg")
            .is_file()
    );
    assert!(
        web_out
            .join("assets/wallpapers/mobile-shulni-crest-1290x2796.jpg")
            .is_file()
    );
    assert!(web_out.join("assets/brand/foundry-hero.jpg").is_file());
    assert!(web_out.join("assets/brand/lockup-dark.svg").is_file());
    let web_brand =
        fs::read_to_string(web_out.join("brand/index.html")).map_err(|e| e.to_string())?;
    assert!(web_brand.contains("<h3>Wallpapers</h3>"));
    assert!(web_brand.contains("foundry-hero.jpg"));
    assert!(web_brand.contains("lockup-dark.svg"));
    assert!(web_brand.contains("guardrail-card--do"));
    assert!(web_brand.contains("brand-carousel"));
    assert!(web_brand.contains("carousel-track"));
    assert!(web_brand.contains("carousel-viewport"));
    assert!(web_brand.contains("carousel-media"));
    assert!(web_brand.contains("carousel-group--clone"));
    assert!(web_brand.contains("social-preview.png"));
    assert!(web_brand.contains("wp-stage"));
    assert!(web_brand.contains("id=\"origin\""));
    let (_, web_css) = read_hashed_css(&web_out, "studio")?;
    assert!(web_css.contains(".carousel-track"));
    let web_readme =
        fs::read_to_string(web_out.join("docs/readme/index.html")).map_err(|e| e.to_string())?;
    assert!(web_readme.contains("social-preview.png"));
    assert!(web_brand.contains("/assets/wallpapers/desktop-shulni-2560x1440.jpg"));
    assert!(web_brand.contains("/assets/wallpapers/desktop-shulni-spear-plant-2560x1440.jpg"));
    assert!(web_brand.contains("/assets/wallpapers/mobile-shulni-crest-1290x2796.jpg"));
    assert!(web_brand.contains("download=\"desktop-shulni-2560x1440.jpg\""));
    let _ = fs::remove_dir_all(&web_out);

    let gh_out = temp_out("wallpapers-gh-pages");
    build_site(&BuildOptions {
        target: SiteTarget::GhPages,
        repo,
        out: gh_out.clone(),
        origin: "https://tantrh.github.io".to_owned(),
        base_path: "/shulni".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert!(!gh_out.join("assets/wallpapers").exists());
    let gh_brand =
        fs::read_to_string(gh_out.join("brand/index.html")).map_err(|e| e.to_string())?;
    assert!(gh_brand.contains("<h3>Wallpapers</h3>"));
    assert!(gh_brand.contains("brand-carousel"));
    assert!(gh_brand.contains("https://shulni.dev/assets/wallpapers/desktop-shulni-2560x1440.jpg"));
    assert!(
        gh_brand.contains("https://shulni.dev/assets/wallpapers/mobile-shulni-crest-1290x2796.jpg")
    );
    let _ = fs::remove_dir_all(&gh_out);
    Ok(())
}

#[test]
fn search_directory_covers_docs_crates_gates_and_g2_with_zero_js() -> Result<(), String> {
    let repo = repo_root();
    let out = temp_out("search-dir");
    build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo,
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;

    let docs = fs::read_to_string(out.join("docs/index.html")).map_err(|e| e.to_string())?;
    let search =
        fs::read_to_string(out.join("docs/search/index.html")).map_err(|e| e.to_string())?;
    assert!(docs.contains("/docs/search/"));
    for radio in [
        "id=\"sk-all\"",
        "id=\"sk-doc\"",
        "id=\"sk-crt\"",
        "id=\"sk-gat\"",
        "id=\"sk-g2\"",
    ] {
        assert!(search.contains(radio), "missing radio {radio}");
    }
    for kind in [
        "data-k=\"doc\"",
        "data-k=\"crt\"",
        "data-k=\"gat\"",
        "data-k=\"g2\"",
    ] {
        assert!(search.contains(kind), "missing corpus rows {kind}");
    }
    assert!(search.contains("search-match-val"));
    assert!(search.contains("az-strip"));
    for sym_id in [
        "id=\"diag-EFF_LEAK\"",
        "id=\"cmd-srx-sn-check\"",
        "id=\"env-SRX_SN_BIN\"",
        "id=\"crate-srx-sn\"",
    ] {
        assert!(search.contains(sym_id), "missing reference anchor {sym_id}");
    }
    let reference =
        fs::read_to_string(out.join("reference/index.html")).map_err(|e| e.to_string())?;
    assert!(reference.contains("id=\"diag-EFF_LEAK\""));
    assert!(reference.contains("id=\"cmd-srx-sn-check\""));
    assert!(reference.contains("https://mandrh.dev/reference/"));
    assert!(reference.contains("https://mandrh.dev/docs/search/"));
    assert!(reference.contains("<!--email_off-->"));
    let trouble = fs::read_to_string(out.join("learn/troubleshooting/index.html"))
        .map_err(|e| e.to_string())?;
    assert!(trouble.contains("EFF_LEAK"));
    assert!(!trouble.contains("diataxis: troubleshooting"));
    let cookbook = fs::read_to_string(out.join("learn/cookbook-check/index.html"))
        .map_err(|e| e.to_string())?;
    assert!(cookbook.contains("emit-c11"));
    assert!(!cookbook.contains("diataxis: howto"));
    let katas =
        fs::read_to_string(out.join("learn/katas/index.html")).map_err(|e| e.to_string())?;
    assert!(katas.contains("01-effect-leak"));
    assert!(katas.contains("not an OS security sandbox"));
    let manifest_json =
        fs::read_to_string(out.join("build-manifest.json")).map_err(|e| e.to_string())?;
    assert!(manifest_json.contains("\"cli_commands\": 30"));
    assert!(manifest_json.contains("\"diagnostics\": 127"));
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("search/index.html"),
            &search
        )
        .is_ok()
    );

    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn layer_a_morph_popover_renders_zero_js_on_shulni_site() -> Result<(), String> {
    let repo = repo_root();
    let out = temp_out("morph-popover");
    build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo,
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;

    let index = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
    assert!(index.contains("id=\"appearance-popover\""));
    assert!(index.contains("id=\"morph-auto\" checked"));
    assert!(index.contains("id=\"density-normal\" checked"));
    assert!(index.contains("id=\"theme-auto\" checked"));
    assert!(index.contains("class=\"ed-stage\""));
    assert!(!index.contains("id=\"morph-popover\""));
    assert!(!index.contains("id=\"density-popover\""));
    assert!(!index.contains("id=\"pal-popover\""));
    assert!(!index.contains("assets/prefs.js"));
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("index.html"),
            &index
        )
        .is_ok()
    );
    assert!(index.contains("type=\"application/ld+json\""));
    let manifest_json =
        fs::read_to_string(out.join("build-manifest.json")).map_err(|e| e.to_string())?;
    assert!(manifest_json.contains("\"pillar\": \"shulni\""));
    assert!(manifest_json.contains("\"json_ld_enabled\": true"));
    assert!(manifest_json.contains("\"design_system_version\": \"editorial-v3\""));
    let (_, css) = read_hashed_css(&out, "site")?;
    assert!(css.contains("main .alert{border-left:4px solid var(--sn-info);"));
    assert!(css.contains("--sn-r-sm: var(--nx-r-sm);"));
    assert!(css.contains("--sn-r-ctrl: var(--nx-r-ctrl);"));
    assert!(index.contains("class=\"diptych\""));
    assert!(index.contains("class=\"receipt-strip\""));
    assert!(index.contains("G0 host ARM64 vs C11 switch"));
    assert!(index.contains("+0.00%"));
    assert!(index.contains("G2 Run 33 14B tuning pass@1"));
    assert!(index.contains("43.33%"));
    assert!(index.contains("G5 RP2350 static SRAM"));
    assert!(index.contains("36,972 B"));
    assert!(index.contains("G14 Pi Zero 2 W probe"));
    assert!(index.contains("class=\"arch-frame\""));
    let hero_btn_start = index
        .find("class=\"hero-copy\"")
        .and_then(|s| index[s..].find("<div class=\"btn-row\">").map(|o| s + o))
        .ok_or("missing hero .btn-row")?;
    let hero_btn_end = index[hero_btn_start..]
        .find("</div>")
        .ok_or("unclosed hero .btn-row")?;
    let hero_btns = &index[hero_btn_start..hero_btn_start + hero_btn_end];
    assert_eq!(
        hero_btns.matches("<a ").count(),
        2,
        "hero .btn-row must contain exactly 2 CTAs: {hero_btns}"
    );
    let showcase =
        fs::read_to_string(out.join("showcase/index.html")).map_err(|e| e.to_string())?;
    let (studio_name, _) = read_hashed_css(&out, "studio")?;
    assert!(showcase.contains(&format!("/assets/{studio_name}")));
    assert!(showcase.contains("name=\"nx-morph\""));
    assert!(showcase.contains("morph-thumb"));
    assert!(showcase.contains("id=\"morph-auto\" checked"));
    for radio in [
        "id=\"morph-f0\"",
        "id=\"morph-f1\"",
        "id=\"morph-f2\"",
        "id=\"morph-f3\"",
        "id=\"morph-f4\"",
        "id=\"morph-f5\"",
    ] {
        assert!(showcase.contains(radio), "missing morph radio {radio}");
    }
    for needle in [
        "This page only",
        "0 B JS",
        "0 B telemetry",
        "0 B third-party JS",
        "script-src 'none'",
        "Three-Zone Optical Graph",
        "540 Hz",
        "zone-0-demo",
        "role=\"group\"",
    ] {
        assert!(showcase.contains(needle), "missing {needle}");
    }
    assert!(!showcase.contains("prefs.js"));
    assert!(!showcase.contains("role=\"radiogroup\""));
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("showcase/index.html"),
            &showcase
        )
        .is_ok()
    );

    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn standardized_nx_components_render_zero_js_on_shulni_site() -> Result<(), String> {
    let repo = repo_root();
    let out = temp_out("nx-kit");
    build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo,
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    let index = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
    let (site_name, css) = read_hashed_css(&out, "site")?;
    let (nx_name, nx_css) = read_hashed_css(&out, "nx")?;
    let (interactive_name, interactive_css) = read_hashed_css(&out, "interactive")?;
    assert_eq!(nx_css, sn_site::theme::NX_CSS);
    assert_eq!(
        sn_site::sha256::sha256_hex(nx_css.as_bytes()),
        sn_site::verify::EXPECTED_NX_CSS_SHA256
    );
    let site_tag = format!("<link rel=\"stylesheet\" href=\"/assets/{site_name}\">");
    let nx_tag = format!("<link rel=\"stylesheet\" href=\"/assets/{nx_name}\">");
    assert!(
        index.contains(&format!("{site_tag}\n{nx_tag}")),
        "index.html must link nx.<sha12>.css immediately after site.<sha12>.css"
    );
    assert!(!index.contains(&interactive_name));
    let studio_html =
        fs::read_to_string(out.join("learn/studio/index.html")).map_err(|e| e.to_string())?;
    assert!(
        studio_html.contains(&format!("/assets/{interactive_name}")),
        "learn/studio/index.html must link route-scoped {interactive_name}"
    );
    assert!(css.contains("--nx-accent"));
    assert!(!css.contains("nx-step-enter"));
    assert!(interactive_css.contains("nx-step-enter"));
    assert!(nx_css.contains("--nx-accent"));
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("index.html"),
            &index
        )
        .is_ok()
    );
    assert!(!index.contains("style=\""));
    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn island_studio_airlock_pins_content_addressed_sri_and_blocks_tampering() -> Result<(), String> {
    use sn_site::verify::{ISLAND_WASM_GZIP_HARD_CAP, verify_site_full};

    let repo = repo_root();

    // 1. Default zero-JS build emits /learn/studio/ with static fallback and zero scripts.
    let def_out = temp_out("island-default");
    let def_m = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo: repo.clone(),
        out: def_out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(def_m.js_file_count, 0);
    assert_eq!(def_m.wasm_file_count, 0);
    let def_studio =
        fs::read_to_string(def_out.join("learn/studio/index.html")).map_err(|e| e.to_string())?;
    assert!(def_studio.contains("nx-island-stage"));
    assert!(def_studio.contains("sn-studio-editor"));
    assert!(def_studio.contains("Seam Contract (@no_trap)"));
    assert!(def_studio.contains("Reject: SN_NO_TRAP_VIOLATION"));
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("learn/studio/index.html"),
            &def_studio
        )
        .is_ok()
    );
    assert!(!def_studio.to_ascii_lowercase().contains("<noscript"));
    let def_headers = fs::read_to_string(def_out.join("_headers")).map_err(|e| e.to_string())?;
    assert!(!def_headers.contains("/learn/studio/*"));
    let _ = fs::remove_dir_all(&def_out);

    // 2. Opt-in island build emits content-addressed /assets/islands/<sha12>-sn_island.{wasm,js}.
    let stage = temp_out("island-stage");
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let wasm_bytes = b"\0asm\x01\0\0\0";
    let boot_bytes = b"export const ok=1;\n";
    fs::write(stage.join("sn_island.wasm"), wasm_bytes).map_err(|e| e.to_string())?;
    fs::write(stage.join("boot.js"), boot_bytes).map_err(|e| e.to_string())?;
    let wasm_name = format!("{}-sn_island.wasm", sn_site::sha256_hex12(wasm_bytes));
    let boot_name = format!("{}-sn_island.js", sn_site::sha256_hex12(boot_bytes));

    let out = temp_out("island-live");
    let m = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo: repo.clone(),
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: Some(stage.clone()),
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(m.js_file_count, 1);
    assert_eq!(m.wasm_file_count, 1);
    assert!(out.join("assets/islands").join(&wasm_name).is_file());
    assert!(out.join("assets/islands").join(&boot_name).is_file());
    let home = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("index.html"),
            &home
        )
        .is_ok()
    );
    let hub = fs::read_to_string(out.join("learn/index.html")).map_err(|e| e.to_string())?;
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("learn/index.html"),
            &hub
        )
        .is_ok()
    );
    let studio =
        fs::read_to_string(out.join("learn/studio/index.html")).map_err(|e| e.to_string())?;
    assert!(studio.contains("data-island=\"studio\""));
    assert!(studio.contains(&wasm_name));
    assert!(studio.contains(&boot_name));
    assert!(studio.contains("integrity=\"sha256-"));
    assert!(studio.contains("data-wasm-integrity=\"sha256-"));
    let headers = fs::read_to_string(out.join("_headers")).map_err(|e| e.to_string())?;
    assert!(headers.contains("/learn/studio/*"));
    assert!(headers.contains("wasm-unsafe-eval"));

    // 3. Tampering WASM bytes fails verification.
    let wasm_path = out.join("assets/islands").join(&wasm_name);
    fs::write(&wasm_path, b"\0asm\x01\0\0\x01").map_err(|e| e.to_string())?;
    assert!(verify_site_full(&repo, &out, SiteTarget::Website, "/", false, true).is_err());
    fs::write(&wasm_path, wasm_bytes).map_err(|e| e.to_string())?;
    assert!(verify_site_full(&repo, &out, SiteTarget::Website, "/", false, true).is_ok());

    // 4. Oversized WASM (> 300 KiB gzip) fails build.
    let mut big = Vec::with_capacity(ISLAND_WASM_GZIP_HARD_CAP + 8192);
    let mut seed: u32 = 0x1234_5678;
    for _ in 0..(ISLAND_WASM_GZIP_HARD_CAP + 8192) {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        big.push((seed >> 24) as u8);
    }
    let big_stage = temp_out("island-big");
    fs::create_dir_all(&big_stage).map_err(|e| e.to_string())?;
    fs::write(big_stage.join("sn_island.wasm"), &big).map_err(|e| e.to_string())?;
    fs::write(big_stage.join("boot.js"), boot_bytes).map_err(|e| e.to_string())?;
    let big_out = temp_out("island-big-out");
    let big_res = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo,
        out: big_out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: Some(big_stage.clone()),
        flagship_dir: None,
        fonts_dir: None,
    });
    assert!(big_res.is_err());

    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&out);
    let _ = fs::remove_dir_all(&big_stage);
    let _ = fs::remove_dir_all(&big_out);
    Ok(())
}

#[test]
fn home_and_readme_surface_verified_capabilities_and_gate_studio_cta() -> Result<(), String> {
    let repo = repo_root();

    // 1. Default gh-pages build stays 0 B JS/WASM, live G0/G2/G5 receipts, no "next-gen", cushioned CTA.
    let gh_out = temp_out("feature-surfacing-gh");
    let gh_m = build_site(&BuildOptions {
        target: SiteTarget::GhPages,
        repo: repo.clone(),
        out: gh_out.clone(),
        origin: "https://tantrh.github.io".to_owned(),
        base_path: "/shulni/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: None,
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(gh_m.js_file_count, 0);
    assert_eq!(gh_m.wasm_file_count, 0);
    let gh_home = fs::read_to_string(gh_out.join("index.html")).map_err(|e| e.to_string())?;
    assert!(gh_home.contains("G0 host ARM64 vs C11 switch"));
    assert!(gh_home.contains("+0.00%"));
    assert!(gh_home.contains("G2 Run 33 14B tuning pass@1"));
    assert!(gh_home.contains("43.33%"));
    assert!(gh_home.contains("G5 RP2350 static SRAM"));
    assert!(gh_home.contains("36,972 B"));
    assert!(gh_home.contains("G14 Pi Zero 2 W probe"));
    assert!(!gh_home.contains("next-gen"));
    assert!(gh_home.contains("/waves/invariants/"));
    assert!(gh_home.contains("Inspect Compiled Output"));
    assert!(!gh_home.contains("Launch Live Compiler Studio"));
    assert!(!gh_home.contains("G15"));
    let _ = fs::remove_dir_all(&gh_out);

    // 2. README surfaces live studio, morph showcase, SARIF/cvc5, SN-BUNDLE-V1, and verify CLI.
    let readme = fs::read_to_string(repo.join("README.md")).map_err(|e| e.to_string())?;
    for needle in [
        "https://shulni.dev/learn/studio/",
        "https://shulni.dev/showcase/",
        "SARIF 2.1.0",
        "SN-BUNDLE-V1",
        "sn-island",
        "cargo xtask verify stdlib --summary",
        "lockup-dark.svg",
        "lockup-light.svg",
        "foundry-hero.jpg",
    ] {
        assert!(readme.contains(needle), "README.md missing '{needle}'");
    }
    Ok(())
}

#[test]
fn webfonts_woff1_csp_and_mono_promotion_verify_cleanly() -> Result<(), String> {
    let repo = repo_root();
    let fonts_dir = temp_out("webfont-stage");
    fs::create_dir_all(&fonts_dir).map_err(|e| e.to_string())?;
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    let head_off = 12u32 + 16;
    let mut ttf = Vec::new();
    ttf.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    ttf.extend_from_slice(&1u16.to_be_bytes());
    ttf.extend_from_slice(&16u16.to_be_bytes());
    ttf.extend_from_slice(&0u16.to_be_bytes());
    ttf.extend_from_slice(&0u16.to_be_bytes());
    ttf.extend_from_slice(b"head");
    ttf.extend_from_slice(&0x1111_2222u32.to_be_bytes());
    ttf.extend_from_slice(&head_off.to_be_bytes());
    ttf.extend_from_slice(&(head.len() as u32).to_be_bytes());
    ttf.extend_from_slice(&head);
    ttf.extend_from_slice(&[0u8; 2]);
    let sha = sn_site::sha256::sha256_hex(&ttf);
    fs::write(fonts_dir.join("SharbhMonoNerdFont-Regular-latin.ttf"), &ttf)
        .map_err(|e| e.to_string())?;
    fs::write(
        fonts_dir.join("web-manifest.toml"),
        format!(
            "subset_count = 1\nspdx = \"Apache-2.0\"\n\n[[subset]]\nfilename = \"SharbhMonoNerdFont-Regular-latin.ttf\"\nfamily = \"Sharbh Mono Nerd Font\"\nweight = 400\nstyle = \"normal\"\nunicode_range = \"U+0020-007E\"\nsha256 = \"{sha}\"\n"
        ),
    )
    .map_err(|e| e.to_string())?;

    for target in [SiteTarget::Website, SiteTarget::GhPages] {
        let out = temp_out(&format!("webfonts-{}", target.as_str()));
        build_site(&BuildOptions {
            target,
            repo: repo.clone(),
            out: out.clone(),
            origin: target.default_origin().to_owned(),
            base_path: target.default_base_path().to_owned(),
            arcade_dir: None,
            island_dir: None,
            flagship_dir: None,
            fonts_dir: Some(fonts_dir.clone()),
        })
        .map_err(|e| e.to_string())?;

        let (_, site_css) = read_hashed_css(&out, "site")?;
        let (_, studio_css) = read_hashed_css(&out, "studio")?;
        assert!(!site_css.contains("@font-face"));
        assert!(!site_css.contains("Sharbh Mono Nerd Font"));
        assert!(studio_css.contains("@font-face"));
        let woffs: Vec<_> = fs::read_dir(out.join("assets/fonts"))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        assert_eq!(woffs.len(), 1);
        let bytes = fs::read(woffs[0].path()).map_err(|e| e.to_string())?;
        assert!(bytes.starts_with(b"wOFF"));
        if target == SiteTarget::Website {
            let hdrs = fs::read_to_string(out.join("_headers")).map_err(|e| e.to_string())?;
            assert!(hdrs.contains("font-src 'self'"));
            assert!(hdrs.contains("/assets/fonts/*"));
        } else {
            let html = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
            assert!(html.contains("font-src 'self'"));
        }
        let _ = fs::remove_dir_all(&out);
    }
    let _ = fs::remove_dir_all(&fonts_dir);
    Ok(())
}

#[test]
fn flagship_airlock_pins_sri_and_blocks_tampering() -> Result<(), String> {
    let cli_bad = sn_site::cli::parse_args(&[
        "build".to_owned(),
        "--target".to_owned(),
        "gh-pages".to_owned(),
        "--repo".to_owned(),
        ".".to_owned(),
        "--out".to_owned(),
        "out".to_owned(),
        "--flagship-dir".to_owned(),
        "stage".to_owned(),
    ]);
    assert!(cli_bad.is_err(), "gh-pages must reject --flagship-dir");

    let repo = repo_root();
    let stage = temp_out("flagship-stage");
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let wasm = b"\x00asm\x01\x00\x00\x00sn-flagship-test";
    let boot = b"export const boot = 1;\n";
    fs::write(stage.join("sn_flagship.wasm"), wasm).map_err(|e| e.to_string())?;
    fs::write(stage.join("boot.js"), boot).map_err(|e| e.to_string())?;

    let out = temp_out("flagship-web");
    let m = build_site(&BuildOptions {
        target: SiteTarget::Website,
        repo: repo.clone(),
        out: out.clone(),
        origin: "https://shulni.dev".to_owned(),
        base_path: "/".to_owned(),
        arcade_dir: None,
        island_dir: None,
        flagship_dir: Some(stage.clone()),
        fonts_dir: None,
    })
    .map_err(|e| e.to_string())?;
    assert_eq!(m.js_file_count, 1);
    assert_eq!(m.wasm_file_count, 1);
    let (flagship_css_name, _) = read_hashed_css(&out, "flagship")?;

    let hub = fs::read_to_string(out.join("learn/index.html")).map_err(|e| e.to_string())?;
    assert!(
        sn_site::verify::verify_tier1_no_executable_scripts(
            std::path::Path::new("learn/index.html"),
            &hub
        )
        .is_ok()
    );
    assert!(hub.contains("/learn/forge/"));
    assert!(hub.contains("/learn/crucible/"));

    let forge =
        fs::read_to_string(out.join("learn/forge/index.html")).map_err(|e| e.to_string())?;
    assert!(forge.contains(&format!("href=\"/assets/{flagship_css_name}\"")));
    let crucible =
        fs::read_to_string(out.join("learn/crucible/index.html")).map_err(|e| e.to_string())?;
    let wasm_sri = sn_site::sha256_sri(wasm);
    let boot_sri = sn_site::sha256_sri(boot);
    assert!(forge.contains("data-game-id=\"1\""));
    assert!(forge.contains("data-grid=\"8\""));
    assert!(forge.contains(&wasm_sri));
    assert!(forge.contains(&boot_sri));
    assert!(crucible.contains("data-game-id=\"2\""));
    assert!(crucible.contains("data-grid=\"8\""));
    assert!(crucible.contains(&wasm_sri));
    assert!(crucible.contains(&boot_sri));

    let wasm_name = format!("{}-sn_flagship.wasm", sn_site::sha256_hex12(wasm));
    let mut bad = wasm.to_vec();
    bad[0] ^= 0xff;
    fs::write(out.join("assets/flagship").join(wasm_name), bad).map_err(|e| e.to_string())?;
    assert!(
        sn_site::verify::verify_site_all(&repo, &out, SiteTarget::Website, "/", false, false, true)
            .is_err()
    );

    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&out);
    Ok(())
}

#[test]
fn minimal_opencode_default_f2_and_density_modes_on_shulni_site() -> Result<(), String> {
    let repo = repo_root();
    for (target, origin, base_path, label) in [
        (SiteTarget::Website, "https://shulni.dev", "/", "min-web"),
        (
            SiteTarget::GhPages,
            "https://tantrh.github.io",
            "/shulni",
            "min-gh",
        ),
    ] {
        let out = temp_out(label);
        build_site(&BuildOptions {
            target,
            repo: repo.clone(),
            out: out.clone(),
            origin: origin.to_owned(),
            base_path: base_path.to_owned(),
            arcade_dir: None,
            island_dir: None,
            flagship_dir: None,
            fonts_dir: None,
        })
        .map_err(|e| format!("{label} build_site: {e}"))?;
        let report =
            sn_site::verify::verify_site_all(&repo, &out, target, base_path, false, false, false)
                .map_err(|e| format!("{label} verify_site: {e}"))?;
        assert_eq!(report.js_file_count, 0);
        let index = fs::read_to_string(out.join("index.html")).map_err(|e| e.to_string())?;
        assert!(index.contains("id=\"appearance-popover\""));
        assert!(index.contains("name=\"nx-morph\""));
        assert!(index.contains("name=\"nx-density\""));
        assert!(
            sn_site::verify::verify_tier1_no_executable_scripts(
                std::path::Path::new("index.html"),
                &index
            )
            .is_ok()
        );
        assert!(index.contains("type=\"application/ld+json\""));
        let (_, css) = read_hashed_css(&out, "site")?;
        assert!(css.contains("--sn-r-sm: var(--nx-r-sm);"));
        assert!(css.contains("--sn-r-ctrl: var(--nx-r-ctrl);"));
        assert!(!css.contains("border-radius: 999px"));
        assert!(!css.contains("backdrop-filter"));
        assert!(css.contains("prefers-color-scheme: dark"));
        let _ = fs::remove_dir_all(&out);
    }
    Ok(())
}

#[test]
fn cli_binary_sanitizes_stderr_enforces_bounds_and_rejects_non_utf8() -> Result<(), String> {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_sn-site");

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).starts_with("sn-site "));

    let trailing = Command::new(bin)
        .args(["--version", "extra"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!trailing.status.success());

    let evil = "\x1b[31m\x1b]0;t\x07\r\u{202E}Bearer cf_secret_888 SRX-PQC-SK1:site_canary";
    let bad = Command::new(bin)
        .arg(evil)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("[REDACTED:K-INV-12]"),
        "expected redacted tag in stderr: {stderr:?}"
    );
    assert!(!stderr.contains('\x1b'));
    assert!(!stderr.contains('\r'));
    assert!(!stderr.contains('\u{202E}'));
    assert!(!stderr.contains("cf_secret_888"));
    assert!(!stderr.contains("site_canary"));

    let many: Vec<String> = (0..65).map(|i| format!("arg{i}")).collect();
    let too_many = Command::new(bin)
        .args(&many)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!too_many.status.success());
    assert!(String::from_utf8_lossy(&too_many.stderr).contains("Too many CLI arguments"));

    let huge = "o".repeat(4_097);
    let long_out = Command::new(bin)
        .args(["build", "--out", &huge])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!long_out.status.success());
    assert!(String::from_utf8_lossy(&long_out.stderr).contains("exceeds maximum length"));

    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let non_utf8 = OsString::from_vec(vec![0xFF, 0xFE]);
        let res = Command::new(bin)
            .arg(non_utf8)
            .output()
            .map_err(|e| e.to_string())?;
        assert_eq!(res.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&res.stderr).contains("CLI arguments must be valid UTF-8.")
        );
    }
    Ok(())
}

#[test]
fn flagship_and_arcade_pages_render_grounded_briefs_and_pass_verification() -> Result<(), String> {
    let repo = repo_root();
    sn_site::narratives::validate_game_narratives(&repo).map_err(|e| e.to_string())?;
    for (target, origin, base_path, prefix, label) in [
        (
            SiteTarget::Website,
            "https://shulni.dev",
            "/",
            "",
            "brief-web",
        ),
        (
            SiteTarget::GhPages,
            "https://tantrh.github.io",
            "/shulni",
            "/shulni",
            "brief-gh",
        ),
    ] {
        let out = temp_out(label);
        build_site(&BuildOptions {
            target,
            repo: repo.clone(),
            out: out.clone(),
            origin: origin.to_owned(),
            base_path: base_path.to_owned(),
            arcade_dir: None,
            island_dir: None,
            flagship_dir: None,
            fonts_dir: None,
        })
        .map_err(|e| format!("{label} build_site: {e}"))?;
        let report =
            sn_site::verify::verify_site_all(&repo, &out, target, base_path, false, false, false)
                .map_err(|e| format!("{label} verify_site_all: {e}"))?;
        assert_eq!(report.broken_link_count, 0);
        for rel in [
            "learn/forge/index.html",
            "learn/slaglift/index.html",
            "learn/slagdive/index.html",
            "learn/effects/index.html",
            "learn/secrets/index.html",
            "learn/pqc/index.html",
        ] {
            let html = fs::read_to_string(out.join(rel))
                .map_err(|e| format!("{label} read {rel}: {e}"))?;
            assert!(
                html.contains("class=\"card game-brief\""),
                "{label} {rel} missing game-brief"
            );
            assert!(
                html.contains("Interactive Concept Trainer &middot; Not a Runtime Benchmark"),
                "{label} {rel} missing honesty pill"
            );
            assert!(
                html.contains(&format!("href=\"{prefix}/docs/principles/")),
                "{label} {rel} missing principle link"
            );
            assert!(
                html.contains(&format!("href=\"{prefix}/docs/specs/")),
                "{label} {rel} missing spec link"
            );
            assert!(
                html.contains(&format!("href=\"{prefix}/docs/adr/")),
                "{label} {rel} missing adr link"
            );
            assert!(
                html.contains(&format!("href=\"{prefix}/docs/research/")),
                "{label} {rel} missing research link"
            );
            assert!(
                html.contains(&format!("href=\"{prefix}/learn/studio/\"")),
                "{label} {rel} missing studio link"
            );
            if target == SiteTarget::GhPages {
                assert!(
                    sn_site::verify::verify_tier1_no_executable_scripts(
                        std::path::Path::new(rel),
                        &html
                    )
                    .is_ok(),
                    "{label} {rel} must have zero executable scripts"
                );
            }
        }
        let _ = fs::remove_dir_all(&out);
    }
    Ok(())
}
