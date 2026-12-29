---
schema_version: 2
version: "0.0.1"
brand_register_mode: "dual-register"
emblem_primary: "#059669"
emblem_pass_seal: "#4ADE80"
ui_theme_source: "brand/themes/shulni.toml"
default_dark: "shulni-dark"
default_light: "shulni-light"
min_delta_e_ok: 0.12
spacing_unit_px: 4
---
# Shulni Visual Design System (`./brand/`)

* **Author:** Sarvex Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Specification
* **Standard:** ASD-STE100 Issue 9
* **References:** [Verbal Identity Kit](./VOICE.md) | [Iconography](./ICONOGRAPHY.md) | [Tokens Manifest](./tokens.toml) | [Social Kit](./social/README.md) | [Theme Source](./themes/shulni.toml) | [Vision](../design/vision.md) | [SN-P12 Legibility](../principles/legibility.md)

This document defines the visual grammar, color tokens, typography rules, and accessibility floors for **Shulni (`sn` / `.sn`)** across CLI diagnostics, `shulni.dev`, `Prangri` quantized `RGB565` / `DRM_FORMAT_C8` displays (`G13`), and code editors.

## 1. Unified Emerald Brand Grammar

Shulni aligns its emblem artwork and editorial UI around **Emerald Obsidian** (dark) and **Mint-Emerald Frost** (light) to match the Sharbh Trika viewer-left emerald wing (`brand/assets/mark.svg`):

| Register | Palette Anchors | Role & Surfaces |
| :--- | :--- | :--- |
| **Mythic Emblem Register** | Emerald wing (`#059669`), Verification seal (`#4ADE80`), Silver crescent (`#F8FAFC`), Trishula steel (`#94A3B8`) | Artwork (`hero.jpg`, `face.jpg`, `trinity-banner.jpg`, `emblem.jpg`, `icon.jpg`, `mark.svg`), badges, and `status_pass` / verified check seals. |
| **Editorial UI Register** | `shulni-dark` canvas (`#08241A`), accent (`#10B981`), info (`#5EEAD4`); `shulni-light` canvas (`#EFFDF6`), accent (`#065F46`), info (`#0D645E`) | Low-fatigue editor surfaces, documentation portals, and syntax colors from `brand/themes/shulni.toml`. |

**Source rule:** `brand/themes/shulni.toml` stays strictly flat TOML 1.0 and drives `shulni.dev` and `tantrh.github.io/shulni`. Shulni mythic and CLI diagnostic tokens live separately in [tokens.toml](./tokens.toml). [Asset Manifest](./manifest.yaml) locks `brand/assets/foundry-hero.jpg` (`1344×756`), `brand/assets/social-preview.png` (`1280×640`), 3D Foundry favicons, and all `14` Foundry assets.

## 2. Token Layers

* **`Primitive`:** Raw hex anchors (`emerald-wing`, `emerald-obsidian`, `mint-emerald-frost`, `forest-emerald`, `silver-crescent`).
* **`Semantic`:** Elevation roles (`bg_canvas`, `bg_recessed`, `bg_elevated`, `bg_overlay`), borders, focus rings, status signals, and Mermaid tokens.
* **`Component`:** Diff tints, `ANSI-16` terminal palettes, `cvd_overlay` overrides, and 20 canonical Tree-sitter syntax roles (`SyntaxTokens`).

## 3. Canonical 20 `SyntaxTokens` Mapping for `.sn`

| Role | `.sn` Construct | `shulni-dark` | `shulni-light` |
| :--- | :--- | :--- | :--- |
| `keyword` | `pub`, `fn`, `struct`, `enum`, `let`, `const`, `extern` | `#34D399` | `#065F46` |
| `keyword_control` | `if`, `else`, `match`, `loop`, `while`, `return`, `continue` | `#6EE7B7` | `#065F46` |
| `type` | Nominal structs, enums, `Result`, `Option`, `Secret`, `Handle` | `#FDE68A` | `#78350F` |
| `type_builtin` | `Unit`, `Bool`, `U8`–`U64`, `I8`–`I64`, `F32`, `F64`, `Str`, `Bytes` | `#FCD34D` | `#713F12` |
| `function` | User-defined functions and methods | `#5EEAD4` | `#0D645E` |
| `function_builtin` | `sn-base` / `sn-sys` core intrinsics and `ct_eq` | `#2DD4BF` | `#115E59` |
| `attribute` | Effect rows (`! {Io, Timer}`), `requires`, `ensures`, `@crypto_leaf` | `#FDE68A` | `#78350F` |
| `string` / `string_escape` | UTF-8 literals and escape sequences | `#86EFAC` / `#4ADE80` | `#14532D` / `#052E16` |
| `number` / `constant` | Integer/float literals and `const` items | `#FDBA74` / `#A7F3D0` | `#9A3412` / `#065F46` |
| `comment` / `comment_doc` | Line comments and doc comments | `#9AB5AA` / `#CBE3D9` | `#3B594D` / `#1A382C` |
| `operator` / `punctuation` | `!`, `?`, `->`, `::`, bitwise ops, delimiters | `#D1FAE5` / `#9AB5AA` | `#062016` / `#3E594E` |
| `variable` / `variable_parameter` | Locals and function parameters | `#ECFDF5` / `#FED7AA` | `#062016` / `#7C2D12` |
| `property` / `macro` / `tag` | Struct fields, reserved slots, `@fn:k` handles | `#7DD3FC` / `#10B981` / `#FCA5A5` | `#075985` / `#065F46` / `#991B1B` |

## 4. Accessibility, `CVD`, Quantization (`G13`), and CLI Output

* **Contrast floors:** `>= 4.5:1` for text, syntax, ANSI `0..=15`, and Mermaid; `>= 3.0:1` for borders, icons, focus rings, and disabled text.
* **`CVD` safety:** `cvd_overlay` enforces Machado (2009) `ΔE_OK >= 0.12` across protanopia, deuteranopia, and tritanopia.
* **`RGB565` & `DRM_FORMAT_C8` (`G13`):** `Sharbh` `srx-docgen` validates post-quantization LUTs to preserve WCAG and `CVD` floors with zero frame tear across `1,000` frames.
* **Typography:** `shulni.dev` sets `--sn-font-mono` to `Sharbh Mono Nerd Font` and `Sharbh Symbols Nerd Font` (`Apache-2.0`). CI builds self-hosted WOFF 1.0 subsets from `Tantrh/sharbh` (`0 B` in Git; live specimen at `https://sharbh.dev/fonts/`). UI prose defaults to native `system-ui`. Optional desktop sidecars use `Sharbh Nerd Font` (`Apache-2.0`) or `Go Mono` (`BSD-3-Clause`). Never bundle `OFL-1.1` fonts.
* **Terminal output (`NO_COLOR`):** Axis 3 precedence `NO_COLOR` or `TERM=dumb` > `TrueColor` > `ANSI-256` > `ANSI-16`. Bracketed text labels (`[PASS]`, `[ERR]`, `[STALE]`, `[PQC-SEAL]`) stay primary.
* **Motion:** `120 ms` fast / `200 ms` normal transitions, `<= 3 Hz` flash limit, `0 ms` under `reduced_motion`.
