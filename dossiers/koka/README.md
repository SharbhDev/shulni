# Koka (`koka-lang/koka`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [koka-lang/koka](https://github.com/koka-lang/koka)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `koka-lang/koka` | `Apache-2.0` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | `koka` compiler targeting C via Perceus runtime. |
| **TUI / Desktop GUI** | None | CLI output only. |
| **IDE** | Partial | VS Code extension with type/effect hover. |
| **Web / Mobile / Tablet / TV** | Partial | Experimental JS/Wasm backends; primary target is host C. |

## Core Concepts and Technical Mechanisms

* Developed by Daan Leijen at Microsoft Research; pioneers row-polymorphic algebraic effects and handlers ([`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8), [MSR-TR-2016-29](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/)).
* Compiles to C using **Perceus** ([`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032)): garbage-free reference counting with in-place reuse analysis.
* Supports multi-shot algebraic effect handlers and functional-first data structures.

```mermaid
flowchart LR
    Src["Koka Source (Row Effects)"] --> Type["Type and Effect Inference"]
    Type --> Perc["Perceus RC + Reuse Analysis"]
    Perc --> C["Generated C + Runtime"]
```

## Release Evolution & Empirical Metrics

* Active research-backed `Apache-2.0` project; gold standard reference for ergonomic algebraic effect typing.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** `koka` compiler targeting host C via the Perceus reference-counting runtime.
* **Agent Ergonomics:** Official VS Code extension with inferred type and effect-row hover tooltips.
* **Interop Contract:** Compiles to portable C with experimental JS/Wasm targets; Perceus heap runtime limits bare-metal embedding.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Peer-reviewed row-polymorphic effect design; Perceus reuse efficiency; compiles cleanly to C; `Apache-2.0`. |
| **Weaknesses** | Perceus relies on heap reference-counting free-lists unfit for zero-heap `RP2350`; multi-shot handlers complicate determinism; small ecosystem. |
| **Opportunities** | Direct design inspiration for Shulni's `! { ... }` effect rows. |
| **Threats** | Functional syntax and multi-shot semantics raise the learning curve for systems/LLM authors. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Strong effect isolation; smaller supply-chain ecosystem than Rust. |
| **Repudiation / Disclosure** | No built-in `SN-INV-01` affine `Secret<T>` opacity or `-fno-lto` archive rule. |
| **DoS / EoP** | Multi-shot handler resumption can duplicate stack/heap state unexpectedly. |

### Competitive Positioning and TCO
* Premier academic testbed for algebraic effects; not engineered for `RP2350` static SRAM, `edit-CAS` agent loops, or `Prangri` GUI hosting.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets functional programming practitioners and PL researchers. High paradigm shift for C/Rust embedded engineers.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Heap RC breaks `RP2350` zero-heap | 9 | 9 | 81 | Shulni uses 3-Stratum arenas/handles (`SN-AF-002`). |
| Multi-shot breaks replay determinism | 8 | 5 | 40 | Shulni restricts effects to single-shot (`SN-AF-006`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Academic credibility through peer-reviewed papers (PLDI, EPTCS) and Microsoft Research technical reports.
* **Distribution and Governance:** Permissive `Apache-2.0` research-led community repository with focused contributor velocity.
* **Shulni Lesson:** Ground core mechanisms in peer-reviewed `T1` literature while targeting production ADE/GUI/MCU workloads directly.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Demonstrates clean, practical row-polymorphic algebraic effects compiling straight to C with impressive Perceus reuse analysis.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni adopts single-shot `! { ... }` effect rows compiling to strict ISO C11, replaces Perceus heap RC with zero-heap 3-Stratum memory fitting `RP2350` `<= 256 KiB` SRAM, transfers Rust-familiar syntax for LLM accuracy, and adds `SN-INV-01` PQC opacity plus `edit-CAS`.
3. **Structural weaknesses Shulni refuses to inherit:** Heap-dependent Perceus reference counting (`SN-AF-002`) and multi-shot resumable continuations (`SN-AF-006`).
