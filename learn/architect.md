# Shulni Systems Architect Guide

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [CONTRIBUTING](../CONTRIBUTING.md) | [Architecture](../design/shulni.md) | [ABI Spec](../specs/abi.md) | [WASM Spec](../specs/wasm.md) | [ADR Index](../adr/README.md)

This guide defines the architectural seams connecting **Shulni (`sn`)**, **Prangri (`pn`)**, **Sharbh (`srx`)**, and audited Rust `Foundation` crates.

## 1. Trinity Hosting Boundaries

```mermaid
flowchart TD
    Shulni["Shulni Compiler (sn / .sn)"] --> Tier1["Backend Tier 1: Strict ISO C11"]
    Shulni --> Tier2["Backend Tier 2: wasm32 / WASI 0.3 (v0.3.0)"]
    Tier1 --> Prangri["Prangri (10 runtime crates)"]
    Tier1 --> Sharbh["Sharbh Core (srxd, srx-pty, srx-editor, srx-vcs, srx-lint)"]
    Sharbh --> Bridge["FoundationBridge (SRX_ABI_VERSION)"]
    Bridge --> Crates["rustls, rusqlite, cedar-policy, tree-sitter, ropey, loro, iroh"]
```

* Shulni evolves strictly to host all `10` `Prangri` runtime crates and the `Sharbh` ADE core before opening to general-purpose `v1.0.0` adoption.
* Audited third-party Rust crates remain behind coarse handle-batched `FoundationBridge` FFI calls rather than unnecessary rewrites.

## 2. Terminology Discipline

* **`Backend Tier 1 / 2 / 3`:** Code-generation targets (ISO C11, `wasm32`/`WASI 0.3`, post-`v0.4` native emitters via `OQ-5`).
* **`Stage 1 / Stage 2a / Stage 2b`:** Self-hosting compiler bootstrap stages (`G8`).
* **`edit-CAS` vs. `content store`:** `edit-CAS` handles function-lease patching; `content store` stores immutable `BLAKE3` blobs.

## 3. Hard Architectural Invariants

* **Zero hidden GC, zero unwinding, zero `'a` lifetimes, zero proc macros** through `v1.0.0`.
* **3-Stratum Memory Model:** Values + lexical arenas, non-storable second-class borrows, generational `Handle<T>` / `SlabPool`.
* **Cryptographic opacity (`SN-INV-01`):** `Secret<T>` never lowers through Stage 1 ISO C11; PQC routines compile inside external `-fno-lto` archives (`PQC-1` to `PQC-7`).
