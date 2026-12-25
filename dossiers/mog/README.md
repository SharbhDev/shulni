# Mog (`voltropy/mog`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [voltropy/mog](https://github.com/voltropy/mog)
* **License:** `MIT`
* **Shulni Verdict:** **`Interop`**
* **Verified Snapshot:** `voltropy/mog` | `main` (no release tag) | `149` stars | pushed `2026-03-09` | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Pure-Rust compiler with in-process `rqbe` backend. |
| **TUI / Desktop GUI** | None | Embedded host-gated scripting runtime only. |
| **IDE** | Partial | Tiny language spec fits inside small context windows. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Pure-Rust compiler using an in-process safe-Rust `rqbe` backend (no LLVM).
* Ships an approximate `6k` LOC Rust runtime.
* Uses flat operators with zero raw pointers, zero threads, and zero POSIX syscalls.
* Enforces host-gated capabilities for safe embedded agent scripts.

```mermaid
flowchart LR
    Script["Mog Script (Flat Caps)"] --> Rqbe["Pure-Rust rqbe Backend"]
    Rqbe --> Host["Host-Gated Runtime (~6k LOC)"]
```

## Release Evolution & Empirical Metrics

* Active `MIT` project on `main` (`149` stars, pushed `2026-03-09`, no release tag) demonstrating LLVM-free Rust compilation via `rqbe`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Pure-Rust compiler and embedded capability runtime.
* **Agent Ergonomics:** Tiny language spec keeps prompt overhead low for constrained agent sandboxes.
* **Interop Contract:** Embeds safely inside Rust hosts via explicit capability gates; `rqbe` merits evaluation for Shulni `Backend Tier 3` (`OQ-5`).

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `MIT` license; pure-Rust `rqbe` backend; zero LLVM; zero raw pointers or ambient syscalls; tiny spec. |
| **Weaknesses** | No threads or direct hardware access; narrower systems scope than Shulni. |
| **Opportunities** | `rqbe` offers a fast pure-Rust native emitter option for Shulni `Backend Tier 3` (`OQ-5`). |
| **Threats** | `rqbe` target coverage lags mature GCC/Clang ISO C11 and LLVM backends. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Host-gated capability table blocks ambient POSIX calls by default. |
| **Repudiation / Disclosure** | No built-in `SN-INV-01` PQC secret opacity or diagnostic redaction. |
| **DoS / EoP** | Removing threads and raw pointers sharply reduces privilege-escalation paths. |

### Competitive Positioning and TCO
* Mog shines for sandboxed agent extensions inside a Rust host. Shulni covers full systems, `Prangri` GUI, `RP2350` bare metal, and dual C11/`WASI 0.3` targets.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets Rust teams embedding untrusted LLM-generated scripts safely. Complements Shulni as an `Interop` study and `rqbe` backend reference.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| `rqbe` lacks niche MCU targets | 7 | 6 | 42 | Shulni retains strict ISO C11 (`Backend Tier 1`) for universal MCU coverage. |
| Spec divergence across versions | 5 | 5 | 25 | Shulni validates `G15` index and EBNF directly inside `srx-sn` tests. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Safe, fast, LLVM-free embedded scripting language for AI agents.
* **Distribution and Governance:** Open-source `MIT` repository on GitHub.
* **Shulni Lesson:** Evaluate `rqbe` as a lightweight pure-Rust `Backend Tier 3` (`OQ-5`) candidate without sacrificing ISO C11 portability.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Delivers a compact pure-Rust compiler (`rqbe`), ~`6k` LOC runtime, and host-gated capabilities with zero LLVM.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni provides full systems structs/enums, `RP2350` `<= 256 KiB` static-SRAM guarantees, `WASI 0.3` parity, `edit-CAS` patching, and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Lack of bare-metal MCU targeting and inability to author low-level drivers or GUI engines.
