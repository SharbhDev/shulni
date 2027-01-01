# Shulni Rust-Oracle-to-Canonical-.sn Migration and Retirement Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Superseded (by [rfc-oracle-retirement.md](./rfc-oracle-retirement.md))
* **Date:** `2026-12-27`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Roadmap](./roadmap.md) | [Architecture](./shulni.md) | [DEFERRED.md](../DEFERRED.md) | [Plan DAG](../plan/README.md) | [ADR Index](../adr/README.md) | [Gates Ledger](../.srx/gates.yaml)

---

## Overview

Shulni (`sn` / `.sn`) currently maintains Rust bootstrap crates alongside native `.sn` stdlib packages and a bounded self-host compiler in `crates/srx-sn/wave4/selfhost/`. This brief defines a formal Rust-oracle-to-canonical-`.sn` migration, parity-cutover, Stage 0 seed, and retirement contract modeled on `SharbhDev/prangri` (`ADR-0003` and `ADR-0004`), delivered later through `ADR-0009`, an updated matrix in [design/roadmap.md](./roadmap.md), and `plan/` tasks.

Because Shulni hosts both a self-hosting compiler and constant-time cryptography (`SN-INV-01`), Prangri's whole-crate deletion rule does not transfer directly. This brief adapts that pattern with permanent Rust/C leaf splits, a minimal frozen ISO C11 Stage 0 seed (`bootstrap/stage0/stage0_min.c`), a persistent stdio worker seam for `sn-lsp` and `sn-site`, and fail-closed per-crate rollback switches.

```mermaid
flowchart LR
    P0["Phase 0: Leaf Split and Asset Relocation"] --> P1["Phase 1: Worker Seam and Tier 2 WASM"]
    P1 --> P2["Phase 2: G8 Cutover and stage0_min.c DDC"]
    P2 --> P3["Phase 3: Post-Soak Retirement and sn-verify"]
```

---

## Analysis

### Ideal Final Result

Every language, stdlib control-plane, verifier, and bridge-schema surface has one canonical `.sn` source of truth. A small, frozen ISO C11 seed (`bootstrap/stage0/stage0_min.c`) bootstraps the full compiler deterministically across GCC, Clang, and MSVC on 3 OSes. Remaining Rust host tools keep `#![forbid(unsafe_code)]` behind a uniform CLI and stdio worker seam. Constant-time crypto (`SN-INV-01`) and `catch_unwind` FFI guards (`G16`) live in minimal permanent Rust/C leaf crates.

### Critical Findings and Blockers (7-Lens Goldfish Review)

* **Blocker 1 — Whole-crate `sn-sys` and `sn-base` migration breaks `SN-INV-01` and `G17.1`–`G17.4`:** `crates/sn-sys/src/lib.rs` exports constant-time PQC and crypto modules (`aead`, `digest`, `ed25519`, `mldsa65`, `mlkem768`, `sha3`, `slhdsa`, `x25519`, `wipe`, and `vault::McuStaticVault` with raw `[u8; 32]` secrets). By contrast, `stdlib/sn-sys/src/vault.sn` (`McuVault8`) stores policy metadata only. `crates/sn-base/src/crypto.rs` contains `ct_eq_bytes`. The [advisory timing workflow](../.github/workflows/timing.yml) runs `ct_g17_2` without failing CI. Use a quiet machine for timing receipts. [.srx/gates.yaml](../.srx/gates.yaml) anchors `G17.1`, `G17.2`, and `G17.4` in `sn-sys`. Both crates must split before retirement: move pure control-plane state machines to `stdlib/sn-sys` and `stdlib/sn-base`, and extract crypto/zeroize/`McuStaticVault`/`HostOsSlab`/`ct_eq_bytes` to a permanent `-fno-lto` leaf (`crates/sn-crypto-leaf` or `srx-pqc-sys`).
* **Blocker 2 — Whole-crate `sn-bridge` migration cannot implement `catch_unwind` or Rust layout checks:** `crates/sn-bridge/src/runtime.rs` calls `std::panic::catch_unwind` in `dispatch_checked` and enforces compile-time Rust `size_of`/`offset_of!` assertions required by `G16`. Shulni forbids unwinding exceptions. Split `sn-bridge` into canonical `.sn` (`stdlib/sn-bridge`: seam schemas, granularity linter, C11 `abi/*.h` codegen, `pqc_mtu`, and route policies) plus a permanent thin Rust host guard (`crates/sn-bridge-host`).
* **Blocker 3 — Cold CLI spawns for `sn-lsp` break `G1` (`p99 <= 100 ms`):** `crates/sn-lsp/src/analysis.rs` (`4,914` LOC) traverses `srx_sn` AST, IR, diagnostics, and package structures directly in memory. Cold-spawning a CLI subprocess per keystroke violates `G1` on `10k LOC` or forces full AST/IR serialization on every edit. Add a persistent framed stdio worker (`srx-sn worker --stdio`) that holds warm SCC caches and package overlays in RAM while keeping `unsafe_code = "forbid"`.
* **Blocker 4 — Fixed-point determinism is not DDC, and static buffers block `G1`:** Running `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` proves cross-OS determinism and fixed-point idempotence, not David Wheeler's Diverse Double-Compiling (DDC). True DDC compares independent compiler lineages (`Stage 1 Rust` vs `stage0_min.c` built with GCC, Clang, and MSVC) on identical `.sn` compiler source. In addition, `crates/srx-sn/wave4/selfhost/` uses tiny static buffers (`SRC_CAP=4096`, `TOK_CAP=1024`, `OUT_CAP=16384`, `FN_CAP=32` in [DEFERRED.md](../DEFERRED.md)), whereas `crates/srx-sn/src/main.rs` allows `16 MiB` files. Full `.sn` `srx-sn` needs arena-backed host scaling (`! {Alloc}`) and 3-OS `G1` benchmarking before the default flip.
* **Major 1 — Live API drift already exists between Rust and `.sn` stdlib:** `stdlib/sn-base/sn.toml` (`0.2.0`) and `crates/sn-base/Cargo.toml` (`0.0.1`) diverge in both directions. `stdlib/sn-base` defines `InlineBuf`, `InlineStr`, and fixed `FrameArena256`/`SlabPool16`, while `crates/sn-base` defines generic `FrameArena<N>`, `SlabPool<N>`, `trap_*_i64`, and `PqcEngine`. Enforce a strict feature freeze on Rust oracle crates once shadow parity starts, plus 1:1 exported surface parity before Step 2 default flip.
* **Major 2 — `sn-island` `Backend Tier 2` WASM size cap (`204,800 B` gzip):** `crates/sn-site/src/verify.rs` enforces `ISLAND_WASM_GZIP_HARD_CAP = 204_800 B`. Minimal 4-module `wave4/selfhost` already emits `stage2_core.wasm = 260,709 B` raw. Full `.sn` studio compiled through `Backend Tier 2` (`sn-emit-wasm`) must pass `<= 204,800 B` gzip and `sn-site check --island-dir` before Rust `srx-sn` retires.
* **Major 3 — `sn-verify` mixes pure analysis with host process control:** `crates/sn-verify/src/lib.rs` combines pure static analysis (`domain.rs`, `analyzer.rs`, `smt2.rs`, `report.rs`) with host OS orchestration (`cvc5.rs` subprocesses, `O_NOFOLLOW` filesystem cache, and `500` C11+UBSan differential runs). Stage `sn-verify` migration directly after `G8` so it imports native `.sn` `srx-sn` IR modules, and keep external `cvc5`/C11 process execution in `sn-xtask` or a thin `! {Io, Timer, BlockFfi}` host runner.
* **Nit — Rollback environment variable scope:** `crates/sn-bridge/src/schema.rs` and [.srx/gates.yaml](../.srx/gates.yaml) already use `SRX_BACKEND_<CRATE>=rust|sn` (for example `SRX_BACKEND_SRX_LINT=rust`). Reserve `SRX_SN_BACKEND=rust|sn` strictly for the `srx-sn` compiler binary and use `SRX_BACKEND_<CRATE>=rust|sn` for per-crate transitions. Fail closed (exit code `3`) if `=rust` is set for a retired crate.

### Concrete Codebase Couplings to Resolve Before Retirement

1. **Canonical non-Rust assets inside `crates/srx-sn/`:** Relocate `bench/llm/tasks.yaml`, `probes/{blood,rp2350}/main.sn`, `wave1/`, `wave3/`, `wave4/`, and conformance fixtures out of `crates/srx-sn/`. Update [.srx/gates.yaml](../.srx/gates.yaml) evidence paths (keeping exact `18 + 7` gate, `6` toolchain, and `30` task counts), `crates/sn-xtask/src/gates.rs`, `crates/sn-xtask/src/g2.rs`, `crates/sn-site/src/`, and `.github/workflows/ci.yml`.
2. **Additional Cargo library consumers:** Beyond `sn-verify`, `sn-lsp`, `sn-reg`, `sn-site`, and `sn-island`, both `fuzz/Cargo.toml` (9 `libfuzzer-sys` targets linking `srx-sn`, `sn-lsp`, `sn-reg`, and `sn-bridge`) and `crates/sn-bridge/Cargo.toml` (`[dev-dependencies] srx-sn`) link Rust `srx-sn`.
3. **`sn-xtask` hardcoded `O_NOFOLLOW` count test:** `crates/sn-xtask/src/lib.rs` asserts `def_count >= 9` across `crates/*/src/**/*.rs`. Deleting `crates/srx-sn` (2 definitions) and `crates/sn-verify` (1 definition) breaks this check until updated.
4. **`sn-xtask` hardcoded verifier build:** `crates/sn-xtask/src/verify.rs` builds `crates/sn-verify/Cargo.toml` directly. Add `SRX_BACKEND_SN_VERIFY=rust|sn` routing before cutover.
5. **`sn-site` library calls and workspace scan:** `crates/sn-site/src/waves.rs` and `ingest.rs` call `srx_sn` directly (`check_source`, `emit_c11`, `build_sidecar`, `guide`, `sha256_hex`), and `collect_workspace_crates` scans Rust `Cargo.toml` members for `crates/sn-base`'s `Apache-2.0 WITH LLVM-exception`. Add `srx-sn inspect-wave --json` and `srx-sn guide --json`, and update `sn-site` to read `.sn` manifests directly.
6. **`sn-reg` Cargo dependency:** `crates/sn-reg/src/resolver.rs` imports `srx_sn::ir::TargetProfile` and `srx_sn::pkg`. Decouple via `srx-sn pkg-resolve --json` or a local manifest parser until `sn-reg` migrates post-`v0.4.0`.
7. **`sn-island` and `sn-island-sys` WASM coupling:** `crates/sn-island/src/lib.rs` calls `srx_sn` in-process for `wasm32-unknown-unknown`. Replace with `.sn` studio compiled by `Backend Tier 2` (`sn-emit-wasm`) matching the 8 C-ABI exports in `crates/sn-island-sys/src/lib.rs` under `204,800 B` gzip.
8. **License and CI continuity:** Carry `Apache-2.0 WITH LLVM-exception` normatively in `stdlib/sn-base/sn.toml` and `stdlib/sn-base/LICENSE`. Update `.github/workflows/ci.yml` `supply-chain` and sanitizer jobs for remaining Rust manifests and `stage0_min.c`.

### Inventive Contradictions and Transforms

| ID | Contradiction | Transform Pattern | Proposed Design |
| :--- | :--- | :--- | :--- |
| **C1** | Full compiler features vs. small auditable `stage0.c` seed (full compiler emits ~30–60k LOC generated C11). | Segmentation, Taking Out, Prior Action | Split `.sn` `srx-sn` into a frozen minimal C11-only kernel (`bootstrap/stage0/stage0_min.c`, ~8–12k LOC C11) and full `srx-sn`. Chain: `CC(stage0_min.c) -> stage1_min -> full Stage 2a -> full Stage 2b == Stage 2c`. |
| **C2** | Zero `unsafe` / zero Cargo coupling vs. `G1` `p99 <= 100 ms` warm latency in `sn-lsp`. | Continuity of Useful Action, Intermediary | Run a persistent framed stdio worker (`srx-sn worker --stdio`) holding warm SCC caches and package overlays in memory, serving `sn-lsp`, `sn-site`, `sn-xtask`, and agent harnesses. |
| **C3** | One canonical `.sn` source for `sn-sys`/`sn-bridge` vs. permanent `SN-INV-01` crypto exclusion and `G16` `catch_unwind`. | Taking Out, Local Quality | Split pure control-plane/schema modules (`stdlib/sn-sys`, `stdlib/sn-bridge`) from permanent leaves (`crates/sn-crypto-leaf` built `-fno-lto`, `crates/sn-bridge-host`). |
| **C4** | Retiring Rust `crates/srx-sn` vs. ongoing DDC trust and `10M` `v1.0.0` fuzz runs. | Dynamics, Parameter Changes | Run `clang -fsanitize=fuzzer,address,undefined` directly against `.sn`-emitted C11 compiler objects, enforce 3-CC (`GCC`/`Clang`/`MSVC`) DDC on `stage0_min.c`, and retain signed immutable tag `v0.4.0-rust-oracle-eol`. |

### Secondary Trade-Offs

* **Contributor build ergonomics:** After Rust `crates/srx-sn` retires, `cargo build --workspace` no longer builds the compiler. `cargo xtask compiler build` wraps `stage0_min.c -> Stage 2` into `target/sn-stage2/` using pinned `.srx/c11-toolchains.yaml` flags.
* **Shadow-phase CI duration:** Dual-running Rust and `.sn` across 3 OSes raises CI runtime. Bound soak to 1 minor release or at least 30 days and 50 green 3-OS commits, with a feature freeze on Rust oracle crates.
* **Persistent worker maintenance:** Deferring `sn-lsp` and `sn-reg` post-`v0.4.0` requires maintaining `srx-sn worker --stdio`. That same JSON seam serves `sn-site`, `sn-xtask`, and external agent harnesses.
* **C11 compiler UB surface:** Unlike Rust `srx-sn`, `stage0_min.c` executes as C11. Gate it on `G9` (`-std=c11 -pedantic-errors -Werror`, UBSan/ASan/MSan/TSan across GCC, Clang, and MSVC) plus C11 `libFuzzer`.

### Failure and Rollback Scenarios

1. **Post-retirement miscompilation:** Keep `N-1` known-good `bootstrap/stage0/stage0_min.c` immutable in Git. CI always bootstraps fresh from `stage0_min.c -> Stage 1_min -> Stage 2a -> Stage 2b == Stage 2c`. Use signed tag `v0.4.0-rust-oracle-eol` for deep bisection.
2. **Seed-poisoning PR risk:** Block PRs that edit `bootstrap/stage0/stage0_min.c` and `.sn` compiler logic together. Seed refresh PRs must compile the new seed using the previous seed on all 3 C11 toolchains with identical SHA-256 receipts and maintainer signature.
3. **Silent retired rollback flag:** Setting `SRX_SN_BACKEND=rust` or `SRX_BACKEND_<CRATE>=rust` after retirement must exit with code `3` and print the retirement version and `v0.4.0-rust-oracle-eol` tag.
4. **Air-gapped offline bootstrap (`ADR-0006`):** Add a CI check building `stage0_min.c -> Stage 2` with zero network access and zero `rustc`/`cargo` on `PATH`.
5. **Cross-OS LLP64 and line-ending drift:** Emit fixed-width `<stdint.h>` types only (`uint64_t`, `int64_t`, `uint32_t`, `uint8_t`, zero `long`), LF line endings, and enforce MSVC `/W4 /WX /permissive- /fp:strict`.
6. **`G1` latency regression after cutover:** Block Step 2 default flip unless `.sn`-compiled `srx-sn` passes `p99 <= 100 ms` on `10k LOC` across Linux, macOS, and Windows in release mode.

---

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Define a formal Rust-oracle-to-canonical-`.sn` migration, parity-cutover, and retirement contract (`ADR-0009`), matrix in [design/roadmap.md](./roadmap.md), and `plan/` tasks.
  * Migrate `sn-base` (control plane), `sn-sys` (control plane), `srx-sn` (whole compiler unit), `sn-bridge` (schema/codegen/policy), and `sn-verify` (pure analysis) to canonical `.sn`.
  * Extract permanent Rust/C leaves for `SN-INV-01` crypto (`crates/sn-crypto-leaf`) and `G16` `catch_unwind`/layout guards (`crates/sn-bridge-host`).
  * Adopt a 3-step lifecycle (shadow parity, default flip with one-restart rollback, retire duplicate Rust crate) and verify `stage0_min.c` via 3-OS / 3-CC DDC.
  * Preserve `unsafe_code = "forbid"`, `SN-INV-01`, `G1` `p99 <= 100 ms`, `Apache-2.0 WITH LLVM-exception` on `sn-base`, and zero delay to `SN-DEF-007`.
* **Out-of-Scope Non-Goals:**
  * Pass-by-pass `sn-ffi` C11 seam glue inside `srx-sn`.
  * Migrating `sn-lsp` or `sn-reg` before `v0.4.0` closes `G8`.
  * Migrating `sn-xtask`, `sn-site`, `@crypto_leaf`, OS shims, or arcade/flagship WASM crates to `.sn`.
  * Altering `.srx/gates.yaml` counts (`18 + 7`), `.srx/c11-toolchains.yaml` count (`6`), or `tasks.yaml` count (`30`).
  * Editing `adr/`, `design/roadmap.md`, or `plan/` files during this brainstorm turn.

---

## Alternatives Weighed

* **Pass-by-pass hybrid `srx-sn` via a new `sn-ffi` leaf crate:** Rejected by author: adds throwaway serialization and FFI glue across AST/IR passes and introduces `unsafe` leaf complexity without accelerating `G8`.
* **Permanent Rust `srx-sn` differential oracle or frozen in-tree Rust Stage 0 seed:** Rejected by author: keeps dual-language compiler maintenance alive permanently instead of converging on an ISO C11 bootstrap seed verified by 3-OS DDC.
* **Single big-bang cutover of all crates at `v0.4.0`:** Rejected by author: delays stdlib and bridge parity checks and removes independent per-crate rollback during soak.
* **Re-baselining `v0.1.0`–`v1.0.0` around migration waves or migrating `sn-xtask`/`sn-site`:** Rejected by author: disrupts the active `plan/` DAG and `SN-DEF-007` hardware runs, and adds host tooling churn outside core compiler value.

---

## Key Decisions & Staging for Next Steps

### Crate-by-Crate Retirement & Rollback Matrix

| Crate / Surface | Classification | Canonical `.sn` Target | Permanent Rust / C Leaf | Rollback Switch | Cutover Target | Prerequisite Gate(s) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`sn-base`** | Split and migrate | `stdlib/sn-base` (`Apache-2.0 WITH LLVM-exception`) | `ct_eq_bytes` -> `crates/sn-crypto-leaf` (`-fno-lto`) | `SRX_BACKEND_SN_BASE=rust\|sn` | `v0.4.0` | 1:1 API parity, `G9`, `G10`, `G17.5` |
| **`sn-sys`** | Split and migrate | `stdlib/sn-sys` (`entropy`, `reactor`, `spsc`, non-crypto `dtn`, policy `McuVault`) | `crates/sn-crypto-leaf` (`aead`, `digest`, `ed25519`, `mldsa65`, `mlkem768`, `sha3`, `slhdsa`, `x25519`, `wipe`, `McuStaticVault`, `HostOsSlab`) | `SRX_BACKEND_SN_SYS=rust\|sn` | `v0.4.0` (control plane); leaf permanent | `SN-INV-01`, `G5`, `G11`, `G12`, `G17.1`–`G17.4` |
| **`srx-sn`** | Whole-compiler migrate | `compiler/srx-sn` plus frozen `bootstrap/stage0/stage0_min.c` | None post-soak (tag `v0.4.0-rust-oracle-eol` retained) | `SRX_SN_BACKEND=rust\|sn` | `v0.4.0` (`G8`); retire post-soak | Asset move, 3-OS/3-CC DDC, `G1 <= 100 ms`, worker seam, `sn-island <= 204,800 B` gz, C11 `libFuzzer` |
| **`sn-bridge`** | Split and migrate | `stdlib/sn-bridge` (schema, ABI `.h` codegen, lint, `pqc_mtu`, routes) | `crates/sn-bridge-host` (`catch_unwind` + Rust `size_of`/`offset_of!`) | `SRX_BACKEND_SN_BRIDGE=rust\|sn` | `v0.4.0` | `G16` ABI and `catch_unwind` parity |
| **`sn-verify`** | Migrate (`V1`/`smt2`/`SARIF`) | `tools/sn-verify` (imports `.sn` `srx-sn` IR) | External `cvc5`/C11 runner in `sn-xtask` or thin host shim | `SRX_BACKEND_SN_VERIFY=rust\|sn` | `v0.4.1` (post-`G8`) | `500`-case differential soundness, `--strict-no-trap` |
| **`sn-lsp`** | Defer post-`v0.4.0` | Future `tools/sn-lsp` (`v1.x`) | Pure Rust via `srx-sn worker --stdio` | `SRX_SN_BACKEND=rust\|sn` | Post-`v0.4.0` | Worker `p99 <= 100 ms`, zero `srx-sn` Cargo dep |
| **`sn-reg`** | Defer post-`v0.4.0` | Future `tools/sn-reg` (`v1.x`) | Pure Rust via `srx-sn` CLI / local parser | `SRX_SN_BACKEND=rust\|sn` | Post-`v0.4.0` | Drop `srx_sn::pkg` Cargo dep, `ADR-0006` parity |
| **`sn-xtask`, `sn-site`, `sn-arcade*`, `sn-flagship*`** | Permanent Rust/WASM | N/A (`sn-island` moves to Tier 2 WASM to drop `srx-sn` dep) | Permanent pure Rust (`*-sys` WASM `cdylib` leaves) | N/A (`sn-site` honors `SRX_SN_BACKEND`) | Permanent | `sn-site` JSON CLI, `sn-xtask` test/path updates |

### 4-Phase Non-Blocking Staging Sequence

Leave `t-v01-hw-probes` (`SN-DEF-007`), `t-v02-prangri-10`, and `t-v03-sharbh-core` untouched on their existing DAG paths:

1. **Phase 0 — Structural Prep (parallel, zero hardware blocking):** Author `adr/0009-oracle-retirement.md`, update [design/roadmap.md](./roadmap.md) and [design/shulni.md](./shulni.md), extract `crates/sn-crypto-leaf` and `crates/sn-bridge-host`, close `sn-base`/`sn-sys` API drift, and move `probes/`, `wave1/`–`wave4/`, `bench/llm/tasks.yaml`, and test fixtures out of `crates/srx-sn/`.
2. **Phase 1 — Consumer Decoupling:** Add `srx-sn worker --stdio`, `srx-sn inspect-wave --json`, and `srx-sn guide --json` with `SRX_SN_BACKEND=rust|sn`. Decouple `sn-site`, `sn-lsp`, and `sn-reg` from the Rust `srx-sn` Cargo crate. Compile `.sn` compiler studio via `Backend Tier 2` (`sn-emit-wasm`) under `204,800 B` gzip.
3. **Phase 2 — `G8` Self-Host Cutover (`v0.4.0`):** Freeze `bootstrap/stage0/stage0_min.c`. Verify 3-OS / 3-CC (`GCC`, `Clang`, `MSVC`) DDC, `G1 <= 100 ms`, `G9` sanitizers, air-gapped no-`rustc` bootstrap, and C11 `libFuzzer` parity. Run shadow parity, then flip default with `SRX_SN_BACKEND=rust|sn`.
4. **Phase 3 — Post-Soak Retirement and `sn-verify` (`v0.4.1`–`v1.0.0`):** Tag signed `v0.4.0-rust-oracle-eol`, delete retired Rust oracle crates, update `sn-xtask` `O_NOFOLLOW` test and `sn-site` inventory, enforce fail-closed exit `3` on retired `=rust` flags, and migrate `sn-verify` onto `.sn` `srx-sn` IR.

### Open Decisions for Author Confirmation

1. Confirm splitting `sn-sys` and `sn-base` (`ct_eq_bytes`) into permanent `-fno-lto` `crates/sn-crypto-leaf` (or `srx-pqc-sys`) and splitting `sn-bridge` into permanent `crates/sn-bridge-host`.
2. Confirm using a minimal frozen C11 seed (`bootstrap/stage0/stage0_min.c`, ~8–12k LOC C11) plus signed tag `v0.4.0-rust-oracle-eol` and C11 `libFuzzer` instead of a full-compiler `stage0.c`.
3. Confirm standardizing `srx-sn worker --stdio` for `sn-lsp`/`sn-site` and scoped rollback variables (`SRX_SN_BACKEND` plus `SRX_BACKEND_<CRATE>`, exiting `3` after retirement).
