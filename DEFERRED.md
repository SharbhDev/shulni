# Shulni Deferred Enforcement Register (`DEFERRED.md`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Shrink-Only Baseline
* **Standard:** ASD-STE100 Issue 9
* **References:** [Roadmap](./design/roadmap.md) | [Feature Freeze](./features/freeze.md) | [Plan DAG](./plan/README.md) | [SN-P06 Empiricism](./principles/empiricism.md)

This register logs every live `v0.0.1` gap between Shulni specifications and current executable compiler enforcement. Entries shrink only as `plan/tasks/` close with tests.

| ID | Spec / Gate Ref | Target Version | Enforced By (When Closed) | Honest `v0.0.1` Status & Rationale |
| :--- | :--- | :--- | :--- | :--- |
| `SN-DEF-007` | `G0`, `G2`, `G5`, `G14`, `G17.1`–`G17.2` | `v0.1.0`–`v0.3.0` | `t-v01-hw-probes`, `t-v03-sharbh-core` | Harnesses exist; physical Pi Zero 2 W, `RP2350`, local `7B`–`14B` 3-arm LLM runs, and NIST ACVP / `dudect` hardware runs remain pending. |
| `SN-DEF-008` | `specs/sn.md` §11, `G8` | `v0.4.0` | `t-v04-selfhost` | `wave4/selfhost/` hosts a zero-recursion pure-`.sn` compiler inside the `256 KiB` SRAM and WASM budgets (`stage2_core.wasm = 215,750 B`, `46,394 B` headroom). It supports `256`-function reachability (`135/256` functions), `768`-slot `put_expr` stacks, generics with monomorphization, unqualified enum `match`, `ensures` contracts, and `Secret<T>` (`SN-INV-01`). It supports tagged `enum` payloads, variant constructors, destructure `match` arms, and `Secret<T>` payload rejection (`ERR_SECRET_LEAK`). It supports closed static `interface`, `impl Interface for Type`, concrete and closed-interface method calls, zero-vtable C11 dispatchers, and `ERR_IFACE_MISMATCH`. It supports `I8`–`I64`, unary `-`, `Handle<T>`, `const Bool`, nested `match`, struct-payload inference, multi-segment qualified calls, block `let-if`, and field borrows. It also supports proof-guided `@no_trap`, `@trusted_extern`, `@allow_secret`, `@crypto_leaf`, compound field-index assignments, and `requires-else`. `wasm.rs` pools scratch locals, emits native `i32` bounds checks and compound assigns, elides fresh composite `let` copies, and interns `8 B` rodata. It passes `78` samples with Tier 1 C11+UBSan and Tier 2 WASM digest parity. It deterministically self-compiles all `45/45` repository `.sn` files: `4/4` stdlib crates (`prangri-core`, `sharbh-core`, `sn-sys`, `sn-base`), `5/5` `wave4/stage2/*.sn`, and `5/5` wave1/wave3/probe files. It proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 fixed point across all `4/4` compiler modules under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS bootstrap parity via `cargo xtask gates check-bootstrap-receipts`. Full-language `srx-sn` rewrite in `.sn` closes `G8` in `v0.4.0`. |
