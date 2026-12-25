# F* / Low* / KaRaMeL (`FStarLang/FStar` + `FStarLang/karamel`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [FStarLang/FStar](https://github.com/FStarLang/FStar) · [FStarLang/karamel](https://github.com/FStarLang/karamel)
* **License:** `Apache-2.0` (`F*` and `KaRaMeL`)
* **Shulni Verdict:** **`Foundation`**
* **Verified Snapshot:** `FStarLang/FStar` (`v2026.12.20`, `3,178` stars, pushed `2026-12-25`) + `FStarLang/karamel` (`v0.9.6.0`, `532` stars, pushed `2026-12-22`) | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Proof checker (`F*` + `Z3`) and `KaRaMeL` C11/Wasm extractor. |
| **TUI / Desktop GUI** | None | Compiler, prover, and extractor tooling. |
| **IDE** | Partial | Interactive editor mode for proof development. |
| **Web / Mobile / TV** | None | Extracts portable C11 and Wasm libraries only. |

## Core Concepts and Technical Mechanisms

* Uses dependent and refinement types discharged through `Z3`.
* Low* models low-level memory safely inside `F*`.
* `KaRaMeL` erases proofs and extracts idiomatic C11 and Wasm code.
* Grounded by empirical LLM repair research ([arXiv:2502.11901](https://arxiv.org/abs/2502.11901)).

```mermaid
flowchart LR
    Fstar["F* / Low* Proof Source"] --> Z3["Z3 Proof Checking"]
    Z3 --> Karamel["KaRaMeL Proof Erasure"]
    Karamel --> Out["Idiomatic C11 and Wasm"]
```

## Release Evolution & Empirical Metrics

* Active ecosystem: `F*` `v2026.12.20` (`3,178` stars, pushed `2026-12-25`) and `KaRaMeL` `v0.9.6.0` (`532` stars, pushed `2026-12-22`).
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** `F*` proof toolchain plus OCaml-hosted `KaRaMeL` extractor.
* **Agent Ergonomics:** Heavy dependent-type proof burden hurts out-of-the-box LLM pass rates without structured error-log repair ([arXiv:2502.11901](https://arxiv.org/abs/2502.11901)).
* **Interop Contract:** Sets the gold standard for proof-erased C11 and Wasm extraction.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0` license; mature dependent/refinement prover; proven C11 and Wasm extraction via `KaRaMeL`. |
| **Weaknesses** | Heavy `Z3` and OCaml toolchain; slow edit-verify loop incompatible with `p99 <= 100 ms` `Tier 0`. |
| **Opportunities** | External verification target for critical Shulni leaf seams. |
| **Threats** | High proof-maintenance cost deters small coding models and rapid product teams. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Proof erasure guarantees memory safety invariants in extracted C11 modulo compiler soundness. |
| **Repudiation / Disclosure** | Shulni still excludes `@crypto_leaf` from `Backend Tier 1` ISO C11 because C optimizers break constant-time guarantees. |
| **DoS / EoP** | Unbounded `Z3` solver queries can stall interactive agent loops if placed in `Tier 0`. |

### Competitive Positioning and TCO
* `F*`/`KaRaMeL` delivers unmatched formal depth for security-critical kernels. Shulni optimizes fast daily agentic iteration (`Tier 0 <= 100 ms`) with optional external verification (`sn-verify`, `cvc5`).

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets formal-methods engineers shipping verified C11/Wasm libraries. Shulni borrows the proof-erased C11/Wasm extraction architecture without requiring dependent-type proofs on every function.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| `Z3` stalls interactive edit loop | 8 | 7 | 56 | Shulni bans `z3-sys` (`SN-AF-012`) and runs optional `cvc5` out-of-process. |
| C11 optimizer breaks CT crypto | 10 | 5 | 50 | Shulni forbids `@crypto_leaf` in `Backend Tier 1` ISO C11. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Extracted verified C11 libraries embedded directly inside production stacks.
* **Distribution and Governance:** Open-source `Apache-2.0` (`F*` and `KaRaMeL`) repositories.
* **Shulni Lesson:** Separate fast deterministic `Tier 0` checking from slow optional proof discharge while erasing checks cleanly in C11 and Wasm.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Demonstrates production proof-erased extraction from safe typed code into idiomatic C11 and Wasm.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni provides zero-dep Rust `Tier 0 <= 100 ms`, `edit-CAS` `@fn:k` patching, and `MultiPL-E`-friendly syntax for `7B`–`14B` models while reserving SMT for optional async `sn-verify` lanes.
3. **Structural weaknesses Shulni refuses to inherit:** Mandatory dependent-type proof burden, OCaml/`Z3` host weight, and slow save-loop latency.
