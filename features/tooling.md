# Shulni Tooling and Automation Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Scripts Policy](../scripts/README.md) | [Fuzz README](../fuzz/README.md) | [Portal Design](../design/portal.md)

This document catalogs active and planned developer tools in the Shulni repository.

## 1. Active Tools (`v0.0.1`)

| Tool | Location | External Deps | Purpose |
| :--- | :--- | :---: | :--- |
| `srx-sn` | `crates/srx-sn` | `0` | Lexer, parser, canonical formatter, SSA IR, C11 emitter, `edit-CAS`, source-map lookup (`G7`). |
| `sn-xtask` | `crates/sn-xtask` | `0` | `docs`, `plan`, `agents`, `gates`, `changelog`, `site`, `install-hooks`, `hook`. |
| `sn-site` | `crates/sn-site` | Standalone | Dual-target zero-JS static portal generator (`shulni.dev`, `gh-pages`). |
| `sn-fuzz` | `fuzz/` | Excluded | Five `libfuzzer-sys` targets (`lexer`, `parser`, `ir_check`, `cas_patch`, `c11_emit`). |

## 2. Planned Tools (`v0.2.0`–`v0.4.0`)

* **`sn-lsp`:** Language Server Protocol server exposing hover types, effect rows, `frame_bytes`, and `FixKind` quick-fixes from `edit-CAS` sidecars.
* **`sn-fmt`:** Standalone canonical formatter enforcing deterministic effect-row sorting and indentation.
* **`sn-test`:** Built-in unit, property, and C11/WASI differential test runner (`G10`).

## 3. Continuous Verification Workflows

* `.github/workflows/ci.yml` — 3-OS build/clippy/test matrix, GCC ISO C11 conformance (`G9`), `sn-site` dual-target check, `cargo-deny`, and deploys.
* `.github/workflows/docs.yml` — fast `sn-xtask`, docs, plan, agents, gates, changelog, zero-JS, and zero-shell checks.
* `.github/workflows/miri.yml` — nightly Miri Stacked Borrows (blocking) and Tree Borrows (advisory).
* `.github/workflows/soak.yml` — scheduled release soak loop over `sn-base`, `sn-sys`, and `srx-sn`.
* `.github/workflows/release.yml` — tagged `v*` release archives, `SHA256SUMS`, SSH signing, and provenance attestation.
