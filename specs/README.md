# Shulni Specifications

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

This directory stores normative specifications for the Shulni compiler, memory model, ABI seams, and backend targets.

| Specification | Status | Contents |
| :--- | :--- | :--- |
| [sn.md](./sn.md) | Normative | `srx-sn` manifest, grammar, typed SSA IR, `edit-CAS`, and Backend Tier 1. Strict ISO C11 is the floor. [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) defines the `C11 ∩ C23 ∩ C++23` property. |
| [memory.md](./memory.md) | Normative (`v0.2.0` check) | 3-Stratum Zero-Lifetime Memory Model (arenas, non-storable borrows, `Handle<T>`). |
| [abi.md](./abi.md) | Normative (`G16` active) | `ModuleSeam` (`abi/*.h`, `SRX_ABI_VERSION`) and coarse `FoundationBridge` rules. |
| [wasm.md](./wasm.md) | Planned (`v0.3.0`) | `Backend Tier 2` (`wasm32`/`WASI 0.3`) and `G10` differential fuzz contract. |
