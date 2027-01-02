# Verify Lane V2: Optional Out-of-Process `cvc5` (`QF_BV`) Proof Replay

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Date:** `2026-12-24`
* **Standard:** ASD-STE100 Issue 9
* **References:** [rfc-contracts-verify.md](./rfc-contracts-verify.md) | [rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) | [rfc-seam-contracts.md](./rfc-seam-contracts.md) | [SN-P05 Soundness](../principles/soundness.md) | [SN-P06 Empiricism](../principles/empiricism.md) | [specs/sn.md](../specs/sn.md)

---

## Overview

This RFC defines `Verify Lane V2` inside the excluded crate `crates/sn-verify`. The lane adds optional out-of-process `cvc5` proof replay using `SMT-LIB 2.6` (`QF_BV`).

`Verify Lane V2` checks only obligations left `unknown` by `Verify Lane V1`. It never links a solver library into `crates/srx-sn` (`SN-AF-012`).

It stays outside `Check Tier 0` (`G1`) and outside `G8` compiler self-hosting. It never removes or skips `Backend Tier 1` ISO C11 or `Backend Tier 2` WASI safety traps (`G9`).

---

## Architectural Boundary

* **Crate location:** `crates/sn-verify` (`publish = false`, standalone excluded workspace).
* **Zero mandatory solver dependency:** Default builds and CI require zero external SMT binaries (`SN-AF-012`).
* **Out-of-process only:** The runner spawns `cvc5` through `std::process::Command` with zero C FFI linking.
* **Graceful degradation:** Missing `cvc5` binaries return `unavailable` without crashing builds or failing `V1` checks.
* **Zero trap elision:** `Backend Tier 1` C11 safety guards remain active regardless of solver verdicts (`G9`).
* **Activation gate:** Full `V2` proof replay activates only after `G8` (`Stage 2a == Stage 2b`) closes.

```mermaid
flowchart LR
    Src[".sn Source or sn.toml"] --> Tier0["srx-sn Check Tier 0 (<= 100 ms)"]
    Tier0 --> V1["Verify Lane V1 (Interval + Diff + Falsifier)"]
    V1 --> Unk["Unknown Obligations Only"]
    Unk --> Smt["SMT-LIB 2.6 (QF_BV) Encoder"]
    Smt --> Solver["Out-of-Process cvc5 (--rlimit)"]
    Solver --> Replay["Bounded Model Replay + V2 Cache"]
    Replay --> Out["K-INV-12 JSONL Verdict"]
```

---

## Bit-Exact `QF_BV` Encoding

Each exported query sets `(set-logic QF_BV)` and `(set-option :produce-models true)`. Solver runs pass `--lang=smt2`, `--seed=0`, and `--rlimit=<N>` for deterministic resource bounds.

* **Default `--rlimit`:** `100000` (hard ceiling `1000000`).
* **Default wall-clock timeout:** `2000 ms` per obligation.

### Type Mapping

| Shulni Type | `SMT-LIB 2.6` Sort | Notes |
| :--- | :--- | :--- |
| `Bool` | `Bool` | Logical predicates and branch guards. |
| `U8` / `I8` | `(_ BitVec 8)` | Signedness selects operator family. |
| `U16` / `I16` | `(_ BitVec 16)` | Exact two's-complement bit-vector semantics. |
| `U32` / `I32` | `(_ BitVec 32)` | Matches `Backend Tier 1` integer widths. |
| `U64` / `I64` | `(_ BitVec 64)` | Matches `Backend Tier 1` integer widths. |
| `Handle<T>` | `(idx: (_ BitVec 32), gen: (_ BitVec 32))` | Split into two immutable bit-vector symbols. |
| Struct fields | Flattened scalar symbols | One symbol per dotted path (`a.cursor`, `s.len`). |

### Arithmetic and Obligation Rules

Narrow integer arithmetic promotes to 64-bit bit-vectors (`(_ zero_extend ...)` or `(_ sign_extend ...)`) to match `Backend Tier 1` ISO C11. Comparisons keep narrow widths only when literals fit without truncation; otherwise both operands widen to 64 bits.

Operators lower to bit-exact wrapping bit-vectors: `bvadd`, `bvsub`, `bvmul`, `bvand`, `bvor`, `bvxor`, `bvshl`, `bvashr` (signed left operand) / `bvlshr`, `bvudiv` / `bvsdiv`, and `bvurem` / `bvsrem`.

Each query asserts entry preconditions and negated obligation formulas, then executes `(check-sat)`. An `unsat` answer proves the obligation within the encoded model.

| Obligation | Negated Assertion Checked for `unsat` |
| :--- | :--- |
| `OBL_BOUNDS` | `(or (bvslt idx 0) (bvsge idx len))` for signed, or `(bvuge idx len)` for unsigned. |
| `OBL_DIV` | `(= rhs 0)`, plus signed `INT64_MIN / -1` overflow check. |
| `OBL_SHIFT` | `(bvuge count bit_width)` for unsigned, or signed negative count check. |
| `OBL_ENSURES` | `(not post)` at each normal return path. |

Early returns from `requires ... else <err>` guards skip `` `ensures` `` assertions, matching [rfc-seam-contracts.md](./rfc-seam-contracts.md).

If any path skips encoding for an obligation coordinate, `Verify Lane V2` blocks any `Proved` upgrade for that coordinate.

`while` and `for` loops stay over-approximated with verified `Verify Lane V1` invariants. `Verify Lane V2` never unrolls unbounded loops.

---

## Model Replay and Differential Soundness Gate

* **Concrete model replay:** Every `cvc5` `sat` response extracts a model and replays it through `falsify.rs`. The lane reports `refuted` only when concrete replay reproduces the failure. Unreplayable models stay `unknown`.
* **Differential soundness gate:** Before marking `V2` stable, generate `10,000` scalar, array, and contract programs. Compare `V2` (`unsat` verdicts) against `Backend Tier 1` ISO C11 + UBSan (`cargo xtask sn-diff`). Require `0` disagreements.

---

## Security, Subprocess Hardening, and Cache Isolation

* **`SN-INV-01` opacity:** Functions marked `@crypto_leaf` or touching `Secret<T>` never emit `.smt2` text or spawn `cvc5`. They return `unsupported`.
* **Subprocess isolation:** Solvers run via `Command::new` with zero shell invocation. When `--cvc5` points to a `z3` binary, the runner passes `-smt2 -in rlimit=<N> sat.random_seed=0`. Queries travel over stdin pipes with zero temp files unless `--emit-smt2` is set.
* **Output cap and hygiene:** Stdout caps at `64 KiB`. Every diagnostic or model string passes `srx_sn::inspect::scrub_secret_text` (`K-INV-12`) before printing.
* **Isolated `V2` cache:** Cache version `sn-verify-v2.54` hashes `(VERIFIER_VERSION_V2, solver_version, rlimit, source_hash, sig_hash, contract_hash, body_hash, dep_env_hash, no_trap)`. Entries save to `<key>.v2` using temporary files and atomic rename so `.v1` and `.v2` entries never collide.
* **Short-circuit, branch, loop, and proved-path guards:** `walk_expr` merges short-circuit `&&` and `||` right-operand trap guards under the left condition. `merge_branch_trap_guards` disjoins both branch trap guards when an `if` condition is opaque and runs before `havoc_prefix`. `Expr::Match` merges arm trap guards before `havoc_prefix`. `Stmt::IndexAssign` emits bounds and compound-op trap guards before havocing aliases. `Stmt::While` re-havocs mutated variables after loops containing `break`. `Stmt::ForRange` compares bounds in 64 bits and gates narrow loop-variable range assertions on non-wrapping bounds. `bit_not_ty` preserves signedness for literal-only signed operands. `walk_expr` skips obligations and emits `false` trap guards for unshadowed trapping module constants. `emit_requires_sat_smt2` splits top-level `&&` conjuncts in plain `requires` and checks trap guards inside `requires ... else` clauses. `encode_expr_expected_inner` and `emit_div` widen narrow arithmetic and division to 64 bits when an operand can exceed target bounds. `encode_expr_expected_inner` and `collect_non_scalar_trap_guards` emit `false` trap guards for unshadowed trapping module constants. Unary negation uses `is_syntax_int_literal_expr` so signed `for` loop variables emit the signed minimum trap guard. Lane V2 also runs trap-reachability checks on V1-proved obligations and downgrades reachable always-trapping paths to `unknown`.

---

## CLI Interface and Output Schema

* `sn-verify emit-smt2 <file.sn|sn.toml> --out-dir <dir> [--all] [--json]`
* `sn-verify check <file.sn> --lane=v2 [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap]`
* `sn-verify pkg-check <sn.toml> --lane=v2 [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap]`
* `sn-verify soundness [--count <n>] [--solver-samples <n>] [--no-solver] [--cvc5 <path>] [--rlimit <n>] [--timeout-ms <ms>] [--json]`
* `cargo xtask verify` forwards `emit-smt2`, `soundness`, `--lane=v2`, `--cvc5`, `--rlimit`, `--timeout-ms`, `--sarif`, and `--summary`.

Verdicts are `proved`, `refuted`, `unknown`, `unsupported`, and `unavailable` (when `--lane=v2` cannot find `cvc5`).

Each `--json` line keeps all `V1` fields and adds `"lane"` and `"solver_rlimit"`:

```json
{"h":"@fn:0","fn":"name","lane":"v2","solver_rlimit":100000,"no_trap":false,"verdict":"proved","proved":2,"refuted":0,"unknown":0,"verify_ms":14,"cache_hit":false,"cex":""}
```

---

## Phased Implementation Plan

1. **Phase 1 (Implemented — Zero-solver export):** Pure-Rust `crates/sn-verify/src/smt2.rs` and `emit-smt2` export deterministic `.smt2` queries. CI requires zero solver binary.
2. **Phase 2 (Implemented — Optional `cvc5` runner):** Pure-Rust `crates/sn-verify/src/cvc5.rs` adds `--rlimit`, wall-clock kill, `falsify.rs` replay, `K-INV-12` scrubbing, and `<key>.v2` caching.
3. **Phase 3 (Implemented — `10,000`-program soundness gate):** `crates/sn-verify/src/soundness.rs` and `cargo xtask verify soundness --count 10000` run batched `Backend Tier 1` ISO C11 + UBSan execution with stratified live `cvc5`/`z3` cross-checking. The live run executed `10,000` programs (`7,500` proved, `2,500` buggy, `78` case kinds, `20` C11 + UBSan batches, `156` solver-checked functions, `196` `QF_BV` queries) with `0` disagreements in `62,596` ms. A `500`-program regression test runs in `crates/sn-verify/tests/verify_soundness_c11.rs`. All `201` `stdlib/` obligations pass `V1` and `V2` (`z3`) `--strict-no-trap` verification.

---

## Evidence Base

* **Supporting:** [`10.1007/978-3-030-99524-9_24`](https://doi.org/10.1007/978-3-030-99524-9_24) (`cvc5` industrial SMT solver); [`2303.05491v2`](https://arxiv.org/abs/2303.05491v2) (`Verus` verifies linear contracts outside runtime loops).
* **Counter-Evidence:** [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) (`PL-Bench` shows LLM proof construction stays brittle; keep SMT outside `Check Tier 0`).
