---
name: design-refresh
description: Audit Shulni language dossiers across all 6 analytical frameworks, refresh live upstream metadata, and sync landscape.md.
---

# Shulni Dossier Refresh Workflow

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Use this skill when auditing or refreshing peer-language dossiers under `dossiers/`.

## Required Sections

Each `dossiers/<slug>/README.md` file must include:

1. `### SWOT Analysis`
2. `### STRIDE Threat Model`
3. `### Competitive Positioning and TCO`
4. `### Jobs-to-be-Done, Personas, and Switching Costs`
5. `### Failure-Mode and Effects Analysis (FMEA)`
6. `### Go-to-Market (GTM) Strategy`
7. `## How Shulni Surpasses or Uses This`

## Procedure

1. Verify live upstream repository license, release tag, stars, and push date.
2. Update the dossier metadata snapshot line with the verification date.
3. Keep `Shulni Verdict` strictly within `Supersede`, `Foundation`, `Interop`, or `Disqualified`.
4. Sync summary rows in `dossiers/README.md`, `dossiers/sources.md`, and `design/landscape.md`.
5. Run `cargo xtask docs check --strict` and fix every reported issue before committing.
