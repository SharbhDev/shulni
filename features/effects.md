# Algebraic Effects Feature Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [ADR-0003](../adr/0003-effects-dispatch.md) | [Shulni Spec](../specs/sn.md) | [Effects Research](../research/effects.md)

Shulni declares all side effects explicitly on function signatures using a closed, single-shot effect bitset (`EffectSet`).

## 1. Wave 0 Effect Set (`8` Effects)

| Effect | Category | Yielding? | Purpose |
| :--- | :--- | :---: | :--- |
| `Alloc` | Memory | No | Heap or slab allocation (banned on `McuStaticVault`). |
| `BlockFfi` | Concurrency | Yes | Blocking external C/OS call routed through `BlockFfiPools`. |
| `Entropy` | Crypto | No | Hardware randomness guarded by SP 800-90B `RCT`/`APT`. |
| `Io` | OS | Yes | File, socket, or PTY I/O routed through `CoreReactor`. |
| `PqcKem` | Crypto | No | Key encapsulation boundary (`SN-INV-01` isolated). |
| `PqcSign` | Crypto | No | Digital signature boundary (`SN-INV-01` isolated). |
| `Task` | Concurrency | Yes | Task scheduling or cancellation boundary. |
| `Timer` | Time | Yes | Monotonic clock wait or timeout. |

## 2. Static Invariants (`crates/srx-sn/src/ir.rs`)

* **`SN-IR-02`:** Rejects effectful recursion where frame budgets cannot be bounded statically.
* **`SN-IR-03`:** Rejects holding locks across yielding effects (`Io`, `Timer`, `Task`, `BlockFfi`).
* **Canonical ordering:** `srx-sn fmt` sorts effect rows deterministically so diffs stay minimal.
* **Tarjan SCC inference:** Propagates transitive effect bitsets across call graphs automatically.

## 3. Zero-Cost Lowering

Shulni omits multi-shot CPS continuations and Perceus reference counting. Effects lower statically to direct C11 calls (`Backend Tier 1`) or `WASI 0.3` imports (`Backend Tier 2`).
