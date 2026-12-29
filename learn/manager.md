# Shulni Engineering and Product Manager Guide

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [CONTRIBUTING](../CONTRIBUTING.md) | [Roadmap](../design/roadmap.md) | [GTM Strategy](../design/gtm.md) | [Plan Dashboard](../plan/README.md) | [Deferred Register](../DEFERRED.md)

This guide tracks governance, delivery risk, licensing compliance, and phase-exit KPIs for **Shulni (`sn` / `.sn`)**.

## 1. Dual-Gate Governance

| Ledger | Scope | Check Command |
| :--- | :--- | :--- |
| `.srx/gates.yaml` | `18` primary + `7` PQC adoption gates (fixed count for `sn-site`) | `cargo xtask gates check` |
| `plan/` (`epics/`, `tasks/`) | SemVer milestones (`v0.0.1` to `v1.0.0`) with `satisfies_gates` links | `cargo xtask plan check` |
| `DEFERRED.md` | Open engineering debt (`SN-DEF-001` to `008`) with exit criteria | `cargo xtask docs check` |

## 2. Four-Phase Go-To-Market KPIs

1. **Phase 1 — Internal Trinity (`v0.1`–`v0.2`):** Self-host `Stage 2` bootstrap (`G8`) and compile `Prangri` runtime crates cleanly across 3 OSes.
2. **Phase 2 — C11 Leaf Drop-In (`v0.2`–`v0.3`):** External teams integrate isolated `.sn` C11 leaf libraries with zero runtime dependencies.
3. **Phase 3 — `WASI 0.3` & Sharbh Core (`v0.3`–`v0.4`):** Ship `Backend Tier 2` (`G10` differential fuzz parity) and pass the `G2` 3-arm agent benchmark.
4. **Phase 4 — Public General-Purpose GA (`v1.0.0`):** Freeze language syntax, `sn-lsp`, and `FoundationBridge` ABI stability.

## 3. Supply-Chain and License Guardrails

* Core code stays `Apache-2.0` (`LICENSE`; `sn-base` uses `Apache-2.0 WITH LLVM-exception`).
* Accept external pull requests with DCO 1.1 `Signed-off-by:` trailers (zero CLA). Maintainers SSH-sign commits on `main` and release tags.
* Allowed dependency SPDX expressions: `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unlicense`, `CC0-1.0`, `Apache-2.0 WITH LLVM-exception`.
* Reject copyleft (`GPL`, `AGPL`, `LGPL`, `MPL`, `EPL`) and source-available (`Relaxed SSPL`, `BSL`, `FSL`, `ELv2`) compiler dependencies.
* Enforce `deny.toml` and `about.toml` in CI on every workspace and excluded crate.
