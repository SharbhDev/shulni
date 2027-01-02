# Shulni Deferred Enforcement Register (`DEFERRED.md`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Shrink-Only Baseline
* **Standard:** ASD-STE100 Issue 9
* **References:** [Roadmap](./design/roadmap.md) | [Feature Freeze](./features/freeze.md) | [Plan DAG](./plan/README.md) | [SN-P06 Empiricism](./principles/empiricism.md)

This register logs every live `v0.0.1` gap between Shulni specifications and current executable compiler enforcement. Entries shrink only as `plan/tasks/` close with tests.
Split an existing entry only to separate closure dates. Do not add new gaps during a split.

For `SN-DEF-008`, see the [bootstrap receipt archive](./bootstrap/receipts/). These receipts do not close `G8`.

| ID | Spec / Gate Ref | Target Version | Enforced By (When Closed) | Honest `v0.0.1` Status & Rationale |
| :--- | :--- | :--- | :--- | :--- |
| `SN-DEF-007` | `G0`, `G2`, `G5` | `v0.1.0` | [`t-v01-hw-probes`](./plan/tasks/t-v01-hw-probes.md) | Repeat the `G0` measurements with current code. The `7B` rerun and fresh Rust baseline remain open. Gate `G5` passed on the RP2350 SRAM receipt. |
| `SN-DEF-008` | `specs/sn.md` §11, `G8` | `v0.4.0` | `t-v04-selfhost` | `wave4/selfhost/` hosts a zero-recursion pure-`.sn` compiler inside the `256 KiB` SRAM and WASM budgets (`stage2_core.wasm = 246,278 B`, `15,866 B` headroom, `522,835 B` combined source). It supports `256`-function reachability (`143/256` functions), `768`-slot `put_expr` stacks, generics with monomorphization, unqualified enum `match`, `ensures` contracts, and `Secret<T>` (`SN-INV-01`). It supports `ct_eq(a, b)` (`srx_sn_ct_eq`), complete `SN-INV-01` secret checks, and float safety rejections (`ERR_FLOAT_OP = 48`, `ERR_FLOAT_COND = 49`). It enforces contract validation (`ERR_CONTRACT_INVALID = 50`), trap-mode `requires` lowering (`abort()`), and secret mutation checks. It supports tagged `enum` payloads, variant constructors, destructure `match` arms, and `Secret<T>` payload rejection (`ERR_SECRET_LEAK`). It supports closed static `interface`, `impl Interface for Type`, concrete and closed-interface method calls, zero-vtable C11 dispatchers, and `ERR_IFACE_MISMATCH`. It supports bounded generic functions (`<T: Interface>`), monomorphized generic method dispatch, nested generic calls, concrete-struct inference, and `SN-MEM-02` borrow-across-Yield rejection (`ERR_YIELD_BORROW = 44`). It enforces `SN-MEM-01` non-storable borrows (`ERR_BORROW_STORED = 45`), `SN-IR-03` lock-across-Yield checks (`ERR_LOCK_ACROSS_YIELD = 46`, `unlock`/`drop_guard`), and `SN-MEM-04` secret containers (`ERR_SECRET_CONTAINER = 47`). `emit.sn` compacts literal runs with `put_bytes_u64` and lowers `Yield` functions to `Frame_<mod><fn>_t` multi-block `switch (sn_frame.state)` state machines (`while (sn_done == 0u)`). It supports `Str`/`Bytes` slices (`srx_slice_t`, string literals, `.len`) and `F32`/`F64` scalar types (`float`/`double`). It supports `I8`–`I64`, unary `-`, `Handle<T>`, `const Bool`, nested `match`, struct-payload inference, multi-segment qualified calls, block `let-if`, and field borrows. It also supports proof-guided `@no_trap`, `@trusted_extern`, `@allow_secret`, `@crypto_leaf`, compound field-index assignments, and `requires-else`. `wasm.rs` pools scratch locals, emits native `i32` bounds checks and compound assigns, elides fresh composite `let` copies, and interns `8 B` rodata. It passes `108` samples with Tier 1 C11+UBSan and Tier 2 WASM digest parity. It deterministically self-compiles all `45/45` repository `.sn` files: `4/4` stdlib crates (`prangri-core`, `sharbh-core`, `sn-sys`, `sn-base`), `5/5` `wave4/stage2/*.sn`, and `5/5` wave1/wave3/probe files. It proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 fixed point across all `4/4` compiler modules under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS bootstrap parity via `cargo xtask gates check-bootstrap-receipts`. Full-language `srx-sn` rewrite in `.sn` closes `G8` in `v0.4.0`. |
| `SN-DEF-009` | `G17.1`, `G17.2` | `v0.3.0` | [`t-v03-sharbh-core`](./plan/tasks/t-v03-sharbh-core.md) | This row inherits the NIST ACVP and `dudect` runs from `SN-DEF-007`. These runs remain open. |
| `SN-DEF-010` | `G11` (device clause), `G14` | `v0.2.0` | [`t-v02-hw-probes`](./plan/tasks/t-v02-hw-probes.md) | `v0.1.0` ships without these device receipts. The RP2350 dual-core SPSC measurement and the Pi Zero 2 W measurement remain open. Gate `G5` passed on the RP2350 SRAM receipt. The `G11` compiler checks remain in `v0.1.0`. |

## Gate Closure

The [historical `G1` receipt](./bench/blood/RESULTS.md) predates the integer-semantics changes. Measure `G1` on the settled revision and a quiet host before it can pass.
The [hosted timing workflow](./.github/workflows/timing.yml) reports `G1` latency and `G17.2` Welch results without failing CI.
Use a quiet machine for timing receipts. Hosted results do not close either gate.

Keep a gate at `harness_ready` until the evidence meets every threshold clause.
Commit the receipt before you set the gate to `passed` in [the gate ledger](./.srx/gates.yaml).
Set `receipt` to its repository path. Record the measured revision in `commit` and the measurement date in `date`.
Use `measured` to compare the result with the threshold. Link any additional tests or receipts as evidence.
`cargo xtask gates check` requires all four fields and a receipt file in `HEAD`.
`cargo xtask plan check` warns when a done task contributes to a gate that has not passed.
