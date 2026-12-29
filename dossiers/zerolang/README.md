# Zero (`vercel-labs/zerolang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [vercel-labs/zerolang](https://github.com/vercel-labs/zerolang)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Supersede`** (optional external CLI study)
* **Verified Snapshot:** `vercel-labs/zerolang` | `v0.14.2` | `5,894` stars | pushed `2026-12-21` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | `zero check --json`, `zero fix --plan --json`, `zero graph --json`, `zero size --json`. |
| **TUI / Desktop GUI** | None | JSON and text stdout only. |
| **IDE** | Partial | Structured JSON consumption; lags `rust-analyzer`. |
| **Web** | Partial | Documentation site at `zerolang.ai`. |
| **Mobile / Tablet / TV** | None | No native mobile or TV tooling. |

## Core Concepts and Technical Mechanisms

* TypeScript-hosted compiler toolchain producing tiny machine-code binaries for agent-written code.
* Separates diagnostic inspection (`check --json`) from proposed mutations (`fix --plan --json`).
* Exposes explicit capability objects, effect-visible signatures, dependency graphs (`graph --json`), and binary-size telemetry (`size --json`).

```mermaid
flowchart LR
    Agent["Coding Agent"] --> Check["zero check --json"]
    Check --> Plan["zero fix --plan --json"]
    Check --> Graph["zero graph and size --json"]
    Plan --> Agent
```

## Release Evolution & Empirical Metrics

* Rapid `v0.14.2` iteration (`5,894` stars). Note Shulni already adopts machine-readable `graph`, `budget`, and `fix-plan` JSON CLI subcommands.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Node/TypeScript-hosted `zero` CLI with JSON-first subcommands (`check`, `fix --plan`, `graph`, `size`).
* **Agent Ergonomics:** Separates read-only diagnostics from structured patch proposals for agent loops.
* **Interop Contract:** Emits small native binaries; lacks Shulni's pinned `abi/*.h` and `WASI 0.3` dual-tier parity.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Strong JSON-first agent UX; clear separation of checks and fix plans; `Apache-2.0` license; high community momentum. |
| **Weaknesses** | Node/TypeScript compiler runtime; pre-`1.0` churn; no `RP2350` static-SRAM gate; no `SN-INV-01` PQC opacity. |
| **Opportunities** | Strong adoption among web/TS teams building coding agents. |
| **Threats** | Pre-`1.0` breaking changes and heavier compiler RSS than pure-Rust `srx-sn`. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Pre-`1.0` toolchain lacks Shulni's pinned 5-tuple `@fn:k` lease verification. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or `K-INV-12` diagnostic scrubbing. |
| **DoS / EoP** | Node/TS runtime conflicts with `512 MiB` SBC and bare-metal workflows. |

### Competitive Positioning and TCO
* Lower barrier for TypeScript teams, higher runtime/tooling footprint for constrained systems compared to zero-dep pure-Rust `srx-sn`.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets JS/TS agent engineers who need structured compiler feedback. Lacks a co-designed GUI toolkit (`Prangri`) or ADE kernel (`Sharbh`).

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Node runtime breaks Misery Floor | 7 | 8 | 56 | Shulni builds `srx-sn` as pure zero-dep Rust `std`. |
| Automated fix widens authority | 9 | 5 | 45 | Shulni marks widening fixes `auto_fixable: false`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Fast `npm`-adjacent onboarding and `zerolang.ai` docs aimed directly at AI-engineering teams.
* **Distribution and Governance:** `Apache-2.0` GitHub releases backed by high developer mindshare (`5,894` stars).
* **Shulni Lesson:** Match Zero's JSON introspection clarity inside pure zero-dep Rust; reject Node/TS runtime weight in the compiler.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Sets a clean bar for machine-readable `check`, `fix --plan`, `graph`, and `size` JSON outputs designed directly for agent loops.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni matches those JSON commands in pure zero-dep Rust (`srx-sn`), adds `edit-CAS` `@fn:k` atomic `K <= 4` rollbacks, enforces `SN-INV-01` PQC opacity, targets `RP2350` `<= 256 KiB` static SRAM, and co-designs `Prangri` (`10` crates) and `Sharbh`.
3. **Structural weaknesses Shulni refuses to inherit:** Node/TypeScript compiler dependency, absence of MCU static-SRAM gates, and lack of compile-time PQC secret opacity.
