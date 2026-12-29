# ADR-0011: Backend Tier 1 Full ISO `C11 ∩ C23 ∩ C++23` Polyglot Emission

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-28`
* **Supersedes:** [ADR-0010](./0010-c23-backend.md)
* **Scope:** `Backend Tier 1` (`c11.rs`), `sn-bridge`, `cc_driver`, `SRX_ABI_VERSION 1u`, tracked `abi/*.h` (`19`), tracked C drivers, CI, and `c11-devloop`.
* **References:** [Design: C23/C++23 Backend](../design/c23-backend.md) | [ADR-0001](./0001-stage1-c11.md) | [ADR-0004](./0004-wasm-backend.md) | [ADR-0009](./0009-oracle-retirement.md) | [FTLC Brief](../design/rfc-ftlc-lessons.md)

## Context

Shulni finalized C23 and C++23 as co-equal host targets for `Backend Tier 1` output.
[ADR-0010](./0010-c23-backend.md) covered only ISO `C11 ∩ C23` and excluded C++23.
Emitted headers and `.c` units previously failed `-std=c++23 -Wall -Wextra -pedantic-errors -Werror` on `_Static_assert`, `{0}` zero-init, compound literals, and missing `extern "C"` guards.
Public ABI keyword rejection also omitted 50 ISO C++23 keywords and alternative operator tokens.

## Decision

1. **Emit polyglot ISO `C11 ∩ C23 ∩ C++23` headers and Stage 1 `.c` units:**
   * Keep `SRX_ABI_VERSION` at `1u` across all `19` tracked `abi/*.h` headers.
   * Define `SRX_STATIC_ASSERT(cond, msg)` mapping to `static_assert` on C23/C++23 and `_Static_assert` on C11.
   * Define `SRX_ZERO_INIT` mapping to `{}` on C23/C++23 and `{0}` on C11.
   * Define `SRX_SLICE_LIT(len_u)` mapping to `srx_slice_t{0u, 0u, (len_u), 0u}` on C++ and `(srx_slice_t){0u, 0u, (len_u), 0u}` on C.
   * Guard `srx_slice_t` with `SRX_SLICE_T_DEFINED` so multiple headers compose cleanly.
   * Wrap `abi/*.h` declarations (including `module.externs`, `srx_sn_ct_eq`, and `sn_platform_trap`) in `extern "C" { ... }` under `__cplusplus`.
   * Wrap `.c` TU `extern` declarations and `HOST_TRAP_SHIM_C` in `extern "C"` under `__cplusplus`.
   * Keep `wave4/selfhost/src/emit.sn` inside `C11 ∩ C23` until `SN-DEF-008` expands `OUT_CAP`. Stage 1 `stage2_core.c` compiles cleanly under C++23.

2. **Reject 109 ISO C11/C23/C++23 keywords at public ABI boundaries:**
   * Extend `ISO_C_KEYWORDS` in `crates/srx-sn/src/c11.rs` from 59 to 109 keywords.
   * Add the same 50 C++23 keywords to `crates/sn-bridge/src/schema.rs`.
   * Keep unconditional `sn_v_` local and `sn_f_` private field prefixing.

3. **Keep tracked C drivers polyglot across C11, C23, and C++23:**
   * Use `SRX_STATIC_ASSERT` across tracked `wave1/`, `wave3/`, `wave4/`, and `probes/` C drivers.
   * Use `#ifdef __cplusplus` `<atomic>` (`std::atomic`) versus C11 `<stdatomic.h>` in `probes/rp2350/sn_trap_rp2350.c` and `probes/rp2350/spsc_harness.c`.

4. **Add `CStd::Cpp23` (`SRX_SN_C_STD=c++23|cpp23`) to all compiler driver helpers:**
   * On `GnuClang`, pass `-std=c++23 -fno-exceptions -fno-rtti` and wrap non-link inputs with `-x c++` (resetting with `-x none` only before link inputs).
   * On `ClangCl`, pass `/Tp` per non-link input with `/clang:-std=c++23 /clang:-pedantic-errors /clang:-fno-exceptions /clang:-fno-rtti`.
   * On native MSVC `cl.exe`, pass `/Tp` per non-link input with `/std:c++23 /EHs-c- /GR- /D_HAS_EXCEPTIONS=0` and skip `/experimental:c11atomics`.
   * Preserve native MSVC `/std:c11` for `G8` 3-CC DDC and keep rejecting `SRX_SN_C_STD=c23` on `MsvcCl`.

5. **Extend `c11-devloop` and require polyglot checks in CI:**
   * Add `clang_c23_o0`, `clang_c23_o2`, `clangxx_cpp23_o0`, `clangxx_cpp23_o2`, and optional `ftlc_cpp23` lanes to `cargo xtask bench c11-devloop`.
   * Require Linux `c23-check` to pass with Clang and GCC in C23 and C++23 modes.
   * Require Windows `cpp23-msvc-check` to pass with `cl.exe` and `SRX_SN_C_STD=c++23`.
   * Keep strict ISO C11 as the G9 floor. Require the polyglot checks in addition to this floor.

## Consequences

* **Positive:** Emitted `abi/*.h` headers and `.c`/`.cc` TUs compile cleanly under `-std=c11`, `-std=c23`, `-std=c++23`, and MSVC `/std:c++23` with zero ABI break.
  Host C++23 drivers link directly with unmangled C ABI symbols.
* **Trade-off:** Public ABI names cannot match ISO C11, C23, or C++23 keywords.
  Stage 2 `emit.sn` output waits on `OUT_CAP` expansion under `SN-DEF-008`.
* **Unchanged:** `SRX_ABI_VERSION` stays `1u`, frozen manifest counts stay unchanged, and `FTLC` stays out-of-band.

## Cross-References

* [ADR-0010 (Superseded)](./0010-c23-backend.md)
* [design/c23-backend.md](../design/c23-backend.md)
* [design/rfc-ftlc-lessons.md](../design/rfc-ftlc-lessons.md)
* [design/rfc-oracle-retirement.md](../design/rfc-oracle-retirement.md)
