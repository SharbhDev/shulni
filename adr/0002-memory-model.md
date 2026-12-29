# ADR-0002: Three-Stratum Zero-Lifetime Memory Model

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** 2026-12-22
* **Scope:** `sn-base`, `srx-sn`, `Prangri` `10`-crate hosting, `Sharbh` ADE core

## Context

Hosting cyclic GUI trees (`pn-layout` `SignalGraph`) and long-lived daemon graphs (`srxd`, `srx-editor`) without tracing GC or explicit `'a` lifetimes requires a complete aliasing and reclamation contract. Lexical arenas alone handle transient frame data only.

## Decision

Adopt a permanent **3-Stratum Memory Model** through `v1.0.0`:

1. **Stratum 1 — Values & Lexical/Caller Arenas:** Transient data uses stack values, `FrameArena`, `PaneEpochArena`, or caller-supplied arenas. Host targets may opt into bounded `! {Alloc}` pools; `RP2350` forbids heap allocation.
2. **Stratum 2 — Non-Storable Second-Class Borrows:** Functions accept `&T` and `&mut T` parameters that cannot be stored inside structs, closures, or return values. Zero `'a` lifetime annotations exist.
3. **Stratum 3 — Generational Slot Handles (`Handle<T>` / `SlabPool`):** Long-lived and cyclic graphs store ABA-safe `(index, generation)` `u64` handles inside fixed-capacity slabs with bounded `Draining` quarantine (`G12`).

## Consequences

* Eliminates `Rc<RefCell<...>>` cycles and `'a` lifetime loops for local `7B`–`14B` models.
* Pays one integer generation check on long-lived graph lookups; arena hot paths stay zero-check.
* Rejects explicit lifetime syntax and tracing GC permanently (`SN-AF-001`, `SN-AF-003`).

## Cross-References

* [ADR Index](./README.md) | [SN-P08 Regions](../principles/regions.md) | [Memory Spec](../specs/memory.md)
