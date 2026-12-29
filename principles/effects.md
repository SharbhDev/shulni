# SN-P09: Single-Shot Algebraic Effects and Static Dispatch

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 3 — Compiler and Runtime
* **Sharbh Mapping:** `P-11`, `P-12`
* **References:** [Principles Index](./README.md) | [ADR-0003](../adr/0003-effects-dispatch.md) | [Compiler Spec](../specs/sn.md)

## 1. Normative Rule

All side effects use single-shot algebraic effect rows (`! { ... }`) lowered to hoisted state machines with zero `setjmp`/`longjmp` and zero split sync/async function colors. MCU profiles require closed static dispatch; host/WASI profiles allow explicit capability-bounded dispatch seams.

## 2. Mechanism and Current Bindings

* Single-shot handlers resume at most once (no backtracking or multi-shot cloning).
* `BlockFfi` isolates uninterruptible OS calls (`fsync`, DNS, SQLite) in partitioned bounded pools (`Net`, `Fs`, `Db` inside `crates/sn-sys/src/reactor.rs`).
* Polymorphism uses monomorphized generics and closed-enum / static-interface dispatch by default (`G11`). Host `v0.3+` plugins add explicit capability-bounded dispatch tables outside `RP2350`.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Alphabetically sorted `! { ... }` effect rows | Live | `crates/srx-sn/src/frontend.rs` |
| Partitioned `BlockFfiPools` (`G12`) | Live | `crates/sn-sys/src/reactor.rs` |
| Full multi-block `Yield` state-machine hoisting | Live | `t-v01-yield-hoisting` (`crates/srx-sn/src/c11.rs`) |

## 4. Refused Anti-Patterns

* Multi-shot resumable continuations or hidden heap-allocated closure frames on `RP2350`.
* Duplicate sync and async standard-library APIs (`read` vs `async_read`).
* Unannotated indirect function pointers crossing effect boundaries.

## 5. Trade-Offs and Precedence

* Dropping multi-shot continuations prevents native nondeterministic backtracking syntax, yet guarantees predictable C11 and `WASI 0.3` state machines.

## 6. Evidence Base

* **Supporting:** [`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8) (Koka row-polymorphic effect types); [MSR-TR-2016-29](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/) (structured effect compilation).
* **Counter-Evidence:** [`10.1145/1538788.1538814`](https://doi.org/10.1145/1538788.1538814) (non-trivial control-flow lowering increases compiler verification burden; keep handlers strictly single-shot).

## 7. Cross-References

* [SN-P03 Authority](./authority.md) | [SN-P05 Soundness](./soundness.md) | [ADR-0003](../adr/0003-effects-dispatch.md)
