# Austral (`austral/austral`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [austral/austral](https://github.com/austral/austral) (Rust port: [lambdaclass/austral.rs](https://github.com/lambdaclass/austral.rs))
* **License:** `Apache-2.0 WITH LLVM-exception`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `austral/austral` | `Apache-2.0 WITH LLVM-exception` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiler emitting C. |
| **TUI / Desktop GUI / IDE** | None | Minimal editor syntax files only. |
| **Web / Mobile / Tablet / TV** | None | No dedicated web or mobile targets. |

## Core Concepts and Technical Mechanisms

* Ada-inspired systems language combining **linear types** with **capability-based security** to block ambient I/O.
* Second-class borrows prevent borrowing escape without complex lifetime annotations.
* Simple, explicit, anti-magic specification aimed at long-lived safety-critical codebases.

```mermaid
flowchart LR
    Src["Austral Source (Linear Types + Capabilities)"] --> Check["Linearity and Capability Check"]
    Check --> C["Emitted C Source"]
```

## Release Evolution & Empirical Metrics

* Reference compiler plus community Rust rewrite (`lambdaclass/austral.rs`). Small ecosystem, minimal production adoption.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Reference compiler plus community Rust rewrite (`lambdaclass/austral.rs`) emitting C source.
* **Agent Ergonomics:** Crisp, short, anti-magic specification readable in one sitting; minimal LSP/IDE ecosystem.
* **Interop Contract:** Straightforward C emission without runtime GC or hidden exception tables.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Simple, auditable specification; linear types + capability security; zero GC; permissive license. |
| **Weaknesses** | Verbose Ada-like syntax weakens LLM transfer (`MultiPL-E`); strict linear ergonomics slow UI/graph code; small ecosystem. |
| **Opportunities** | Proves second-class borrows eliminate `'a` lifetime annotations cleanly. |
| **Threats** | Stalled ecosystem momentum compared to Rust and newer agentic languages. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Strong capability isolation against confused-deputy libraries. |
| **Repudiation / Disclosure** | Lacks Shulni's `SN-INV-01` PQC `-fno-lto` archive rule and `K-INV-12` scrub. |
| **DoS / EoP** | No built-in `G11` effect non-recursion or `G12` reactor quarantine. |

### Competitive Positioning and TCO
* Exceptional conceptual clarity for safety-critical modules; missing GUI/ADE primitives, `WASI 0.3` dual-tier parity, and agentic `edit-CAS` workflow.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets safety-critical engineers seeking readable, anti-magic C replacements. High friction for reactive GUI trees without `Handle<T>`.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Pure linear types block cyclic UIs | 7 | 8 | 56 | Shulni pairs Stratum 2 borrows with Stratum 3 `Handle<T>`. |
| Ada-like syntax hurts `7B`–`14B` LLMs | 6 | 7 | 42 | Shulni uses Rust-transfer surface syntax (`SN-P11`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Long-form technical design essays articulating simplicity, linearity, and capability security against C/Rust complexity.
* **Distribution and Governance:** Permissive `Apache-2.0 WITH LLVM-exception` community project with modest adoption velocity.
* **Shulni Lesson:** Clear architecture writing earns early technical trust, but real internal dogfooding (`Prangri`, `Sharbh`) sustains delivery.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Pioneers remarkably clear anti-magic systems design uniting linear types, capability security, and non-escaping borrows.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni adopts Austral's non-storable second-class borrow discipline inside its 3-Stratum Memory Model, adds generational `Handle<T>` for cyclic `Prangri` UIs, swaps Ada syntax for Rust-transfer ergonomics, and adds `edit-CAS` `@fn:k`, `WASI 0.3`, and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Pure-linearity friction on cyclic graphs, verbose unfamiliar syntax for LLMs, and lack of a unified reactor/GUI story.
