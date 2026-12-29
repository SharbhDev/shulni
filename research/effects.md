# Algebraic Effects Research Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Index](./README.md) | [Catalog YAML](./catalog.yaml) | [Effects Feature Spec](../features/effects.md)

This brief documents why Shulni adopts explicit single-shot effect bitsets rather than multi-shot handlers or reference-counted continuations.

## 1. Key Evidence

* **Row-polymorphic effects:** Koka ([DOI `10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8)) and Leijen's technical report ([MSR-TR-2016-29](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/)) prove that declaring side effects in function signatures clarifies control flow and testing boundaries.
* **Perceus reuse:** Perceus ([DOI `10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032)) achieves garbage-free reference counting with in-place reuse on host CPUs, yet still requires heap headers and RC traffic unsuitable for bare-metal `RP2350` static SRAM vaults.

## 2. Design Implications

* Shulni retains explicit `! { ... }` effect rows in signatures (`Alloc`, `BlockFfi`, `Entropy`, `Io`, `PqcKem`, `PqcSign`, `Task`, `Timer`).
* Shulni omits multi-shot continuations and Perceus heap RC so every effect lowers cleanly to strict ISO C11 (`Backend Tier 1`) without `setjmp`/`longjmp`.
* Tarjan SCC inference checks transitive effect sets and enforces `SN-IR-03` (no lock held across yielding calls).
