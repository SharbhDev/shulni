# Rattle (`anthropics/rattle` + `AnTT`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [anthropics/rattle](https://github.com/anthropics/rattle)
* **License:** `Apache-2.0` (with folder-specific license exceptions; unmaintained research preview)
* **Shulni Verdict:** **`Disqualified`** (for core linkage / unmaintained preview) — clean-room contract study
* **Verified Snapshot:** `anthropics/rattle` | `27,769` stars | pushed `2026-12-17` | verified `2026-12-21`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiler and proof-checker CLI across `rattle/`, `antt/`, and `x86-model/`. |
| **TUI** | None | Terminal diagnostics only. |
| **Desktop GUI** | None | No desktop app. |
| **IDE** | None | Relies on CLI plus root `AGENTS.md` and `SKILL.md`. |
| **Web / Mobile / Tablet / TV** | None | Linux `x86-64` target only. |

## Core Concepts and Technical Mechanisms

* Rust-like dependent-type language with Polonius-style borrowing and `requires`/`ensures` contracts.
* Cartesian cubical proof assistant (`antt/`) checks explicit proof terms without external SMT solvers.
* Formal `x86-model/` encodes Linux `x86-64-v3` semantics in Lean and AnTT to eliminate runtime bounds checks.
* Bundles `AGENTS.md` and `SKILL.md` directly inside the repo to steer coding agents.

```mermaid
flowchart LR
    Src["Rattle Source (requires and ensures)"] --> Comp["rattle/ Compiler"]
    Comp --> AnTT["antt/ Cubical Proof Checker"]
    AnTT --> X86["x86-model/ (Linux x86-64-v3)"]
```

## Release Evolution & Empirical Metrics

* Released December 17, 2026 as an unmaintained research preview accepting zero external PRs.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`. Upstream notes known proof holes and zero third-party security audits.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Source repo groups `rattle/`, `antt/`, and `x86-model/` with Linux `x86-64` CLI scripts.
* **Agent Ergonomics:** Ships root `AGENTS.md` and `SKILL.md` guides so coding agents construct proof-carrying functions.
* **Interop Contract:** No portable C11 ABI header emission or cross-OS linker workflow.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | End-to-end contract-to-byte verification concept; zero external SMT dependency; built-in `SKILL.md` authoring guide. |
| **Weaknesses** | Unmaintained preview; known proof holes; Linux `x86-64` only; folder-specific license exceptions. |
| **Opportunities** | Proves demand for proof-carrying agent code generation without runtime bounds checks. |
| **Threats** | False assurance if teams deploy un-audited preview binaries in production. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Un-audited parser edge cases may accept unsound proof terms. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or PQC isolation rules. |
| **DoS / EoP** | Missing OS/sandbox boundary; proof-term blowup during agent loops. |

### Competitive Positioning and TCO
* Unmaintained upstream, missing ARM64/Windows/`RP2350` targets, and heavy dependent-type authoring raise 5-year TCO. Shulni pairs `Tier 0` `@no_trap` checks with optional `sn-verify` V1/V2 proofs.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets verification researchers testing LLM-authored proof terms. Switching real ADE/GUI repos onto Rattle incurs full rewrites with zero library ecosystem.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Unsound proof accepted silently | 10 | 6 | 60 | Keep Rattle out of Shulni core; require `G9`/`G10` executable checks. |
| ARM64 / MCU target absent | 9 | 10 | 90 | Shulni emits portable strict ISO C11 (`Backend Tier 1`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Public research preview backed by viral social reach (`27,769` stars) and bundled `SKILL.md` proof demos.
* **Distribution and Governance:** Unmaintained read-only preview accepting zero external PRs; no commercial or package-registry funnel.
* **Shulni Lesson:** Adopt built-in `SKILL.md` guides and [`ADR-0007`](../../adr/0007-seam-contracts.md) seam contracts (`@no_trap`, `requires ... else <err>`). Reject unmaintained previews and single-architecture lock-in.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Demonstrates how `SKILL.md` guidance and contract-driven checking shrink unchecked agent guesswork and eliminate proven bounds checks.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni ships an `Apache-2.0` pure-Rust compiler (`crates/sn-base` under `Apache-2.0 WITH LLVM-exception`) for macOS, Linux, Windows, `512 MiB` SBCs, and `RP2350` MCUs. `Backend Tier 1` emits strict ISO C11 and `Backend Tier 2` emits `wasm32` / `WASI 0.3`. [`ADR-0007`](../../adr/0007-seam-contracts.md) adds executable `requires ... else <err>` guards and linear `O(AST)` `@no_trap` checks within `Tier 0` (`p99 <= 100 ms`). Optional `sn-verify` V1 and V2 (`QF_BV` SMT-LIB 2.6 / `cvc5`) discharge deeper obligations offline while `SN-INV-01` enforces `Secret<T>` opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Unmaintained preview status, folder-specific license exceptions, Linux `x86-64` lock-in, and high dependent-type friction for routine UI and daemon code.
