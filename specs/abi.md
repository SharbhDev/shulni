# Normative Specification: `ModuleSeam` and `FoundationBridge` ABI (`specs/abi.md`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative (`G16` Active)
* **Standard:** ASD-STE100 Issue 9
* **References:** [Specs Index](./README.md) | [SN-P10 Seams](../principles/seams.md) | [ADR-0005](../adr/0005-trinity-authority.md)

This document specifies the C-ABI contract connecting Shulni (`srx-sn`), `Prangri` (`pn-*`), `Sharbh` (`srx-*`), and external C/Rust drop-in consumers.

## 1. `ModuleSeam` Header Contract (`G16`)

* Zero `cbindgen` (`MPL-2.0` banned in `deny.toml`).
* Track committed `.h` headers under `<crate>/abi/<crate>.h` (never gitignored `target/sn/`).
* Emit `#define SRX_ABI_VERSION 1u` and fail closed on version mismatch at startup.
* Use fixed-width `<stdint.h>` POD structs only; emit C11 `_Static_assert(sizeof(...))` and `_Static_assert(offsetof(...))` matched by Rust `size_of` / `offset_of!` tests.
* Wrap Rust entry points in `std::panic::catch_unwind` so panics convert to typed error codes instead of unwinding across C-ABI.
* Additive-only `N-1` schema decoding across `SQLite`, `.srxcap`, `ui-state.v1.json`, `loro`, and `srx-proto`.

### Seam Guards and Trap Sinks

* Functions exported across `abi/*.h` can declare `requires ... else <err>` guards on non-`Unit` return types.
* Guards run in source order at entry, stay active under `--contracts=erase`, and skip `ensures` on fallback return.
* `SRX_ABI_VERSION 1u` stays unchanged (`G16`).
* Default `--trap-sink=inline` emits no external trap symbol.
* Opt-in `--trap-sink=platform` calls `extern void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id);`.
* Low byte of `fault_kind_word` holds `SnFaultKind` (`1..=11`); upper `24` bits hold `mod_tag_24` and `fn_tag_24`.

## 2. Coarse-Grained `FoundationBridge` Rules

External Rust `Foundation` crates stay behind handle-batched seams to prevent per-byte FFI overhead:

| `Foundation` Crate | Handle / Batch Seam | Prohibited Pattern |
| :--- | :--- | :--- |
| `ropey` | `BufferHandle` (range edit batch, viewport slice) | Per-character `char_at(i)` FFI calls |
| `tree-sitter` | `ParseHandle` (incremental edit + span batch) | Per-token callback across C-ABI |
| `cedar-policy` | `PolicyBatch` (request slice -> decision bitset) | Unbatched loop in hot UI render path |
| `rusqlite` / `loro` | Transaction-scoped `DbHandle` / `DocHandle` | Unchecked raw pointer borrows |
| `rustls` / `iroh` | `StreamFrame` ring buffers (`Draining` leases) | Secret bytes copied into normal `.sn` arenas |

## 3. Rollback Contract

* Track B consumers keep `SRX_BACKEND_<CRATE>=rust|sn` and `SRX_GUI_BACKEND=gpui|srx-sbc` switches for `<= 1` restart rollback with zero data loss.
* `crates/sn-bridge/` implements the zero-dependency schema registry, granularity linter, 3-target zero-`cbindgen` emitter (`.sn`, strict ISO C11 `abi/<seam>.h`, and Rust `catch_unwind` host stubs), `SlabPool`-backed host dispatch runtime, `SRX_BACKEND_<CRATE>` router, and `N-1` additive schema envelope decoder (`SN-FF-029`).
