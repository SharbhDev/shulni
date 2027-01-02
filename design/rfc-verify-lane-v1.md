# Verify Lane V1: Isolated Pure-Rust Interval and Difference-Bound Checker

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented
* **Date:** `2026-12-23`
* **Standard:** ASD-STE100 Issue 9
* **References:** [rfc-contracts-verify.md](./rfc-contracts-verify.md) | [rfc-verify-lane-v2.md](./rfc-verify-lane-v2.md) | [SN-P05 Soundness](../principles/soundness.md) | [SN-P06 Empiricism](../principles/empiricism.md) | [specs/sn.md](../specs/sn.md) | [specs/memory.md](../specs/memory.md)

---

## Overview

This RFC defines `Verify Lane V1` in the excluded crate `crates/sn-verify`. The crate proves safety and contract obligations for pure **Shulni (`.sn`)** functions with zero external dependencies.

`Verify Lane V1` stays outside `Check Tier 0` (`G1`) and outside `G8` compiler self-hosting. It never removes or skips `Backend Tier 1` ISO C11 safety traps (`G9`).

---

## Architectural Boundary

* **Crate location:** `crates/sn-verify` (`publish = false`, standalone workspace root).
* **Dependencies:** Only `srx-sn = { path = "../srx-sn", version = "0.0.1" }` and Rust `std`.
* **Safety lints:** `#![forbid(unsafe_code)]`, `unwrap_used = "deny"`, `expect_used = "deny"`, and `rust_2018_idioms = "deny"`.
* **License:** `Apache-2.0` (listed in `REUSE.toml`).
* **Zero trap elision:** `Backend Tier 1` C11 safety guards remain active regardless of prover verdicts.

```mermaid
flowchart LR
    Src[".sn Source or sn.toml"] --> Core["srx-sn Check Tier 0 (<= 100 ms)"]
    Core --> Verify["sn-verify (Verify Lane V1)"]
    Verify --> Domain["Interval + Diff + Sum Domain"]
    Domain --> Falsify["Bounded Concrete Falsifier"]
    Falsify --> Cache["Opt-In SHA-256 Cache"]
    Cache --> Out["K-INV-12 JSONL Verdict"]
```

---

## Abstract Domain

`Verify Lane V1` tracks each scalar variable and dotted struct field path (`a.cursor`, `s.offset`, `s.len`) in a sound `RelEnv` state:

1. **Closed `i128` intervals:** Each variable maps to `[lo, hi]` with saturating transfer functions.
2. **Difference bounds:** Entries `(a, b) -> c` encode `a - b <= c` for loop and index reasoning.
3. **Sum upper bounds:** Entries `(a, b) -> c` encode `a + b <= c` for overflow checks such as `a.cursor <= CAP - len`.
4. **Linear aliases:** Exact forms `v = a + b` or `v = a + k` transfer bounds to local bindings such as `let end = start + len`.

The analyzer refines states along `if` branches, early `return` paths, and short-circuit `&&` or `||` expressions. It adds wrap-safe `(x + k) < y` offset refinement, bounded 1-hop difference propagation, and sound monotone `while`-loop induction bounds.

It models width-aware integer arithmetic, `wrap_*` and `as_*_wrap` builtins, and signed overflow bounds in `eval_interval` and `falsify.rs`. It guards constant-subtraction patterns (`C - y`) against underflow, enforces exact narrow shift widths, and havocs `&mut` borrows and `loop`-mutated variables.

* **Seam guards (`requires ... else <err>`):** The analyzer checks guard and fallback obligations on the failing branch while skipping `` `ensures` ``, then refines the passing branch for the body.
* **Interprocedural summaries:** A non-recursive two-pass analyzer extracts proved `` `ensures` `` clauses, `Ok(...)` and scalar bounds, `Handle::index()` bounds, `Result` predicates, and parameter diffs. Callers apply these facts only after proving every plain `requires`.

---

## Proof Obligations and Verdicts

The checker collects four obligation classes:

| Obligation | Condition Proved |
| :--- | :--- |
| `OBL_BOUNDS` | Array index satisfies `0 <= idx < N`. |
| `OBL_DIV` | Divisor excludes `0`, and signed division excludes `MIN / -1`. |
| `OBL_SHIFT` | Shift count satisfies `0 <= count < bit_width`. |
| `OBL_ENSURES` | Every `` `ensures` `` clause evaluates to true at each return site. |

Each function receives one honest verdict:

* `proved`: All collected obligations are proved with zero unknown items.
* `refuted`: The bounded concrete falsifier found a reproducible counterexample.
* `unknown`: At least one obligation remains unproved and no counterexample appeared.
* `unsupported`: The function carries `@crypto_leaf` or `Secret<T>` opacity (`SN-INV-01`).

---

## Bounded Concrete Falsifier

When static analysis leaves an obligation `unknown`, `falsify.rs` executes a pure-Rust bounded interpreter on scalar, fixed-array, and plain-struct inputs. It applies deterministic boundary vectors plus seeded PRNG samples under a `4,096`-step limit per input.

Each interpreter run can also create or copy a maximum of `262,144` value nodes. A value node is one scalar, array, or struct. The falsifier does not generate inputs when the parameter types of a function need more than `16,384` value nodes or more than `8` nesting levels. When a limit stops a run, that run gives no result, and the obligation stays `unknown`.

The falsifier skips inputs that fail `requires`. It skips unconstrained synthesis for borrowed struct parameters to prevent false refutations on unencoded struct invariants. It reports concrete bounds, division, shift, or `` `ensures` `` failures as `refuted`.

---

## Security and Cache Provenance

* **`SN-INV-01` opacity:** Functions marked `@crypto_leaf` or touching `Secret<T>` return `unsupported` without symbolic or concrete evaluation.
* **`K-INV-12` hygiene:** Counterexamples pass `srx_sn::inspect::scrub_secret_text` so secrets, host paths, and 64-character hex hashes never leak.
* **Opt-in cache:** Passing `--cache-dir <dir>` stores verdicts under SHA-256 `(VERIFIER_VERSION, source_hash, sig_hash, contract_hash, body_hash, dep_env_hash, no_trap)`. Cache version `sn-verify-v1.57` isolates entries after soundness and precision updates. Writes use temporary files plus atomic rename.
* **Short-circuit, shift-assign, and fail-closed trap checks:** `eval_interval_checked`, `expr_has_definite_oob_index`, and `eval_expr` propagate definite traps from `&&` and `||` right operands, composite literals (`ArrayLit`, `ArrayRepeat`, `StructLit`), `Expr::Borrow`, and `Expr::Try`. `Stmt::Assign` propagates definite traps for `<<=` and `>>=`. `Stmt::IndexAssign` and `Expr::Index` set `definite_trap` on definite out-of-bounds indices and definite compound-op traps. `is_int_literal_expr`, `expr_int_ty`, and `expr_signedness` recognize literal-only `if` and `match` expressions. `bit_not_ty` preserves signedness for literal-only signed operands. `Stmt::ForRange` compares bounds in 64 bits and widens wrapped narrow loop variables to full type bounds. `record_div` catches high-bit unsigned `/=` negative quotients, and `Stmt::Assign` wraps `%=` modularly without trapping. `eval_module_consts_info` classifies module `const` initializers into safe values, definite traps, and potentially trapping constants. `eval_expr`, `eval_interval_checked`, `expr_may_trap_inner`, and `falsify` enforce those classifications and inline const expressions. `expr_may_trap_inner` fails closed on unknown calls, methods, and control-flow expressions. `eval_interval_checked`, `exact_arith_interval`, `expr_may_trap_inner`, `record_div`, `eval_const_bin`, and `falsify` cast operands to 64 bits before arithmetic and division. Narrow signed division traps only when the quotient exceeds the target maximum, and narrow results wrap to target width. Unary negation wraps syntax-only integer literals to signed 64 bits and uses `is_syntax_int_literal_expr` to match `Backend Tier 1` trap checks for `for` loop variables. `refine_cmp` skips refinement when either operand falls outside 64-bit signed or unsigned bounds.

---

## CLI Interface and Output Schema

* `sn-verify check <file.sn> [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap]`
* `sn-verify pkg-check <sn.toml> [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap]`
* `cargo xtask verify <check|pkg-check|stdlib> [--json] [--sarif] [--summary] [--cache-dir <dir>] [--strict-no-trap]`

Exit codes are `0` when zero functions fail, `1` when any function is `refuted`, and `2` on parse or check errors. With `--strict-no-trap`, any `@no_trap` function marked `unknown` or `refuted` also exits `1`. Each `--json` line matches:

```json
{"h":"@fn:0","fn":"name","no_trap":false,"verdict":"proved","proved":2,"refuted":0,"unknown":0,"verify_ms":1,"cache_hit":false,"cex":""}
```

---

## Verification Plan

* Run `cargo test --manifest-path crates/sn-verify/Cargo.toml` against all four `stdlib/` packages.
* Confirm `350/350` `stdlib/` functions and `307/307` `@no_trap` functions report `proved` (`0` unknown, `0` refuted).
* Confirm off-by-one indexing, unchecked division, narrow shift overflows, and violated `` `ensures` `` clauses report `refuted` with scrubbed counterexamples.
* Confirm `@crypto_leaf` and `Secret<U64>` return `unsupported`, and opaque helpers return `unknown`.
* Confirm cache hit, cache miss, and body-change invalidation.
