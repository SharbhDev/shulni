# Post-v0.4.0 Dual-Mode Native Backend Tier 3 Evaluation (`OQ-5`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Draft
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [C23 Backend Design](./c23-backend.md) | [Asset-Gen RFC](./rfc-sn-asset-gen.md) | [Architecture](./shulni.md) | [Language Spec](../specs/sn.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Overview

This document specifies the post-`v0.4.0` **`OQ-5` `Backend Tier 3`** evaluation RFC for **Shulni (`sn` / `.sn`)**. It implements **Track 3** (`C1` and `C4`) from [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) and honors [ADR-0004](../adr/0004-wasm-backend.md). Work starts strictly after gate `G8` (`SN-DEF-008`, self-hosting parity) closes.

`Backend Tier 3` is an opt-in fast dev and agent host native emitter. It lives as a canonical `.sn` module inside `compiler/srx-sn/` and stays outside `bootstrap/stage0/stage0_min.c`. No Rust oracle code returns after [ADR-0009](../adr/0009-oracle-retirement.md) retires `crates/srx-sn/`.

`v1` pilots **`aarch64`** host objects (`Mach-O` and `ELF`) using one unified relocatable object (`pkg.o`) plus one OS linker call. `x86-64` (`ELF` and `PE/COFF`) follows only after `aarch64` passes parity and speedup gates. Microcontroller targets (`Thumb-2` and `RV32IMAC`) stay permanently on `Backend Tier 1`.

`Backend Tier 1` (strict ISO `C11 ∩ C23 ∩ C++23` polyglot per [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md)) remains permanent. Release builds, `G9` sanitizers, `RP2350` builds (`G5`, `G17.4`), and `G8` 3-CC Diverse Double-Compiling (`DDC`) continue on `Backend Tier 1`.

## The Problem

Multi-TU C++ speedups reported by `FTLC` do not transfer directly to Shulni. Shulni already merges each package into one module (`LoadedPackage.merged_module`) and runs `Tier 0` checks in process (`G1`, `p99 <= 100 ms`). Still, every native edit-compile-run loop under `Backend Tier 1` spawns an external C compiler (`clang -O0`, `gcc`, or `cl.exe`).

Three constraints block a naive closed-world native emitter:

1. **Mandatory external archives (`SN-P02`, `G17.3`):** Shulni keeps cryptographic routines inside external `-fno-lto` `.a` archives so optimizing codegen cannot remove `zeroize`. A zero-archive compiler breaks Rank 1 secrecy guarantees.
2. **Coarse Rust FFI seams (`SN-P10`, `G16`):** Packages link `FoundationBridge` crates and shrunk-in-place `crates/sn-sys` / `crates/sn-bridge` leaves. Dropping relocatable linking cuts off these seams.
3. **Host OS and multi-ISA soundness risk (`SN-P05`):** Shipping four ISAs (`ARM64`, `x86-64`, `Thumb-2`, `RV32IMAC`) at once doubles register-allocation and ABI surface. On Apple Silicon `aarch64`, `macOS` kills unsigned `Mach-O` executables (`SIGKILL`) unless `LC_CODE_SIGNATURE` ad-hoc hashes and `dyld` fixups exist.

`Backend Tier 3` needs a narrow, evidence-gated design that speeds up host agent loops without risking secrecy, FFI seams, or `SN-P05` soundness.

## Glossary and Protected Baseline

* **Backend Tiers:**
  * `Backend Tier 1` (`sn-emit-core`): Permanent ISO `C11 ∩ C23 ∩ C++23` emitter ([c23-backend.md](./c23-backend.md), [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md)).
  * `Backend Tier 2` (`sn-emit-wasm`): Freestanding `wasm32` / `WASI 0.3` emitter (`G10`).
  * `Backend Tier 3` (`OQ-5`): Optional post-`v0.4.0` host native emitter specified in this RFC.
* **Bootstrap Stages (`G8`):** `Stage 0` (`bootstrap/stage0/stage0_min.c` seed), `Stage 1` (Rust `crates/srx-sn`), `Stage 2a` / `Stage 2b` (self-hosted compiler generations). Keep `Stage` strictly separate from `Backend Tier`.
* **Key Terms:**
  * `OQ-5`: Open Question 5 deferring native emitter evaluation until `G8` closes ([ADR-0004](../adr/0004-wasm-backend.md)).
  * `DDC`: Diverse Double-Compiling (`GCC`, `Clang`, and `MSVC` checking bootstrap determinism).
  * `pkg.o`: Single whole-package relocatable object file emitted in one compiler pass.
  * `AAPCS64`: Arm `64`-bit Procedure Call Standard for `aarch64` calls and stack frames.
  * `Mach-O` / `ELF` / `PE/COFF`: Relocatable object formats for `macOS`, `Linux`, and `Windows`.
  * `FoundationBridge`: Coarse handle-batched Rust FFI seam (`G16`, `SRX_ABI_VERSION 1u`).
  * `@crypto_leaf` / `Secret<T>` / `SN-INV-01`: Constant-time crypto marker and affine opaque secret rules excluding crypto code from `Backend Tier 3`.
  * `SN-P02` / `SN-P05` / `SN-P10`: Principles for crypto isolation, soundness, and FFI seam boundaries.
  * `SN-DEF-007` / `SN-DEF-008`: Active deferred hardware/LLM runs and full `G8` self-hosting work ([DEFERRED.md](../DEFERRED.md)).
* **Gates:** `G0` (runtime overhead `<= 10%` ARM64), `G1` (`Tier 0` `10k LOC` check `p99 <= 100 ms`), `G5` (`RP2350` `<= 256 KiB` SRAM), `G8` (3-OS bootstrap parity), `G9` (strict ISO C + sanitizers), `G10` (`10,000`-program differential fuzz parity), `G15` (`<= 2,000`-token `stdlib-index`), `G16` (`FoundationBridge` ABI + `catch_unwind`), `G17.3` (`-fno-lto` crypto archive isolation), `G17.4` (`RP2350` `<= 64 KiB` Flash vault).
* **Frozen Counts:** [.srx/gates.yaml](../.srx/gates.yaml) keeps `18` primary + `7` PQC gates. [.srx/c11-toolchains.yaml](../.srx/c11-toolchains.yaml) keeps `6` toolchains. `bench/llm/tasks.yaml` keeps `30` `G2` tasks. `dossiers/` keeps `24` peer languages. `SRX_ABI_VERSION` stays `1u`.

## Goals

1. Keep `Backend Tier 3` strictly inside canonical `.sn` `compiler/srx-sn/`, excluded from `bootstrap/stage0/stage0_min.c`, and post-`G8`.
2. Ship an opt-in `aarch64` pilot (`Mach-O` and `ELF`) emitting one relocatable `pkg.o` plus one OS linker call.
3. Preserve external `-fno-lto` PQC `.a` archives (`SN-P02`, `G17.3`) and `FoundationBridge` FFI seams (`SN-P10`, `G16`).
4. Meet `>= 2.0x` warm compile-run speedup over `Backend Tier 1` + `clang -std=c11 -O0` on a `10k LOC` non-crypto host package.
5. Pass `10,000`-program differential stdout, exit-code, and trap parity against `Backend Tier 1` (`clang + UBSan`, `G10`-class bar).
6. Keep `Backend Tier 1` permanent for release builds, `G9` sanitizers, `RP2350` (`G5`/`G17.4`), and `G8` 3-CC DDC.
7. Keep `LLGUIDANCE_EBNF`, `.sn` grammar, `stdlib-index` (`<= 2,000` tokens, `G15`), and all frozen manifest counts unchanged.

**Explicit `OQ-5` Kill / No-Go Criteria:** Reject or archive `Backend Tier 3` if any condition holds:

* Warm `10k LOC` compile-run speedup over `clang -std=c11 -O0` stays below `2.0x`.
* Differential testing fails `10,000`-program parity against `Backend Tier 1` (`clang + UBSan`).
* Multi-ISA maintenance harms `SN-P05` soundness or delays `SN-DEF-007` or `SN-DEF-008`.

## Non-Goals

* Writing `Backend Tier 3` codegen before `v0.4.0` `G8` (`SN-DEF-008`) closes.
* Adding Rust native codegen inside retiring `crates/srx-sn/` or creating a new Rust oracle crate.
* Adding `Backend Tier 3` code to `bootstrap/stage0/stage0_min.c`.
* Native emitters for bare-metal MCUs (`Thumb-2` and `RV32IMAC`); MCUs stay permanently on `Backend Tier 1`.
* Replacing `Backend Tier 1` for `--release`, `G9` sanitizers (`UBSan`/`ASan`/`MSan`/`TSan`), or `G8` 3-CC DDC.
* Lowering `@crypto_leaf`, `Secret<T>`, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` code through `Backend Tier 3`.
* Shipping a custom `.a` static linker or direct unsigned `Mach-O` executable emitter in `v1`.
* Adding compiler plugins (`SN-AF-004`), LLVM dependencies, or `FTLC` toolchain coupling.

## Open Questions

All three architectural questions for `OQ-5` have settled resolutions for `v1`:

* **Q1 — Where does `Backend Tier 3` live after `ADR-0009` retires `crates/srx-sn/`?**
  * *Resolution:* Canonical `.sn` module inside `compiler/srx-sn/`, excluded from `bootstrap/stage0/stage0_min.c`, with zero Rust oracle resurrection.
* **Q2 — Which target ISA slice ships first?**
  * *Resolution:* Host-only `aarch64` pilot (`Mach-O` and `ELF`) first, then `x86-64` (`ELF` and `PE/COFF`). Keep MCU targets (`Thumb-2` and `RV32IMAC`) permanently on `Backend Tier 1`.
* **Q3 — Which object and linker strategy (`C1`) ships in `v1`?**
  * *Resolution:* Unified single whole-package `pkg.o` plus one OS linker call (`ld`, `lld`, or `link.exe`). Gate any direct zero-`extern` executable emitter on receipts showing linker overhead `>= 25%` of dev-loop time.

## Critical User Journeys (CUJs)

### CUJ 1: Fast Opt-In `aarch64` Dev-Loop Build (`pkg.o` Thin Link)

* **Given**: A pure `.sn` `10k LOC` non-crypto host package runs on `aarch64` (`macOS` or `Linux`) after `G8` closes.
* **When**: The author invokes the opt-in dev profile targeting `Backend Tier 3`.
* **Then**: `compiler/srx-sn/` emits one `pkg.o` and runs one OS linker call. Warm compile-run latency beats `clang -std=c11 -O0` by `>= 2.0x`. Runtime stdout and exit code match `Backend Tier 1`.

### CUJ 2: Single-Object Thin Link With `-fno-lto` PQC `.a` and `FoundationBridge`

* **Given**: A host package calls `extern fn` routines in a prebuilt `-fno-lto` PQC `.a` archive and a `FoundationBridge` Rust leaf.
* **When**: The author builds the non-crypto `.sn` package with `Backend Tier 3` (`pkg.o`).
* **Then**: `pkg.o` emits external symbol relocations matching `SRX_ABI_VERSION 1u`. One OS linker call joins `pkg.o`, the `.a` archive, and the Rust leaf with zero inlining across crypto boundaries (`G17.3`, `G16`).

### CUJ 3: `10,000`-Program Differential Parity Gate

* **Given**: CI runs the differential fuzz suite on `aarch64` (`macOS` and `Linux`) using `Backend Tier 1` (`clang + UBSan`) as the oracle.
* **When**: The suite compiles and runs `10,000` deterministic generated programs covering scalars, structs, enums, loops, bounds traps, and integer overflow.
* **Then**: `Backend Tier 3` matches `Backend Tier 1` on exit code, trap category, and stdout `SHA-256` across all `10,000` programs (`G10`-class parity).

### CUJ 4: Profile-Split Safety and Fail-Closed Routing

* **Given**: A package uses `--release`, `--sanitizers`, `--profile mcu-static-vault`, `Thumb-2`, `RV32IMAC`, or `@crypto_leaf` code.
* **When**: The author explicitly requests `Backend Tier 3`.
* **Then**: The compiler rejects the request with an explicit diagnostic and names `Backend Tier 1` as the required backend. `bootstrap/stage0/stage0_min.c` remains unchanged.

## Technical Plan (Architecture)

### 1. Profile-Split Backend Ladder and Whole-Package `pkg.o` Flow (`C1` and `C4`)

`Backend Tier 3` adds an opt-in fast dev lane beside permanent `Backend Tier 1` and `Backend Tier 2`. An explicit eligibility guard routes every build before code emission.

```mermaid
flowchart LR
    SN["sn.toml + src/*.sn"] --> FE["compiler/srx-sn (Tier 0 Check + Typed SSA IR)"]
    FE --> G["Eligibility Guard (dev + host + non-crypto)"]
    G -->|"release / G9 / MCU / crypto"| T1["Backend Tier 1 (ISO C11/C23/C++23)"]
    G -->|"wasm32"| T2["Backend Tier 2 (wasm32 / WASI 0.3)"]
    G -->|"opt-in dev host"| T3["Backend Tier 3 (native_*.sn -> pkg.o)"]
    T3 --> LD["OS Linker (ld / lld / link.exe)"]
    EXT["-fno-lto PQC .a + FoundationBridge"] --> LD
    LD --> BIN["Host Dev Binary"]
```

### 2. Eligibility Guard and Stage 0 Exclusion (`stage0_entry.sn`)

`compiler/srx-sn/src/stage0_entry.sn` defines which compiler subsystems enter `bootstrap/stage0/stage0_min.c`. Add `SubNativeTier3` to `Stage0Subsystem` and return `false` from `stage0_includes_subsystem(SubNativeTier3)`. This keeps `stage0_min.c` small and free of native instruction encoding.

The eligibility guard fails closed (exit `1`, naming `Backend Tier 1`) whenever any condition applies:

* `--release` or `--sanitizers` flags appear.
* Target profile is `mcu-static-vault`, `Thumb-2`, or `RV32IMAC`.
* Any module contains `@crypto_leaf`, `Secret<T>`, `subtle`, or `zeroize` tokens (mirroring `scan_fn_for_crypto_token` and `scan_name_for_crypto_token`).

### 3. Whole-Package `aarch64` Pilot (`Mach-O` + `ELF64`) and `x86-64` Extension

Native emission runs inside `compiler/srx-sn/src/native_*.sn` with zero LLVM and zero Rust oracle code. It uses fixed-capacity buffers and zero recursion, matching `sn-base` rules.

* **`v1` (`aarch64` pilot):** Emits deterministic `AAPCS64` machine code with `16`-byte stack alignment. Emits explicit bounds, overflow, and divide-by-zero traps matching `TrapSink::Inline` (`brk #1`) and `TrapSink::Platform` (`sn_platform_trap`). Writes relocatable `Mach-O` (`macOS` `arm64`: `ARM64_RELOC_BRANCH26`, `ARM64_RELOC_PAGE21`, `ARM64_RELOC_PAGEOFF12`) and `ELF64` (`Linux` `aarch64`: `R_AARCH64_CALL26`, `R_AARCH64_ADR_PREL_PG_HI21`, `R_AARCH64_ADD_ABS_LO12_NC`).
* **`v2` (`x86-64` follow-on):** Starts only after `aarch64` passes parity and `>= 2.0x` speedup. Emits `System V AMD64` (`ELF64`) and `Win64` (`PE/COFF`, `32`-byte shadow space, `16`-byte stack alignment).
* **MCU targets:** `Thumb-2` and `RV32IMAC` stay permanently on `Backend Tier 1`.

### 4. Unified `pkg.o` Thin Link, `SRX_ABI_VERSION 1u`, and Crypto Isolation

`Backend Tier 3` emits one deterministic relocatable object (`pkg.o`) per package:

* Sets timestamps to `0`, sorts symbols lexicographically, and fixes section alignment and offsets.
* Places static constants in `.rodata` with direct PC-relative loads (no stack array copying).
* Emits external symbol relocations matching `SRX_ABI_VERSION 1u` and `abi/*.h` C-ABI rules.

One OS linker call (`cc`, `ld`, `lld`, or `link.exe`) joins `pkg.o` with `-fno-lto` PQC `.a` archives and `FoundationBridge` leaves. Linker path checks reject control, bidi, and symlink inputs. On Apple Silicon `macOS`, the system linker adds `LC_CODE_SIGNATURE` ad-hoc signatures and `dyld` chained fixups automatically.

### 5. Deterministic Trap Semantics and `10,000`-Program Differential Parity

`Backend Tier 3` mirrors `Backend Tier 1` trap categories (`SnFaultKind`: bounds, signed overflow, divide-by-zero, contract failure, `unreachable`) and exit codes.

CI runs `10,000` seeded differential programs on `aarch64` (`macOS` and `Linux`). Every program compares `Backend Tier 3` against `Backend Tier 1` (`clang -std=c11 -fsanitize=undefined`) on stdout `SHA-256`, exit code, and trap category. Any single mismatch blocks promotion.

### 6. Phase 0 Benchmark Gate and Phase 2 Direct-Executable Gate

* **Phase 0 (Pre-Codegen Measurement):** Measure `Backend Tier 1` + `clang -std=c11 -O0` warm compile-run latency (`T_c11_o0`) and OS linker floor (`T_link`) on `10k LOC` `aarch64` `macOS` and `Linux` via `cargo xtask bench c11-devloop`. If `T_c11_o0 <= 120 ms` or `T_link >= 0.5 * T_c11_o0`, `pkg.o` cannot hit `>= 2.0x`, so `OQ-5` halts at No-Go.
* **Phase 2 Direct-Executable Gate (`C1` Fast-Path):** Starts only if `v1` `pkg.o` passes `10,000`-program parity AND measured `T_link >= 25%` of dev-loop time on pure zero-`extern` packages. Pilots a static Linux `ELF64` executable first; `macOS` `Mach-O` stays on `pkg.o` plus `ld` unless ad-hoc `LC_CODE_SIGNATURE` signing beats `ld`.

## Risks and Mitigations

| Risk | Impact | Likelihood | Mitigation |
| :--- | :--- | :--- | :--- |
| `SN-P05` instruction-encoding, register, or ABI bug in `.sn` backend. | High | Medium | Require `10,000`-program differential oracle against `clang + UBSan` plus `G16` ABI layout tests. |
| OS linker latency erodes speedup below `2.0x`. | High | Medium | Measure `T_link` in Phase 0 before writing codegen; gate Phase 2 direct executable on `T_link >= 25%`. |
| Apple Silicon `macOS` kills unsigned `Mach-O` binaries (`SIGKILL`). | High | Low | Delegate final executable linking and ad-hoc signing to OS `ld` in `v1`. |
| Crypto boundary bypass (`SN-INV-01`, `G17.3`). | High | Low | Fail-closed eligibility guard rejects `@crypto_leaf`, `Secret<T>`, `subtle`, and `zeroize` tokens before lowering. |
| `stage0_min.c` seed bloat (`ADR-0009`). | High | Low | Return `false` for `SubNativeTier3` in `stage0_entry.sn`; verify zero `stage0_min.c` diff in CI. |
| Multi-ISA maintenance drag harms `SN-P05`. | Medium | Medium | Gate `x86-64` on `aarch64` parity and speedup; keep MCU permanently on `Backend Tier 1`. |
| Non-deterministic `pkg.o` timestamps or symbol order. | Medium | Low | Zero headers, sort symbols lexicographically, and assert byte-identical repeat `pkg.o` emission. |

## Alternatives Considered

### Alternative A: Embed `LLVM`, `Cranelift`, or `QBE` as a Native Backend Dependency

* **Pros:** Reuses mature register allocation, instruction selection, and multi-ISA object emission.
* **Cons:** Violates pure-`.sn` post-`G8` self-hosting inside `compiler/srx-sn/`. Adds large external C++ or Rust dependencies and expands the `ADR-0006` offline audit surface. `LLVM` compile latency also undermines the fast dev-loop goal.
* **Reason for Rejection:** Breaks self-hosting simplicity, auditability, and zero-external-dependency compiler posture.

### Alternative B: Build `Backend Tier 3` in Rust (`crates/srx-sn/` or `crates/sn-emit-native`)

* **Pros:** Faster initial prototyping using Rust tooling and existing `crates/srx-sn/` data structures.
* **Cons:** Putting code inside `crates/srx-sn/` resurrects a crate scheduled for deletion under [ADR-0009](../adr/0009-oracle-retirement.md). A standalone `crates/sn-emit-native` crate introduces a permanent serialized IR contract and keeps a Rust compiler binary alive post-`G8`.
* **Reason for Rejection:** Conflicts with `ADR-0009` oracle retirement. Canonical `.sn` inside `compiler/srx-sn/` keeps one compiler language.

### Alternative C: Ship All Four ISAs (`ARM64`, `x86-64`, `Thumb-2`, `RV32IMAC`) in `v1`

* **Pros:** Covers host and bare-metal microcontroller targets under one backend release.
* **Cons:** Quadruples instruction encoding, calling-convention, and relocation defect surface (`SN-P05`) before proving `Tier 3` beats `clang -O0`. Bare-metal MCUs rely on `GCC` and `Clang` `-fstack-usage` and Flash size optimizations (`G5`, `G17.4`).
* **Reason for Rejection:** Excessive soundness risk prior to empirical validation. `aarch64` ships first, `x86-64` follows, and MCUs stay on `Backend Tier 1`.

### Alternative D: Direct Unsigned Executables in `v1` or an Embedded Static `.a` Linker

* **Pros:** Eliminates OS linker startup overhead on pure zero-`extern` packages immediately.
* **Cons:** Requires emitting `Mach-O` `LC_CODE_SIGNATURE` ad-hoc hashes, `dyld` chained fixups, `ELF` `PT_LOAD`/`PT_DYNAMIC` headers, or multi-OS `.a` relocation solvers in `v1`. Apple Silicon `macOS` terminates unsigned `Mach-O` executables (`SIGKILL`).
* **Reason for Rejection:** High complexity before measuring OS linker cost. Unified `pkg.o` plus one OS linker ships first; Phase 2 gates direct Linux `ELF64` executables on `T_link >= 25%`.

### Alternative E: Replace `Backend Tier 1` With `Backend Tier 3` or `FTLC` for Release, `G9`, and `G8` DDC

* **Pros:** Eliminates maintaining two host-capable backends over time.
* **Cons:** Loses `UBSan`, `ASan`, `MSan`, and `TSan` sanitizers (`G9`), `RP2350` bare-metal toolchains (`G5`), `-fno-lto` `.a` archive isolation (`G17.3`), and 3-CC DDC trust (`G8`). `FTLC` rejects `.a`/`.o` archives and lacks sanitizers.
* **Reason for Rejection:** Compromises core safety, secrecy, and bootstrap guarantees. `Backend Tier 1` stays permanent.

## Non-Functional Requirements

* **Security & Secrecy (`SN-INV-01`, `SN-P02`, `G17.3`):** Fail-closed eligibility guard rejects `@crypto_leaf`, `Secret<T>`, `subtle`, and `zeroize` tokens before native emission. External `-fno-lto` PQC `.a` archives stay unmerged behind C-ABI relocations. Linker paths reject control, bidi, and symlink inputs.
* **Performance & Budgets (`G0`, `G1`, `G5`, `G15`):** Zero impact on `LLGUIDANCE_EBNF`, `stdlib-index` (`<= 2,000` tokens, `G15`), or `Tier 0` `check` (`G1`). `Backend Tier 3` must hit `>= 2.0x` warm compile-run speedup over `clang -std=c11 -O0` on `10k LOC` to pass `OQ-5`.
* **Determinism & Rollback:** `pkg.o` uses zero timestamps, fixed section layout, and sorted symbol tables; repeat emissions match byte-for-byte. Reverting opt-in `--backend native` restores permanent `Backend Tier 1` immediately. `SRX_ABI_VERSION` remains `1u`.

## Additional Resources

* [FTLC Architectural Lessons Brief](./rfc-ftlc-lessons.md) — Source analysis for Track 3 (`C1` and `C4`).
* [ADR-0004](../adr/0004-wasm-backend.md) — Backend naming ladder and `OQ-5` deferral rule.
* [Oracle Retirement Design](./rfc-oracle-retirement.md) — `ADR-0009` ownership of `compiler/srx-sn/` and `stage0_min.c`.
* [C23 Backend Design](./c23-backend.md) — Permanent `Backend Tier 1` polyglot contract (`ADR-0011`).

## Future Improvements

* **Phase 2 Direct Linux `ELF64` Executable:** Emit static zero-`extern` Linux executables directly if `T_link >= 25%` of dev-loop time.
* **Peephole Optimization Pass:** Narrow redundant `aarch64` stack-slot reloads if dev-loop test runtime exceeds release tolerance.
* **DWARF v5 Line Tables:** Emit line-number sections inside `pkg.o` for native host debugging once parity stabilizes.

## Detailed Implementation Plan

Implementation starts only after `G8` (`SN-DEF-008`) closes and Phase 0 confirms a Go result. All changes add zero external Cargo dependencies and leave `crates/srx-sn/`, `bootstrap/stage0/stage0_min.c`, `LLGUIDANCE_EBNF`, and frozen manifest counts (`.srx/gates.yaml`: `18 + 7`, `.srx/c11-toolchains.yaml`: `6`, `bench/llm/tasks.yaml`: `30`, `dossiers/`: `24`, `SRX_ABI_VERSION 1u`) untouched.

### Phase 0: `OQ-5` Baseline Benchmark and Go/No-Go Receipt

* **`crates/sn-xtask/src/bench_devloop.rs` (Modify):** Record warm `Backend Tier 1` + `clang -std=c11 -O0` compile-run time (`T_c11_o0`) and OS linker time (`T_link` on a pre-emitted `.o`) on `10k LOC` `aarch64` `macOS` and `Linux`.
* **`design/rfc-oq5-backend-tier3-bench.md` (Create):** Store raw `p50`/`p95`/`p99` timings, host OS, compiler versions, and `T_link / T_c11_o0` ratio.
* **Go/No-Go Gate:** Halt at No-Go if `T_c11_o0 <= 120 ms` or `T_link >= 0.5 * T_c11_o0`. Otherwise continue to Phase 1.

### Phase 1: Stage 0 Exclusion, Eligibility Guard, and `aarch64` Codegen (`.sn`)

* **`compiler/srx-sn/src/stage0_entry.sn` (Modify):** Add `SubNativeTier3` to `Stage0Subsystem`. Return `false` from `stage0_includes_subsystem(SubNativeTier3)` so `stage0_min.c` excludes native codegen.
* **`compiler/srx-sn/src/native_guard.sn` (Create):** Implement fail-closed eligibility guard. Exit `1` naming `Backend Tier 1` when `--release`, `--sanitizers`, `mcu-static-vault`, `Thumb-2`, `RV32IMAC`, `@crypto_leaf`, `Secret<T>`, `subtle`, or `zeroize` appear.
* **`compiler/srx-sn/src/native_aarch64.sn` (Create):** Implement deterministic single-pass `AAPCS64` machine-code emission from Typed SSA IR using fixed-capacity buffers and zero recursion. Enforce `16`-byte stack alignment and emit `SnFaultKind` traps (`brk #1` / `sn_platform_trap`).
* **Checkpoint 1:** Unit tests for `stage0_entry.sn`, `native_guard.sn`, and `native_aarch64.sn` pass. `bootstrap/stage0/stage0_min.c` `SHA-256` stays unchanged.

### Phase 2: Deterministic `Mach-O` + `ELF64` `pkg.o` Emitter and OS Thin Linker

* **`compiler/srx-sn/src/obj_macho.sn` (Create):** Write deterministic `Mach-O` `arm64` relocatable objects (`0` timestamps, sorted symbols, `ARM64_RELOC_BRANCH26`, `ARM64_RELOC_PAGE21`, `ARM64_RELOC_PAGEOFF12`).
* **`compiler/srx-sn/src/obj_elf64.sn` (Create):** Write deterministic `ELF64` `aarch64` relocatable objects (`R_AARCH64_CALL26`, `R_AARCH64_ADR_PREL_PG_HI21`, `R_AARCH64_ADD_ABS_LO12_NC`).
* **`compiler/srx-sn/src/native_link.sn` (Create):** Validate linker path and input paths against control, bidi, and symlink attacks. Run one OS linker call (`cc`, `ld`, `lld`, or `link.exe`) joining `pkg.o`, `-fno-lto` PQC `.a` archives, and `FoundationBridge` leaves (`SRX_ABI_VERSION 1u`).
* **`compiler/srx-sn/src/main.sn` (Modify):** Wire opt-in `--backend native` flag and export `native_*` modules without importing them from `stage0_entry.sn`.
* **Checkpoint 2:** CUJ 1, CUJ 2, and CUJ 4 pass on `aarch64` `macOS` and `Linux`. Repeat `pkg.o` emission produces identical `SHA-256` bytes.

### Phase 3: `10,000`-Program Differential Parity, `x86-64`, and Direct-Executable Gate

* **`tests/compiler/tests/tier3_parity.rs` (Create):** Run `10,000` seeded differential programs comparing `Backend Tier 3` against `Backend Tier 1` (`clang -std=c11 -fsanitize=undefined`) on stdout `SHA-256`, exit code, and trap category.
* **`compiler/srx-sn/src/native_x86_64.sn` and `obj_coff.sn` (Create, gated on `aarch64` pass):** Emit `System V AMD64` (`ELF64`) and `Win64` (`PE/COFF`, `32`-byte shadow space, `16`-byte alignment).
* **Optional Phase 2 Direct Executable (`compiler/srx-sn/src/exec_elf64.sn`):** Create only if `T_link >= 25%` of dev-loop time on pure zero-`extern` Linux packages.
* **Checkpoint 3:** `10,000/10,000` differential parity passes and `>= 2.0x` speedup receipt lands.

### Phase 4: Docs, ADR Promotion, and Governance Checks

* **`adr/0012-oq5-backend-tier3.md` (Create upon Go decision) and `adr/README.md` (Modify):** Record final `OQ-5` Go/No-Go verdict.
* **`design/README.md` (Modify):** Update `rfc-oq5-backend-tier3.md` status from `Draft` to `Proposed` or `Implemented`.
* **`specs/sn.md` (Modify):** Document opt-in `--backend native` CLI flag without changing `LLGUIDANCE_EBNF`.
* **`.github/workflows/ci.yml` (Modify):** Add non-blocking `aarch64` `tier3_parity` job and `stage0_min.c` zero-diff check.

### Verification Plan

* **Phase 0 Dev-Loop Baseline:**
  * `cargo xtask bench c11-devloop`
* **Parity and Bootstrap Checks:**
  * `cargo test --manifest-path tests/compiler/Cargo.toml --test tier3_parity`
  * `git diff --exit-code bootstrap/stage0/stage0_min.c`
  * `cargo test --release --manifest-path tests/compiler/Cargo.toml --test gates_conformance g1_ten_thousand_loc_check_runs_without_smt -- --test-threads=1`
* **Governance and Doc Checks:**
  * `cargo xtask docs check && cargo xtask plan check && cargo xtask agents check && cargo xtask gates check && cargo xtask site check`
  * Confirm `stdlib-index <= 2,000` tokens (`G15`) via `tests/compiler`.

---

*Drafted with EGM*
