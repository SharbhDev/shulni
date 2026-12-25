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
| `SN-DEF-008` | `specs/sn.md` §11, `G8` | `v0.4.0` | `t-v04-selfhost` | `wave4/selfhost/` hosts a zero-recursion pure-`.sn` compiler with static buffers (`SRC_CAP=4096`, `TOK_CAP=1024`, `OUT_CAP=16384`, `FN_CAP=32`, `STMT_CAP=256`, `EXPR_CAP=512`), `mod`/`use`/`pub use`, `const`, `struct` (nested fields and array fields), `enum` (qualified and unqualified unit variants), typed `U8`/`U16`/`U32`/`U64`/`I8`/`I16`/`I32`/`I64`/`Bool`/`Unit` scalars, `Result`/`Option` (scalar and struct payloads), `?`, `match`, fixed arrays, array literals, multi-arg calls, `if`/`else if` statements and `EX_IF` value expressions, `loop`/`for`/`while`, `&T`/`&mut T`, hex/bin/underscore ints, bitwise/unary ops (including unary `-`), all 10 compound assignments (including `arr[i]` and `s.arr[i]`), `if`/`else if` tail returns, `extern fn`, C11 keyword `signed` escaping (`put_var_ident`), proof-guided `@no_trap` divisors and shifts with `const` operands, `@trusted_extern`, `@allow_secret`, `@crypto_leaf`, and `requires-else` across 57 samples with Tier 1/Tier 2 digest parity. It deterministically self-compiles 22 verbatim production files (`lex.sn`, 5/5 `wave4/stage2/{cas,lexer,parser,checker,emitter}.sn`, `sn-base/{math,slice,crypto}.sn`, `sharbh-core/{agent,editor,kit,lint,vcs}.sn`, and `prangri-core/{core,diff,layout,platform,render,seam,shell,web}.sn`) and proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 bootstrap fixed point across all 4 compiler modules under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS (`Linux`, `macOS`, `Windows`) `Stage 2a == Stage 2b == Stage 2c` SHA-256 receipt parity via `cargo xtask gates check-bootstrap-receipts`. Full-language `srx-sn` rewrite in `.sn` closes `G8` in `v0.4.0`. |
