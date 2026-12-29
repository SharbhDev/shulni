# Interoperability and Backend Tiers Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [ABI Spec](../specs/abi.md) | [WASM Spec](../specs/wasm.md) | [ADR-0004](../adr/0004-wasm-backend.md)

Shulni supports incremental adoption across existing C, C++, Rust, and WebAssembly hosts via stable ABI seams.

## 1. Backend Tier Ladder

| Backend Tier | Output | Target Milestone | Key Properties |
| :--- | :--- | :--- | :--- |
| **Backend Tier 1** | Strict ISO C11 (`-std=c11 -pedantic-errors -Werror`) | `v0.0.1`–`v0.1.0` | Zero GNU extensions, zero `setjmp`/`longjmp`, `6` pinned toolchains. |
| **Backend Tier 2** | `wasm32` / `WASI 0.3` Component Model (`WIT`) | `v0.3.0` | Powers `pn-web` and sandboxed `Sharbh` plugins; `G10` differential fuzz vs. C11. |
| **Backend Tier 3** | Native emitter evaluation (`OQ-5`) | Post-`v0.4.0` | Evaluated only if C11 compile speed or codegen blocks measured goals. |

## 2. `ModuleSeam` (`abi/*.h`)

* `srx-sn` emits deterministic C11 headers stamped with `SRX_ABI_VERSION`.
* `wave1`, `wave3`, and `wave4` conformance tests verify emitted headers match tracked `abi/*.h` contracts byte-for-byte.

## 3. `FoundationBridge` (Rust Crate Reuse)

* Audited Rust crates (`rustls`, `rusqlite`, `cedar-policy`, `tree-sitter`, `ropey`, `loro`, `alacritty_terminal`, `iroh`) remain behind coarse, handle-batched FFI seams.
* Fine-grained per-character or per-node FFI calls are forbidden across the bridge to avoid marshaling overhead.
