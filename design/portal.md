# Shulni Static Portal Architecture

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Brand Design](../brand/DESIGN.md) | [Scripts Policy](../scripts/README.md) | [Arcade Design](./arcade.md)

This document defines the dual-target pure-Rust static portal (`crates/sn-site`) that publishes **Shulni** documentation, wave explorers, gates, and LLM indices.

## 1. Dual Deployment Targets

```mermaid
flowchart LR
    Repo["Shulni Repo Docs, Gates, and .sn Waves"] --> Gen["crates/sn-site (Pure Rust)"]
    Gen --> Web["dist/website (shulni.dev)"]
    Gen --> Gh["dist/gh-pages (tantrh.github.io/shulni)"]
    Arcade["sn-arcade-sys (wasm32) + sn-arcade-boot"] --> Airlock["/learn/* CSP Airlock (6 routes)"]
    Airlock --> Web
```

| Target | Host | Origin and Base Path | Special Files |
| :--- | :--- | :--- | :--- |
| `website` | Cloudflare Pages (`shulni-web`) | `https://shulni.dev/` | `_headers`, `_redirects`, optional 6-route `/learn/*` airlock |
| `hub` | Cloudflare Pages (`shulni-hub`) | `https://hub.shulni.dev/` | Built by `Tantrh/hub`, `0 B` JS, `0 B` WASM, `connect-src 'none'` |
| `market` | Cloudflare Pages (`shulni-market`) | `https://market.shulni.dev/` | Built by `Tantrh/hub`, `0 B` JS, `0 B` WASM, `connect-src 'none'` |
| `gh-pages` | GitHub Pages mirror | `https://tantrh.github.io/shulni` | `.nojekyll`, `0 B` JS, `0 B` WASM |

Cloudflare Zone Dynamic Redirect Rules send permanent `301` redirects (with path and query preserved) to `https://shulni.dev` from: `www.shulni.dev`, `shulni.com`, `www.shulni.com`, and `shulni.sharbh.dev`.

## 2. Zero-JS Default and Airlock Security

* Track zero `.js` files in Git (`git ls-files "*.js"` stays empty).
* Emit `script-src 'none'` CSP headers on all standard documentation and explorer routes.
* Publish `/showcase/` as a zero-JS adaptive fidelity playground for tiers `F0` through `F4` with `0 B` JS/WASM under `script-src 'none'`.
* Provide a global header `FX` popover Morph Slider (`popover="auto"`, `name="srx-morph"` radio inputs, CSS `:has()` tiers) with zero scripts.
* Confine the interactive `sn-arcade` WebGL2/WASM build strictly to `/learn/{effects,arena,secrets,cas,ffi,pqc}/` on the `website` target with `'wasm-unsafe-eval'` and SHA-256 Subresource Integrity.
* Confine the event-driven `sn-island` Rust-WASM compiler studio to `/learn/studio/` on the `website` target with `worker-src 'none'`, SHA-256 SRI, `0 Hz` idle, live `nx-flow` SVG, and hash permalinks with Copy Permalink and Reset Defaults buttons.
* Share byte-identical `crates/sn-site/assets/nx.css` and `crates/sn-site/src/nx.rs` with `sharbh` and `prangri`, including `nx-flow`, `.nx-studio-banner`, `.nx-studio-actions`, cross-document `@view-transition`, and `:target` flash under `prefers-reduced-motion: no-preference`.
* Use finite iterations on legacy non-F4 CSS animations for true `0 Hz` idle rest.
* Emit `<!--email_off-->` around contact addresses so Cloudflare email obfuscation never injects scripts.

## 3. Hard Verification Budgets (`crates/sn-site/src/verify.rs`)

| Budget | Ceiling | Purpose |
| :--- | :--- | :--- |
| Single HTML page (gzip) | `153,600 B` | Fast cold load on SBCs and mobile links. |
| `llms-full.txt` corpus | `512 KiB` | Normative LLM bundle without generated C11 bloat. |
| `gh-pages` total archive | `25 MiB` | Stay well below GitHub Pages mirror limits. |
| Inline `style="` attributes | `0` | Enforce strict stylesheet CSP compliance. |
| Route OG PNG cards (`assets/og/*.png`) | `64 KiB` each | Deterministic pure-Rust `1200x630` cards verified for PNG signature. |
| Broken internal links | `0` | Guarantee zero dead routes across both targets. |

## 4. Machine-Readable Exports

* `/llms.txt` — compact route map for coding agents and documentation crawlers.
* `/llms-full.txt` — normative corpus combining G15 stdlib index, Lark EBNF grammar, `specs/sn.md`, `adr/0001-stage1-c11.md`, `principles/README.md`, and `AGENTS.md`.
* `/spec/stdlib-index.yaml` — live-validated G15 stdlib index exported by `srx-sn`.
* `/spec/grammar.lark` — live-validated G2 `LLGuidance` grammar exported by `srx-sn`.
* `/build-manifest.json` — commit SHA and build metadata verified after every deploy.
