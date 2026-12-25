# NanoLang (`jordanhubbard/nanolang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [jordanhubbard/nanolang](https://github.com/jordanhubbard/nanolang)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `jordanhubbard/nanolang` | `v5.1.0` | `646` stars | pushed `2026-12-25` | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiles to C and NanoISA v2 / NanoVM v2 bytecode. |
| **TUI / Desktop GUI** | None | CLI compiler and VM only. |
| **IDE** | Partial | Unambiguous grammar simplifies agent editing. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Uses unambiguous static syntax designed for LLM generation.
* Requires mandatory `shadow` test blocks on every function.
* Transpiles to C and compiles to load-time verified NanoISA v2 / NanoVM v2 bytecode.
* Verifies core semantics in Coq with zero axioms.

```mermaid
flowchart LR
    Fn["Function + Mandatory shadow Block"] --> Verify["Load-Time Verifier"]
    Verify --> Out["C Output and NanoVM v2"]
```

## Release Evolution & Empirical Metrics

* Active release `v5.1.0` (`646` stars, pushed `2026-12-25`) with zero-axiom Coq core proofs.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Transpiler to C plus NanoVM v2 bytecode compiler and verifier.
* **Agent Ergonomics:** Mandatory `shadow` blocks force immediate inline self-tests on every generated function.
* **Interop Contract:** Emits C source; lacks Shulni's pinned `abi/*.h` seam checks and `WASI 0.3` dual-tier differential tests.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0` license; unambiguous grammar; mandatory inline `shadow` tests; zero-axiom Coq core proof. |
| **Weaknesses** | Custom VM adds runtime surface; lacks 3-Stratum `Handle<T>` and `RP2350` PQC isolation. |
| **Opportunities** | Strong formal-assurance story for small agent-authored utilities. |
| **Threats** | High friction when `shadow` blocks demand mock harnesses for IO-heavy functions. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Load-time bytecode verifier reduces malformed-instruction tampering inside NanoVM v2. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` affine opacity or diagnostic secret scrubbing. |
| **DoS / EoP** | Custom VM dispatch carries higher attack surface than strict ISO C11 AOT emission. |

### Competitive Positioning and TCO
* NanoLang excels at compact verified kernels. Shulni targets full systems, GUI (`Prangri`), and PQC workflows with zero custom VM runtime.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets teams that want machine-checked semantics and forced per-function tests for LLM output. Shulni adds Rust-adjacent syntax (`MultiPL-E` transfer) and `G10` C11/WASM parity.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Rigid inline tests bloat prompts | 5 | 6 | 30 | Shulni keeps `stdlib-index` `<= 2,000` tokens and separates test suites from leaf signatures. |
| Non-Rust syntax hurts `7B`–`14B` models | 7 | 6 | 42 | Shulni keeps Rust-adjacent `.sn` syntax per `MultiPL-E`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Zero-axiom Coq core proof combined with mandatory inline tests.
* **Distribution and Governance:** Open-source `Apache-2.0` repository on GitHub.
* **Shulni Lesson:** Study mandatory inline test blocks and load-time verification for future optional `Tier 1` checks.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Combines unambiguous syntax, mandatory `shadow` tests, and zero-axiom Coq semantics.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni compiles directly to strict ISO C11 and `WASI 0.3` with zero VM overhead, enforces `SN-INV-01` PQC opacity, and validates `RP2350` SRAM caps.
3. **Structural weaknesses Shulni refuses to inherit:** Custom bytecode VM maintenance cost and mandatory inline test overhead inside leaf prompt windows.
