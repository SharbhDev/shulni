# Rust (`rust-lang/rust` + `Verus` / `Kani`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [rust-lang/rust](https://github.com/rust-lang/rust) | [verus-lang/verus](https://github.com/verus-lang/verus)
* **License:** `MIT OR Apache-2.0` (Rust and Verus)
* **Shulni Verdict:** **`Foundation`** (bootstrap & `FoundationBridge` crates) / **`Supersede`** (Misery-Floor SBC/MCU/GUI authoring)
* **Verified Snapshot:** Rust `1.100.1` (Nov 27, 2026; never type `!` & Allocator API stable) | Verus `MIT`/`Apache-2.0` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | `rustc`, `cargo`, `clippy`, `rustfmt`, `miri`, `cargo-fuzz`, `verus`, `kani`. |
| **TUI / Desktop GUI** | Full | Mature ecosystem (`ratatui`, `gpui`, `wgpu`). |
| **IDE** | Full | `rust-analyzer` gold standard. |
| **Web / Mobile / Tablet / TV** | Full | `wasm32`, iOS, Android, bare-metal `#![no_std]`. |

## Core Concepts and Technical Mechanisms

* Zero-cost ownership, borrowing, and explicit `'a` lifetimes delivering memory safety without GC.
* Massive `crates.io` ecosystem (`rustls`, `rusqlite`, `cedar-policy`, `tree-sitter`, `ropey`, `loro`, `iroh`, `alacritty_terminal`).
* Formal verification via `Verus` ([`2303.05491v2`](https://arxiv.org/abs/2303.05491v2)) and `Kani` out-of-process.

```mermaid
flowchart LR
    Src["Rust Source (+ 'a Lifetimes + Macros)"] --> Borrow["Polonius / NLL Borrow Checker"]
    Borrow --> LLVM["LLVM / Cranelift"]
    Borrow --> Verus["Verus / Kani Formal Proofs"]
    LLVM --> Bridge["FoundationBridge (Sharbh / Shulni)"]
```

## Release Evolution & Empirical Metrics

* **Rust `1.100.1`** (Nov 27, 2026) stabilizes `!` and core `std::alloc::Allocator`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured` (`G2` 3-arm benchmark harness ready in `bench/llm/tasks.yaml`).

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** `cargo`, `Cargo.toml`/`Cargo.lock`, `clippy`, `rustfmt`, `cargo-deny`, `cargo-fuzz`, and `miri`.
* **Agent Ergonomics:** Structured `--message-format=json` diagnostics and gold-standard `rust-analyzer` LSP.
* **Interop Contract:** Stable `extern "C"` FFI boundary powering Shulni's `FoundationBridge` crate reuse.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Industry-leading safety, `crates.io`, `rust-analyzer`, `Verus`/`Kani`/`Miri`, massive LLM pretraining corpus (`MultiPL-E`). |
| **Weaknesses** | Cyclic GUI friction (`Rc<RefCell<...>>`), `'a` lifetimes, procedural macros, split sync/`async`, slow incremental rebuilds. |
| **Opportunities** | Serves as permanent `Stage 1` bootstrap and `FoundationBridge` provider for Shulni. |
| **Threats** | High `G2` bar: constrained Rust harnesses may match Shulni on local `7B`–`14B` models. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Mature `cargo-deny` and lockfiles; `build.rs` and proc-macros widen compile-time trust. |
| **Repudiation / Disclosure** | Secret opacity (`zeroize`/`subtle`) relies on library conventions, not compiler-enforced `Secret<T>`. |
| **DoS / EoP** | `unsafe` blocks require `Miri` and encapsulation audits ([`2612.15912v1`](https://arxiv.org/abs/2612.15912v1)). |

### Competitive Positioning and TCO
* Lowest 5-year TCO for general systems software; Shulni competes strictly on zero-`'a`, zero-macro, `edit-CAS`, dual-floor SBC/MCU simplicity, and `SN-INV-01` compiler opacity.

### Jobs-to-be-Done, Personas, and Switching Costs
* Incumbent gold standard for Sharbh Track A. Zero reason to rewrite audited `Foundation` crates (`rustls`, `rusqlite`, `cedar`, `tree-sitter`).

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Constrained Rust beats Shulni on `G2` | 8 | 5 | 40 | Honest stop-loss: pause syntax expansion, keep harness on Rust. |
| Proc-macro obscures effects/cost | 6 | 7 | 42 | Shulni bans procedural macros (`SN-AF-004`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Memory safety without GC, `crates.io` ecosystem gravity, and progressive C/C++ replacement via `extern "C"`.
* **Distribution and Governance:** Rust Foundation stewardship, dual `MIT OR Apache-2.0`, 6-week release train, and industry-wide adoption.
* **Shulni Lesson:** Adopt disciplined release trains, `cargo-deny` supply-chain gates, and honest `G2` comparisons against Rust baselines.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Sets the global benchmark for safe systems performance, `crates.io` depth, `rust-analyzer`, and formal tooling (`Verus`/`Kani`/`Miri`).
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni **reuses** Rust as its `Stage 1` bootstrap and `FoundationBridge` provider, while aiming to beat Rust on local `7B`–`14B` agent loops (`G2`), cyclic GUI ergonomics (`Handle<T>` without `Rc<RefCell>`), unified single-shot effects (no `async` split), `SN-INV-01` compiler secret opacity, and zero-LLVM `Backend Tier 1` C11 portability.
3. **Structural weaknesses Shulni refuses to inherit:** Explicit `'a` lifetime annotations (`SN-AF-003`), procedural macros (`SN-AF-004`), split sync/`async` function colors, and library-only secret opacity.
