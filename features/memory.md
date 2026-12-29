# Memory Model Feature Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Normative Memory Spec](../specs/memory.md) | [ADR-0002](../adr/0002-memory-model.md) | [Memory Research](../research/memory.md)

Shulni replaces explicit lifetime graphs (`'a`) and tracing garbage collection with the **3-Stratum Memory Model**.

```mermaid
flowchart LR
    S1["Stratum 1: Values + Lexical Arenas"] --> S2["Stratum 2: Non-Storable & / &mut Params"]
    S2 --> S3["Stratum 3: Generational Handle<T> / SlabPool"]
```

## 1. Three Strata

| Stratum | Mechanism | Allowed Storage | Cost |
| :--- | :--- | :--- | :--- |
| **1. Values and Arenas** | `FrameArena`, `PaneEpochArena`, `CallerArena` | Stack or bulk-reset arena | Zero per-object free |
| **2. Second-Class Borrows** | Non-storable `&T` and `&mut T` parameters | Function calls only (cannot escape or sit in structs) | Zero runtime tag |
| **3. Generational Handles** | `Handle<T>` inside `SlabPool` / `BufLease` | Cyclic graphs (`Prangri` widget trees, `srx-editor`) | Generation check prevents ABA |

## 2. Dual Hardware Profiles

* **`HostOsSlab` (`512 MiB` SBC and desktop):** Bounded slab growth with explicit `! { Alloc }` effect row and draining caps.
* **`McuStaticVault` (`RP2350`, `256 KiB` static SRAM):** Zero dynamic allocation; `Alloc` rejected at compile time; fixed static frame budgets.

## 3. Verification Contracts

* `sn-base/tests/base_contract.rs` verifies arena C11 layout parity, `FrameArena` resets, draining caps, and `10,000`-cycle ABA generation checks.
* `srx-sn/src/ir.rs` rejects unbounded recursion (`SN-IR-02`) and computes static `inferred_frame_bytes` per function.
