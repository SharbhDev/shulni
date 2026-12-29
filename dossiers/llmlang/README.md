# LLMLang (`paulprogrammer/llmlang` / `rb3m/LMLang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [paulprogrammer/llmlang](https://github.com/paulprogrammer/llmlang) (sibling [rb3m/LMLang](https://github.com/rb3m/LMLang))
* **License:** `GPL-3.0` with Runtime Exception (`paulprogrammer/llmlang`); `Apache-2.0` (`rb3m/LMLang`)
* **Shulni Verdict:** **`Disqualified`** (`paulprogrammer/llmlang` `GPL-3.0` compiler) / **`Supersede`** (design study)
* **Verified Snapshot:** `paulprogrammer/llmlang` (`GPL-3.0` + runtime exc.) & `rb3m/LMLang` (`Apache-2.0`) | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Prototype compilers and JSON diagnostic runners. |
| **TUI / Desktop GUI / IDE** | None | No mature IDE or LSP ecosystem. |
| **Web / Mobile / Tablet / TV** | None | Experimental CLI scope only. |

## Core Concepts and Technical Mechanisms

* Explores prefix-arity ASTs, De Bruijn indices, compile-time linear ownership, and minimal token redundancy.
* Strips human-friendly syntax sugar and overloading to shrink theoretical token length.

```mermaid
flowchart LR
    Agent["Coding Agent"] --> Prefix["Prefix-Arity / De Bruijn Source"]
    Prefix --> Check["Linear Ownership Checker"]
    Check --> Out["Structured JSON Error or Output"]
```

## Release Evolution & Empirical Metrics

* Early experimental projects without production applications or MCU/GUI benchmarks.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Experimental CLI compilers emitting structured JSON diagnostics from prefix-arity or De Bruijn input.
* **Agent Ergonomics:** Eliminates overloading and syntax sugar to shrink theoretical token count.
* **Interop Contract:** No mature FFI ABI header contract, LSP, or cross-OS packaging story.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Explores theoretical token compression, unambiguous scoping (De Bruijn), and linear ownership. |
| **Weaknesses** | Severe `MultiPL-E` pretraining penalty from alien syntax; hostile to human code review; `GPL-3.0` compiler in `paulprogrammer/llmlang`. |
| **Opportunities** | Academic research on minimal unambiguous IR encodings. |
| **Threats** | High error rates on zero-shot `7B`–`14B` models unfamiliar with De Bruijn indices. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Unfamiliar indices increase human review blind spots. |
| **Repudiation / Disclosure** | No PQC opacity or capability-effect audit trail. |
| **DoS / EoP** | Unproven runtime safety without mature sanitizer suites. |

### Competitive Positioning and TCO
* Saves theoretical characters per token at the cost of massive retry spikes on real pretrained LLMs and unreadable human diffs.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets language theorists testing LLM compression hypotheses. Unusable for teams shipping real GUI/ADE systems.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Alien syntax triggers `MultiPL-E` collapse | 9 | 8 | 72 | Shulni transfers familiar Rust-subset syntax (`SN-P11`). |
| `GPL-3.0` contaminates `MIT` core | 10 | 4 | 40 | Ban `paulprogrammer/llmlang` code linkage (`SN-P01`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Academic curiosity around minimal unambiguous prefix-arity languages for LLM generation.
* **Distribution and Governance:** Split ecosystems (`paulprogrammer/llmlang` `GPL-3.0` with runtime exception; `rb3m/LMLang` `Apache-2.0`); no production funnel.
* **Shulni Lesson:** Never trade pretrained LLM syntax transfer and permissive `MIT` licensing for marginal theoretical token compression.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Tests how far syntactic unambiguousness and linear ownership can compress machine-authored programs.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni uses a `MIT` pure-Rust compiler, familiar Rust-like readable syntax (keeping `git diff` auditable), a `<= 2,000`-token KV-cached stdlib index, and real `Prangri`/`Sharbh` dogfooding.
3. **Structural weaknesses Shulni refuses to inherit:** `GPL-3.0` compiler licensing, De Bruijn human unreadability, and alien syntax that sacrifices pretrained LLM transfer.
