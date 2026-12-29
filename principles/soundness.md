# SN-P05: Memory Safety, Non-Recursion, and Bounded Checks

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 2 — Epistemic and Soundness
* **Sharbh Mapping:** `P-04`
* **References:** [Principles Index](./README.md) | [Compiler Spec](../specs/sn.md) | [ADR-0002](../adr/0002-memory-model.md)

## 1. Normative Rule

Normal `.sn` modules contain zero `unsafe` blocks, zero effect recursion, zero locks held across yield points, and zero SMT solver calls inside `Tier 0` checks. Stack and arena bounds stay statically computable.

## 2. Mechanism and Current Bindings

* `SN-IR-02` (`G11`) rejects direct and mutual recursion across functions with non-empty effect rows or `Yield` terminators.
* `SN-IR-03` (`G12`) forbids holding mutable borrows or lock guards across yielding calls.
* `SN-IR-05` (`G1`) groups same-module call graphs into Tarjan SCCs to keep warm `Tier 0` checks at `p99 <= 100 ms` on `10k LOC`.
* Optional SMT verification (`cvc5`) runs out-of-process in `Verify Lane V2` only, bounded by `--rlimit` and cached by provenance hash.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Warm `Tier 0` check (`G1`) | Live | `v_sn_03_ten_thousand_loc_check_runs_without_smt` |
| No effect recursion (`G11`) | Live | `srx-sn check` and `conformance.rs` |
| Suspension safety & `Draining` quarantine (`G12`) | Live | `crates/sn-sys/src/reactor.rs` |

## 4. Refused Anti-Patterns

* Allowing unbounded recursive effect frames on `RP2350`.
* Blocking interactive editor typing on uncached SMT solver runs.

## 5. Trade-Offs and Precedence

* Rejecting effect recursion forces iterative state machines for recursive I/O protocols, which guarantees bounded static SRAM on MCUs.

## 6. Evidence Base

* **Supporting:** [`10.1007/978-3-030-99524-9_24`](https://doi.org/10.1007/978-3-030-99524-9_24) (`cvc5` industrial SMT); [`2303.05491v2`](https://arxiv.org/abs/2303.05491v2) (`Verus` proves linear contracts cleanly outside runtime loops).
* **Counter-Evidence:** [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) (`PL-Bench` shows LLM proof construction remains brittle; keep proofs outside fast `Tier 0` checks).

## 7. Cross-References

* [SN-P07 Floor](./floor.md) | [SN-P08 Regions](./regions.md) | [Verify Lane V1](../design/rfc-verify-lane-v1.md) | [Verify Lane V2](../design/rfc-verify-lane-v2.md) | [DEFERRED.md](../DEFERRED.md)
