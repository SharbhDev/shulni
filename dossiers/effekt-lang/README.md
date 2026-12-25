# Effekt (`effekt-lang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [effekt-lang/effekt](https://github.com/effekt-lang/effekt)
* **License:** `MIT`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `effekt-lang/effekt` | `v0.90.0` | `491` stars | pushed `2026-12-22` | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiler targeting LLVM `Machine` IR and other backends. |
| **TUI / Desktop GUI** | None | CLI compiler and research tooling. |
| **IDE** | Partial | Language tooling supported by research group. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Uses lexical effect handlers with implicit capability and evidence passing.
* Reduces effect-polymorphism annotation noise for authors and LLMs.
* Compiles to LLVM `Machine` IR for native execution.

```mermaid
flowchart LR
    Lex["Lexical Effect Handlers"] --> Ev["Implicit Capability Passing"]
    Ev --> Mach["LLVM Machine IR"]
```

## Release Evolution & Empirical Metrics

* Active `MIT` release `v0.90.0` (`491` stars, pushed `2026-12-22`) exploring lexical effect safety.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Compiler CLI lowering lexical effects to `Machine` IR / LLVM.
* **Agent Ergonomics:** Removing explicit effect-polymorphism variables lowers prompt and generation token bloat.
* **Interop Contract:** LLVM native target; lacks Shulni's strict ISO C11, `WASI 0.3`, and `RP2350` static-SRAM gates.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `MIT` license; lexical effect handlers; implicit capability passing reduces boilerplate. |
| **Weaknesses** | LLVM backend footprint; lacks `SN-INV-01` PQC opacity and `RP2350` static-SRAM caps. |
| **Opportunities** | Strong design reference for concise effect typing and `G11`/`G12` safety. |
| **Threats** | Implicit capability passing can obscure exact authority boundaries during quick PR reviews. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Lexical scoping helps prevent accidental handler capture across modules. |
| **Repudiation / Disclosure** | Implicit capabilities hide exact side effects from line-level diffs; no `Secret<T>` opacity. |
| **DoS / EoP** | Requires static checks against unbounded effect recursion on small targets. |

### Competitive Positioning and TCO
* Effekt leads research on lexical capability safety. Shulni chooses explicit sorted `! { ... }` effect rows so every diff shows authority changes clearly (`CapabilityChange`).

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets researchers and engineers writing modular effectful programs. Shulni adds explicit diff visibility, zero-dep Rust compilation, and `RP2350` bare-metal support.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Hidden capability widening in PRs | 8 | 5 | 40 | Shulni requires explicit sorted `! { ... }` rows and marks widening `requires_human_approval: true`. |
| LLVM violates Misery Floor | 7 | 7 | 49 | Shulni lowers through `Backend Tier 1` ISO C11 and `Backend Tier 2` `WASI 0.3`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Peer-reviewed PL papers demonstrating lexical effect safety and LLVM performance.
* **Distribution and Governance:** Open-source `MIT` GitHub organization.
* **Shulni Lesson:** Keep capability passing predictable while preserving explicit sorted effect rows for human approval gates.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Shows how lexical effect handlers and implicit evidence passing cut effect-polymorphism boilerplate.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni drops LLVM, makes every authority boundary explicit in `! { ... }`, enforces zero effect recursion (`G11`) and zero locks across yield (`G12`), and enforces `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Heavy LLVM toolchain dependency and implicit authority hidden from line-level diffs.
