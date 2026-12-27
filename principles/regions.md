# SN-P08: Three-Stratum Zero-Lifetime Memory Model

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 3 — Compiler and Runtime
* **Sharbh Mapping:** `P-07`, `P-11`
* **References:** [Principles Index](./README.md) | [Memory Spec](../specs/memory.md) | [ADR-0002](../adr/0002-memory-model.md)

## 1. Normative Rule

Shulni eliminates both tracing garbage collection and explicit `'a` lifetime annotations across all versions through `v1.0.0`. Every value, borrow, and long-lived graph obeys the 3-Stratum Memory Model.

## 2. Mechanism and Current Bindings

1. **Stratum 1 — Values and Lexical/Caller Arenas:** Transient data allocates into `FrameArena`, `PaneEpochArena`, or a caller-provided arena (`crates/sn-base/src/slice.rs`).
2. **Stratum 2 — Non-Storable Second-Class Borrows:** Functions may accept `&T` or `&mut T` parameters that never escape the call frame, never enter struct fields, and never appear in return types.
3. **Stratum 3 — Generational Slot Handles (`Handle<T>` / `SlabPool`):** Long-lived cyclic graphs (`pn-layout` `SignalGraph`, `srxd` sessions, `srx-editor` views) store ABA-safe `(index, generation)` handles inside fixed slabs (`crates/sn-base/src/lease.rs`).

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| `FrameArena` & `SlabPool` zero-alloc core | Live | `crates/sn-base` unit tests |
| Non-storable borrow escape rejection | Planned (`v0.2.0`) | `specs/memory.md` (`SN-DEF-002`) |
| Zero leaked observers across `50` morphs (`G6`) | Planned (`v0.2.0`) | `Tantrh/prangri` |

## 4. Refused Anti-Patterns

* Adding `'a` lifetime parameters to user-facing structs or trait bounds.
* Introducing a hidden tracing GC or implicit reference-counting runtime on desktop targets.
* Storing raw pointers inside hoisted async/effect frame structs across `Yield`.

## 5. Trade-Offs and Precedence

* Generational `Handle<T>` checks add one integer generation compare on long-lived graph lookup, trading negligible cost for zero `'a` annotations and zero cyclic leak graphs.

## 6. Evidence Base

* **Supporting:** [`10.1006/inco.1996.2613`](https://doi.org/10.1006/inco.1996.2613) (region inference); [`10.1145/3371109`](https://doi.org/10.1145/3371109) (Stacked Borrows); [`10.1145/3735592`](https://doi.org/10.1145/3735592) (Tree Borrows).
* **Counter-Evidence:** [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032) (Perceus RC handles arbitrary graphs cleanly without handles, yet loses zero-heap determinism on MCUs).

## 7. Cross-References

* [SN-P05 Soundness](./soundness.md) | [SN-P07 Floor](./floor.md) | [ADR-0002](../adr/0002-memory-model.md)
