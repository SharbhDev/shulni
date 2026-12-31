# Post-v0.4.0 Dual-Mode Native Backend Tier 3 Evaluation (`OQ-5`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [Review Report](./rfc-oq5-backend-tier3-review.md) | [Phase 0 Receipt](./rfc-oq5-backend-tier3-bench.md) | [ADR-0012](../adr/0012-oq5-backend-tier3.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0006](../adr/0006-airgap-proximity.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [C23 Backend Design](./c23-backend.md) | [Asset-Gen RFC](./rfc-sn-asset-gen.md) | [Architecture](./shulni.md) | [Language Spec](../specs/sn.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Overview

This RFC specifies a lean Phase 0-first **`OQ-5` `Backend Tier 3`** evaluation for **Shulni (`sn` / `.sn`)**. It covers **Track 3** (`C1` and `C4`) from [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) and follows [ADR-0004](../adr/0004-wasm-backend.md). Code work starts only after gate `G8` (`SN-DEF-008`) closes and Phase 0 reports a Go verdict.

`Backend Tier 3` is an opt-in dev and agent host native emitter. It lives as canonical `.sn` modules inside `compiler/srx-sn/`. It stays outside `bootstrap/stage0/stage0_min.c`. No Rust oracle code returns after [ADR-0009](../adr/0009-oracle-retirement.md) retires `crates/srx-sn/`.

Version `v1` pilots **`Linux aarch64` `ELF64`** only. It emits one whole-package relocatable object (`pkg.o`) and runs one host `cc` linker call. `Backend Tier 1` (ISO `C11 ∩ C23 ∩ C++23`, [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md)) stays the default backend for releases, `G9` sanitizers, MCUs, and `G8` `DDC`.

## The Problem

Multi-file C++ speedups from `FTLC` (*Faster Than Light Compiler*) do not transfer directly to Shulni. Shulni merges each package into one module (`LoadedPackage.merged_module` in `crates/srx-sn/src/pkg.rs`). It runs `Tier 0` checks in process (`G1`, `p99 <= 100 ms`).

Committed `macos-aarch64` receipts in [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) expose a sharper bottleneck (`Apple clang 21.0.0`, where `gcc` wraps Apple clang). In that table, `Compile p50` fuses compile and link without `T_emit_c11`. Column `0 ms` Compile Ceiling equals `Total p50 / Run p50`. Independent medians do not sum exactly. Runtime (`run_p50_ms`) consumes `60.5%` to `79.9%` of total `-O0` time:

| Unit (`loc = 10000`) | Lane | Compile p50 (ms) | Run p50 (ms) | Total p50 (ms) | `0 ms` Compile Ceiling |
| :--- | :--- | ---: | ---: | ---: | ---: |
| `fixture_10k` | `clang_c11_o0` | `228.525` | `313.502` | `517.951` | `1.65x` |
| `sn_base_pkg` | `clang_c11_o0` | `125.160` | `404.572` | `522.521` | `1.29x` |
| `sn_base_slice` | `clang_c11_o0` | `83.763` | `301.371` | `385.154` | `1.28x` |
| `sn_base_lease` | `clang_c11_o0` | `74.085` | `298.310` | `373.267` | `1.25x` |

Furthermore, `-O2` already beats `-O0` on total time in those same `macos-aarch64` receipts. For example, `sn_base_lease` drops from `373.267 ms` (`-O0`) to `111.350 ms` (`-O2`, `3.35x`). `sn_base_slice` drops to `122.696 ms` (`3.14x`). `fixture_10k` `clang_c23_o2` drops to `293.071 ms` (`1.77x`). Governing `Linux aarch64` Checkpoint 0 passed (`go`) in [ADR-0012](../adr/0012-oq5-backend-tier3.md) via run `52560227805` (`T_emit_c11 = 69.358 ms`, `T_cc_o0 = 518.900 ms`, `T_link_t1 = 30.286 ms`, `T_exec_first = 0.773 ms`, `headroom_ratio = 0.9497`, `link_ratio = 0.0490`). Phase 1 still waits on `G8` (`SN-DEF-008`).

Three permanent Shulni constraints also block a closed-world native emitter:

1. **External crypto archives (`SN-P02`, `G17.3`):** Cryptographic code stays in external `-fno-lto` `.a` archives so optimizers cannot erase `zeroize`.
2. **Coarse Rust FFI seams (`SN-P10`, `G16`):** Packages link `FoundationBridge` crates and shrunk Rust leaf crates (`crates/sn-sys`, `crates/sn-bridge`) across `SRX_ABI_VERSION 1u`.
3. **Host OS and ISA soundness (`SN-P05`):** Shipping multiple ISAs and object formats at once multiplies ABI and relocation defect surface.

## Glossary, Gates, and Protected Baseline

* **Backend Tiers:**
  * `Backend Tier 1` (`sn-emit-core`): Default permanent ISO `C11 ∩ C23 ∩ C++23` emitter ([c23-backend.md](./c23-backend.md)).
  * `Backend Tier 2` (`sn-emit-wasm`): Freestanding `wasm32` / `WASI 0.3` emitter (`crates/srx-sn/src/wasm.rs`, `4,975` lines).
  * `Backend Tier 3` (`OQ-5`): Optional post-`v0.4.0` host native emitter evaluated in this RFC.
* **Bootstrap Stages (`G8`):** `Stage 0` (`bootstrap/stage0/stage0_min.c`, not yet created), `Stage 1` (`crates/srx-sn`), `Stage 2a`/`2b` (self-hosted generations), and `Stage 2c_src` (regenerated C seed feeding `Stage 0`).
* **Key Terms:**
  * `FTLC`: External single-process C23/C++23 compiler evaluated in [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md).
  * `Track 3` / `C1` / `C4`: The `Backend Tier 3` track, thin-link contradiction, and profile-split contradiction in [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md).
  * `OQ-5`: Open Question 5 deferring native codegen evaluation until `G8` closes ([ADR-0004](../adr/0004-wasm-backend.md)).
  * `Tier 0`: In-process `srx-sn check` static verification lane (`G1`, `p99 <= 100 ms`).
  * `Rank 1`: Highest-priority Shulni secrecy and memory-safety invariant tier ([principles/README.md](../principles/README.md)).
  * `DDC`: Diverse Double-Compiling (`GCC`, `Clang`, and `MSVC` checking bootstrap determinism).
  * `sn.toml`: Package manifest selecting dependencies, targets, and profiles (including `mcu-static-vault`).
  * `pkg.o`: Single whole-package `ELF64` relocatable object emitted in one compiler pass.
  * `AAPCS64`: Arm 64-bit Procedure Call Standard for `aarch64` calls, arguments, and stack frames.
  * `FoundationBridge`: Coarse handle-batched Rust FFI seam (`G16`, `SRX_ABI_VERSION 1u`).
  * `HostOsSlab` / `McuStaticVault`: Restricted crypto vault types matching `mcu-static-vault` profiles (`crates/srx-sn/src/backend_common.rs:13-14`).
  * `@crypto_leaf` / `Secret<T>` / `SN-INV-01`: Constant-time marker and affine opaque secret rules. Opaque `Secret<T>` handles forward as `uint64_t` values (`specs/sn.md` §4).
  * `SN-AF-004`: Refused anti-feature forbidding procedural macros and compiler plugins ([features/freeze.md](../features/freeze.md)).
  * `LLGUIDANCE_EBNF`: Frozen constrained-decoding grammar in `crates/srx-sn/src/guide.rs`.
  * `stdlib-index`: Compact agent API index bounded at `2,000` tokens (`G15`).
  * `K-INV-12`: Secret-redaction rule scrubbing sensitive tokens from stderr via `SECRET_DIAGNOSTIC_PREFIXES` (`crates/srx-sn/src/c11.rs:153`).
  * `capability_change`: Lowercase JSONL `fix_kind` value (`specs/sn.md` §5) indicating backend or capability routing changes.
  * `unprefixed`: Symbol names emitted without a leading underscore (`_`), matching Linux `ELF64` rules.
  * `dossiers/`: Catalog of peer programming language dossiers ([dossiers/README.md](../dossiers/README.md)). Count is a coordination surface.
  * `SN-P02` / `SN-P05` / `SN-P10`: Principles for crypto isolation, soundness, and FFI seams.
  * `SN-DEF-007` / `SN-DEF-008`: Deferred hardware/LLM runs and `G8` self-hosting work ([DEFERRED.md](../DEFERRED.md)).

| Gate | Requirement Summary |
| :--- | :--- |
| `G0` | Runtime overhead `<= 10%` on `ARM64` against reference builds. |
| `G1` | `Tier 0` check on `10k LOC` runs at `p99 <= 100 ms`. |
| `G2` | `30`-task LLM code-generation benchmark (`bench/llm/tasks.yaml`). |
| `G5` | `RP2350` SRAM usage stays `<= 256 KiB`. |
| `G8` | Three-OS self-hosting parity (`Stage 2a == Stage 2b`) and 3-CC `DDC`. |
| `G9` | Strict ISO C with `UBSan`, `ASan`, `MSan`, and `TSan` sanitizers. |
| `G10` | `10,000`-sample differential parity against `Backend Tier 1`. |
| `G15` | `stdlib-index` stays `<= 2,000` tokens. |
| `G16` | `FoundationBridge` ABI layout parity and `catch_unwind` isolation. |
| `G17.3` | External `-fno-lto` PQC `.a` archive crypto isolation. |
| `G17.4` | `RP2350` Flash vault stays `<= 64 KiB`. |

* **Frozen Counts:** [.srx/gates.yaml](../.srx/gates.yaml) keeps `18 + 7` gates. [.srx/c11-toolchains.yaml](../.srx/c11-toolchains.yaml) keeps `6` toolchains. `bench/llm/tasks.yaml` keeps `30` `G2` tasks. `dossiers/` count is a coordination surface. `SRX_ABI_VERSION` stays `1u`. Dated snapshot (`2026-12-31`): live catalog holds `25` dossiers.

## Goals

1. Run a decomposed Phase 0 benchmark gate before writing any `Backend Tier 3` codegen.
2. Keep `Backend Tier 3` strictly inside canonical `.sn` `compiler/srx-sn/`, post-`G8`, and outside `bootstrap/stage0/stage0_min.c`.
3. Pilot one target only in `v1`: `Linux aarch64` `ELF64` (`pkg.o`) plus one host `cc` linker call.
4. Keep external `-fno-lto` PQC `.a` archives (`SN-P02`, `G17.3`) and `FoundationBridge` seams (`SN-P10`, `G16`).
5. Pass `10,000`-sample parity via `crates/sn-xtask/src/sn_diff.rs` against `Backend Tier 1` (`clang + UBSan`).
6. Keep `Backend Tier 1` default and permanent for releases, `G9`, `RP2350`, and `G8` `DDC`.
7. Keep `LLGUIDANCE_EBNF`, `.sn` grammar, `stdlib-index` (`<= 2,000` tokens), and frozen counts unchanged.

**Checkpoint 0 Kill / No-Go Criteria (Pre-Codegen, `Linux aarch64` `p50` paired sums):** Record No-Go in `adr/0012-oq5-backend-tier3.md` if Phase 0 shows:

* `(T_emit_c11 + T_cc_o0) <= 0.5 * (T_emit_c11 + T_cc_o0 + T_link_t1 + T_exec_first_o0)`.
* Or `Backend Tier 1` `-O2` (or split-opt `-O2` stdlib `.a` plus `-O0`/`-O1` user `.c`) already removes the dev-loop gap.

**Checkpoint 2 Kill / No-Go Criteria (Pilot Gate, `Linux aarch64` `p50` paired sums):** Archive `Backend Tier 3` if the pilot fails:

* `T_emit_t3 + T_link_t3 + T_exec_first_t3 <= 0.5 * (T_emit_c11 + T_cc_o0 + T_link_t1 + T_exec_first_o0)`.
* `T_exec_warm_t3 <= T_exec_warm_o0` (`C4` runtime bound).
* Zero mismatches in `sn_diff.rs` across `10,000` seeded samples.
* Soundness and schedule safety (`SN-P05`, `SN-DEF-007`, `SN-DEF-008`).

## Non-Goals

* Writing `Backend Tier 3` codegen before `G8` (`SN-DEF-008`) closes and Phase 0 reports Go.
* Building native codegen inside retiring `crates/srx-sn/` or a new Rust oracle crate.
* Placing `Backend Tier 3` code inside `bootstrap/stage0/stage0_min.c` or weakening `Rank 1` crypto rules.
* Shipping `macOS` `Mach-O`, `x86-64` `ELF64`, `Win64` `PE/COFF`, direct static `ELF64` (`exec_elf64.sn`), or `TrapSink::Platform` in `v1`.
* Native emitters for MCUs (`Thumb-2`, `RV32IMAC`). MCUs stay permanently on `Backend Tier 1`.
* Replacing `Backend Tier 1` for `--release`, `G9` sanitizers, or `G8` 3-CC `DDC`.
* Lowering `@crypto_leaf` bodies, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` in `Tier 3`.
* Adding incremental `.o` caches, dev `.so` hosts, custom `.a` linkers, LLVM, or plugins (`SN-AF-004`).

## Open Questions

The author resolved all three design questions for this Phase 0-first `v1` evaluation:

* **Q1 — Where does `Backend Tier 3` live after `ADR-0009` retires `crates/srx-sn/`?**
  * *Resolution:* Canonical `.sn` modules in `compiler/srx-sn/`, excluded from `STAGE0_EXPORT_ROOTS` and `stage0_min.c`, with zero Rust oracle resurrection.
* **Q2 — Which target ISA and format ship first?**
  * *Resolution:* `Linux aarch64` `ELF64` only in `v1`. `macOS` `Mach-O` (`arm64`), `x86-64` `ELF64`, and `Win64` `PE/COFF` move to `Future Improvements`.
* **Q3 — Which object and linker strategy (`C1`) ships in `v1`?**
  * *Resolution:* One unified whole-package `pkg.o` plus one host `cc` linker call (`pkg.o` before `.a` archives). Unpinned `lld`, `link.exe`, and deferred `exec_elf64.sn` stay outside `v1`.

## Critical User Journeys (CUJs)

### CUJ 1: Opt-In `Linux aarch64` Dev-Loop Build (`pkg.o` Thin Link)

* **Given**: A non-crypto `10k LOC` `.sn` package builds on `Linux aarch64` after `G8` and Phase 0 Go.
* **When**: The author passes `--backend native` in dev mode.
* **Then**: `compiler/srx-sn/` emits one `pkg.o` and invokes host `cc` once. Total `p50` edit-compile-run time beats `Backend Tier 1` `-O0` by `>= 2.0x`. Warm runtime stays `<= T_exec_warm_o0`.

### CUJ 2: External `-fno-lto` PQC `.a` and `FoundationBridge` Linking

* **Given**: A host package calls opaque `extern fn` stubs in a `-fno-lto` PQC `.a` archive and a `FoundationBridge` Rust leaf. Callers forward opaque `Secret<T>` `uint64_t` handles without `@crypto_leaf` bodies.
* **When**: The author compiles with `--backend native`.
* **Then**: `pkg.o` emits unprefixed `SRX_ABI_VERSION 1u` relocations. Host `cc` links `pkg.o` before `.a` archives so GNU `ld` resolves symbols cleanly (`G16`, `G17.3`).

### CUJ 3: `10,000`-Sample Differential Parity

* **Given**: `crates/sn-xtask/src/sn_diff.rs` runs on `ubuntu-24.04-arm` (`continue-on-error: true` until `Tier 3` stabilizes; blocking locally before promotion).
* **When**: It executes `10,000` seeded input samples per function with `DEFAULT_SEED = 0x5EED_5401` and `DEFAULT_TIMEOUT_MS = 10_000`.
* **Then**: `Backend Tier 3` matches `Backend Tier 1` (`clang + UBSan`) on return values and normalized `{ok, trapped}` status.

### CUJ 4: Fail-Closed Guard Routing

* **Given**: A build sets `--release`, `--sanitizers`, `mcu-static-vault`, `Thumb-2`, `RV32IMAC`, `@crypto_leaf` bodies, or forbidden crypto tokens.
* **When**: The author passes `--backend native`.
* **Then**: The guard exits `1` with JSONL `TIER3_INELIGIBLE` (`fix_kind: "capability_change"`) naming `Backend Tier 1`. Invalid `--backend` exits `2`. `SRX_SN_BACKEND` checks run first.

## Technical Plan (Architecture)

### 1. Profile-Split Backend Ladder (`C1` and `C4`)

`Backend Tier 1` stays the default backend. Opt-in `--backend native` enters the eligibility guard and fails closed on ineligible builds instead of falling back silently.

```mermaid
flowchart LR
    SN["sn.toml + src/*.sn"] --> FE["compiler/srx-sn (Tier 0 Check + Typed SSA IR)"]
    FE --> SEL{"CLI --backend Flag"}
    SEL -->|"default / c11"| T1["Backend Tier 1 (ISO C11/C23/C++23)"]
    SEL -->|"wasm32"| T2["Backend Tier 2 (wasm32 / WASI 0.3)"]
    SEL -->|"native"| G{"Eligibility Guard"}
    G -->|"ineligible"| ERR["Exit 1: TIER3_INELIGIBLE"]
    G -->|"dev + linux-aarch64 + eligible"| T3["Backend Tier 3 (pkg.o)"]
    T3 --> CC["Host cc Linker (pkg.o before .a)"]
    EXT["-fno-lto PQC .a + FoundationBridge"] --> CC
    CC --> BIN["Linux aarch64 Dev Binary"]
```

### 2. Current Readiness and Stage 0 Exclusion (`ADR-0009`)

Today `compiler/srx-sn/src/` contains only four pure `! {}` files: `guide.sn`, `main.sn`, `stage0_entry.sn`, and `studio_wasm.sn`. Typed SSA IR, CLI parsing, file I/O, and process-spawn shims do not exist yet.

`bootstrap/stage0/stage0_min.c` also does not exist yet (`ADR-0009` Phase 2 creates it). `STAGE0_EXPORT_ROOTS` in `crates/sn-xtask/src/compiler.rs:8` controls seed inclusion, not `stage0_entry.sn`.

Therefore `v1` leaves `stage0_entry.sn`, `compiler/srx-sn/abi/srx_sn_compiler.h`, and `stage0_min.c` untouched (zero seed diff). Native modules stay outside `STAGE0_EXPORT_ROOTS`, and `stage0_entry.sn` never imports them. CI runs `cargo xtask gates check-seed-guard` (already in `.github/workflows/ci.yml:133-137`).

### 3. CLI, `SRX_SN_BACKEND`, Contracts, and Eligibility Guard

* **Flags and Values:** `--backend` accepts `c11` (default, `Backend Tier 1`) or `native` (`Backend Tier 3`). Invalid `--backend <value>` exits `2`.
* **`SRX_SN_BACKEND` Precedence:** `SRX_SN_BACKEND` selects the compiler implementation and runs before `--backend`. In retiring `crates/srx-sn/src/main.rs:353-406`, invalid values and pre-seed `sn` return exit `3`. Post-`G8` `compiler/srx-sn/src/stage0_entry.sn:36,112-119` maps `BackendInvalid` to exit `2` and reserves `STAGE0_EXIT_ORACLE_RETIRED = 4` strictly for retired `rust` (`adr/0009-oracle-retirement.md:45`).
* **Guard Rules (Exit `1`):** Reuse `ItemAttrs::is_crypto_leaf` (`crates/srx-sn/src/frontend.rs:226-227`) and substring scan `FORBIDDEN_BACKEND_CRYPTO_TOKENS` (`subtle`, `zeroize`, `HostOsSlab`, `McuStaticVault`, `crates/srx-sn/src/backend_common.rs:13-20`). Scan `fn`, `extern fn`, `struct`, `enum`, `const`, and `impl`. Reject `--release`, `--sanitizers`, `mcu-static-vault`, `Thumb-2`, and `RV32IMAC`.
* **Opaque PQC Seams (`CUJ 2`):** Permit opaque `extern fn` PQC stubs and callers carrying `! {PqcKem, PqcSign, Entropy}` that only forward opaque `Secret<T>` `uint64_t` handles (`specs/sn.md` §4). Lower `Instr::CtEq` as `R_AARCH64_CALL26` to external `-fno-lto` `srx_sn_ct_eq`.
* **Contracts:** Support `--contracts=trap|erase`. `erase` removes plain `requires`, `ensures`, and arithmetic/bounds traps while keeping `requires ... else` boundary guards active.
* **Diagnostics and Overflow:** Emit JSONL `TIER3_INELIGIBLE` with `fix_kind: "capability_change"` (`specs/sn.md` §5), naming `Backend Tier 1`. Scrub stderr with `SECRET_DIAGNOSTIC_PREFIXES` (`crates/srx-sn/src/c11.rs:153`, `K-INV-12`). Cap overflow fails closed with exit `1` and zero truncation.

### 4. `Linux aarch64` Lowering and `ELF64` `pkg.o` Contract

Native `.sn` modules use post-`G8` host `! {Alloc}` arenas (`rfc-oracle-retirement.md`), `MAX_SN_FILE_BYTES = 16 MiB` (`crates/srx-sn/src/main.rs:15` `u64`, `compiler/srx-sn/src/stage0_entry.sn:31` `U32`), and zero recursion. One-line edits rebuild `pkg.o` completely because `v1` has no incremental `.o` cache.

* **Lowering Scope (`v1`):** Single-pass spill-all or linear-scan register allocation. Lower `F32`/`F64`, `16`-byte `srx_slice_t`, `Yield` `Frame_<fn>` state structs, and `.data`/`.bss`/`.rodata.str1.1` sections. Reject variadic `extern fn` in `v1`.
* **`Linux aarch64` `AAPCS64`:** Enforce `16`-byte stack alignment, `x29`/`x30` frame records, and `x8` indirect `sret`. Return `HFA` aggregates (up to `32 B` `4×double`) in `v0`–`v3`, and other `9..=16 B` structs in `x0`/`x1`. Pass narrow stack args in `8`-byte slots (callee extends). Preserve `x19`–`x28` and lower 64-bit `d8`–`d15`. Linux does not reserve `x18`.
* **`ELF64` `pkg.o`:** Emit `ET_REL`, `EM_AARCH64`, `SHT_RELA` (explicit `r_addend`), and `.note.GNU-stack` (`flags=0`). Partition all `STB_LOCAL` symbols (index `0` null first) before `STB_GLOBAL`/`STB_WEAK`, sort lexicographically inside each partition, and set `SHT_SYMTAB.sh_info`. Zero timestamps, omit `_` prefixes, and load `.rodata` PC-relative. Emit `R_AARCH64_CALL26` (including `abort` and `srx_sn_ct_eq`), `R_AARCH64_JUMP26`, `R_AARCH64_ADR_PREL_PG_HI21`, `R_AARCH64_ADD_ABS_LO12_NC` (zero-offset loads/stores), `R_AARCH64_ABS64` (pointer slots), and GOT relocs (`R_AARCH64_ADR_GOT_PAGE` + `R_AARCH64_LD64_GOT_LO12_NC`) or `-no-pie` for PIE-default Linux `cc`.
* **Host `cc` Linker:** Run host `cc` once with `pkg.o` strictly before `.a` archives (GNU `ld` left-to-right rule). Note `check_safe_ancestors_nofollow` (`crates/srx-sn/src/depot.rs:13-25`) allows system root symlinks on macOS only, so exempt system `cc` lookup on Linux (`/bin -> /usr/bin`, `/etc/alternatives/cc`) while checking package inputs via `validate_safe_rel_path` (`depot.rs:959`). Apply a `30 s` timeout and `K-INV-12` stderr scrubbing.

### 5. Trap Semantics and `10,000`-Sample Parity (`sn_diff.rs`)

Hosted `Backend Tier 1` `TrapSink::Inline` emits `abort()` (`SIGABRT`, `crates/srx-sn/src/c11.rs:1080-1096`, `abort()` at line `1087`), not `brk #1`. `v1` uses inline mode only (`TrapSink::Platform` is deferred). Emit explicit compare-and-branch guards calling `abort` for `sdiv`/`udiv` (`0`, `INT64_MIN / -1`), `srem` (`INT64_MIN % -1`), and `ShiftRange` (`>= bit_width`).

`crates/srx-sn/src/fault.rs:9-21` defines `11` `SnFaultKind` discriminants (`1..=11`, no `unreachable`): `AddOverflow`, `SubUnderflow`, `MulOverflow`, `DivByZero`, `DivOverflow`, `ShiftRange`, `Bounds`, `RequiresFailed`, `EnsuresFailed`, `InvalidState`, and `TryUnwrap`. All map to fatal inline traps.

Extend existing `crates/sn-xtask/src/sn_diff.rs` (`3,527` LOC, `DEFAULT_SAMPLES = 10_000`, `DEFAULT_SEED = 0x5EED_5401`, `DEFAULT_TIMEOUT_MS = 10_000`). Today `sn_diff.rs` requires `--baseline <path> --candidate <path> --fn <@fn:k|name>`, links renamed `v0_sn_*`/`v1_sn_*` into `driver.c`, checks `DONE valid=... total=...` (exit `10` on `REFUTED`), and skips `@crypto_leaf`/effectful functions. Adding `--backend native` links renamed `pkg.o` symbols into `driver.c` and checks normalized `{ok, trapped}` status against `clang + UBSan` (`exit 1` or `SIGABRT`).

### 6. Phase 0 Decomposed Benchmark Equations (`bench_devloop.rs`)

`crates/sn-xtask/src/bench_devloop.rs` already implements `--srx-sn <path>` (`lines 201, 379-388`) and `--iters <n>` (`line 327`, default `5`). It currently fuses compile and link (including `driver.c`) and omits `p95`/`p99` for run and total times.

Phase 0 adds `--measure-link`, separates `T_emit_c11`, `T_cc_o0` (`-c`, noting whether `driver.c` compiles once), `T_link_t1`, `T_exec_first`, and `T_exec_warm` across `--iters 20` on `fixture_10k`, and measures `cc -O1`/`-O2` reference lanes:

* **Decision statistic:** `p50` of paired per-iteration sums (`p95`/`p99` logged as telemetry).
* **Checkpoint 0 (Pre-Codegen Go):** `(T_emit_c11 + T_cc_o0) > 0.5 * (T_emit_c11 + T_cc_o0 + T_link_t1 + T_exec_first_o0)`.
* **Checkpoint 2 (Pilot Go):** `T_emit_t3 + T_link_t3 + T_exec_first_t3 <= 0.5 * (T_emit_c11 + T_cc_o0 + T_link_t1 + T_exec_first_o0)`.
* **Runtime bound (`C4`):** `T_exec_warm_t3 <= T_exec_warm_o0`.
* **Multi-OS tie-break:** `Linux aarch64` governs the `v1` verdict. `macOS aarch64` measurements stay informational for future `Mach-O` work.

Record either Go or No-Go in `adr/0012-oq5-backend-tier3.md`.

## Risks and Mitigations

| Risk | Impact | Likelihood | Mitigation |
| :--- | :--- | :--- | :--- |
| `T_run` dominates dev-loop (`60.5%`–`79.9%` on macOS). | High | High | Run decomposed Phase 0 (`-O0`/`-O1`/`-O2`) before codegen; enforce Go/No-Go math. |
| `SN-P05` instruction, register, or `AAPCS64` bug. | High | Medium | Require `10,000`-sample `sn_diff.rs` parity and `G16` ABI checks. |
| GNU `ld` drops symbols due to archive order. | High | Medium | Always pass `pkg.o` strictly before `.a` archives to host `cc`. |
| PIE-default Linux `cc` rejects non-GOT data relocs. | High | Medium | Emit GOT relocs or pass `-no-pie` during `v1` dev linking. |
| Silent dev-vs-release behavioral drift. | High | Medium | Run `sn_diff.rs` parity in CI. Keep `Backend Tier 1` for releases and `G9`. |
| `FoundationBridge` ABI layout mismatch. | High | Low | Pin `SRX_ABI_VERSION 1u` checks against `compiler/srx-sn/abi/*.h`. |
| Crypto boundary bypass (`Rank 1`, `SN-INV-01`, `G17.3`). | High | Low | Scan `is_crypto_leaf`, forbidden tokens, `const`, `impl`, and call `srx_sn_ct_eq`. |
| `stage0_min.c` seed bloat (`ADR-0009`). | High | Low | Keep `stage0_entry.sn` and `STAGE0_EXPORT_ROOTS` untouched; run `check-seed-guard`. |
| Linker stderr leaks secrets (`K-INV-12`). | Medium | Low | Scrub stderr with `SECRET_DIAGNOSTIC_PREFIXES` before printing. |
| Non-deterministic `pkg.o` bytes. | Medium | Low | Zero timestamps, partition/sort `SHT_SYMTAB`, verify byte-identical `SHA-256`. |

## Alternatives Considered

### Alternative A: Keep `Backend Tier 1` Only, Cache `.o`, or Split-Opt `-O2` Stdlib

* **Pros:** Zero new backend code. Precompiling unchanged stdlib (`sn-base`, `sn-sys`) at `-O2` into `.a` and compiling edited user `.c` at `-O0`/`-O1` resolves the `C4` cliff directly.
* **Cons:** Full `pkg.o` C compilation still spawns `cc` on every single-module edit.
* **Reason for Comparison:** Default outcome if Phase 0 reports No-Go or `-O2`/split-opt meets dev budgets.

### Alternative B: Use `Backend Tier 2` (`wasm32` / `WASI 0.3`) for Host Dev Loops

* **Pros:** Reuses `#![forbid(unsafe_code)]` `crates/srx-sn/src/wasm.rs` (`4,975` lines).
* **Cons:** Loses native `-fno-lto` PQC `.a` archives (`G17.3`) and native `FoundationBridge` Rust FFI (`G16`) without Wasm host shims.
* **Reason for Rejection:** Breaks native FFI parity during dev loops.

### Alternative C: Add an In-Process Typed SSA IR Evaluator

* **Pros:** Zero object writing and zero external linker spawn for pure `.sn` tests.
* **Cons:** Cannot call native `.a` crypto archives or `FoundationBridge` leaves. Interpreter slowdown worsens `T_run`, which already takes `60.5%`–`79.9%` of total time.
* **Reason for Rejection:** Fails `CUJ 2` and compounds the runtime bottleneck.

### Alternative D: Embed `LLVM`, `Cranelift`, or `QBE`

* **Pros:** Reuses mature codegen and register allocation.
* **Cons:** Breaks pure-`.sn` post-`G8` self-hosting inside `compiler/srx-sn/`. Expands the `ADR-0006` offline audit surface.
* **Reason for Rejection:** Conflicts with minimal, auditable compiler dependencies.

### Alternative E: Build `Backend Tier 3` in Rust (`crates/srx-sn/` or New Crate)

* **Pros:** Prototypes quickly in existing Rust code.
* **Cons:** Conflicts with [ADR-0009](../adr/0009-oracle-retirement.md) retirement of `crates/srx-sn/`. A separate crate creates a permanent Rust compiler binary.
* **Reason for Rejection:** One compiler language inside `compiler/srx-sn/` reduces drift.

### Alternative F: Ship Multi-ISA `v1`, Direct Executables, or Replace `Backend Tier 1`

* **Pros:** Covers more hosts or removes `cc` startup latency earlier.
* **Cons:** Multi-ISA multiplies `SN-P05` risk. Direct `ELF64` requires `PT_LOAD` layout and breaks `.a` linking. `Mach-O` needs `LC_CODE_SIGNATURE`. Replacing `Tier 1` loses `G9` sanitizers, `G5`, `G17.3`, and `G8` `DDC`.
* **Reason for Rejection:** Deferred until Phase 0 and `Linux aarch64` `ELF64` succeed.

## Non-Functional Requirements

* **Security & Secrecy (`Rank 1`, `SN-INV-01`, `SN-P02`, `K-INV-12`):** Reject `@crypto_leaf` bodies and forbidden tokens before lowering. Route `Instr::CtEq` to `-fno-lto` `srx_sn_ct_eq`. Keep `.a` archives unmerged. Scrub stderr via `SECRET_DIAGNOSTIC_PREFIXES`.
* **Operational Limits:** `MAX_SN_FILE_BYTES = 16 MiB`, symbol cap `65,536`, section cap `64`, linker timeout `30 s`. Cap overflow exits `1`. The `255` trap-sites-per-function cap applies only if deferred `TrapSink::Platform` lands later.
* **Budgets (`G0`, `G1`, `G5`, `G15`):** Zero impact on `LLGUIDANCE_EBNF`, `stdlib-index` (`<= 2,000` tokens), or `Tier 0` `check`.
* **Determinism & Rollback:** Repeat `pkg.o` emits identical bytes. Dropping `--backend native` returns to `Backend Tier 1` immediately. `SRX_ABI_VERSION` stays `1u`.

## Additional Resources

* [FTLC Architectural Lessons Brief](./rfc-ftlc-lessons.md) — Source evaluation and `macos-aarch64` receipts.
* [OQ-5 Review Report](./rfc-oq5-backend-tier3-review.md) — Consolidated 5-stage Goldfish review and re-audit delta.
* [ADR-0004](../adr/0004-wasm-backend.md) — Backend tiers and `OQ-5` deferral.
* [ADR-0006](../adr/0006-airgap-proximity.md) — Air-gap and offline audit constraints.
* [Oracle Retirement Design](./rfc-oracle-retirement.md) — `ADR-0009` ownership of `compiler/srx-sn/` and `stage0_min.c`.
* [C23 Backend Design](./c23-backend.md) — Permanent `Backend Tier 1` contract (`ADR-0011`).

## Future Improvements

* **`macOS` `arm64` `Mach-O` Backend:** Add `_` symbol prefixes, `ARM64_RELOC_ADDEND`, `LC_BUILD_VERSION`, `LC_SYMTAB`/`nlist_64`, `x18` reservation, and `ld` signing.
* **`x86-64` `ELF64` and `Win64` `PE/COFF`:** Add `System V AMD64` and `Win64` (`.pdata`/`.xdata`, `COFF` relocs, `XMM6`–`XMM15`).
* **Direct Static `Linux ELF64` Executable (`exec_elf64.sn`):** Evaluate only if `T_link_t3 >= 25%` on zero-`extern` packages.
* **`TrapSink::Platform` Mode:** Add `sn_platform_trap` telemetry (`255` sites/fn cap) if dev profiling needs site IDs.
* **DWARF v5 Line Tables:** Emit debug line tables inside `pkg.o` after parity stabilizes.

## Detailed Implementation Plan

Phase 0 runs independently using existing `crates/sn-xtask/src/bench_devloop.rs`. Phases 1 and 2 start only after `G8` (`SN-DEF-008`) closes and Phase 0 reports Go. Post-`G8` prerequisites supply `compiler/srx-sn/` IR/CLI/I/O and `bootstrap/stage0/stage0_min.c`. Retiring `crates/srx-sn/` receives zero `Tier 3` code ([ADR-0009](../adr/0009-oracle-retirement.md)). Add zero external Cargo dependencies. Keep all frozen counts unchanged (`18 + 7` gates, `6` toolchains, `30` `G2` tasks, `SRX_ABI_VERSION 1u`).

### Phase 0: Decomposed Baseline Benchmark and Go/No-Go ADR

* **`crates/sn-xtask/src/bench_devloop.rs` (Modify):** Add `--measure-link` and `-O1`/`-O2` lanes. Reuse existing `--srx-sn` and `--iters 20`. Separate `T_emit_c11`, `T_cc_o0`, `T_link_t1`, `T_exec_first`, and `T_exec_warm`. Emit `link/run/total` `p50`/`p95`/`p99`. Add `evaluate_oq5_phase0_gate`.
* **`design/rfc-oq5-backend-tier3-bench.md` (Modify):** Append the governing `Linux aarch64` `--iters 20` decomposed timings (`-O0`/`-O1`/`-O2`) and headroom ratios.
* **`adr/0012-oq5-backend-tier3.md` (Create):** Record the `Linux aarch64` Go or No-Go verdict and informational `macOS aarch64` data.
* **`adr/README.md` (Modify):** Register `ADR-0012`.
* **Checkpoint 0:** On No-Go, update `rfc-oq5-backend-tier3.md` and `design/README.md`, close `OQ-5`, and skip Phases 1 and 2.

### Phase 1: `Linux aarch64` `ELF64` `pkg.o` Pilot (`.sn`, Post-`G8` + Phase 0 Go)

Exact `.sn` filenames below are provisional until post-`G8` `compiler/srx-sn/` IR/CLI architecture lands. Leave `stage0_entry.sn`, `abi/srx_sn_compiler.h`, and `bootstrap/stage0/stage0_min.c` untouched.

* **`compiler/srx-sn/src/native_guard.sn` (Create, provisional):** Implement fail-closed eligibility guard (exit `1`, `TIER3_INELIGIBLE`, `"capability_change"`). Reuse `is_crypto_leaf` and `FORBIDDEN_BACKEND_CRYPTO_TOKENS` across `fn`, `extern fn`, `struct`, `enum`, `const`, and `impl`. Allow opaque `Secret<T>` handle forwarding.
* **`compiler/srx-sn/src/native_aarch64.sn` (Create, provisional):** Lower Typed SSA IR to `Linux aarch64` `AAPCS64` code (`! {Alloc}` arena, `16 MiB` cap, zero recursion). Emit `abort()` traps, `sdiv`/`udiv`/`srem`/`ShiftRange` guards, and `srx_sn_ct_eq` calls.
* **`compiler/srx-sn/src/obj_elf64.sn` (Create, provisional):** Emit deterministic `ET_REL` `EM_AARCH64` `SHT_RELA` `pkg.o` with `.note.GNU-stack` (`flags=0`). Partition `STB_LOCAL` before `STB_GLOBAL`, sort each partition, set `sh_info`, zero timestamps, and emit `ABS64`/GOT relocs.
* **`compiler/srx-sn/src/native_link.sn` (Create, provisional):** Check package paths and exempt Linux system `cc` symlinks. Call host `cc` with `pkg.o` before `.a`. Enforce `30 s` timeout and `K-INV-12` stderr scrubbing.
* **`compiler/srx-sn/src/main.sn` (Modify):** Wire `--backend c11|native` (invalid exit `2`), `SRX_SN_BACKEND` precedence, and `--contracts=trap|erase`.
* **`compiler/srx-sn/sn.toml` (Modify, if needed):** Register new native `.sn` modules.
* **`compiler/srx-sn/sn.lock` (Modify):** Regenerate lock hash via `srx-sn pkg-lock`.
* **Checkpoint 1:** CUJs 1, 2, and 4 pass on `Linux aarch64`. Repeat `pkg.o` matches byte-for-byte. `check-seed-guard` passes.

### Phase 2: `10,000`-Sample Parity, CI, and Promotion

* **`crates/sn-xtask/src/sn_diff.rs` (Modify):** Add `--backend native` linking renamed `pkg.o` symbols into `driver.c`. Reuse `DEFAULT_SAMPLES = 10_000`, `DEFAULT_SEED = 0x5EED_5401`, and `DEFAULT_TIMEOUT_MS = 10_000`. Check normalized `{ok, trapped}` status.
* **`specs/sn.md` (Modify):** Document `--backend c11|native` and `--contracts=trap|erase` in §6 CLI rows without altering `LLGUIDANCE_EBNF`.
* **`.github/workflows/ci.yml` (Modify):** Add `ubuntu-24.04-arm` (`continue-on-error: true`, temporary) parity job. Keep existing `check-seed-guard` job (`ci.yml:133-137`).
* **`design/README.md` (Modify):** Update `rfc-oq5-backend-tier3.md` status to `Implemented` or `Archived`.
* **`adr/0012-oq5-backend-tier3.md` (Modify):** Record final parity and speedup numbers.
* **Checkpoint 2:** `10,000/10,000` differential parity passes, pilot meets speedup and `C4` bounds, and all governance checks exit `0`.

### Verification Plan

* **Phase 0 Baseline:**
  * `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- bench c11-devloop --measure-link --iters 20`
* **Rust Crate Checks (`sn-xtask` and `tests/compiler`, excluded from root workspace):**
  * `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml --check`
  * `cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings`
  * `cargo test --manifest-path crates/sn-xtask/Cargo.toml`
  * `cargo fmt --manifest-path tests/compiler/Cargo.toml --check`
  * `cargo clippy --manifest-path tests/compiler/Cargo.toml --all-targets -- -D warnings`
  * `cargo test --manifest-path tests/compiler/Cargo.toml`
* **Parity and Bootstrap Checks (Phases 1 and 2):**
  * `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- sn-diff --backend native --baseline <base.sn> --candidate <cand.sn> --fn <name> --samples 10000`
  * `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- gates check-seed-guard --base origin/main --head HEAD`
  * `git diff --exit-code bootstrap/stage0/stage0_min.c`
  * `cargo run -p srx-sn -- stdlib-index --max-tokens 2000`
* **Governance and Doc Checks:**
  * `cargo xtask docs check && cargo xtask plan check && cargo xtask agents check && cargo xtask gates check && cargo xtask site check`

---

*Drafted with EGM*
