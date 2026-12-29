# ISO C11 / C23 (`ISO/IEC 9899:2011`, `ISO/IEC 9899:2024`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [open-std.org WG14](https://www.open-std.org/jtc1/sc22/wg14/)
* **License:** Open international standard (compilers vary: GCC `GPL-3.0` out-of-process, Clang `Apache-2.0 WITH LLVM-exception`, MSVC proprietary)
* **Shulni Verdict:** **`Foundation`** (`Backend Tier 1` portable target) / **`Supersede`** (human/agent authoring language)
* **Verified Snapshot:** `C11` (`ISO/IEC 9899:2011`) superseded by active **`C23` (`ISO/IEC 9899:2024`, Oct 31, 2024)**; `C2y` in progress | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Universal compiler support (GCC, Clang, MSVC, `arm-none-eabi-gcc`, `riscv32-unknown-elf-gcc`). |
| **TUI / Desktop GUI / IDE** | Full | Decades of tooling (`clangd`, GDB, LLDB, sanitizers). |
| **Web / Mobile / Tablet / TV** | Full | Runs on every CPU, MCU, and OS in existence. |

## Core Concepts and Technical Mechanisms

* Universal portable systems ABI (`<stdint.h>`, `_Static_assert`, `_Alignas`, `_Atomic`) with zero runtime requirement.
* C23 (`ISO/IEC 9899:2024`) adds `constexpr`, `typeof`, `nullptr`, `_BitInt`, and binary literals; Shulni targets strict **ISO C11** for maximum MSVC/GCC/Clang/`RP2350` compatibility.
* Famous for Undefined Behavior traps (signed overflow, strict aliasing, uninitialized reads, UAF).

```mermaid
flowchart LR
    SN["Shulni Typed SSA IR"] --> Emit["sn-emit-core (Backend Tier 1)"]
    Emit --> C11["Strict ISO C11 (uintN_t, memcpy, _Static_assert)"]
    C11 --> Comp["GCC / Clang / MSVC / RP2350 Cross-GCC"]
```

## Release Evolution & Empirical Metrics

* `C11` (Dec 2011) -> `C17` (2018 bugfix) -> **`C23` (`ISO/IEC 9899:2024`, Oct 31, 2024)** -> `C2y` in progress.
* **Head-to-head benchmark vs. Shulni:** `G0` target is `<= 10%` effect overhead vs. C baseline on ARM64 (physical run pending under `SN-DEF-007`).

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Universal toolchains (`gcc`, `clang`, `msvc`, `arm-none-eabi-gcc`) driven by CMake, Make, Meson, or Cargo `cc`.
* **Agent Ergonomics:** Decades of `clangd` LSP, GDB/LLDB debuggers, and UBSan/ASan/MSan/TSan sanitizers.
* **Interop Contract:** De facto universal system ABI; Shulni emits strict ISO C11 headers (`abi/*.h`, `SRX_ABI_VERSION`).

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Universal hardware/OS reach; mature sanitizers (UBSan/ASan/MSan/TSan); tiny `RP2350` footprint; frozen ABI. |
| **Weaknesses** | Severe UB footguns; no memory safety, effects, modules, generics, or `Secret<T>` opacity for humans/agents. |
| **Opportunities** | Ideal portable `Backend Tier 1` target and drop-in `abi/*.h` interop surface. |
| **Threats** | Optimizing C compilers erase `zeroize` and break constant-time cryptography. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Header macro drift and missing bounds checks enable memory corruption. |
| **Repudiation / Disclosure** | Uninitialized stack reads and erased `zeroize` leak secrets. |
| **DoS / EoP** | Buffer overflows and UAF remain the primary CVE class globally. |

### Competitive Positioning and TCO
* Unbeatable as a **compilation target** (`Backend Tier 1`); unacceptable 5-year security TCO as a primary **authoring language** for autonomous agents.

### Jobs-to-be-Done, Personas, and Switching Costs
* Every embedded, kernel, and FFI consumer already compiles C11 — making Shulni's `abi/*.h` leaf drop-in wedge near-zero friction.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Emitted C11 triggers silent UB | 10 | 4 | 40 | `uintN_t` traps, `memcpy`, zero-init, `-pedantic-errors -Werror`, `G9` sanitizers. |
| C compiler eliminates `zeroize` | 10 | 6 | 60 | Ban crypto from `Backend Tier 1` C11; link external `-fno-lto` `.a` (`G17.3`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Pre-installed everywhere across OS kernels, embedded SDKs, and FFI ecosystems for over five decades.
* **Distribution and Governance:** ISO/IEC JTC1/SC22/WG14 open international standardization implemented by independent vendors.
* **Shulni Lesson:** Treat C11 as the universal distribution vehicle (`Backend Tier 1` leaf wedge) rather than fighting existing host build systems.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Universal portability across every OS and MCU (including `RP2350`), mature sanitizers, and stable ABI interoperability.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni **uses** strict ISO C11 as `Backend Tier 1` (`sn-emit-core`) while **replacing** hand-written C with static memory safety (3-Stratum model), algebraic effects, checked unsigned math, `edit-CAS` `@fn:k` agent workflows, and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Signed overflow UB, strict-aliasing traps, uninitialized reads, header-macro sprawl, and manual `malloc`/`free` security bugs.
