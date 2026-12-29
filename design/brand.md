# Shulni Brand and Palette Engineering

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Brand DESIGN](../brand/DESIGN.md) | [Iconography](../brand/ICONOGRAPHY.md) | [Tokens](../brand/tokens.toml) | [Theme Source](../brand/themes/shulni.toml)

This document explains the engineering constraints behind Shulni's Dual-Register visual system, quantization rules, and accessibility verification.

## 1. Two Coordinated Registers

Shulni separates artwork identity from long-session reading comfort while preserving byte-parity with `Sharbh`.

```mermaid
flowchart LR
    Emblem["Mythic Emblem Register (#059669, #4ADE80, #F8FAFC)"] --> Art["SVGs, Hero Art, Verification Seals"]
    UI["Editorial UI Register (shulni.toml)"] --> Editors["Portal, CLI Themes, Editor Syntax"]
    UI --> Parity["Byte-identical to Sharbh brand/themes/shulni.toml"]
```

* Keep `brand/themes/shulni.toml` strictly flat TOML 1.0 (zero inline tables or arrays) because `crates/sn-site/src/theme.rs` parses it directly.
* Store emblem anchors, `RGB565` mappings, and CLI seal colors exclusively in `brand/tokens.toml`.

## 2. OKLCH Lightness and WCAG 2.2 Floors

| Surface / Role | Contrast Floor | Dark Anchor (`shulni-dark`) | Light Anchor (`shulni-light`) |
| :--- | :---: | :--- | :--- |
| Body text on canvas | `>= 4.5:1` | `#ECFDF5` on `#08241A` | `#062016` on `#ECFDF5` |
| Primary accent | `>= 4.5:1` | `#10B981` | `#065F46` |
| Semantic info | `>= 4.5:1` | `#5EEAD4` | `#0D645E` |
| Verification pass seal | `>= 4.5:1` (paired) | `#4ADE80` | `#14532D` |
| Borders and focus rings | `>= 3.0:1` | High-contrast muted emerald | Deep pine edge |

## 3. Color Vision Deficiency (CVD) and Hardware Quantization

* Enforce Machado (2009) `ΔE_OK >= 0.12` across protanopia, deuteranopia, and tritanopia via `cvd_overlay`.
* Never convey pass/fail or error class by color alone; always emit bracketed ASCII labels (`[PASS]`, `[ERR]`, `[STALE]`, `[PQC-SEAL]`).
* Quantize palettes cleanly to `RGB565` (`RP2350` TFT displays) and `DRM_FORMAT_C8` (`256`-color `512 MiB` SBC framebuffers) under gate `G13`.

## 4. Asset Hygiene and Licensing

* Keep `brand/assets/mark.svg` and diagram SVGs inline-script-free and integer-dimensioned (`width` and `height`).
* Use system font stacks by default (`system-ui`, `ui-monospace`); permit optional `Go Mono` (`BSD-3-Clause`) or `Sharbh Nerd Font` (`Apache-2.0`).
* Never bundle `OFL-1.1` fonts inside Shulni releases or `sn-site`.
