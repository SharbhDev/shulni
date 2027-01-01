# Shulni Rust-Oracle-to-Canonical-.sn Migration and Retirement Design

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [C23 Backend Design](./c23-backend.md) | [FTLC Evaluation Brief](./rfc-ftlc-lessons.md) | [Brainstorm Brief](./rfc-rust-to-shulni-migration.md) | [Review Report](./rfc-oracle-retirement-review.md) | [Roadmap](./roadmap.md) | [Architecture](./shulni.md) | [DEFERRED.md](../DEFERRED.md) | [Plan DAG](../plan/README.md) | [ADR Index](../adr/README.md) | [Toolchains](../.srx/c11-toolchains.yaml) | [Gates Ledger](../.srx/gates.yaml)

---

## Overview

Shulni (`sn` / `.sn`) maintains pure-Rust bootstrap crates alongside native `.sn` standard library packages (`stdlib/sn-base`, `stdlib/sn-sys`). It also hosts a bounded self-host compiler in `crates/srx-sn/wave4/selfhost/`.

This design defines the Rust-oracle-to-canonical-`.sn` migration, parity-cutover, Stage 0 seed, and retirement contract (`adr/0009-oracle-retirement.md`). It adapts `SharbhDev/prangri` (`ADR-0003` and `ADR-0004`), where Rust crates serve as temporary oracles before retirement.

This document separates oracle retirement (`ADR-0009`) from backend dialect selection (`ADR-0010`). [C23 Backend Design](./c23-backend.md) owns `Backend Tier 1` minimal `C11 ∩ C23` segmented core (`SRX_ABI_VERSION 1u`, native Windows MSVC `cl.exe` preserved, 3-compiler `GCC` + `Clang` + `MSVC` Diverse Double-Compiling, `DDC`). **FTLC** (*Faster Than Light Compiler*) stays out-of-band per [FTLC Evaluation Brief](./rfc-ftlc-lessons.md) (`FTLC Track 1`).

Core mechanisms:

1. **Shrink-in-place permanent leaves:** Keep `crates/sn-sys` for `-fno-lto` crypto (`SN-INV-01`) and `entropy.rs`. Keep `crates/sn-bridge` for `std::panic::catch_unwind` and Rust layout checks (`G16`). Keep `crates/sn-verify` as a thin standalone host runner for `cvc5`, sanitizers, and caching. Retire `crates/sn-base` after parity.
2. **Pruned Stage 0 `C11 ∩ C23` seed:** Commit `bootstrap/stage0/stage0_min.c` (`~8–12k` LOC ISO `C11 ∩ C23`) emitted from `compiler/srx-sn/src/stage0_entry.sn`. Verify via 3-compiler (`GCC` + `Clang` + `MSVC`) DDC over deterministic emitted source.
3. **Bounded decoupling and executable rollback:** Reuse `crates/srx-sn/src/mcp.rs` framing for a 3-op LSP worker (`srx-sn worker --stdio`). Keep batch queries on one-shot CLI JSON flags. Restrict runtime rollback env vars to executables and seams (`exit 4` post-retirement, avoiding `exit 3 = I/O error`).

## The Problem

Shulni lacks an explicit retirement contract for its Rust bootstrap crates. Five defects result:

1. **Live dual-source drift:** `stdlib/sn-base/sn.toml` (`0.2.0`) defines `InlineBuf`, `InlineStr`, and fixed arenas. `crates/sn-base/Cargo.toml` (`0.0.1`) defines `FrameArena<N>`, `SlabPool<N>`, `trap_*_i64`, and `PqcEngine`. `stdlib/sn-sys/src/vault.sn` (`McuVault8`) stores policy metadata only, while `crates/sn-sys/src/vault.rs` (`McuStaticVault`) stores raw `[u8; 32]` secrets.
2. **Crypto, entropy, and unwinding prevent whole-crate deletion:** `crates/sn-sys` links `crates/sn-base` for 25+ crypto types (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`). `McuStaticVault` embeds `crate::entropy::{ConditionedEntropy, SiliconStepping}` (which uses `crate::wipe` for `G17.4` TRNG fault checks). `crates/sn-bridge` links `crates/sn-base` and uses `catch_unwind` plus Rust `size_of`/`offset_of!` assertions (`G16`).
3. **Missing Stage 0 seed and DDC contract:** Shulni compiles itself. Retiring Rust `crates/srx-sn` after `G8` (`Stage 2a -> Stage 2b_src == Stage 2c_src`) requires a small auditable seed, a seed-poisoning defense, and a zero-`cargo` `cc` bootstrap command.
4. **Heavy asset and consumer couplings inside `crates/srx-sn/`:** Seven Cargo targets link Rust `srx-sn` (`sn-verify`, `sn-lsp`, `sn-reg`, `sn-site`, `sn-island`, `fuzz/Cargo.toml`, and `sn-bridge` dev-dependencies). Canonical assets (`probes/`, `wave1/`, `wave3/`, `wave4/`, `bench/llm/tasks.yaml`, `edit_tasks.yaml`, and gate evidence) also reside inside `crates/srx-sn/`.
5. **Missing rollback exit contract:** Operators have no documented boundary separating compile-time `#![no_std]` libraries from runtime seam switches (`SRX_BACKEND_SRX_LINT`).

## Glossary and Protected Baseline

* **Backend Tiers:** `Backend Tier 1` emits `C11 ∩ C23` segmented core (`sn-emit-core`, [c23-backend.md](./c23-backend.md)). `Backend Tier 2` emits freestanding `wasm32` / `WASI 0.3` (`sn-emit-wasm`). `Backend Tier 3` covers post-`v0.4.0` native emitters (`OQ-5`).
* **Bootstrap Stages (`G8`):**
  * `Stage 0`: Committed `bootstrap/stage0/stage0_min.c` seed.
  * `Stage 1`: Rust `crates/srx-sn` bootstrap compiler.
  * `Stage 1_min`: Native compiler binary built by `cc` from `stage0_min.c`.
  * `Stage 2a`: Native compiler binary built by `cc` from C emitted by `Stage 1` or `Stage 1_min`.
  * `Stage 2b_src` / `Stage 2c_src`: Deterministic ISO `C11 ∩ C23` source emitted when `Stage 2a` (and the compiler built from `Stage 2b_src`) compiles `compiler/srx-sn/`.
* **Acronyms:** **DDC** = Diverse Double-Compiling (comparing independent compiler lineages). **SCC** = Strongly Connected Component memoization graph. **DCE** = Dead-Function Elimination. **V1** = Pure-Rust `sn-verify` interval/difference-bound abstract interpreter (`V2` invokes `cvc5`). **`! {Alloc}`** = Explicit heap-allocation effect row. **`FoundationBridge`** = Coarse handle-batched Rust FFI seam (`G16`). **`K-INV-12`** = Secret/path redaction rule (`SECRET_DIAGNOSTIC_PREFIXES`). **`SN-AF-004`** = Zero procedural macros/plugins. **`SN-DEF-007`** = Pending physical hardware/`7B`–`14B` LLM runs ([DEFERRED.md](../DEFERRED.md)). **`ADR-0006`** = Air-gap offline depot boundary.
* **Gate IDs:** `G1` (`10k LOC` check `p99 <= 100 ms`), `G5` (`RP2350` `<= 256 KiB` SRAM), `G8` (self-host parity), `G9` (strict ISO C11/C23 + sanitizers), `G10` (`10,000`-program `Tier 1` vs. `Tier 2` fuzz parity), `G11` (zero effect recursion), `G12` (tickless reactor), `G15` (`50 MiB` cache / `2,000`-token index), `G16` (`FoundationBridge` ABI + `catch_unwind`), `G17`–`G17.5` (PQC KATs, constant-time, `-fno-lto`, `RP2350` vault, downgrade pin).
* **Track Naming:** `Sharbh Track A` stays permanently in Rust; `Sharbh Track B` hosts Shulni. `FTLC Track 1–3` refers to evaluation tracks inside [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md).
* **Protected Files and Counts:** [.srx/gates.yaml](../.srx/gates.yaml) keeps `18` primary + `7` PQC sub-gates (`18 + 7`). [.srx/c11-toolchains.yaml](../.srx/c11-toolchains.yaml) keeps `6` targets and retains its `c11` filename for continuity with `sn-xtask` and `sn-site` parsers. `tasks.yaml` keeps `30` `G2` tasks. `dossiers/` count is a coordination surface; live count lives in [dossiers/README.md](../dossiers/README.md). `brand/themes/shulni.toml` stays untouched as a workspace-wide protected invariant. Dated snapshot (`2026-12-31`): live catalog holds `25` dossiers after `dossiers/vx/`.

## Goals

* **Canonical `.sn` ownership:** Move `sn-base` (non-crypto), `sn-sys` (non-crypto/non-entropy control plane), `srx-sn` (compiler), `sn-bridge` (schema, ABI codegen, lint, `pqc_mtu`, routes), `sn-verify` (pure `V1`/`smt2`/shrinking/`SARIF`), and `sn-island` (studio core) to `.sn`.
* **Self-contained permanent Rust leaves:** Shrink `crates/sn-sys` (`-fno-lto` crypto + `sn-base/src/crypto.rs` + `entropy.rs` + `wipe.rs`), `crates/sn-bridge` (`catch_unwind` + `size_of`/`offset_of!` + runtime seam routing), and `crates/sn-verify` (`cvc5`, `cache`, `soundness`, CLI) with zero Cargo dependency on `crates/sn-base` or `crates/srx-sn`. Keep `sn-xtask`, `sn-site`, `sn-island-boot`, and `sn-arcade*`/`sn-flagship*` in Rust.
* **Three-step cutover lifecycle:** (1) Shadow parity (`1` minor release, or `>= 30` days and `50` green 3-OS commits, with Rust feature freeze and `stderr` deprecation warnings on `=rust` overrides). (2) Default flip with rollback on executable/seam boundaries. (3) Delete retired Rust code after zero legacy-env CI runs.
* **Auditable offline bootstrap:** Bootstrap `bootstrap/stage0/stage0_min.c` offline with a single `cc` command and zero `rustc`/`cargo` on `PATH`. Verify 3-CC (`GCC` + `Clang` + `MSVC`) DDC across 3 OSes. Retain signed tag `v0.4.0-rust-oracle-eol`.
* **Zero invariant regression:** Preserve `unsafe_code = "forbid"`, `SN-INV-01`, `G1 <= 100 ms`, `Apache-2.0 WITH LLVM-exception` on `stdlib/sn-base`, protected counts (`18+7`, `6`, `30`), and zero delay to `SN-DEF-007`.

## Non-Goals

* Defining `Backend Tier 1` dialect or Windows `clang-cl` rules (delegated to [c23-backend.md](./c23-backend.md), `ADR-0010`).
* Adding `FTLC` to `.srx/c11-toolchains.yaml`, CI gates, or DDC (stays out-of-band per [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) `FTLC Track 1`).
* Adding pass-by-pass `sn-ffi` C-ABI seam glue inside `srx-sn`.
* Migrating `sn-lsp` or `sn-reg` to `.sn` before `v0.4.0` closes `G8`.
* Migrating `sn-xtask`, `sn-site`, `sn-island-boot`, OS platform shims, or arcade/flagship WASM crates to `.sn`.
* Re-baselining `v0.1.0`–`v1.0.0` milestones or delaying `t-v01-hw-probes`, `t-v02-prangri-10`, or `t-v03-sharbh-core`.

## Open Questions

None open. All backend dialect questions route to [c23-backend.md](./c23-backend.md).

## Critical User Journeys (CUJs)

### CUJ 1: Non-Crypto Stdlib Parity and `crates/sn-base` Retirement

* **Given:** `crates/sn-base/src/crypto.rs` (including `PqcEngine`, `Secret<T>`, and `ct_eq_bytes`) resides in `-fno-lto` `crates/sn-sys`. `crates/sn-bridge` inlines minimal lease/status types and `SRX_ABI_VERSION`. Both Rust leaves drop `sn-base` from `Cargo.toml`. Non-crypto Rust features freeze.
* **When:** `stdlib/sn-base` and `stdlib/sn-sys` pass 1:1 exported-symbol parity on the defined non-crypto manifest surface across 30 days and 50 green 3-OS commits.
* **Then:** `G9`, `G10`, `G17`–`G17.5` pass. Compile-time selection flips default builds to `.sn`. `crates/sn-base` retires. `stdlib/sn-base` retains `Apache-2.0 WITH LLVM-exception`.

### CUJ 2: Whole-Compiler `G8` Cutover and Warm `sn-lsp` Latency

* **Given:** Canonical assets sit outside `crates/srx-sn/`. All 7 Cargo consumers (including `sn-verify` and `sn-lsp`) decouple from Rust `crates/srx-sn`. [c23-backend.md](./c23-backend.md) Phase 0 `C11 ∩ C23` rules pass conformance.
* **When:** `stage0_min.c` compiles via `GCC`, `Clang`, and native `MSVC` `cl.exe` across 3 OSes. `sn-lsp` edits a `10k LOC` workspace via the 3-op `srx-sn worker --stdio`.
* **Then:** `SHA-256(Stage 2b_src)` matches across `Rust Stage 1`, `GCC`, `Clang`, and `MSVC` lineages (`Stage 2b_src == Stage 2c_src`). `G1` warm check stays `p99 <= 100 ms`. `sn_island.wasm` stays `<= 204,800 B` gzip. `SRX_SN_BACKEND=rust` rolls back in one restart during soak.

### CUJ 3: Clean-Checkout Air-Gapped Build and Retired Switch Rejection

* **Given:** Post-soak retirement tags signed `v0.4.0-rust-oracle-eol` and removes `crates/srx-sn` and `crates/sn-base`.
* **When:** A user runs the standalone `cc` bootstrap command offline with zero `rustc`/`cargo` on `PATH`, or sets `SRX_SN_BACKEND=rust`.
* **Then:** `cc` builds `Stage 1_min` and `Stage 2` offline with matching `Stage 2b_src == Stage 2c_src` SHA-256 digests. `SRX_SN_BACKEND=rust` exits with code `4`, printing `SRX_ERR_ORACLE_RETIRED`, the retirement version, and `v0.4.0-rust-oracle-eol`.

## Technical Plan (Architecture)

### 1. Phase Dependency Gate and Baseline Delegation

Oracle retirement (`ADR-0009`) consumes [c23-backend.md](./c23-backend.md) (`ADR-0010`: `C11 ∩ C23` segmented core at `SRX_ABI_VERSION 1u`, native Windows MSVC `cl.exe` preserved, 3-CC `GCC` + `Clang` + `MSVC` DDC) without duplicating dialect design. FTLC stays out-of-band.

```mermaid
flowchart LR
    P0["Phase 0: Leaf Split, Asset Move, Drift Freeze"] --> P1["Phase 1: Consumer Decouple, C11/C23 Ready, sn-verify Cutover"]
    P1 --> P2["Phase 2: stage0_min.c, 3-CC DDC, Soak Flip"]
    P2 --> P3["Phase 3: Tag EOL, Retire Rust Oracles, Exit 4"]
```

### 2. Self-Contained Crate Boundaries and Retirement Matrix

| Crate / Surface | Disposition | Canonical `.sn` Target | Surviving Rust Leaf | Switch Boundary | Phase | Key Gates |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`sn-base`** | Retire after parity | `stdlib/sn-base` (`Apache-2.0 WITH LLVM-exception`) | Move `src/crypto.rs` (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`, constants, validators) to `crates/sn-sys` | Compile-time manifest / Git revert | P0–P3 | Non-crypto parity, `G9`, `G10`, `G17`, `G17.5` |
| **`sn-sys`** | Shrink in place | `stdlib/sn-sys` (`reactor`, `spsc`, non-crypto `dtn`, `McuVault8` policy) | `crates/sn-sys` keeps `aead`, `digest`, `ed25519`, `mldsa65`, `mlkem768`, `sha3`, `slhdsa`, `x25519`, `wipe`, `entropy`, `McuStaticVault`, `HostOsSlab`, moved `crypto.rs` (`-fno-lto`) | Compile-time manifest / Git revert | P0–P3 | `SN-INV-01`, `G5`, `G11`, `G12`, `G17.1`–`G17.4` |
| **`sn-bridge`** | Shrink in place | `stdlib/sn-bridge` (`schema.rs`, `codegen.rs`, `pqc_mtu.rs`, lint, routes) | `crates/sn-bridge` keeps `dispatch_checked` (`catch_unwind`), `size_of`/`offset_of!`, inline lease/status/`SRX_ABI_VERSION`, and host `SRX_BACKEND_<CRATE>` router | `BridgeCrate` runtime env vars (`SRX_BACKEND_SRX_LINT`) | P0–P3 | `G16` ABI + `catch_unwind` parity |
| **`sn-verify`** | Shrink in place | `tools/sn-verify` (pure `V1`, `smt2`, shrinking, `SARIF 2.1.0`) | `crates/sn-verify` keeps thin CLI driver (`cvc5.rs`, `cache.rs`, `soundness.rs`, zero `srx-sn` dep) | `SRX_BACKEND_SN_VERIFY=rust\|sn` (executable) | P1–P2 | `500`-case soundness, `--strict-no-trap` |
| **`srx-sn`** | Migrate and retire | `compiler/srx-sn` + `bootstrap/stage0/stage0_min.c` | None post-soak (tag `v0.4.0-rust-oracle-eol`) | `SRX_SN_BACKEND=rust\|sn` (executable, `exit 4` post-EOL) | P0–P3 | Assets moved, 3-CC DDC, `G1 <= 100 ms`, `libFuzzer` |
| **`sn-island`** | Retire lib; keep `sn-island-boot` | `compiler/srx-sn/src/studio_wasm.sn` (`Backend Tier 2` `sn-emit-wasm` freestanding `wasm32`) | `sn-island-boot` binary only (zero `srx-sn` dep); retire `crates/sn-island-sys` | `SRX_SN_BACKEND=rust\|sn` at site build | P1 | 8 WASM exports, `<= 204,800 B` gzip |
| **`sn-lsp`** | Defer `.sn` post-`v0.4.0` | Future `tools/sn-lsp` (`v1.x`) | Pure Rust via 3-op `srx-sn worker --stdio` | `SRX_SN_BACKEND=rust\|sn` | P1 | `p99 <= 100 ms`, zero `srx-sn` dep |
| **`sn-reg`** | Defer `.sn` post-`v0.4.0` | Future `tools/sn-reg` (`v1.x`) | Pure Rust with local manifest/`TargetProfile` parser | N/A | P1 | Zero `srx-sn` dep, `ADR-0006` parity |
| **`sn-xtask`, `sn-site`, `sn-arcade*`, `sn-flagship*`** | Permanent Rust/WASM | N/A | Permanent pure Rust (`*-sys` WASM `cdylib` leaves) | N/A (`sn-site` honors `SRX_SN_BACKEND`) | P0–P3 | `docs`/`gates`/`site` checks green |

* **API-Drift Freeze and Parity Scope:** Upon `ADR-0009` acceptance, freeze new non-crypto features in Rust `crates/sn-base` and `crates/sn-sys`. Parity checks compare the exact intersection of exported non-crypto symbols (`InlineBuf`, `InlineStr`, bounded arenas, `trap_*_i64`, `spsc`, `reactor`, policy `McuVault8`). Crypto traits (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`) stay solely in `-fno-lto` `crates/sn-sys`.
* **`sn.toml` License Field:** Extend `crates/srx-sn/src/pkg.rs` (and `compiler/srx-sn/`) to accept an optional `license` string so `stdlib/sn-base/sn.toml` declares `Apache-2.0 WITH LLVM-exception`.

### 3. Pruned Stage 0 Seed (`stage0_min.c`), 3-CC DDC, and Offline Build

* **Pruned Single-Source Seed:** Emit `bootstrap/stage0/stage0_min.c` (`~8–12k` LOC ISO `C11 ∩ C23`) from `compiler/srx-sn/src/stage0_entry.sn` (`lex`, `parse`, `ir`, `c11_emit` only; excludes `lsp`, `wasm`, `dwarf`, `mcp`, `guide`). Reuse the same DCE pass used by `studio_wasm.sn`.
* **Initial Phase 2 Seed and Refresh Rule:** Phase 2 lands the initial `bootstrap/stage0/stage0_min.c` emitted by Rust `Stage 1` after 3-CC DDC passes. Thereafter, CI rejects any PR editing both `bootstrap/stage0/stage0_min.c` and `compiler/srx-sn/`. A seed-refresh PR builds `Stage 1_min` from the *prior* `stage0_min.c`, runs `Stage 1_min` on `compiler/srx-sn/` to emit the candidate seed, verifies bit-exact output on `GCC`, `Clang`, and native `MSVC`, and carries maintainer signature.
* **3-CC DDC Hash Equation:** Compare deterministic emitted source only, never native executables:
  * `Stage 2a_rust = cc(Stage 1_emit(compiler_sn))`
  * `Stage 2a_gcc  = gcc(stage0_min.c) -> emit(compiler_sn) -> gcc(...)`
  * `Stage 2a_clang = clang(stage0_min.c) -> emit(compiler_sn) -> clang(...)`
  * `Stage 2a_msvc = cl(stage0_min.c) -> emit(compiler_sn) -> cl(...)`
  * Assert `SHA-256(Stage 2a_rust(compiler_sn)) == SHA-256(Stage 2a_gcc(compiler_sn)) == SHA-256(Stage 2a_clang(compiler_sn)) == SHA-256(Stage 2a_msvc(compiler_sn))` and `Stage 2b_src == Stage 2c_src` across Linux, macOS, and Windows.
* **Standalone Zero-`cargo` Offline Command:**
  `cc -std=c11 -O2 -o stage1_min bootstrap/stage0/stage0_min.c && ./stage1_min emit-c11 compiler/srx-sn/src/main.sn -o stage2a.c`
  (`cargo xtask compiler build` wraps this as a convenience dev command only.)
* **Host-Arena Scaling and Fuzzing:** Replace `wave4/selfhost/` static caps (`SRC_CAP=4096`) with `! {Alloc}` arena scaling (`MAX_SN_FILE_BYTES = 16 MiB`). Block Step 2 default flip until `G1` (`p99 <= 100 ms` on `10k LOC`) passes on all 3 OSes. Replace the 6 Rust compiler fuzz targets in `fuzz/Cargo.toml` with `clang -fsanitize=fuzzer,address,undefined` harnesses in `fuzz/c11/` testing emitted ISO `C11 ∩ C23` compiler code directly. Keep `lsp_json`, `reg_bundle`, and `bridge_abi` in `fuzz/Cargo.toml`.

### 4. Reused `mcp.rs` Framing, Narrow 3-Op Worker, and Rollback Contract

* **Reuse Existing Transport:** Reuse the bounded `Content-Length` framing, limits (`MAX_MCP_MESSAGE_BYTES = 8 MiB`, `MAX_MCP_HEADER_LINE_BYTES = 8 KiB`, `MAX_MCP_HEADER_COUNT = 64`, `MAX_JSON_DEPTH = 64`, `MAX_JSON_NODES = 250_000`), and `K-INV-12` scrubbing already implemented in `crates/srx-sn/src/mcp.rs` and `crates/sn-lsp/src/transport.rs`.
* **Normative 3-Op `srx-sn worker --stdio` Schema:**
  * Request: `{ "id": u64, "op": "overlay_update" | "check" | "lsp_query", "params": { ... } }`.
  * `overlay_update` params: `{ "path": str, "version": u64, "text": str }`.
  * `check` params: `{ "manifest_or_root": str }`.
  * `lsp_query` params: `{ "kind": "hover" | "type_def" | "impl" | "call_hierarchy" | "selection_range" | "diagnostics", "path": str, "line": u32, "col": u32 }`.
  * Response: `{ "id": u64, "ok": bool, "payload": object, "diagnostics": [], "body_hash": str, "fn_handles": [] }`.
* **Cache and Circuit Breaker:** Evict LRU SCC/overlay entries past `50 MiB` (`G15`). Set a `5 s` per-request timeout. Cancel stale in-flight requests on newer `overlay_update` versions. `crates/sn-lsp` restarts a crashed worker up to `3` times with exponential backoff, then degrades cleanly to read-only diagnostics.
* **Stateless One-Shot CLI Commands:** Serve `sn-site` strictly via `srx-sn inspect-wave --json` and `srx-sn guide --json` (zero batch ops inside the worker). Decouple `sn-reg` via a small local manifest and `TargetProfile` parser (no `pkg-resolve` CLI needed).
* **Executable-Only Rollback Env Vars and Exit Code `4`:**
  * Runtime switches apply strictly to executable/seam boundaries: `SRX_SN_BACKEND=rust|sn`, `SRX_BACKEND_SN_VERIFY=rust|sn`, and existing `BridgeCrate` seams routed inside host `crates/sn-bridge`.
  * Bare-metal `#![no_std]` libraries (`sn-base`, `sn-sys`) select backend at compile time.
  * During Step 2 soak, any `=rust` override prints a deprecation warning to `stderr` (keeping `stdout` JSON clean). CI non-rollback jobs enforce zero `=rust` overrides before Step 3 deletion.
  * Post-retirement, setting a retired `=rust` override exits with code `4` (unused in `specs/sn.md` §6; avoids `exit 3 = I/O error`) and prints `SRX_ERR_ORACLE_RETIRED`, the retirement version, and `v0.4.0-rust-oracle-eol`.

### 5. `sn-verify` Shrink-in-Place and `sn-island` Tier 2 WASM

* **`sn-verify`:** Move pure `V1` analysis (`domain.rs`, `analyzer.rs`, `falsify.rs`, `smt2.rs`, `report.rs`) to `tools/sn-verify` importing `.sn` `srx-sn` IR directly. Shrink `crates/sn-verify` in place to a thin standalone CLI host runner owning `cvc5.rs`, `cache.rs` (`O_NOFOLLOW`), and `soundness.rs`, invoking `tools/sn-verify` via JSON over stdio (dropping `crates/sn-verify/Cargo.toml`'s `srx-sn` dependency). `crates/sn-xtask/src/verify.rs` remains a thin repo wrapper honoring `SRX_BACKEND_SN_VERIFY=rust|sn`. Complete `sn-verify` decoupling and soak **before** deleting `crates/srx-sn`.
* **`sn-island`:** Compile `compiler/srx-sn/src/studio_wasm.sn` (omitting CLI, `dwarf`, `mcp`, and filesystem `pkg`) directly to freestanding `wasm32-unknown-unknown` via `Backend Tier 2` (`sn-emit-wasm` with DCE) exporting the 8 symbols (`studio_init`, `studio_in_ptr`, `studio_in_cap`, `studio_compile`, `studio_out_ptr`, `studio_out_len`, `studio_status_ptr`, `studio_status_len`). Gate cutover on `<= 204,800 B` gzip and `sn-site check --island-dir`. Retire both `crates/sn-island` lib and `crates/sn-island-sys`; keep `sn-island-boot` binary without `srx-sn`.

### 6. Complete Codebase Coupling Inventory

1. **Non-Rust assets inside `crates/srx-sn/`:** Relocate `probes/`, `wave1/`, `wave3/`, `wave4/`, `bench/llm/tasks.yaml`, `bench/llm/edit_tasks.yaml`, and fixtures out of `crates/srx-sn/`. Note `wave2/` lives in `SharbhDev/prangri`.
2. **Surviving runtime deps on `crates/sn-base`:** `crates/sn-sys/Cargo.toml` (`line 12`) and `crates/sn-bridge/Cargo.toml` (`line 12`).
3. **All 7 direct Cargo deps on `crates/srx-sn`:** `crates/sn-verify`, `crates/sn-lsp`, `crates/sn-reg`, `crates/sn-site`, `crates/sn-island`, `fuzz/Cargo.toml`, and `crates/sn-bridge` `[dev-dependencies]`.
4. **Protected ledger and license checks:** `.srx/gates.yaml` (`G15` `crates/srx-sn/src/guide.rs`, `G17` `crates/sn-base/src/crypto.rs`, and 6 Rust test gates `G1`, `G3`, `G7`, `G10`, `G17.3`, `G17.6`), `REUSE.toml`, and `crates/sn-xtask/src/docs.rs` (`check_sovereignty_guards`, `load_workspace_crates`, `ISO_C11` badge URL).
5. **`sn-xtask` hardcoded refs:** `lib.rs` (`unix_o_nofollow` count: `12` today, `9` after deleting `srx-sn/{lib,main}.rs` and moving `sn-bridge/codegen.rs`), `gates.rs` (`tasks.yaml`, `BootstrapReceipt` schema), `g2.rs` (`tasks.yaml` + `edit_tasks.yaml`), `bench.rs`, `release.rs` (`RELEASE_BINS`, `sn-bridge` smoke tests), `sn_diff.rs`, `main.rs`, and `verify.rs`.
6. **`sn-site`, `brand/`, and CI:** `crates/sn-site/src/{waves,ingest}.rs`, `brand/narrative.yaml` (`ISO C11` sync), `.github/workflows/ci.yml` (`11` hardcoded `crates/srx-sn/...` verify steps, `sn-verify` jobs, `sn-island-boot`), and [the advisory timing workflow](../.github/workflows/timing.yml) (`ct_g17_2`).

## Alternatives Considered

### Alternative A: Pass-by-Pass Hybrid `srx-sn` via New `sn-ffi` Crate

* **Pros:** Mirrors Prangri's `pn-ffi` seam per compiler pass.
* **Cons:** Forces serialization and C-ABI glue across AST, HIR, and SSA IR graphs, introducing an `unsafe` leaf deleted immediately after `G8`.
* **Reason for Rejection:** High throwaway glue cost without accelerating `G8`.

### Alternative B: Permanent Rust `srx-sn` Oracle or Rust Stage 0 Seed

* **Pros:** Avoids maintaining a generated ISO `C11 ∩ C23` seed file.
* **Cons:** Preserves permanent dual-language compiler maintenance and forces `rustc`/`cargo` on every clean checkout.
* **Reason for Rejection:** Fails the single-canonical-`.sn`-compiler and offline zero-`cargo` bootstrap goals.

### Alternative C: Single Big-Bang Cutover at `v0.4.0`

* **Pros:** Avoids staggered transition states.
* **Cons:** Delays stdlib, bridge, and verifier parity checks until `G8` closes and prevents isolating single-crate regressions.
* **Reason for Rejection:** Increases rollback blast radius compared to phased per-crate cutover.

### Alternative D: New Leaf Crates (`sn-crypto-leaf`, `sn-bridge-host`) or Unified `sn-host-leaf`

* **Pros:** Clean crate names or minimal crate count.
* **Cons:** New crate names churn `.srx/gates.yaml` (`G17.1`, `G17.2`, `G17.4`), `ci.yml` (`ct_g17_2`), and Cargo imports. One unified crate mixes `no_std` `-fno-lto` MCU crypto with `std` `catch_unwind` host FFI.
* **Reason for Rejection:** Shrink-in-place `crates/sn-sys` and `crates/sn-bridge` preserves gate evidence paths and isolates crypto from `std` unwinding.

### Alternative E: Reorient `ADR-0009` to Dual-Lane C23/C++23 + FTLC and Full `stage0.cc`

* **Pros:** Single-hop bootstrap with no pruned entrypoint subset and optional single-process FTLC host speed.
* **Cons:** Collides with [c23-backend.md](./c23-backend.md) (`ADR-0010`), breaks the 6-target `.srx/c11-toolchains.yaml` single-`flags` schema (MSVC `/std:c++23preview` needs `19.43`, `/std:clatest` is C-only), introduces FTLC early-stage instability ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)), and yields an unauditable `30–60k` LOC generated seed.
* **Reason for Rejection:** Separating `ADR-0009` from `ADR-0010`, keeping `C11 ∩ C23` via `c23-backend.md`, keeping FTLC out-of-band, and pruning `stage0_min.c` preserves buildability and auditability.

### Alternative F: Move `cvc5`/Sanitizers/Cache into `sn-xtask` and Build a 10-Op Worker Daemon

* **Pros:** Eliminates `crates/sn-verify` and exposes one daemon for batch and editor calls.
* **Cons:** Bloats repo-governance `sn-xtask` with solver logic, breaks standalone `sn-verify`, and duplicates `crates/srx-sn/src/mcp.rs` framing plus batch CLI flags.
* **Reason for Rejection:** Shrink-in-place `crates/sn-verify` and reusing `mcp.rs` for a 3-op LSP worker avoids duplication and keeps layering clean.

## Risks & Mitigations

| Risk | Likelihood / Impact | Mitigation |
| :--- | :--- | :--- |
| **`stage0_min.c` seed poisoning or post-retirement miscompilation** | Low / Critical | Keep `N-1` `stage0_min.c` immutable in Git; CI blocks PRs editing both `stage0_min.c` and `compiler/srx-sn/`; require 3-CC DDC receipts + signed tag `v0.4.0-rust-oracle-eol`. |
| **`srx-sn worker --stdio` crash-loop, hang, or OOM DoS** | Medium / High | Reuse `mcp.rs` caps (`8 MiB` frame, `64` headers, depth `64`), `50 MiB` LRU eviction (`G15`), `5 s` timeout, version-based cancellation, and max-`3` restart circuit breaker. |
| **`G1` (`> 100 ms`) or `sn-island` (`> 204,800 B` gz) regression on cutover** | Medium / High | Hard-block Phase 2 default flip until 3-OS release `G1` benchmark and `sn-site check --island-dir` pass with `<= 204,800 B` gzip. |

## Non-Functional Requirements

* **Security:** `SN-INV-01` keeps `PqcEngine`, `Secret<T>`, `zeroize`, `entropy`, `McuStaticVault`, `HostOsSlab`, and `ct_eq_bytes` exclusively inside `-fno-lto` `crates/sn-sys`. All worker and CLI diagnostics obey `K-INV-12`. Clean-checkout `stage0_min.c` builds work offline (`ADR-0006`) with zero `rustc`/`cargo`.
* **Performance:** `G1` warm `10k LOC` check `p99 <= 100 ms` across 3 OSes. Worker LRU cache `<= 50 MiB` (`G15`). `sn_island.wasm` `<= 204,800 B` gzip.
* **Rollout and Rollback:** Soak spans `1` minor release (or `>= 30` days and `50` green 3-OS commits) with `stderr` deprecation warnings on `=rust` overrides. Post-retirement `=rust` exits `4` (`SRX_ERR_ORACLE_RETIRED`).

## Detailed Implementation Plan

### Phase 0 — Governance, Leaf Shrink Prep, and Asset Relocation

Repo stays 100% buildable under ISO C11/Rust throughout `ADR-0010` Phase 0 ([c23-backend.md](./c23-backend.md)).

1. **`adr/0009-oracle-retirement.md` (Create) and [adr/README.md](../adr/README.md) (Modify):** Codify shrink-in-place leaves, 3-step lifecycle, `stage0_min.c` rules, 3-op worker, and `exit 4` (`SRX_ERR_ORACLE_RETIRED`). Register `ADR-0009`.
2. **[design/roadmap.md](./roadmap.md), [design/shulni.md](./shulni.md), and `specs/sn.md` (Modify):** Add new `§4` (Crate-by-Crate Retirement & Rollback Matrix) to `design/roadmap.md`. Update `design/shulni.md` `§1` (backend ladder) and `§8` (workspace crates). Document `exit 4` (`SRX_ERR_ORACLE_RETIRED`) in `specs/sn.md` §6.
3. **`plan/tasks/t-v04-oracle-leaves.md`, `t-v04-oracle-assets.md`, `t-v04-oracle-decouple.md`, `t-v04-oracle-retire.md` (Create) and [plan/README.md](../plan/README.md) (Modify):** Add downstream tasks under `e-v04-selfhost-lsp` without touching `t-v01-hw-probes`, `t-v02-prangri-10`, or `t-v03-sharbh-core`. Run `cargo xtask plan sync`.
4. **`crates/sn-sys/` and `crates/sn-base/` (Modify):** Move full `crates/sn-base/src/crypto.rs` (`Secret`, `PqcEngine`, `CryptoSuite`, `CryptoError`, `PqcEnvelopeHeader`, `PqcVersionFloor`, `TargetProfile`, `ct_eq_bytes`, constants, validators) into `-fno-lto` `crates/sn-sys`. Keep `entropy.rs` and `wipe.rs` inside `crates/sn-sys`. Remove `sn-base` from `crates/sn-sys/Cargo.toml`. Freeze non-crypto features in Rust `crates/sn-base` and `crates/sn-sys`.
5. **`crates/sn-bridge/` (Modify):** Inline minimal `BufLease`/status/`SRX_ABI_VERSION` items in `crates/sn-bridge/src/runtime.rs` and `schema.rs`. Remove `sn-base` from `[dependencies]` and `srx-sn` from `[dev-dependencies]` in [crates/sn-bridge/Cargo.toml](../crates/sn-bridge/Cargo.toml). Keep `SRX_BACKEND_<CRATE>` routing inside host `crates/sn-bridge`.
6. **`crates/srx-sn/{probes,wave1,wave3,wave4,bench,tests}/` (Move):** Move to repo-level `probes/`, `wave1/`, `wave3/`, `wave4/`, `bench/llm/{tasks.yaml,edit_tasks.yaml}`, and `tests/compiler/`. Migrate `G1`, `G3`, `G7`, `G10`, `G17.3`, `G17.6` tests to CLI-driven conformance harnesses.
7. **[.srx/gates.yaml](../.srx/gates.yaml) (Modify, `18 + 7` unchanged):** Update relocated `evidence:` paths, point `G17` to `crates/sn-sys/src/crypto.rs`, and plan `G15` redirect to `compiler/srx-sn/src/guide.sn`.
8. **[crates/sn-xtask/src/gates.rs](../crates/sn-xtask/src/gates.rs), [g2.rs](../crates/sn-xtask/src/g2.rs), and [bench.rs](../crates/sn-xtask/src/bench.rs) (Modify):** Update hardcoded paths for `probes/`, `tasks.yaml`, and `edit_tasks.yaml`. Add `BootstrapReceipt` `schema_version=2` in `gates.rs` for multi-compiler receipts sharing an `os`.
9. **[crates/srx-sn/src/pkg.rs](../crates/srx-sn/src/pkg.rs) and `stdlib/sn-base/sn.toml` (Modify):** Add optional `license` string parsing to `sn.toml`. Declare `Apache-2.0 WITH LLVM-exception` in `stdlib/sn-base/sn.toml` and `stdlib/sn-base/LICENSE`.

### Phase 1 — Consumer Decoupling and `sn-verify` / `sn-island` Cutover

1. **`compiler/srx-sn/src/{main,guide,studio_wasm,stage0_entry}.sn` (Create) and `stdlib/sn-bridge/{sn.toml,sn.lock,src/schema.sn,src/codegen.sn,src/pqc_mtu.sn}` (Create):** Port `sn-bridge` pure modules (`schema.rs`, `codegen.rs`, `pqc_mtu.rs`, lint, routes) to `.sn`. Implement 3-op `srx-sn worker --stdio` reusing `mcp.rs` framing/limits (`50 MiB` LRU, `5 s` timeout, cancellation). Implement `inspect-wave --json`, `guide --json`, and `SRX_SN_BACKEND` / `SRX_BACKEND_SN_VERIFY` switches (`stderr` deprecation warning on `=rust`).
2. **`tools/sn-verify/src/{lib,domain,analyzer,falsify,smt2,report}.sn` (Create) and `crates/sn-verify/` (Modify):** Shrink `crates/sn-verify` in place to host runner (`cvc5.rs`, `cache.rs`, `soundness.rs`, CLI) invoking `tools/sn-verify` via stdio JSON. Remove `srx-sn` from `crates/sn-verify/Cargo.toml`. Keep `crates/sn-xtask/src/verify.rs` as a thin wrapper.
3. **`crates/sn-lsp/` and `crates/sn-reg/` (Modify):** Switch `crates/sn-lsp/src/analysis.rs` to supervise `srx-sn worker --stdio` (max-`3` restarts, overlay replay) and remove `srx-sn` from `crates/sn-lsp/Cargo.toml`. Replace `srx_sn::ir::TargetProfile` and `srx_sn::pkg` in `crates/sn-reg/src/resolver.rs` with a local parser and remove `srx-sn` from `crates/sn-reg/Cargo.toml`.
4. **`crates/sn-island/` and `crates/sn-site/` (Modify):** Compile `studio_wasm.sn` via `Backend Tier 2` (`sn-emit-wasm` with DCE) directly to freestanding `target/island/sn_island.wasm` (`<= 204,800 B` gzip, 8 flat exports). Keep `sn-island-boot` without `srx-sn` in `crates/sn-island/Cargo.toml`. Replace in-process `srx_sn` calls in `crates/sn-site/src/{waves,ingest}.rs` with `srx-sn inspect-wave --json` and `guide --json`; remove `srx-sn` from `crates/sn-site/Cargo.toml`.
5. **[crates/sn-xtask/src/docs.rs](../crates/sn-xtask/src/docs.rs), [release.rs](../crates/sn-xtask/src/release.rs), [sn_diff.rs](../crates/sn-xtask/src/sn_diff.rs), [main.rs](../crates/sn-xtask/src/main.rs), and `brand/narrative.yaml` (Modify):** Update `docs.rs` (`load_workspace_crates` to read `.sn` manifests; dynamic badge URL per [c23-backend.md](./c23-backend.md)), `release.rs` (`RELEASE_BINS` and `sn-bridge` smoke checks), `sn_diff.rs` (binary lookup), and `main.rs` (`compiler build`).

### Phase 2 — `stage0_min.c`, 3-CC DDC, and Shadow Parity Soak (`v0.4.0`)

Prerequisite: [c23-backend.md](./c23-backend.md) Phase 0 escaping and `CcDriver` hygiene pass; `.srx/c11-toolchains.yaml` keeps its 6 targets unchanged.

1. **`bootstrap/stage0/stage0_min.c` (Create in separate PR):** Commit pruned ISO `C11 ∩ C23` seed emitted from `compiler/srx-sn/src/stage0_entry.sn`. Enable seed-poisoning PR check in `sn-xtask` and `.github/workflows/ci.yml`.
2. **`fuzz/c11/` (Create) and [fuzz/Cargo.toml](../fuzz/Cargo.toml) (Modify):** Add `clang -fsanitize=fuzzer,address,undefined` harnesses for the 6 compiler targets; retain `lsp_json`, `reg_bundle`, and `bridge_abi` in `fuzz/Cargo.toml`.
3. **`.github/workflows/ci.yml` (Modify):** Update 11 `crates/srx-sn/...` steps, `sn-verify`, `sn-island-boot`, `ct_g17_2`, 3-CC DDC receipts, air-gapped zero-`cargo` `cc` bootstrap job, and zero-legacy-env soak gate.
4. **Shadow Parity and Default Flip:** Run 30 days / 50 green 3-OS commits verifying `G1 <= 100 ms`, `G9`, `G10`, `sn-verify` `500`-case soundness, and `sn_island.wasm <= 204,800 B` gzip. Flip defaults to `.sn`.

### Phase 3 — Post-Soak Oracle Retirement (`v0.4.1`–`v1.0.0`)

1. **Tag `v0.4.0-rust-oracle-eol` (Signed Git Tag):** Preserve immutable Rust oracle history for forensic bisection.
2. **`crates/srx-sn/`, `crates/sn-base/`, `crates/sn-island-sys/`, and non-leaf `crates/sn-sys/` + `crates/sn-bridge/` (Delete / Shrink):** Remove `srx-sn` and `sn-base` from `[workspace].members` in [Cargo.toml](../Cargo.toml). Note `crates/sn-verify` remains in `[workspace].exclude` (shrunk host runner). Delete `crates/sn-island-sys/` and `crates/sn-island/src/lib.rs` (keeping `sn-island-boot`). Delete `crates/sn-bridge/src/{codegen.rs,pqc_mtu.rs,main.rs}` after `.sn` parity.
3. **[REUSE.toml](../REUSE.toml) and [crates/sn-xtask/src/docs.rs](../crates/sn-xtask/src/docs.rs) (Modify):** Remove `"crates/sn-base/**"` and `"crates/srx-sn/**"` from `REUSE.toml` and update `check_sovereignty_guards` (`docs.rs:623-628`).
4. **[crates/sn-xtask/src/lib.rs](../crates/sn-xtask/src/lib.rs) (Modify):** Verify `workspace_o_nofollow_definitions_are_linux_arm64_safe` matches exact surviving count (`def_count < 9` remains satisfied at `9` after removing `srx-sn/{lib,main}.rs` and `sn-bridge/codegen.rs`; adjust to `8` if `sn-verify/src/lib.rs` merges into `main.rs`).
5. **Enforce `exit 4` (`SRX_ERR_ORACLE_RETIRED`):** Fail closed on any retired `=rust` override across `srx-sn`, `sn-xtask`, and `crates/sn-bridge`.

### Verification Plan

* **Repo Checks:** Run `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask agents check`, and `cargo xtask gates check`.
* **Site and Island Budget:** Run `cargo run --release --manifest-path crates/sn-site/Cargo.toml -- check --repo . --verify-target website --verify-target gh-pages --island-dir target/island` (`0` broken links; `sn_island.wasm <= 204,800 B` gzip).
* **Workspace and Lints:** Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace -- --skip ten_thousand_loc`.
* **Constant-Time PQC (`G17.2`):** Run `cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1` on a quiet machine for gate evidence. Hosted CI reports the same tests without blocking a change.
* **3-CC DDC and Fixed Point (`G8`):** Run `cargo xtask gates check-bootstrap-receipts <receipts-dir>` (`schema_version=2`). Confirm `Stage 2b_src == Stage 2c_src` matches `Rust Stage 1` across `GCC`, `Clang`, and native `MSVC` on 3 OSes.
* **Offline Zero-`cargo` Build:** Run `cc -std=c11 -O2 -o stage1_min bootstrap/stage0/stage0_min.c && ./stage1_min emit-c11 compiler/srx-sn/src/main.sn -o stage2a.c` with zero network and zero `rustc`/`cargo` on `PATH`.
* **Targeted New-Behavior Tests:** (1) Worker crash-and-restart replay (asserts recovery on crashes 1–3 and read-only degrade on crash 4); (2) `50 MiB` LRU eviction; (3) `K-INV-12` scrub on worker diagnostics; (4) seed-poisoning PR check (rejects dual-edit PR, passes seed-only PR); (5) retired `=rust` returns exit `4` with `SRX_ERR_ORACLE_RETIRED`; (6) `studio_wasm.sn` 4-mode output parity against retired `sn-island`.
* **Performance and Fuzz Smoke (`G1`, `v1.0.0` GA):** Assert warm `10k LOC` check `p99 <= 100 ms` on 3 OSes. Run `fuzz/c11/` smoke checks in Phase 2 (`10M` runs required at `v1.0.0` GA).

---

*Drafted with EGM*
