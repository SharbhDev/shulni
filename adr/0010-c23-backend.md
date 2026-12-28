# ADR-0010: Backend Tier 1 Minimal `C11 ∩ C23` Segmented Core

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Superseded by [ADR-0011](./0011-c23-cpp23-polyglot-backend.md)
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-28`
* **Scope:** `Backend Tier 1` (`c11.rs`, `wave4/selfhost/src/emit.sn`), `sn-bridge`, `cc_driver`, `SRX_ABI_VERSION 1u`, `3-CC` `G8` DDC, and post-`v0.4.0` probed C23 extensions.
* **References:** [ADR-0011 (Supersedes this ADR)](./0011-c23-cpp23-polyglot-backend.md) | [Design: C23 Backend](../design/c23-backend.md) | [ADR-0001](./0001-stage1-c11.md) | [ADR-0004](./0004-wasm-backend.md) | [Oracle Retirement RFC](../design/rfc-oracle-retirement.md)

## Context

`GCC 15` defaults to `-std=gnu23` and `clang -std=c23` rejects C23 keywords used as unescaped identifiers.
`crates/srx-sn/src/c11.rs` and `crates/srx-sn/wave4/selfhost/src/emit.sn` previously emitted private struct fields and tagged-enum union payloads raw.
Test and verification harnesses also duplicated C compiler detection and misrouted `clang-cl` flags.
Forcing a pre-`v0.4.0` `SRX_ABI_VERSION 2u` cutover breaks C11, C++11, native MSVC `cl.exe`, and `rust-bindgen` consumers without wire-layout gain.
See [ADR-0009](./0009-oracle-retirement.md) for the Rust-oracle retirement contract.

## Decision

1. **Keep public headers and Stage 0 inside ISO `C11 ∩ C23`:**
   * Keep `SRX_ABI_VERSION` at `1u` across all `16` committed `abi/*.h` headers.
   * Keep `_Static_assert`, explicit `uint32_t tag;`, `uint8_t` wire `Bool`, and `{0}` zero-init.
   * Keep `sn_platform_trap` non-`_Noreturn` so `SN_TRAP_HOST_MOCK` returns cleanly.
   * Keep native Windows MSVC `cl.exe` in `.srx/c11-toolchains.yaml` (`6` frozen targets) to preserve `3-CC` `G8` DDC (`GCC`, `Clang`, `MSVC`).
   * Keep [ADR-0001](./0001-stage1-c11.md) unrenamed.

2. **Enforce Phase 0 keyword rejection and private escaping:**
   * Reject the closed 59-keyword ISO C11/C23 list on `extern fn`, `pub struct` fields, and `pub enum` payload variants with `DIAG_C11_IDENT_KEYWORD`.
   * Reject C11/C23 keywords on `PodStructSpec`, `PodField`, `BridgeOpSpec`, and `BridgeParam` names in `crates/sn-bridge/src/schema.rs`.
   * Prefix locals and parameters unconditionally with `sn_v_` and non-`pub` struct/enum fields with `sn_f_` in `c11.rs`, `emit.sn`, and `sn_diff.rs`.
   * Keep local `#define` constants unprefixed in `emit.sn` and check leading `_` before prefixing `sn_v_`.

3. **Consolidate C compiler drivers with `SRX_SN_C_STD`:**
   * Add transitional `crates/srx-sn/src/cc_driver.rs` for `conformance.rs`, `selfhost_stage2.rs`, `wasm_g10.rs`, `g3_lint_shadow.rs`, and `crates/sn-verify/src/soundness.rs`.
   * Add permanent zero-dependency `crates/sn-xtask/src/cc_driver.rs` for `sn_diff.rs` and `bench.rs` (`run_g0` only).
   * Keep a minimal local helper inside `crates/sn-bridge/tests/bridge_contract.rs` so `ADR-0009` removes dev-dependencies cleanly.
   * Match `clang-cl` / `clang-cl.exe` before `cl` / `cl.exe` on lowercased basenames and reject `SRX_SN_C_STD=c23` on `MsvcCl`.

4. **Verify C23 in a non-blocking Linux CI job:**
   * Add `c23-check` (`continue-on-error: true`, outside `bootstrap-3os-parity`) on `ubuntu-latest` running `clang` and `gcc-14` with `SRX_SN_C_STD=c23`.

5. **Defer probed private-TU C23 extensions until after `v0.4.0`:**
   * Gate `<stdckdint.h>` and `#embed` (`>= 4096 B`) on `G8`, `SN-DEF-007`, and `>= 2%` measured gain.
   * Guard `#embed` with nested `#if __STDC_VERSION__ >= 202311L && defined(__has_embed)` and `#if __has_embed("...") == __STDC_EMBED_FOUND__`.

## Consequences

* **Positive:** Private `.sn` identifiers stay safe under `-std=c11` and `-std=c23 -pedantic-errors -Werror` with zero ABI breakage.
  `clang-cl`, `cl.exe`, `clang`, and `gcc-14` route through consistent driver helpers.
* **Trade-off:** Public ABI names cannot match ISO C11/C23 keywords.
  Windows native `cl.exe` remains on `/std:c11`.
* **Out-of-band:** `FTLC` stays outside `.srx/c11-toolchains.yaml` until `SN-DEF-007` closes.

## Cross-References

* [design/c23-backend.md](../design/c23-backend.md)
* [design/c23-backend-review.md](../design/c23-backend-review.md)
* [design/rfc-ftlc-lessons.md](../design/rfc-ftlc-lessons.md)
* [design/rfc-oracle-retirement.md](../design/rfc-oracle-retirement.md)
