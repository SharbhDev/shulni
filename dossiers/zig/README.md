# Zig (`ziglang/zig`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [codeberg.org/ziglang/zig](https://codeberg.org/ziglang/zig) (mirror: [ziglang/zig](https://github.com/ziglang/zig))
* **License:** `MIT`
* **Shulni Verdict:** **`Interop`** / **`Supersede`**
* **Verified Snapshot:** Zig `0.17.1` (Nov 2026; primary moved to Codeberg) | `MIT` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | `zig build`, `zig cc` cross-compiler, `zig test`. |
| **TUI / Desktop GUI** | None | CLI output only. |
| **IDE** | Partial | Community `zls` LSP (strong but smaller than `rust-analyzer`). |
| **Web / Mobile / Tablet / TV** | Partial | Strong cross-compilation to `wasm32`, ARM, RISC-V. |

## Core Concepts and Technical Mechanisms

* No hidden control flow, no hidden memory allocations, explicit allocator parameters, and `comptime` metaprogramming.
* Built-in `zig cc` cross-compiler makes C interop and embedded compilation exceptionally clean.
* Manual memory management with debug-mode safety checks (no compile-time borrow checker or effect rows).

```mermaid
flowchart LR
    Src["Zig Source (comptime + explicit Allocator)"] --> ZC["zig Compiler / LLVM / Self-Host"]
    ZC --> Native["Cross-Compiled Native / Bare Metal"]
    ZC --> CC["zig cc (C Drop-In Cross Compiler)"]
```

## Release Evolution & Empirical Metrics

* Primary development moved from GitHub to Codeberg (`codeberg.org/ziglang/zig`); **`0.17.1`** shipped November 2026 (`0.16.0` April 2026, `0.17.0` October 2026).
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Self-contained `zig build`, `zig test`, and `zig cc` drop-in C/C++ cross-compiler (`build.zig.zon`).
* **Agent Ergonomics:** Clear explicit allocator arguments and community `zls` LSP support.
* **Interop Contract:** Direct C header translation (`@cImport`) and premier cross-compilation to `wasm32`, ARM, and RISC-V.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Clean `MIT` license; zero hidden allocations; premier `zig cc` cross-compiler; bare-metal ARM/RISC-V strength. |
| **Weaknesses** | Manual memory management leaves UAF/aliasing bugs possible in ReleaseFast; pre-`1.0` churn; no algebraic effects or `SN-INV-01` PQC opacity. |
| **Opportunities** | Optional external `Backend Tier 1` C11 cross-compiler candidate for `RP2350` builds. |
| **Threats** | Memory-safety compliance mandates favor statically safe languages over manual-free Zig. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Pre-`1.0` language churn requires tight version pinning. |
| **Repudiation / Disclosure** | Manual slices and pointers lack `SN-INV-01` secret opacity. |
| **DoS / EoP** | ReleaseFast strips safety checks, re-exposing C-class UAF vulnerabilities. |

### Competitive Positioning and TCO
* Superb TCO as a C replacement and cross-linker; weaker static safety guarantees for autonomous LLM agent loops than Shulni.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets C/embedded engineers replacing Make/CMake + GCC. High risk if autonomous agents generate unsafe pointer code.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Agent introduces UAF in ReleaseFast | 9 | 7 | 63 | Shulni enforces 3-Stratum memory safety at compile time. |
| `comptime` obscures error traces | 6 | 5 | 30 | Shulni avoids general `comptime` / proc-macros. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Zero-friction drop-in C cross-compiler (`zig cc`) letting teams adopt Zig one build step at a time.
* **Distribution and Governance:** Zig Software Foundation (`MIT`), primary hosting on Codeberg (`codeberg.org/ziglang/zig`), donation-funded independence.
* **Shulni Lesson:** Mirror the incremental drop-in build wedge (`Backend Tier 1` C11 leaves) while keeping compile-time memory safety intact.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Transparent explicit allocators, zero hidden control flow, clean `MIT` license, and best-in-class cross-compilation (`zig cc`).
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni adopts Zig's explicit-allocator honesty (`! {Alloc}`) and zero-hidden-control-flow spirit, then adds **compile-time memory safety** (3-Stratum model), **explicit capability effect rows**, **non-escaping `Secret<T>` opacity**, and **hash-free `edit-CAS` `@fn:k` patching**.
3. **Structural weaknesses Shulni refuses to inherit:** Manual `free()` UAF hazards in release builds, absent static effect tracking, and unchecked arbitrary `comptime` expansion.
