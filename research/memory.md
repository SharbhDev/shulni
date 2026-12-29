# Memory Models and Region Research Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Index](./README.md) | [Catalog YAML](./catalog.yaml) | [Memory Feature Spec](../features/memory.md)

This brief synthesizes the primary literature grounding Shulni's **3-Stratum Memory Model**.

## 1. Key Evidence

* **Region-based memory:** Tofte and Talpin ([DOI `10.1006/inco.1996.2613`](https://doi.org/10.1006/inco.1996.2613)) show lexical regions replace per-object heap freeing with deterministic bulk resets (`FrameArena`, `PaneEpochArena`, `CallerArena`).
* **Aliasing soundness:** Stacked Borrows ([DOI `10.1145/3371109`](https://doi.org/10.1145/3371109)) and Tree Borrows ([DOI `10.1145/3735592`](https://doi.org/10.1145/3735592)) formalize the aliasing invariants validated by Shulni's nightly Miri workflow (`.github/workflows/miri.yml`).
* **Unsafe encapsulation:** Empirical analysis of unsafe Rust ([DOI `10.1145/3798277`](https://doi.org/10.1145/3798277)) confirms that keeping unsafe code quarantined behind minimal boundaries reduces defect surface; Shulni enforces `#![forbid(unsafe_code)]` across workspace crates.

## 2. Design Implications

```mermaid
flowchart LR
    Lit["Tofte-Talpin + Borrows + Unsafe Audits"] --> S1["Bulk-Reset Arenas (Zero Heap on MCU)"]
    Lit --> S2["Non-Storable Second-Class Params"]
    Lit --> S3["Generational Handle<T> in SlabPool"]
```

* Reject explicit `'a` lifetime graphs in `.sn` to eliminate cyclic GUI borrow friction.
* Reject tracing GC and implicit heap reference counting on `RP2350`.
* Pair non-storable parameters with generational `Handle<T>` slots checked across `10,000` reuse cycles.
