# With (`withlang-dev/with`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [withlang-dev/with](https://github.com/withlang-dev)
* **License:** `MIT`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `withlang-dev/with` | `MIT` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Self-hosted single-binary toolchain bundling LLVM, Clang, and linker. |
| **TUI / Desktop GUI** | None | CLI output only. |
| **IDE** | Full | Editor extensions for VS Code, Neovim, JetBrains, Emacs, and Zed. |
| **Web / Mobile / Tablet / TV** | None | Native LLVM targets focus. |

## Core Concepts and Technical Mechanisms

* Self-hosted, LLVM-native systems language created by Eric Hartford with ownership-based memory safety.
* First-class C interop via `use c_import(...)` for incremental C migration.
* Generates built-in machine-readable agent guidance automatically into new projects.

```mermaid
flowchart LR
    Src["With Source (ownership + c_import)"] --> Self["Self-Hosted With Compiler"]
    Self --> LLVM["Bundled LLVM + Clang + Linker"]
    LLVM --> Bin["Native Binary"]
```

## Release Evolution & Empirical Metrics

* Achieves self-hosted byte-identical builds with broad editor support (`withlang-dev/*`) under `MIT`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Single self-hosted binary bundling LLVM, Clang, and linker with minimal host setup.
* **Agent Ergonomics:** Automatically generates machine-readable agent guidance inside new projects; ships plugins for 5 editors.
* **Interop Contract:** Direct C header consumption via `use c_import(...)`.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Clean `MIT` license; self-hosted; batteries-included toolchain; broad editor plugins; easy `c_import`. |
| **Weaknesses** | Bundled LLVM/Clang bloats distribution size; lacks algebraic effects, `WASI 0.3` dual-tier parity, and `SN-INV-01` PQC opacity. |
| **Opportunities** | Appeals to solo developers migrating C codebases with AI agents. |
| **Threats** | Competes directly with Zig, Rust, and Shulni for agentic systems-language mindshare. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Bundled toolchain simplifies installs but concentrates update responsibility. |
| **Repudiation / Disclosure** | No compile-time `Secret<T>` opacity or human-approval widening gates. |
| **DoS / EoP** | Direct `c_import` without coarse `FoundationBridge` quarantine risks C UB leakage. |

### Competitive Positioning and TCO
* Fast out-of-the-box native start; larger compiler distribution and weaker capability/PQC boundaries than Shulni.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets indie/game/AI-infra developers wanting ownership safety without Rust friction. No co-designed GUI toolkit (`Prangri`) or ADE (`Sharbh`).

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Bundled LLVM exceeds Misery Floor | 7 | 7 | 49 | Shulni omits LLVM from `Backend Tier 1` and targets existing C11 compilers. |
| Unbounded `c_import` spreads UB | 8 | 5 | 40 | Shulni isolates C behind tracked `abi/*.h` + `G16` checks. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Batteries-included single install plus broad editor coverage (`VS Code`, `Neovim`, `JetBrains`, `Emacs`, `Zed`) for solo C migrators.
* **Distribution and Governance:** Permissive `MIT` open-source development targeting indie and AI-infrastructure builders.
* **Shulni Lesson:** Ship generated agent guidance out of the box (`G15`/`llms.txt`), while keeping compiler distribution tiny via `Backend Tier 1` C11.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Ships a self-hosted `MIT` ownership language with effortless C imports, broad editor plugins, and generated agent guidance.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni avoids bundling LLVM/Clang, guarantees `RP2350` `<= 256 KiB` static SRAM via strict ISO C11, adds explicit `! { ... }` algebraic effect rows, enforces `edit-CAS` `@fn:k` patches, and isolates post-quantum secrets with `SN-INV-01`.
3. **Structural weaknesses Shulni refuses to inherit:** Heavy bundled LLVM toolchain weight, absent algebraic effect typing, and lack of compile-time PQC opacity.
