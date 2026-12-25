# Hylo (`hylo-lang/hylo-new`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [hylo-lang/hylo-new](https://github.com/hylo-lang/hylo-new)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Foundation`**
* **Verified Snapshot:** `hylo-lang/hylo-new` | Active experimental (formerly Val) | verified `2026-12-25`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiler pipeline targeting LLVM. |
| **TUI / Desktop GUI** | None | CLI compiler only. |
| **IDE** | Partial | Research-stage tooling. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Uses Mutable Value Semantics (MVS) with zero garbage collection and zero `'a` lifetime annotations.
* Performs in-place mutation through uniqueness checking.
* Provides first-class subscript projection bundles (`inout` and `var`).
* Targets LLVM for native code generation.

```mermaid
flowchart LR
    Mvs["Mutable Value Semantics (Zero 'a)"] --> Sub["Subscript Projections (inout/var)"]
    Sub --> Llvm["LLVM Native Output"]
```

## Release Evolution & Empirical Metrics

* Active experimental rewrite (`hylo-new`, formerly Val) under `Apache-2.0`. Exact GitHub star count not recorded in snapshot.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Experimental LLVM-backed compiler pipeline.
* **Agent Ergonomics:** Eliminating `'a` lifetime annotations removes the largest borrow-checker trap for coding models.
* **Interop Contract:** Native LLVM output; lacks Shulni's portable strict ISO C11 and `WASI 0.3` dual-tier ABI parity.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0` license; zero GC; zero `'a` lifetimes; clean MVS mutation model. |
| **Weaknesses** | Experimental rewrite churn; LLVM host dependency; no effect rows or PQC opacity. |
| **Opportunities** | Proves value-semantic systems programming without lifetime syntax. |
| **Threats** | Slower ecosystem growth compared to stable Rust. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | No `edit-CAS` lease verification for concurrent agent edits. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or `K-INV-12` diagnostic redaction. |
| **DoS / EoP** | No static effect rows to block ambient IO or lock-across-yield deadlocks. |

### Competitive Positioning and TCO
* Strongest non-Rust conceptual foundation for Shulni's second-class borrow design. Shulni adds explicit effects, `Handle<T>`, and C11/WASM emitters.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets systems programmers who reject lifetime annotations and GC pauses. Shulni applies the same zero-`'a` ergonomic lesson with smaller Rust-adjacent syntax.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Uniqueness gaps allow hidden copies | 7 | 5 | 35 | Shulni enforces explicit second-class `&`/`&mut` params and static frame budgets. |
| Experimental compiler churn | 6 | 7 | 42 | Shulni keeps `srx-sn` zero-dep stable Rust with `G9`/`G10` parity tests. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Academic papers and clear Swift-adjacent value-semantics essays.
* **Distribution and Governance:** Open-source `Apache-2.0` organization on GitHub.
* **Shulni Lesson:** Zero-`'a` mutation semantics dramatically simplify both human audits and `7B`–`14B` code synthesis.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Demonstrates safe in-place mutation without GC or explicit `'a` lifetime annotations via MVS and projection bundles.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni pairs zero-`'a` second-class borrows with `Handle<T>` (`SlabPool`), single-shot `! { ... }` effect rows, strict ISO C11 emission, and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Heavy LLVM compiler weight and absence of explicit capability effect rows.
