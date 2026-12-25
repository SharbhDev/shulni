# Blood (`jkindrix/blood`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [jkindrix/blood](https://github.com/jkindrix/blood)
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `jkindrix/blood` | `main` (no release tag) | `141` stars | pushed `2026-12-12` | verified `2026-12-26`

> **Disambiguation:** This dossier tracks `jkindrix/blood` (`Apache-2.0`). It is completely distinct from `anomalyco/blood`, tracked in [dossiers/blood/README.md](../blood/README.md).

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Self-hosting compiler targeting LLVM. |
| **TUI / Desktop GUI** | None | Compiler CLI only. |
| **IDE** | Partial | Content-addressed build model aids caching. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Combines Koka-inspired algebraic effects with Vale-inspired generational memory.
* Adds linear and affine types plus multiple dispatch.
* Uses Unison-inspired content-addressed builds targeting LLVM.

```mermaid
flowchart LR
    Src["Blood Source"] --> Eff["Effects and Gen Memory"]
    Eff --> Build["Content-Addressed LLVM Build"]
```

## Release Evolution & Empirical Metrics

* Pre-release self-hosting compiler on `main` (`141` stars, pushed `2026-12-12`, `Apache-2.0`, no release tag).
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Content-addressed build pipeline lowering to LLVM.
* **Agent Ergonomics:** Explicit algebraic effects and content hashes support repeatable incremental builds.
* **Interop Contract:** Relies on LLVM backend; lacks Shulni's strict ISO C11 (`Backend Tier 1`) and `WASI 0.3` (`Backend Tier 2`) dual targets.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0` license; self-hosting; generational memory plus algebraic effects; content-addressed builds. |
| **Weaknesses** | Heavy LLVM dependency; pre-release status; multiple dispatch complicates local LLM reasoning. |
| **Opportunities** | Strong conceptual benchmark for safe effectful systems languages. |
| **Threats** | Frequent name collision with `anomalyco/blood` confuses evaluators and models. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Content-addressed build hashes reduce silent artifact substitution. |
| **Repudiation / Disclosure** | No built-in `SN-INV-01` PQC secret opacity or diagnostic redaction. |
| **DoS / EoP** | Multi-shot effect handlers and multiple dispatch widen stack and code-size variance. |

### Competitive Positioning and TCO
* LLVM unlocks deep optimization but raises host toolchain cost above Shulni's zero-dep pure-Rust `srx-sn` plus portable ISO C11 output.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets systems researchers exploring algebraic effects with generational references. Switching to Shulni keeps generational `Handle<T>` while removing LLVM and multiple dispatch.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Multi-shot handlers risk heap clones | 8 | 5 | 40 | Shulni enforces single-shot effects with zero effect recursion (`G11`). |
| LLVM violates Misery Floor | 7 | 7 | 49 | Shulni lowers through `Backend Tier 1` ISO C11 and `Backend Tier 2` `WASI 0.3`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Self-hosting research compiler unifying Koka, Vale, and Unison concepts.
* **Distribution and Governance:** Open-source `Apache-2.0` GitHub repository.
* **Shulni Lesson:** Disambiguate colliding project names explicitly with `<name>-<org>` dossier slugs.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Unifies algebraic effects, generational memory, affine types, and content-addressed builds in a self-hosting `Apache-2.0` compiler.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni drops LLVM, multiple dispatch, and multi-shot continuations to run on `256 KiB` `RP2350` MCUs with `edit-CAS` leases and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Heavy LLVM toolchain weight, ambiguous multiple dispatch, and name collision risk.
