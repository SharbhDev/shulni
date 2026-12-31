# Vx (`vx-lang/Vx`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [vx-lang/Vx](https://github.com/vx-lang/Vx) | [vxlang.org](https://vxlang.org/)
* **License:** `Apache-2.0 WITH LLVM-exception` (cite the `LICENSE` file; GitHub SPDX is `NOASSERTION`)
* **Shulni Verdict:** **`Supersede`** (MCU, SBC, and ADE authoring)
* **Verified Snapshot:** `vx-lang/Vx` | `v0.0.7` | `362` stars | pushed `2026-12-31` | verified `2026-12-31`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | `vxc` compiles, runs, and emits objects, MLIR, and executables. |
| **TUI / Desktop GUI** | None | CLI compiler and tools only. |
| **IDE** | Partial | `vx-analyzer` LSP, VS Code extension, and Emacs mode. |
| **Web** | None | `fleet/host-wasm32-simd128.vx` is a `--host` machine model. Release artifacts target macOS arm64 and Linux x86-64. |
| **Mobile / Tablet / TV** | None | No mobile or TV client. |

## Core Concepts and Technical Mechanisms

* Types carry residency (`Memory::CPU_DRAM`, `Memory::GPU_HBM`, `Memory::NPU_HBM`) and topology (`Topology::GPU[0]`, `Topology::NPU[0]`).
* Explicit `transfer()` moves values across declared bus edges. Missing transfers fail with coded diagnostics (`E6003`, `E6002`).
* Capacity admission (`E6009`, `E6010`) checks a working set against a declared machine file before codegen.
* `v0.0.7` proves contracts with a solver written in Vx. `z3` is optional (`VX_SOLVER=z3`). README and paper texts still describe Z3 as required.
* Host `extern fn` export exists on x86-64 and AArch64, including struct passing. `ROADMAP.md` still marks C ABI export open.
* Backends lower through MLIR to host CPU, NVIDIA PTX, Apple Metal, Apple Neural Engine, and a remote worker.
* [`fleet/cortex-m7.vx`](https://github.com/vx-lang/Vx/blob/main/fleet/cortex-m7.vx) models STM32H743 (`512 KiB` AXI SRAM, `128 KiB` DTCM). Vx emits no code for `arch: thumbv7em`.
* Issue [#4305](https://github.com/vx-lang/Vx/issues/4305) lists riscv32 and microcontrollers as out of scope. The live `fleet/` listing holds `18` `.vx` files. README still says `16`.

```mermaid
flowchart LR
    Src["Vx source plus fleet machine file"] --> Place["Placement, visibility, and capacity check"]
    Place --> MLIR["MLIR vx dialect"]
    MLIR --> CPU["Host CPU LLVM"]
    MLIR --> GPU["NVIDIA, Metal, or ANE"]
    Place --> MCU["Cortex-M7 model with no codegen"]
```

## Release Evolution & Empirical Metrics

* Latest release [`v0.0.7`](https://github.com/vx-lang/Vx/releases/tag/v0.0.7) published `2026-12-11`. Live API snapshot on `2026-12-31`: `362` stars, `51` forks, `960` open issues, pushed `2026-12-31`. README now claims `v0.0.8`. The newest GitHub tag remains `v0.0.7`.
* Paper [https://arxiv.org/abs/2611.32217](https://arxiv.org/abs/2611.32217) (`v1`, `2026-11-24`) lags `v0.0.7`. Do not treat the paper as tag evidence.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Source builds need LLVM 22, CMake, Ninja, and optional `z3`. Release install uses `curl` from [vxlang.org](https://vxlang.org/). Package manager work stays open ([#1275](https://github.com/vx-lang/Vx/issues/1275)).
* **Agent Ergonomics:** Coded diagnostics name the missing transfer and the capacity miss. `--diagnostics-json` records admission and routing cost.
* **Interop Contract:** Host C ABI export is not a Shulni `FoundationBridge` seam. Shulni keeps coarse `SRX_ABI_VERSION` headers, ISO C11 `Backend Tier 1`, and no MLIR, CUDA, or Metal on the misery floor.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Placement types, explicit `transfer()`, capacity admission, coded diagnostics, and a permissive `LICENSE` file. |
| **Weaknesses** | MLIR/LLVM 22 host stack; GPU and NPU runtimes; no MCU backend; README claims `v0.0.8` with no matching tag; ROADMAP and paper drift from `v0.0.7`. |
| **Opportunities** | Teach fail-closed fit checks and diagnostics that name the missing seam. Keep GPU and NPU work as optional host kernels. |
| **Threats** | "One language, every chip" claims collide with Shulni `SN-P07`. Copying placement types or fleet syntax would break Rank 1–3 invariants. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | LLVM 22, CUDA, Metal, and optional `z3` widen the compiler audit surface. |
| **Repudiation / Disclosure** | Tag `v0.0.7` `packages/vx_pqc` holds field, pack, poly, and SHA3 files only. Live `main` adds ML-KEM, hybrid X25519MLKEM768, SLH-DSA, FN-DSA check, SHA-2, and SHAKE x4. ML-DSA stays open. Neither tree is `SN-INV-01` or an external `-fno-lto` archive. |
| **DoS / EoP** | GPU drivers and MLIR footprints sit outside the `512 MiB` SBC and `256 KiB` RP2350 floors. |

### Competitive Positioning and TCO
* Vx optimizes heterogeneous host, GPU, and NPU programs. Shulni targets `512 MiB` SBCs (`<= 32 MiB` idle `VmRSS`), `256 KiB` RP2350 MCUs, ADE leaves, and `Backend Tier 1` ISO C11. Vx TCO includes LLVM 22 and optional accelerator runtimes.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets kernel and heterogeneous-systems authors who need compile-time placement and capacity checks. MCU authors get a Cortex-M7 model with no object output. A switch of a Shulni MCU leaf to Vx loses `G5`, `G9`, and `SN-INV-01`.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Cortex-M7 `512 KiB` admission treated as RP2350 `G5` | 9 | 6 | 54 | Keep `G5` on the live post-link receipt [`bench/rp2350/SRAM_RECEIPT.md`](../../bench/rp2350/SRAM_RECEIPT.md). Map later estimates to RP2350 constants only. |
| Frontend estimate treated as a pass | 8 | 7 | 56 | `srx-sn budget` stays advisory. `within_rp2350_sram` is an estimate flag from that command. Only a measured `G5` receipt may pass. |
| MLIR or in-check solver enters `Tier 0` | 9 | 4 | 36 | Refuse MLIR, placement types, and `Tier 0` solvers (`SN-AF-012`, `G1`). |
| GPU kernels land on the misery floor | 9 | 5 | 45 | Keep GPU and NPU kernels host-only. Mojo already owns GPU/MLIR `Interop`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Compile-time placement and capacity checks for heterogeneous host and accelerator programs.
* **Distribution and Governance:** Public GitHub repository (`vx-lang/Vx`) under `Apache-2.0 WITH LLVM-exception`. NOTICE asks for credit. That request is not a license condition.
* **Shulni Lesson:** Live `budget` stays advisory. Post-link gate text names `G5` as the SRAM authority. A later complete estimate may reject. Keep one RP2350 floor. Do not import `fleet/*.vx` syntax. Credit the Vx Project when Shulni reuses capacity-admission ideas. Copy no Vx source (`SN-P01`).

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Vx types residency, checks capacity against a declared machine file, and names the missing transfer before codegen.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni authors MCU, SBC, and ADE programs in `.sn` and emits ISO C11 through `Backend Tier 1`. Live `budget` stays advisory. Gate `G5` stays `harness_ready` until evidence review closes. GPU and NPU kernels stay host-only. Mojo owns GPU/MLIR `Interop`.
3. **Structural weaknesses Shulni refuses to inherit:** Placement types, MLIR, GPU loops, autodiff, macros, region borrows, in-check solvers, and any claim that Cortex-M7 admission or `within_rp2350_sram` is `G5`.
