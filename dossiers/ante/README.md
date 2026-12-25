# Ante (`jfecher/ante`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [jfecher/ante](https://github.com/jfecher/ante)
* **License:** `MIT`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `jfecher/ante` | `master` (no release tag) | `2,397` stars | pushed `2026-12-23` | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Experimental compiler CLI. |
| **TUI / Desktop GUI** | None | CLI only. |
| **IDE** | Partial | Research-stage language tooling. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Pairs ownership and borrowing with lenient `&shared mut` references.
* Tracks shape-stability to prevent invalidating references during mutation.
* Integrates algebraic effects and handlers without a tracing GC.

```mermaid
flowchart LR
    Own["Ownership + &shared mut"] --> Shape["Shape-Stability Check"]
    Shape --> Eff["Algebraic Effect Handlers"]
```

## Release Evolution & Empirical Metrics

* Active experimental compiler on `master` (`2,397` stars, pushed `2026-12-23`, no release tag) under `MIT`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Experimental compiler CLI exploring safe aliasing and effects.
* **Agent Ergonomics:** Relaxing strict exclusivity with shape-stability reduces borrow-checker churn during edits.
* **Interop Contract:** Lacks Shulni's pinned `ModuleSeam` C11 ABI headers and `WASI 0.3` parity runner.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `MIT` license; shape-stability research; ownership paired with algebraic effects without GC. |
| **Weaknesses** | Experimental maturity; complex aliasing soundness rules; no `RP2350` SRAM gate. |
| **Opportunities** | Advances soundness theory for effect handlers under ownership. |
| **Threats** | Lenient `&shared mut` increases cognitive load for small coding models. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | No `edit-CAS` lease protocol for concurrent agent edits. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or diagnostic scrubbing. |
| **DoS / EoP** | Unbounded effect recursion risks stack overflow on small MCUs. |

### Competitive Positioning and TCO
* Ante offers valuable theory on shared mutable borrows and effects. Shulni ships simpler second-class borrows plus generational `Handle<T>` for predictable `256 KiB` MCU lowering.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets language researchers studying zero-GC shared mutability with effects. Shulni prioritizes `MultiPL-E` syntax transfer and verified C11/WASM backends.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Complex aliasing rules confuse agents | 7 | 6 | 42 | Shulni keeps strict non-storable `&`/`&mut` params and `Handle<T>`. |
| Soundness regressions in handlers | 9 | 4 | 36 | Shulni enforces single-shot effects and forbids effect recursion (`G11`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Technical blog posts explaining shared mutability and shape stability.
* **Distribution and Governance:** Open-source `MIT` repository on GitHub.
* **Shulni Lesson:** Check every interaction between borrows and effect handlers statically before codegen.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Investigates exact soundness rules for algebraic effect handlers interacting with zero-GC ownership and shape-stable `&shared mut`.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni trades lenient aliasing for simpler second-class borrows, generational `Handle<T>`, single-shot `! { ... }` rows, `G11`/`G12` checks, and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Complex `&shared mut` rules and experimental-only backend guarantees.
