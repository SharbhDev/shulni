# Shulni Standardized Iconography Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Standard
* **Standard:** ASD-STE100 Issue 9
* **References:** [Verbal Identity Kit](./VOICE.md) | [Design System](./DESIGN.md) | [Tokens Manifest](./tokens.toml) | [Social Kit](./social/README.md) | [Vision](../design/vision.md)

This document defines the canonical visual grammar for **Shulni (`sn` / `.sn`)**, the viewer-left emerald wing of the Sharbh Trika. *Shulini* refers to the classical Sanskrit iconography; **Shulni** names the language, repository, CLI, and brand.

## 1. Classical *Ugra-Shulini* Visual Canon

In classical Indian iconography (*Akasha Bhairava Kalpa*, *Shulini Kalpa*, Chola bronzes), **Shulini** wields the trident (*Trishula*) and forms one wing of **Sharabheshwara**. In the Sharbh Trika, Shulni embodies strict order, static verification, and clear invariants before execution.

| Element | Visual Specification | Engineering Meaning |
| :--- | :--- | :--- |
| **Emerald feathered eagle wings** | Broad emerald-green feathered wings on Shulni and four companions. | Parallel verified compilation and fast `Tier 0` checks. |
| **Viewer-left silver crescent moon** | Upright glowing silver-white crescent moon anchored on the helmet-crown (`Kirita-Mukuta`). | Converging verification (left `Shulni`, center `Sharbh`, right `Prangri`). |
| **Hooded neck cobra (`Naga`)** | Dark hooded cobra coiled around the neck and shoulders. | Guarded trust boundaries and fail-closed `SN-INV-01` secret opacity. |
| **Eight radial arms (`Ashtabhuja`)** | Four muscular arms per side (`8` hands total) that hold distinct arsenals including the `Trishula`. | Simultaneous enforcement across types, effects, regions, ABI, and PQC. |
| **Short `Mundamala` & crimson centerpiece** | Rising-Up diagonal ascent, luminous fair-emerald skin, short fine-bead-sized `Mundamala` (*narmund*) garland, bicep `Rudraksha` wraps, gold `Kamarbandh` side chains, crimson-and-gold narrow front centerpiece, four uniform emerald companions, shattered sandstone canyon, and `Jvala-Mala` hellfire. | Minimal, zero-bloat runtime discipline (no GC, no hidden heap). |

## 2. Hard Prohibitions

* Do not add animal mounts, lions, tigers, or chariots to Trika v2 Shulni hero artwork.
* Do not add side cloth or hip-wrap panels to the crimson front V-flap.
* Do not place text, logos, watermarks, or UI badges inside raster artwork.
* Do not rotate the crescent moon downward or sideways on the primary mark.
* Do not copy, trace, or redistribute third-party copyrighted artwork.

## 3. Official Brand Asset Suite (`brand/assets/`)

| Asset | Format & Ratio | Role & Clear-Space Rule |
| :--- | :--- | :--- |
| `./assets/hero.jpg` | JPEG, `16:9` | Official Shulni hero banner. Full container width, dark frame only. |
| `./assets/foundry-hero.jpg` | JPEG, `1344×756` (`16:9`) | Hybrid Wave 5 + Cobra 3D foundry render: emerald-obsidian titanium monolith, frosted glass wings, Trishula on top, crescent moon, crystal cobra, and zero base. |
| `./assets/lockup-dark.svg` | SVG, `520×128` | Horizontal crest and `SHULNI` wordmark lockup for dark backgrounds. |
| `./assets/lockup-light.svg` | SVG, `520×128` | Horizontal crest and `SHULNI` wordmark lockup for light backgrounds. |
| `./assets/face.jpg` | JPEG, `3:4` | Dark-oil close-up face card portrait. Centered portrait card. |
| `./assets/trinity-banner.jpg` | JPEG, `16:9` | Sharbh Trika banner (`Shulni` viewer-left, `Sharbh` center, `Prangri` viewer-right). |
| `./assets/social-banner.jpg` | JPEG, `16:9` | Social and OpenGraph banner (`1200×630` safe crop). |
| `./assets/social-preview.png` | PNG, `1280×640` | GitHub repository social preview card and default `shulni.dev` `og:image` / `twitter:image` (Hybrid Wave 5 + Cobra foundry render with matching squircle icon). |
| `./assets/emblem.jpg` | JPEG, `1:1` | Detailed crest artwork (`96–160 px` with `20%` margin). |
| `./assets/icon.jpg` | JPEG, `512×512` (`1:1`) | Hybrid Wave 5 + Cobra app icon, `shulni.dev` navbar (`30×30`) and hero (`72×72` desktop, `52×52` mobile) mark, and source for derived favicons (`favicon.ico`, `favicon-32x32.png`, `apple-touch-icon.png`). `brand/assets/mark.svg` stays the Register A vector and print mark. |
| `./assets/mark.svg` | SVG, `256×256` | Geometric mark: left emerald wing blades, right-biased Trishula, upright crescent moon. |
| `./assets/mono.svg` | SVG, `256×256` | Monochrome `currentColor` tray and CLI badge mark (`20%` clear space, no glow `< 24 px`). |

Platform-sized exports live in [brand/social/README.md](./social/README.md). Desktop, ultrawide, and mobile wallpapers live in [brand/wallpapers/README.md](./wallpapers/README.md). Print-flattened Register A vector masters (`mark-dark.svg`, `mark-light.svg`, `sticker-diecut.svg`) live in [brand/print/README.md](./print/README.md). [Asset Manifest](./manifest.yaml) locks all `14` Foundry assets: master (`1344×756`, also the unified desktop and mobile `shulni.dev` backdrop), icon (`512×512`), favicons (`32×32` PNG and ICO, `180×180` touch icon), social preview (`1280×640`), social avatar (`512×512`), banners (`1500×500`, `1584×396`, `2560×1440`, `1200×630`), and wallpapers (`2560×1440`, `3440×1440`, `1290×2796`). Archived visual explorations stay in `brand/drafts/` (never linked in production pages).

## 4. Diagnostic CLI Glyphs and Text Markers

| Marker | Color Token | Meaning |
| :--- | :--- | :--- |
| `[PASS]` | `emblem_pass_seal` (`#4ADE80`) | `srx-sn check`, `fmt --check`, or gate verification passed. |
| `[ERR]` | `status_fail` (`#F87171`) | Syntax, type, effect (`EFF_LEAK`), or `G11`/`G12` invariant failure. |
| `[STALE]` | `status_warn` (`#FDE68A`) | Stale `@fn:k` `edit-CAS` lease or `K > 4` batch rejection (exit `2`). |
| `[PQC-SEAL]` | `emblem_primary` (`#059669`) | `SN-INV-01` affine `Secret<T>` check or external `-fno-lto` archive verified. |
| `[HOLD]` | `status_info` (`#5EEAD4`) | Human approval required (`signature_widening`, `capability_change`, `pqc_unsafe`). |

## Generated Assets

<!-- srx:brand:start:inventory_assets -->
| Path | Size | Bytes | SHA-256 |
| :--- | :--- | ---: | :--- |
| `brand/assets/apple-touch-icon.png` | 180x180 | 26071 | `0f03581dd0cd` |
| `brand/assets/favicon-32x32.png` | 32x32 | 1749 | `16805d324e4e` |
| `brand/assets/favicon.ico` | 32x32 | 1771 | `2c67f569b299` |
| `brand/assets/foundry-hero.jpg` | 1344x756 | 68193 | `a216126019a6` |
| `brand/assets/icon.jpg` | 512x512 | 33010 | `1fb8bb1acc35` |
| `brand/assets/lockup-dark.svg` | vector | 119507 | `59d1671d6b1b` |
| `brand/assets/lockup-light.svg` | vector | 119510 | `bfb2595c8388` |
| `brand/assets/mark-light.svg` | vector | 96266 | `44fd84629253` |
| `brand/assets/mark.svg` | vector | 96266 | `9d5c5e5f5ab7` |
| `brand/assets/mono.svg` | vector | 8538 | `3a89ededb5ff` |
| `brand/assets/social-banner.jpg` | 1200x630 | 63057 | `6febbfe48bcd` |
| `brand/assets/social-preview.png` | 1280x640 | 129823 | `ee839ecb82c7` |
<!-- srx:brand:end:inventory_assets -->
