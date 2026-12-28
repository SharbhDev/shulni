# Blood (`anomalyco/blood`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [anomalyco/blood](https://github.com/anomalyco/blood)
* **License:** `MIT`
* **Shulni Verdict:** **`Interop`** / **`Supersede`** (bounded `G0` wave study)
* **Verified Snapshot:** `anomalyco/blood` | `4,542` stars | pushed `2026-12-23` | verified `2026-12-24`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Self-hosting compiler (`compiler/`) targeting `LLVM` native and `wasm32`, offline `blood guide` cards, and pure-Blood CLI utilities (`bgrep`, `bfd`, `bdu`, `bjq`, `bawk`). |
| **TUI / Desktop GUI** | None | Compiler and CLI stdout only. |
| **IDE** | Partial | Emerging LSP plus bundled `skills/blood/SKILL.md` agent guide. |
| **Web** | Partial | Emits `wasm32` modules (`wasm-ld`); no hosted web IDE. |
| **Mobile / Tablet / TV** | None | No mobile or TV client. |

## Core Concepts and Technical Mechanisms

* Zero-`unsafe`, zero-GC self-hosting language using value semantics, lexical ownership without `'a` lifetime annotations, linear types, zero-RC layouts (`buf<T>`, 23-byte inline `str`), and `Arena` capabilities.
* Declares statically resolved typed effects/capabilities (`needs { ... }`) and errors (`fails { ... }`), structured concurrency (`Tasks` lexical scopes), refinement types, and compile-time `@derive` codegen.
* Stores program items in an incremental, definition-addressed store for millisecond checks and selective test reruns; compiles via `LLVM` (`-O3`, `--lto=thin`, requiring `Clang 16+` on Linux or Xcode CLT on macOS) and `wasm32`.
* `anomalyco/blood` does not use blanket generational references or multiple dispatch; those belong to the separate `jkindrix/blood` project.

```mermaid
flowchart LR
    Src["Blood Source (.blood)"] --> Store["Definition-Addressed Store"]
    Store --> Check["Ownership, Effect, and Refinement Check"]
    Check --> LLVM["LLVM Native (-O3 / ThinLTO)"]
    Check --> WASM["wasm32 Guest (wasm-ld)"]
```

## Release Evolution & Empirical Metrics

* Active `MIT` repo (`4,542` stars), self-hosting `compiler/`, and pure-Blood zero-`unsafe` CLI replacements (`bgrep`, `bfd`, `bdu`, `bjq`, `bawk`), informing Shulni's `G0` spike (`probes/blood/main.sn`).
* **Head-to-head `G0` (`100,000` rounds, Apple M5 Max):** Shulni C11 `-O2` matches C11 `switch` at `189,000 ns` (`+0.00%`, checksum `0x22940573bdb2c518`). Pinned Blood `-O3` (`5b223545`) runs at `152,607 ns` median with `0` allocs ([RESULTS.md](../../bench/blood/RESULTS.md)).
* **Bare-metal `RP2350` `G5` SRAM:** Shulni uses `36,904 / 262,144 B` (`14.1%`) under `arm-none-eabi-gcc 16.2.0` with zero heap symbols. Blood does not target `RP2350`.
* **Symmetric `G2` (`qwen2.5-coder:7b` and `14b`, real compiler checks):** Shulni beats pinned `blood check` by `+13.34 pp` (`7B`) and `+11.11 pp` (`14B`) on `pass@1`. Under GBNF v5, `7B` Shulni leads overall at `53.33%` `pass@repair` (Run 9), and `14B` stateful repair beats `constrained_rust` (`52.22%` vs `51.11%`) with `80.00%` `pqc_opacity` (Run 10; [G2_RESULTS.md](../../bench/blood/G2_RESULTS.md)).

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Self-hosting compiler CLI with `package.blood`, `workspace.blood`, and a local definition-addressed store targeting `LLVM` native and `wasm32`.
* **Agent Ergonomics:** Offline `blood guide` reference cards, bundled `skills/blood/SKILL.md`, and millisecond incremental check/test loops.
* **Interop Contract:** `wasm32` guest compatibility; native builds require `LLVM`/`Clang` host toolchains.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `MIT` license; zero `unsafe` self-hosting compiler; lexical ownership without `'a`; static `needs`/`fails` services; refinement types; `@derive`; definition-addressed incremental store; shipped CLI tools (`bgrep`, `bfd`, `bdu`, `bjq`, `bawk`). |
| **Weaknesses** | Heavy `LLVM`/`Clang` host toolchain dependency; no bare-metal `RP2350` no-MMU target; no first-class generational handle stratum for cyclic GUI/editor graphs; `@derive` codegen expands hidden tokens. |
| **Opportunities** | `wasm32` guest interop inside `srx-wasm`; offline `guide` and incremental definition-hashing lessons for `srx-oracle.db` and `srx-sn`. |
| **Threats** | Pre-`1.0` ABI/syntax churn and lack of constrained MCU or PQC security guarantees. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Rapidly evolving self-host bootstrap lacks `G8`/`G17` deterministic supply-chain hardening. |
| **Repudiation / Disclosure** | No affine `Secret<T>` opacity (`SN-INV-01`) or external `-fno-lto` cryptographic seam. |
| **DoS / EoP** | Safe `wasm32` guest code still needs `wasmtime` `fuel` and linear-memory caps. |

### Competitive Positioning and TCO
* `LLVM` increases build footprint and host toolchain weight compared to Shulni's `Backend Tier 1` strict ISO C11 emitter, though Blood already ships fast native CLI tools today.

### Jobs-to-be-Done, Personas, and Switching Costs
* Appeals to systems and CLI developers seeking Rust-class speed without `'a` lifetimes or `unsafe`, plus fast agent feedback loops. High switching cost for bare-metal MCU and C-ABI embedded teams.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| `LLVM` backend blocks `RP2350` bare-metal target | 8 | 6 | 48 | Shulni lowers `Backend Tier 1` to strict ISO C11 (`sn-emit-core`). |
| `@derive` codegen hides effect and allocation cost from `7B`–`14B` models | 6 | 6 | 36 | Shulni bans macros and keeps canonical plain-text `.sn` explicit. |
| Cyclic GUI/editor graphs lack a dedicated generational handle stratum | 6 | 5 | 30 | Shulni provides Stratum 3 `Handle<T>` (`SlabPool`) with `Draining` quarantine (`G12`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Zero-`unsafe` CLI drop-in replacements (`bgrep`, `bfd`, `bdu`, `bjq`, `bawk`), `blood guide` cards, and `SKILL.md` for AI coding agents.
* **Distribution and Governance:** Permissive `MIT` GitHub repository (`anomalyco/blood`) backed by Anomaly with rapid community iteration.
* **Shulni Lesson:** Adopt compact offline agent guides, `SKILL.md`, and definition-level incremental caching; keep `Backend Tier 1` free of `LLVM`.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Combines `MIT` licensing, zero `unsafe`, a self-hosting compiler, lexical ownership without `'a`, static `needs`/`fails` services, refinement types, a definition-addressed store, and real CLI tools (`bgrep`, `bfd`, `bdu`, `bjq`, `bawk`).
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni keeps canonical plain-text `.sn` in Git (with hash-free sidecar `edit-CAS` `@fn:k` for local `7B`–`14B` models), adds Stratum 3 `Handle<T>` (`SlabPool`) for cyclic GUI/editor graphs, drops `LLVM` from `Backend Tier 1` in favor of strict ISO C11, and enforces `RP2350` `<= 256 KiB` SRAM plus `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Mandatory `LLVM` build weight on `Backend Tier 1`, hidden `@derive` code generation, unbounded recursive effects on MCUs, and absence of compiler-enforced cryptographic secret opacity.
