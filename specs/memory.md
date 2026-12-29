# Normative Specification: Three-Stratum Memory Model (`specs/memory.md`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative (`v0.2.0` Enforced — `t-v02-borrows-handles`)
* **Standard:** ASD-STE100 Issue 9
* **References:** [Specs Index](./README.md) | [SN-P08 Regions](../principles/regions.md) | [ADR-0002](../adr/0002-memory-model.md)

This specification defines memory safety rules for Shulni without garbage collection or explicit `'a` lifetime annotations.

## 1. Stratum 1 — Values and Lexical/Caller Arenas

* Primitive scalars and plain structs pass by value or allocate into the current lexical `FrameArena`.
* Functions returning variable-length slices accept a caller-supplied `CallerArena` parameter.
* Host targets (`Desktop`, `SBC`) permit bounded heap pools behind `! {Alloc}`; `RP2350` rejects `! {Alloc}` at compile time (`G5`).
* Hoisted state-machine frames store arena slices strictly as `(arena_id, offset, len)` tuples, never raw pointers across `Yield`.

## 2. Stratum 2 — Non-Storable Second-Class Borrows

* Parameters marked `&T` or `&mut T` remain strictly second-class:
  1. Cannot be stored in struct fields, enum variants, globals, or captured closures.
  2. Cannot be returned directly or wrapped inside a return value.
  3. Cannot alias mutably (`&mut T` forbids concurrent `&T` or `&mut T` to the same root within one call).
  4. Cannot be held across a `CallEffect` or `Yield` terminator (`G12`, `SN-IR-03`).

## 3. Stratum 3 — Generational Slot Handles (`Handle<T>` / `SlabPool`)

* Long-lived cyclic graphs (`pn-layout` `SignalGraph`, `srxd` sessions, `srx-editor` views) store `Handle<T>` values backed by `SlabPool<SLOTS>`.
* `Handle<T>` packs `(index: u32, generation: u32)` into `u64` (ABA-safe).
* Lookups return `Option<&T>` / `Option<&mut T>` (returning `None` on stale generation, never UB).
* Canceled in-flight I/O leases enter bounded `Draining` quarantine until terminal `CQE`, `kqueue`, or `CancelIoEx`; full quarantine returns `Err(SlabExhausted)`.

## 4. Compile-Time Rejections

| Rule | Rejection Condition |
| :--- | :--- |
| `SN-MEM-01` | Storing `&T` or `&mut T` in a struct, enum, or return value. |
| `SN-MEM-02` | Holding `&mut T` or lock guard across `Yield` (`G12`). |
| `SN-MEM-03` | Declaring `! {Alloc}` on `RP2350` MCU profile (`G5`). |
| `SN-MEM-04` | Storing plaintext `Secret<T>` bytes inside `FrameArena` or `SlabPool` (`SN-INV-01`). |
