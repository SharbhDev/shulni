# Shulni Feature Wishlist and Refused Anti-Features

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Feature Freeze](./freeze.md) | [Feature Matrix](./matrix.md) | [Deferred Register](../DEFERRED.md)

This document separates candidate enhancements (`v0.2.0`–`v1.0.0`) from anti-features that Shulni permanently refuses.

## 1. Candidate Wishlist (`v0.2.0`–`v1.0.0`)

| ID | Proposal | Source / Motivation | Target |
| :--- | :--- | :--- | :--- |
| `SN-W-01` | Bounded parametric generics without boxed dynamic dispatch | `Prangri` collections and `srx-editor` ropes | `v0.2.0` |
| `SN-W-02` | Multi-file module namespaces and `sn.toml` declarative manifests | Hosting `10` `Prangri` crates cleanly | `v0.2.0` |
| `SN-W-03` | `sn-lsp` incremental server backed by `edit-CAS` sidecars | Sub-`100 ms` editor diagnostics and hover types | `v0.2.0`–`v0.4.0` |
| `SN-W-04` | `Backend Tier 2` (`wasm32` / `WASI 0.3`) Component Model WIT emitter | `pn-web` and sandboxed `Sharbh` plugins | `v0.3.0` |
| `SN-W-05` | Optional async SMT verification (`cvc5` / `Z3`) outside `Tier 0` | High-assurance protocol and parser proofs | `v0.4.0`+ |
| `SN-W-06` | `Backend Tier 3` native codegen evaluation (`OQ-5`) | Compile-time speed beyond host C11 | Post-`v0.4.0` |

## 2. Refused Anti-Features (Permanent Through `v1.0.0`)

| Refusal | Reason | Alternative in Shulni |
| :--- | :--- | :--- |
| Hidden tracing GC (`WasmGC` / stop-the-world) | Breaks `RP2350` determinism and tail latency | 3-Stratum Memory Model |
| Explicit `'a` lifetime annotations | High cyclic-GUI and local-LLM friction | Lexical arenas + non-storable borrows + `Handle<T>` |
| Unwinding exceptions (`setjmp`/`longjmp`) | Breaks ISO C11 portability and stack budgets | Explicit `Result<T, E>` returns |
| Procedural macros | Obscures effect rows and compile-time trust | Explicit code and declarative `sn.toml` |
| Implicit heap allocation | Violates `McuStaticVault` (`256 KiB` SRAM) | Explicit `! { Alloc }` and `FrameArena` |
| Multi-shot CPS effect handlers | Heap-copies continuations; conflicts with MCUs | Single-shot `! { ... }` effect bitsets |
| Executable build scripts (`build.rs`) | Arbitrary code execution at compile time | Purely declarative `sn.toml` |
| Non-OSI compiler dependencies (`SSPL`, `GPL-3.0`) | Violates `MIT` clean-room posture (`SN-P01`) | Closed SPDX allowlist in `deny.toml` |
