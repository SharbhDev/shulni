# Fire (`justrach/firelang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [justrach/firelang](https://github.com/justrach/firelang)
* **License:** `MIT`
* **Shulni Verdict:** **`Supersede`** (optional `WASM` `Interop`)
* **Verified Snapshot:** `justrach/firelang` | `v0.0.3.12` | `116` stars | pushed `2026-12-23` | verified `2026-12-23`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Self-hosted `fire` / `firec` / `firelang` CLI (`init`, `fmt`, `lint`, `rules`, `check`, `verify`, `test`, `run`, `build`, `port`, `pkg`, `add` with `SHA-256` digest check) and five standalone checked utilities. |
| **TUI / Desktop GUI** | Partial | Terminal coding agent `firecode` (`harness/agent.fire`) with offline demo and `ACP v2` (`firecode acp`); no desktop GUI framework. |
| **IDE** | Partial | Early editor extension (`editor/`) plus `ACP v2` editor integration and published `firelang.si/skill.md`. |
| **Web** | Full | Interactive browser playground (`firelang.si`) running `WASM` modules with JS/`.d.ts` bindings. |
| **Mobile / Tablet / TV** | None | No native mobile or TV client. |

## Core Concepts and Technical Mechanisms

* Pairs `requires`/`ensures` contracts and `theorem ... := by decide` obligations with mandatory `Z3` checking (`fire check`) and optional `Lean 4` proof replay (`fire verify` over `u64`, `bool`, and `nat`).
* Self-hosted compiler bootstraps from a `C11` seed (`bootstrap/build.sh --seed`) and emits native `ARM64`/`x86-64` binaries (macOS, Linux, Windows via system linker or `Zig 0.15.2`) and `WASM` modules with `.d.ts`/JS wrappers.
* Safe user code forbids raw pointers, unchecked frees, inline assembly, and arbitrary FFI; it uses scalar and slice primitives (`u64`, `bool`, `nat`, `Bytes`, `MutBytes`, `Words`, `MutWords`, `AtomicWords`) over minimal C shims (`runtime/os.c`, `runtime/os_win.c`, `runtime/heap.c`).
* Dual verification (`fire verify`) excludes native-only arrays, owners, maps, and trusted system code; upstream docs note that the compiler itself stays unverified.
* Supports evolutionary agent loops (`fire code lab evolve`), `fire port` transpilation from pure Rust or Zig functions, and `SHA-256` digest-locked packages (`fire pkg` / `fire add`).

```mermaid
flowchart LR
    Src["Fire Source (requires and ensures)"] --> Comp["Self-Hosted firec (C11 Seed)"]
    Comp --> Z3["Z3 Check + Optional Lean 4 Replay"]
    Comp --> Native["Native ARM64/x86-64 (System Linker / Zig)"]
    Comp --> Wasm["WASM + JS / .d.ts"]
    Comp --> Agent["Fire Code (firecode / ACP v2)"]
```

## Release Evolution & Empirical Metrics

* Experimental release `v0.0.3.12` (`116` stars, pushed `2026-12-23`) ships six OS/arch native kits, five checked Fire CLI utilities (`v0.0.3.11+`), and the `firecode` agent harness (`ACP v2`).
* Upstream reports a `64.51 ms` median single-function warm rebuild on a 32-function Mac benchmark (different scope from Shulni `10k LOC` `G1` checks).
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Self-hosted `fire`/`firec` CLI with `SHA-256` digest-locked `fire pkg` / `fire add` (Go package manager) and helper stack (`Z3`, `Zig 0.15.2`, `Python 3.9+` for lint/`fire port`, `cjson` for `firecode`, optional `Lean 4`, `Node 24` for evolution lab).
* **Agent Ergonomics:** Contract-locked optimization loops (`requires`/`ensures`), published `firelang.si/skill.md`, `firecode` terminal agent (`ACP v2`), `fire port` (pure Rust/Zig), and browser playground (`firelang.si`).
* **Interop Contract:** Emits `WASM` modules with `.d.ts`/JS wrappers, native binaries across 6 OS/arch targets (system linker or `Zig`), and checked Zig bridge exports (`fire zig-lib`).

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `MIT` license; C11-seeded self-hosted compiler; `Z3` checking and `Lean 4` replay; `SHA-256` package digests; `firecode` (`ACP v2`); `fire port`; `firelang.si/skill.md`. |
| **Weaknesses** | Small community (`116` stars); pre-`1.0` churn; unverified compiler; heavy external stack (`Z3`/`Zig`/`Python`/`Go`/`cjson`/`Lean 4`); no MCU/no-MMU floor or cyclic GUI handle stratum. |
| **Opportunities** | Well suited for tiny verified `WASM` or Zig kernel libraries and offline agent optimization labs. |
| **Threats** | Solver timeout variance; unproved OS shims (`runtime/os_win.c`); maintenance risk from a small contributor base. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Good `SHA-256` package hygiene; compiler stays unverified and trust relies on external solvers and OS shims. |
| **Repudiation / Disclosure** | No built-in `Secret<T>` opacity or external `-fno-lto` PQC archive boundary. |
| **DoS / EoP** | Unmetered `WASM` guests need host `fuel` caps; checked programs execute with full user permissions. |

### Competitive Positioning and TCO
* Low friction for verified scalar/slice kernels and JS/TS `WASM` widgets. High TCO for full GUI/ADE hosting (`Prangri`/`Sharbh`) or bare-metal MCUs due to multi-runtime toolchain weight and missing effect/handle strata.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets AI-agent researchers and developers writing small contract-proved algorithms or `WASM`/Zig leaf utilities (`bytekit`, `debounce`, `ringkit`). Cannot host `Prangri` or `Sharbh` or fit static `256 KiB` `RP2350` SRAM.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Solver spikes stall edit loops | 7 | 7 | 49 | Shulni isolates SMT strictly outside `Tier 0` (`G1`). |
| Grammar breaks pre-`1.0` | 6 | 8 | 48 | Shulni tracks freeze items in `features/freeze.md`. |
| Multi-runtime stack (`Z3`/`Zig`/`Python`/`Go`/`cjson`) breaks offline or constrained builds | 7 | 6 | 42 | Shulni keeps a zero-dependency pure-Rust compiler lowering to strict `ISO C11`. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Browser playground (`firelang.si`), `firelang.si/skill.md`, `firecode` (`ACP v2`), `fire port`, and verified `WASM`/Zig kernels.
* **Distribution and Governance:** Permissive `MIT` GitHub releases (`116` stars) with automated 6-target native builds and minimal institutional overhead.
* **Shulni Lesson:** Adopt `SHA-256` digest locking and `SKILL.md` agent packaging; reject mandatory `Z3`/`Zig`/`Python`/`Go`/`Lean 4` dependencies in core builds.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Combines `MIT` licensing, a C11-seeded self-hosted compiler, `Z3`/`Lean 4` contract verification, `SHA-256` package digests, `fire port`, `firecode` (`ACP v2`), and a live `WASM` playground.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni removes `Z3`/`Zig`/`Python`/`Go`/`Lean 4` from core builds, provides a 3-Stratum memory model (`FrameArena`, second-class borrows, `SlabPool` `Handle<T>`) and single-shot `! { ... }` effects for GUI/ADE hosting (`Prangri` + `Sharbh`), enforces `edit-CAS` `@fn:k` for local `7B`–`14B` models, and protects `RP2350` static SRAM plus `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Mandatory SMT solver latency in `Tier 0` checks, multi-runtime host toolchain sprawl, narrow scalar/kernel dual-proof scope, and absence of bare-metal MCU or compiler-enforced secret boundaries.
