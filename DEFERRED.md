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
| `SN-DEF-008` | `specs/sn.md` §11, `G8` | `v0.4.0` | `t-v04-selfhost` | `wave4/selfhost/` hosts a zero-recursion pure-`.sn` compiler with static buffers (`SRC_CAP=4096`, `TOK_CAP=1024`, `OUT_CAP=16384`, `FN_CAP=32`, `STMT_CAP=256`, `EXPR_CAP=512`), `mod`/`use`/`pub use`, `const`, `struct` (nested fields and array fields), `enum` (qualified and unqualified unit variants), typed `U8`/`U16`/`U32`/`U64`/`Bool`/`Unit` scalars, `Result`/`Option` (scalar and struct payloads), `?`, `match`, fixed arrays, array literals, multi-arg calls, `if`/`else if` statements and `EX_IF` value expressions, `loop`/`for`/`while`, `&T`/`&mut T`, hex/bin/underscore ints, bitwise/unary ops, all 10 compound assignments, `if`/`else if` tail returns, `extern fn`, proof-guided `@no_trap` divisors (`!= 0`, `> N`, `>= 1`), `@trusted_extern`, `@allow_secret`, `@crypto_leaf`, and `requires-else` across 54 samples with Tier 1/Tier 2 digest parity. It deterministically self-compiles verbatim `lex.sn` (731 lines, bit-exact Stage 1 vs Stage 2 `lex_all` token parity), `wave4/stage2/{cas,lexer,parser,checker,emitter}.sn` (5/5), and `stdlib/sn-base/src/{math,slice,crypto}.sn`, and proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 bootstrap fixed point (`stage2b.c == stage2c.c`) for all 4 compiler modules (`lex.sn + parse.sn + check.sn + emit.sn`, bit-exact Stage 1 vs Stage 2 `emit_c11_buf` digest parity) under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS (`Linux`, `macOS`, `Windows`) `Stage 2a == Stage 2b == Stage 2c` SHA-256 receipt parity via `cargo xtask gates check-bootstrap-receipts`. Full-language `srx-sn` rewrite in `.sn` closes `G8` in `v0.4.0`. |
