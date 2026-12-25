# Semaprax (`wavect/semaprax`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [wavect/semaprax](https://github.com/wavect/semaprax)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `wavect/semaprax` | Active Beta (`v0.10.x`/`v0.11.x`) | verified `2026-12-25`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Rust compiler and interpreter targeting semantic graph edits. |
| **TUI / Desktop GUI** | None | CLI and revision-patched graph tooling only. |
| **IDE** | Partial | Structured graph representation aids agent tools. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Pairs plain-text `.spx` files in Git with a versioned semantic program graph patched by revision.
* Uses ownership and borrowing without a tracing GC.
* Lowers programs to native C11 (Clang) and Core Wasm.

```mermaid
flowchart LR
    Src["Plain-text .spx in Git"] --> Graph["Versioned Semantic Graph"]
    Graph --> Lower["C11 and Core Wasm"]
```

## Release Evolution & Empirical Metrics

* Active Beta release line (`v0.10.x`/`v0.11.x`). Exact GitHub star count not recorded in snapshot.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Rust compiler and interpreter with revision-based graph patching.
* **Agent Ergonomics:** Exposes structured graph nodes so agents patch semantic units instead of raw text lines.
* **Interop Contract:** Lowers to Clang C11 and Core Wasm; lacks pinned `abi/*.h` seam verification and `WASI 0.3` dual-tier parity tests.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Closest architectural peer to Shulni; `Apache-2.0` license; plain-text Git files; C11 and Core Wasm targets. |
| **Weaknesses** | Pre-`1.0` beta; no `RP2350` static-SRAM ceiling; no `SN-INV-01` PQC opacity. |
| **Opportunities** | High appeal for teams wanting safe agentic C11 and Wasm builds. |
| **Threats** | Sync drift between plain-text `.spx` files and the revision graph store. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Graph revision patching requires lease checks to block stale concurrent writes. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or `K-INV-12` diagnostic scrubbing. |
| **DoS / EoP** | No documented `RP2350` stack-frame or `G12` lock-across-yield static gate. |

### Competitive Positioning and TCO
* Both Semaprax and Shulni target zero-GC C11 and Wasm via Rust compilers. Shulni lowers total cost inside Sharbh by adding `edit-CAS` sidecars, `RP2350` checks, and `Prangri` UI hosting.

### Jobs-to-be-Done, Personas, and Switching Costs
* Serves AI-assisted systems engineers who want semantic patching over Git source files. Switching to Shulni adds pinned `ModuleSeam` C-ABI headers and PQC-safe leaf boundaries.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Semantic graph drifts from Git text | 8 | 5 | 40 | Shulni treats plain-text `.sn` as single source of truth; sidecars regenerate cleanly. |
| Missing PQC secret boundary | 9 | 4 | 36 | Shulni bans `@crypto_leaf` from `Backend Tier 1` ISO C11. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Direct C11 and Core Wasm compilation paired with agent-ready semantic graphs.
* **Distribution and Governance:** Open-source `Apache-2.0` repository under `wavect`.
* **Shulni Lesson:** Keep regenerable sidecar leases subordinate to plain-text Git files so merges never corrupt state.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Matches the exact C11 + Wasm zero-GC niche with plain-text Git compatibility and semantic revision edits.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni enforces regenerable v3 `edit-CAS` sidecars (`K <= 4` rollback), `SN-INV-01` secret opacity, `RP2350` `<= 256 KiB` SRAM checks, and co-designed `Prangri` / `Sharbh` kernels.
3. **Structural weaknesses Shulni refuses to inherit:** Risk of graph-to-text split brain, missing MCU static-SRAM enforcement, and absent constant-time crypto isolation.
