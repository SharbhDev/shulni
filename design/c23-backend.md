# Shulni Backend Tier 1 Polyglot `C11 ∩ C23 ∩ C++23` Design (`ADR-0011`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [ADR-0010 (Superseded)](../adr/0010-c23-backend.md) | [ADR-0001](../adr/0001-stage1-c11.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [AGENTS.md](../AGENTS.md) | [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [GTM Strategy](./gtm.md) | [C11 Dossier](../dossiers/c11/README.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [Specs: Language](../specs/sn.md) | [Specs: ABI](../specs/abi.md) | [DEFERRED.md](../DEFERRED.md) | [Toolchains](../.srx/c11-toolchains.yaml) | [Gates Ledger](../.srx/gates.yaml) | [Tasks Manifest](../bench/llm/tasks.yaml) | [Oracle Retirement](./rfc-oracle-retirement.md) | [FTLC Brief](./rfc-ftlc-lessons.md) | [Review Report](./c23-backend-review.md)

---

## Overview

This design defines how **Shulni (`sn` / `.sn`)** adopts ISO C23 (`ISO/IEC 9899:2024`) and ISO C++23 (`ISO/IEC 14882:2024`) inside `Backend Tier 1` (`sn-emit-core`). It preserves `SRX_ABI_VERSION 1u`, native Windows MSVC `cl.exe`, and 3-compiler Diverse Double-Compiling (`DDC`) for `G8`. It aligns with [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md) (`ADR-0009`). [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) supersedes [ADR-0010](../adr/0010-c23-backend.md) and extends emission from `C11 ∩ C23` to full `C11 ∩ C23 ∩ C++23` polyglot output.

The design uses a **polyglot `C11 ∩ C23 ∩ C++23` boundary**:

* **Public `abi/*.h` headers (`19` tracked files) and Stage 1 `.c` units:** Compile cleanly under `-std=c11`, `-std=c23`, `-std=c++23`, and MSVC `/std:c++23` at `SRX_ABI_VERSION 1u`. They emit `SRX_STATIC_ASSERT`, `SRX_ZERO_INIT`, `SRX_SLICE_LIT`, `SRX_SLICE_T_DEFINED`, and `extern "C"` linkage guards.
* **Stage 2 freestanding emitter (`wave4/selfhost/src/emit.sn`):** Stays inside `C11 ∩ C23` while `OUT_CAP = 16384`. Stage 1 output (`stage2_core.c`) compiles cleanly under C++23.
* **Private emitted `.c` translation units (TUs):** Compile under `-std=c11`, `-std=c23`, and `-std=c++23` in **Phase 0**. After `v0.4.0` `G8` and `SN-DEF-007` close, **Phase 1** enables probed private-TU C23 extensions (`#embed` and `<stdckdint.h>`) only when benchmarks show `>= 2%` gain.
* **Out-of-band FTLC:** The Faster Than Light Compiler (FTLC, a C23/C++23 compiler by Rysana, Inc.) stays out of `.srx/c11-toolchains.yaml`. Out-of-band benchmarking runs via `cargo xtask bench c11-devloop` across C11, C23, and C++23 lanes ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)).

## Key Terms

| Term | Definition |
| :--- | :--- |
| **`C23 Core`** | `-std=c23`, `static_assert`, `enum : uint32_t`, `{}` zero-init, and C23 keywords. `static constexpr` needs upstream `Clang 19+`. |
| **`Probed C23 Extensions`** | Optional private-TU C23 code guarded by `__STDC_VERSION__ >= 202311L` plus `__has_embed` or `__has_include(<stdckdint.h>)`, distinct from `Backend Tier 2` (`wasm32`). |
| **`Tier 0`** | In-process `srx-sn check` static pass budgeted at `p99 <= 100 ms` (`G1`). It emits zero C code. |
| **`Stage 1 / 2a / 2b / 2c`** | `G8` bootstrap stages: `Stage 1` (Rust) or `stage0_min.c` builds `Stage 2a`, which builds identical `Stage 2b` and `Stage 2c`. |
| **`SN-DEF-007` / `SN-DEF-008`** | Open [DEFERRED.md](../DEFERRED.md) gaps: physical Pi Zero 2 W, `RP2350`, and `7B`–`14B` runs (`SN-DEF-007`); full `.sn` self-host `G8` (`SN-DEF-008`). |
| **`SN-P02` / `SN-P04` / `SN-P05`** | Normative [principles/README.md](../principles/README.md) rules: secret opacity (`SN-P02`), deterministic builds (`SN-P04`), and soundness (`SN-P05`). |
| **`SN-INV-01` / `SN-AF-004`** | Crypto exclusion from `Backend Tier 1` C (`SN-INV-01`, `G17.3`) and zero compiler plugins or macros (`SN-AF-004`, [features/freeze.md](../features/freeze.md)). |
| **`G0` / `G5` / `G7` / `G10` / `G16`** | [Gates](../.srx/gates.yaml): `G0` ARM64 overhead vs. C baseline, `G5` `RP2350` SRAM, `G7` source-map traps, `G10` C vs. `wasm32` parity, `G16` ABI headers. |
| **`SN_TRAP_HOST_MOCK`** | Test mode in `crates/srx-sn/probes/rp2350/sn_trap_rp2350.c` where non-`_Noreturn` `sn_platform_trap` records a fault and returns. |
| **`srx-sn worker --stdio`** | Persistent framed stdio server (`ADR-0009`) decoupled from `sn-lsp` and `sn-site`. |

## The Problem

Keeping `Backend Tier 1` unprepared for `-std=c23` leaves two defects open ahead of `v0.4.0`:

1. **C23 keyword collisions break valid `.sn` code under `-std=c23`:** `crates/srx-sn/src/frontend.rs` accepts identifiers that are C23 keywords (`bool`, `nullptr`, `constexpr`, `typeof`, `typeof_unqual`, `alignas`, `alignof`, `static_assert`, `thread_local`). `crates/srx-sn/src/c11.rs` emits struct fields (`emit_struct_header`), tagged-enum union payload fields (`emit_tagged_enum_def`), and seven expression/assignment access sites raw. `crates/srx-sn/wave4/selfhost/src/emit.sn` escapes only `signed` in `put_var_ident` and bypasses it on multiple paths. Valid `.sn` code fails under `GCC 15` (defaults to `-std=gnu23`) and `clang -std=c23`.
2. **Seven duplicated C compiler drivers mishandle `clang-cl`:** Seven Rust files duplicate compiler detection and flags (`conformance.rs`, `wasm_g10.rs`, `g3_lint_shadow.rs`, `bridge_contract.rs`, `sn_diff.rs`, `soundness.rs`, and `bench.rs`). Checking `lower == "cl" || lower.ends_with("cl.exe")` misroutes both `clang-cl` (not matched, sends `-std=*`) and `clang-cl.exe` (matches `ends_with("cl.exe")`, sends `/std:*`). `clang-cl` rejects both flags and requires `/clang:-std=*`. Ten tests in `conformance.rs` also bypass `C11Toolchain` and branch directly on `is_msvc`.

Forcing a pre-`v0.4.0` `SRX_ABI_VERSION 2u` cutover and dropping native MSVC `cl.exe` adds wide churn with zero wire-layout gain. Every substantive C23 gain (`#embed`, `<stdckdint.h>`) belongs inside private `.c` TUs behind version-checked preprocessor probes.

## Goals

* **Eliminate C23 keyword collisions (`Phase 0`):** Reject C11/C23 keywords on `pub struct`/`pub enum` fields crossing `abi/*.h`, `extern fn` names, and `sn-bridge` `PodField`/`PodStructSpec`/`BridgeOpSpec`/`BridgeParam` names. Prefix private struct/union fields unconditionally with `sn_f_` and locals/params unconditionally with `sn_v_` in both `c11.rs` and `emit.sn` (eliminating keyword byte tables in `emit.sn`).
* **Consolidate seven C compiler drivers cleanly (`Phase 0`):** Add one transitional pure-`std` `srx_sn::cc_driver` helper (for `conformance.rs`, `wasm_g10.rs`, `g3_lint_shadow.rs`, and `soundness.rs`), one permanent pure-`std` `sn_xtask::cc_driver` helper (for `sn_diff.rs` and `bench.rs`, leaving `g2.rs`'s `find_in_path` intact), and a self-contained helper inside `crates/sn-bridge/tests/bridge_contract.rs` so `ADR-0009` can remove `[dev-dependencies] srx-sn` without rework. Route all ten bypassing `conformance.rs` sites through `C11Toolchain`.
* **Add non-blocking Linux `-std=c23` CI verification (`Phase 0`):** Run `SRX_SN_C_STD=c23` checks on `ubuntu-latest` with `clang` and `apt-get`-installed `gcc-14` (`continue-on-error: true`, not in `bootstrap-3os-parity` `needs:`).
* **Preserve `SRX_ABI_VERSION 1u` and `G8` 3-CC DDC:** Keep all `16` committed `abi/*.h` headers, `bootstrap/stage0/stage0_min.c`, native MSVC `cl.exe` in [`.srx/c11-toolchains.yaml`](../.srx/c11-toolchains.yaml) (`6` targets), and `G8` 3-CC DDC (`GCC`, `Clang`, `MSVC`) intact.
* **Gate post-`v0.4.0` probed private-TU C23 extensions (`Phase 1`):** Require both `G8` and `SN-DEF-007` closed plus `>= 2%` measured gain (binary size, ARM64 `G0` runtime, or compile time) with zero `G10` (`wasm32`) parity regressions.

## Non-Goals

* Bumping `SRX_ABI_VERSION` to `2u` or breaking C11, C++11, native MSVC `cl.exe`, or default `rust-bindgen` consumers ([design/shulni.md](./shulni.md) CUJ 5).
* Replacing native Windows MSVC `cl.exe` with `clang-cl` in `.srx/c11-toolchains.yaml` or dropping `G8` 3-CC DDC.
* Emitting C23 `bool` on the ABI wire (stays `uint8_t` to prevent invalid-`_Bool` UB) or `unreachable()` after `sn_platform_trap` (returns in `SN_TRAP_HOST_MOCK`).
* Emitting `[[unsequenced]]` or `[[reproducible]]` attributes (merged single-TU `pkg.rs` output already gets intra-TU IPO without UB risk under `--contracts=trap`, which traps failed `requires`/`ensures` at runtime, or `&T` aliasing).
* Emitting `nullptr`, `typeof`, or `static constexpr` in baseline output.
* Adding `c_std` to `.map.yaml` `schema_version: 2` (source-map trap resolution for `G7` does not depend on C standard) or adding new frontend/IR/EBNF checked-math intrinsics (`wasm.rs` and `guide.rs` stay unchanged).
* Adopting FTLC plugins (`SN-AF-004`), renaming `.srx/c11-toolchains.yaml` or `adr/0001-stage1-c11.md`, editing `dossiers/`, or changing frozen counts (`18 + 7` gates, `6` toolchains, `30` tasks in [tasks.yaml](../bench/llm/tasks.yaml)).
* Rewriting `wave4/selfhost/src/emit.sn` compound literals before `SN-DEF-008` expands `OUT_CAP`.

## Critical User Journeys (CUJs)

### CUJ 1: C11 and C23 Keyword-Safe Emission Parity (`Phase 0`)

* **Given:** A `.sn` fixture defines private structs, private fields, tagged-enum payload variants, constants, and locals named after C23 keywords (`bool`, `nullptr`, `constexpr`, `typeof`, `typeof_unqual`, `alignas`, `alignof`, `static_assert`, `thread_local`).
* **When:** CI compiles the fixture through both `c11.rs` and `wave4/selfhost/src/emit.sn` (via its existing self-host driver test), then builds both outputs with `clang` and `gcc-14` under `-std=c11` and `-std=c23 -pedantic-errors -Werror`.
* **Then:** All four builds exit `0` with zero warnings, public `abi/*.h` keyword fields reject with a dedicated diagnostic code, and `wave4/selfhost/sn.lock` verifies without error.

### CUJ 2: Shared `CcDriver` Routing With `SRX_SN_C_STD` (`Phase 0`)

* **Given:** A caller sets `SRX_SN_CC` to `clang`, `gcc-14`, `clang-cl`, `clang-cl.exe`, `cl`, or `cl.exe`, and sets optional `SRX_SN_C_STD=c11|c23` (default `c11`).
* **When:** Any of the seven C-compiler harnesses invokes its `CcDriver` helper.
* **Then:** `clang-cl` and `clang-cl.exe` resolve to `ClangCl` (`/clang:-std=c11` or `/clang:-std=c23` plus `/clang:-pedantic-errors`), `cl`/`cl.exe` resolve to `MsvcCl` (`/std:c11`; returns `Err` if `c23` requested), and GNU/Clang resolve to `GnuClang` (`-std=c11` or `-std=c23`, keeping `-Wall -Wextra -pedantic-errors -Werror`).

### CUJ 3: Unbroken `SRX_ABI_VERSION 1u` Consumers and 3-CC `G8` DDC (`Permanent`)

* **Given:** External C11, C23, C++11, native MSVC `cl.exe`, and default `rust-bindgen` consumers include generated `abi/*.h` headers ([design/shulni.md](./shulni.md) CUJ 5), and CI runs `MSan` on Linux Clang only (matching `.srx/c11-toolchains.yaml`).
* **When:** `Sharbh`, `Prangri`, and `G8` bootstrap builds compile `abi/*.h` and `bootstrap/stage0/stage0_min.c` across `GCC`, `Clang`, and native `MSVC` on Linux, macOS, and Windows.
* **Then:** All `16` committed `abi/*.h` headers pass `_Static_assert` checks at `SRX_ABI_VERSION 1u`, `Bool` remains `uint8_t`, and 3-CC `G8` DDC stays intact.

### CUJ 4: Post-`v0.4.0` Probed Private-TU C23 Extensions (`Phase 1`, `G5`, `G10`)

* **Given:** Both `G8` and `SN-DEF-007` are closed, benchmarks prove `>= 2%` gain on `G0` ARM64 runtime, binary size, or compile time, and a `.sn` module contains `sn-asset-gen` static byte tables (`>= 4096 B`) or checked-overflow arithmetic.
* **When:** `srx-sn` compiles the module for `RP2350` (`arm-none-eabi-gcc 14.2 -ffreestanding -fstack-usage`) and host `GCC 15+` / `Clang 19+`.
* **Then:** Strict `-std=c11 -pedantic-errors` and `GCC 14.2` take the pure-C11 `#else` branches within `<= 256 KiB` SRAM (`G5`), while `-std=c23` on `GCC 15+` / `Clang 19+` activates `#embed` and `<stdckdint.h>` with `>= 10,000`-program `G10` parity against `wasm32`.

---

## Technical Plan (Architecture)

```mermaid
flowchart LR
    IR["Typed SSA IR (ir.rs)"] --> Emit["c11.rs + emit.sn (Unconditional sn_v_ / sn_f_ Private Escaping)"]
    Emit --> AbiH["Public abi/*.h (C11 ∩ C23, SRX_ABI_VERSION 1u, Keyword-Rejected)"]
    Emit --> Seed["stage0_min.c (C11 ∩ C23, 3-CC DDC)"]
    Emit --> PrivC["Private .c TU (C11 Base + Phase 1 Probed #embed / stdckdint.h)"]
    AbiH --> H1["srx_sn::cc_driver (4 harnesses, transitional)"]
    PrivC --> H1
    AbiH --> H3["bridge_contract.rs self-contained helper (ADR-0009 safe)"]
    PrivC --> H2["sn_xtask::cc_driver (sn_diff, bench)"]
    H1 --> Comp["GnuClang | ClangCl | MsvcCl"]
    H2 --> Comp
    H3 --> Comp
    Comp --> CI["G9 Sanitizers (MSan: Linux Clang only) + G5 RP2350 + Non-Blocking Linux C23 CI"]
```

### 1. Closed Keyword List and Zero-Table Escaping (`Phase 0`)

* **Single closed ISO C11/C23 keyword list** (used only for static boundary rejection in `c11.rs` and `sn-bridge/src/schema.rs`): `auto`, `bool`, `break`, `case`, `char`, `const`, `constexpr`, `continue`, `default`, `do`, `double`, `else`, `enum`, `extern`, `false`, `float`, `for`, `goto`, `if`, `inline`, `int`, `long`, `nullptr`, `register`, `restrict`, `return`, `short`, `signed`, `sizeof`, `static`, `static_assert`, `struct`, `switch`, `thread_local`, `true`, `typedef`, `typeof`, `typeof_unqual`, `union`, `unsigned`, `void`, `volatile`, `while`, `alignas`, `alignof`, `_Alignas`, `_Alignof`, `_Atomic`, `_BitInt`, `_Bool`, `_Complex`, `_Decimal32`, `_Decimal64`, `_Decimal128`, `_Generic`, `_Imaginary`, `_Noreturn`, `_Static_assert`, `_Thread_local`.
* **Public ABI boundary (fail-closed rejection, zero silent rename):** Reject any name in the closed list on `extern fn`, `pub struct` fields, `pub enum` payload variants (`c11.rs`, new diagnostic `C11_IDENT_KEYWORD`), and `sn-bridge` `PodField.name`, `PodStructSpec.name`, `BridgeOpSpec.name`, `BridgeParam.name` (`crates/sn-bridge/src/schema.rs` keeps a local copy because `srx-sn` is only a dev-dependency). Existing `abi/*.h` spelling stays untouched.
* **Private fields and locals (unconditional prefix, zero keyword table in `emit.sn`):**
  * `crates/srx-sn/src/c11.rs` already prefixes locals and params unconditionally with `sn_v_`. Extend private (non-`pub`) struct fields and private tagged-enum union payload fields to unconditional `sn_f_` prefixing across `emit_struct_header`, `emit_tagged_enum_def`, `offsetof` assertions, `Stmt::Assign`, `Stmt::IndexAssign`, `Expr::Call`, `Expr::StructLit`, `Expr::Field`, `Expr::Match`, and `lower_lvalue_ptr`.
  * `crates/srx-sn/wave4/selfhost/src/emit.sn`: Simplify `put_var_ident` to emit `sn_v_` unconditionally (checking original leading `_` byte before emitting `sn_v_` for `ST_LET` `(void)` suppress). Add `put_field_ident` emitting `sn_f_` unconditionally (zero byte-table checks in `.sn`). Keep `put_consts` aligned with `EX_VAR` (`cn_mod > 0` keeps `#define SRX_<mod>__<name>`; `cn_mod == 0` matches `EX_VAR`). Verify `OUT_CAP = 16384` headroom across the 34 self-compiled files.
* **`sn_diff.rs` driver parity:** Apply the matching `sn_f_` rule for non-public test struct/variant field accesses in `crates/sn-xtask/src/sn_diff.rs` (`emit_random_init`, `emit_type_helpers`, and `ExprParser::parse_postfix`).

### 2. `CcDriver` Consolidation Contract (`Phase 0`)

Because `crates/sn-xtask` is zero-dep pure `std` ([AGENTS.md](../AGENTS.md) §4) and `ADR-0009` removes `[dev-dependencies] srx-sn` from `crates/sn-bridge/Cargo.toml`:

1. **`crates/srx-sn/src/cc_driver.rs`** (transitional until `ADR-0009` retires `srx-sn`/`sn-verify`): serves `conformance.rs`, `wasm_g10.rs`, `g3_lint_shadow.rs`, and `soundness.rs`.
2. **`crates/sn-xtask/src/cc_driver.rs`** (permanent): serves `sn_diff.rs` and `bench.rs`. (`g2.rs` runs zero C compilers; it only exports `pub(crate) fn find_in_path` reused by `bench.rs`.)
3. **`crates/sn-bridge/tests/bridge_contract.rs`**: uses a minimal local `CcDriver` helper so removing `[dev-dependencies] srx-sn` in `ADR-0009` requires zero rework.

* **Basename detection:** Lowercase `Path::new(bin).file_name()` and match `clang-cl` / `clang-cl.exe` **before** `cl` / `cl.exe`.
* **Standard selector:** `SRX_SN_C_STD=c11|c23` (default `c11`). Passing `c23` with `MsvcCl` returns `Err("MSVC cl.exe does not support -std=c23")`.
* **Driver flags & options struct (`CompileOpts`: `opt`, `debug`, `repro`, `compile_only`, `extra_flags`, `defines`):**
  * `GnuClang`: `-std=c11|c23 -Wall -Wextra -pedantic-errors -Werror -ffp-contract=off`, `.o`, `SanMode::{None, Ubsan, AsanUbsan, Msan, Tsan}` (`Msan` on Linux Clang only).
  * `ClangCl`: `/clang:-std=c11|c23 /clang:-pedantic-errors /W4 /WX /fp:strict` (no `/permissive-`, which is MSVC's C++ flag), `.obj`, default CRT `/MT`, ASan uses `/MD -fsanitize=address -fsanitize-trap=undefined` and fails closed with a clear error if `clang_rt.asan_dynamic-x86_64.dll` is missing from `PATH`.
  * `MsvcCl`: `/std:c11 /W4 /WX /permissive- /fp:strict` (preserving `.srx/c11-toolchains.yaml` flags plus per-test `/experimental:c11atomics`, `/DSN_TRAP_HOST_MOCK=1`, `/Brepro`), `.obj`, no sanitizers.
* **Harness specifics:** `bench.rs` (`eval_rp2350_sram_json`) never overrides `arm-none-eabi-gcc` with `SRX_SN_CC`. `sn_diff.rs` preserves `asan_options_value` and `Verdict::compiler` tag format (`"c11:clang"` under default `c11`, `"c23:clang"` under `c23`). `soundness.rs` honors `SRX_SN_CC` and skips gracefully on `MsvcCl` where UBSan is absent.

### 3. Permanent `C11 ∩ C23` Public Boundary (`SRX_ABI_VERSION 1u`)

Keep `SRX_ABI_VERSION` at `1u` across `crates/sn-base/src/math.rs`, `stdlib/sn-base/src/math.sn`, `stdlib/sn-sys/src/lib.sn`, `stdlib/sharbh-core/src/lib.sn`, `crates/srx-sn/src/c11.rs`, `crates/sn-bridge/src/schema.rs` (re-export), and all `16` committed `abi/*.h` headers. Keep `_Static_assert`, explicit `uint32_t tag;`, `uint8_t` wire `Bool`, `{0}` zero-init, and non-`_Noreturn` `sn_platform_trap` (never emit `unreachable()` because `SN_TRAP_HOST_MOCK` returns after recording traps). Keep `bootstrap/stage0/stage0_min.c` strictly inside `C11 ∩ C23` for `G8` 3-CC DDC.

### 4. Post-`v0.4.0` Probed Private-TU C23 Extensions (`Phase 1`)

* **Correct `math.sn` state & zero-new-IR lowering (`<stdckdint.h>`):** `stdlib/sn-base/src/math.sn` uses `requires ... else Err(...)` (`trap_add_u64`/`trap_sub_u64`/`trap_div_u64`/`trap_rem_u64`) and an inline `if a > U64_MAX / b` guard (`trap_mul_u64`). Lower checked arithmetic inside `crates/srx-sn/src/c11.rs` only — zero new frontend/IR/EBNF intrinsics, leaving `wasm.rs`, `guide.rs`, and `stdlib/sn-base/abi/sn_base.h` unchanged. Guard strictly with `#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_include) && __has_include(<stdckdint.h>)` and pure-C11 `#else` fallback.
* **Binary asset embedding (`#embed`):** Prerequisite: `sn-asset-gen` ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) Track 4). Threshold: static byte arrays `>= 4096 B` carried via `ModuleIr` asset metadata. Guard with **nested** `#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)` then `#if __has_embed("...") == __STDC_EMBED_FOUND__` (because `#if` does not short-circuit function-like `__has_embed` inside `&&`). Reject `..` traversal, pass explicit `--embed-dir=<dir>` (GCC `15+` / Clang `19+`), and emit plain C11 byte-array initializers in `#else` (also covering `__STDC_EMBED_NOT_FOUND__` and `__STDC_EMBED_EMPTY__`).

---

## Risks and Mitigations

* **`OUT_CAP = 16384` overflow in `wave4/selfhost/src/emit.sn`:** Unconditional `sn_v_` and `sn_f_` prefixes expand output bytes. Check peak byte usage across all 34 self-compiled files in Phase 0 before merging.
* **Missing `clang_rt.asan_dynamic-x86_64.dll` on Windows `ClangCl`:** Check `PATH` before launching ASan binaries and return an actionable error instead of opaque `0xc0000142` crashes.
* **`#embed` path traversal or missing asset (`Phase 1`):** Enforce `is_safe_rel_path` (`O_NOFOLLOW`) inside `sn-asset-gen`, reject `..`, and fall back cleanly when `__STDC_EMBED_FOUND__` is false.
* **Cross-compiler divergence (`Phase 1`):** Run `G10` (`>= 10,000` programs vs. `wasm32`) across both C11-fallback (`GCC 14.2`, `MSVC`) and C23-active (`GCC 15+`, `Clang 19+`) builds.
* **Ubuntu `24.04` default GCC `13.x` lacking C23:** Install `gcc-14` explicitly via `apt-get update && apt-get install -y gcc-14` in the non-blocking CI job.

---

## Alternatives Considered

### Alternative A: Pre-`v0.4.0` Breaking Cutover to C23-Only `abi/*.h` (`SRX_ABI_VERSION 2u`)

* **Pros:** Uses bare `static_assert` and `enum : uint32_t` in both `.c` and `abi/*.h`.
* **Cons:** Forces an ABI bump with zero wire-layout change, breaks C11/C++11/MSVC/`bindgen` consumers ([design/shulni.md](./shulni.md) CUJ 5), regenerates `16` headers, updates `8` `.c` drivers, `3` `stdlib` packages, and `g2.rs`/`bench.rs` ahead of `SN-DEF-007` and `SN-DEF-008`.
* **Reason for Rejection:** High migration cost for purely syntactic changes; `C11 ∩ C23` at `SRX_ABI_VERSION 1u` keeps every consumer working.

### Alternative B: Replace Native MSVC `cl.exe` With `clang-cl` Pre-`v0.4.0`

* **Pros:** Runs `-std=c23` on all three desktop CI OSes immediately.
* **Cons:** Reduces `G8` DDC from 3 compiler lineages (`GCC`, `Clang`, `MSVC`) to 2 (`GCC`, `Clang`/`clang-cl`) and adds Windows `/MD` + ASan DLL CI plumbing.
* **Reason for Rejection:** Retaining `cl.exe` preserves 3-CC DDC; `ClangCl` remains supported in `cc_driver` for optional runs.

### Alternative C: Target MSVC `/std:clatest` for C23 3-CC DDC

* **Pros:** Keeps `cl.exe` in `.srx/c11-toolchains.yaml` while enabling newer syntax.
* **Cons:** Moving target across VS updates; lacks full `constexpr`, native `bool`, `#embed`, and `<stdckdint.h>` parity.
* **Reason for Rejection:** Fails reproducible strict checking (`SN-P04`, `G9`).

### Alternative D: Emit `[[unsequenced]]` / `[[reproducible]]` Attributes

* **Pros:** Standard ISO C purity hints.
* **Cons:** Merged single-TU `pkg.rs` output already gets intra-TU IPO; `[[unsequenced]]` risks UB under `--contracts=trap` or `&T` aliasing without new proofs.
* **Reason for Rejection:** Premature optimization with soundness risk and zero proven `G0` bottleneck.

### Alternative E: Dual-Lane C23/C++23 + FTLC Backend (`stage0.cc`, 4-CC DDC)

* **Pros:** Single-process host builds for zero-`extern` tools.
* **Cons:** Breaks pure-C `abi/*.h`, adds `-fno-exceptions -fno-rtti` MCU risk, enlarges the Stage 0 seed, and couples core builds to a compiler that rejects `.a`/`.o` archives and ships no sanitizers.
* **Reason for Rejection:** Pure `C11 ∩ C23` keeps `stage0_min.c` portable; FTLC stays out-of-band post-`SN-DEF-007` ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)).

### Alternative F: Selective 59-Keyword Byte Table in `emit.sn` or 7 Duplicated Drivers

* **Pros:** Avoids prefixing non-keyword local variables or adding shared helper modules.
* **Cons:** Duplicates a 59-keyword table across Rust and `.sn` ASCII byte checks and drifts on C2y keywords; seven driver copies keep drifting on `clang-cl` flags.
* **Reason for Rejection:** Unconditional `sn_v_` / `sn_f_` private prefixing plus shared `cc_driver` helpers eliminates keyword tables in `.sn` and centralizes flags.

---

## Non-Functional Requirements

* **Security & Soundness (`SN-P02`, `SN-P04`, `SN-P05`, `G9`):** External `-fno-lto` PQC `.a` archives stay outside `Backend Tier 1` (`SN-INV-01`, `G17.3`). `Bool` stays `uint8_t` over FFI, `sn_platform_trap` never emits `unreachable()`, and `bootstrap/stage0/stage0_min.c` keeps `G8` 3-CC DDC.
* **Performance (`G0`, `G1`, `G5`, `G10`):** Phase 0 changes C symbol spelling only, adds zero runtime overhead, and leaves `Tier 0` (`G1`, `p99 <= 100 ms`) untouched. Phase 1 requires `>= 2%` gain on `G0` ARM64 runtime, binary size, or compile time and zero `G5` (`<= 256 KiB` SRAM) regression.
* **Rollback:** Phase 0 stays backward-compatible with `-std=c11` and `SRX_ABI_VERSION 1u`. Phase 1 probes revert individually via preprocessor guards.

---

## Additional Resources

* [ADR-0001: Stage 1 Strict ISO C11 Backend](../adr/0001-stage1-c11.md) — Current baseline kept unrenamed.
* [ADR-0004: Backend Tier 2 (`wasm32`/`WASI 0.3`)](../adr/0004-wasm-backend.md) — `G10` differential parity contract.
* [Oracle Retirement Design](./rfc-oracle-retirement.md) — Aligned `ADR-0009` design (`stage0_min.c`, 3-CC DDC).
* [FTLC Lessons Brief](./rfc-ftlc-lessons.md) — Companion Track 1 (`post-SN-DEF-007`) and Track 4 (`sn-asset-gen`) brief.
* [Consolidated 5-Stage Review Report](./c23-backend-review.md) — Initial findings and re-audit log.

---

## Future Improvements

* **GCC `15` cross-toolchain promotion:** Re-evaluate making `#embed` and `<stdckdint.h>` baseline once `arm-none-eabi-gcc 15+` and `riscv32-unknown-elf-gcc 15+` standardize in CI.
* **Post-`SN-DEF-007` FTLC C23 dev-loop benchmark:** Run `cargo xtask bench c11-devloop` comparing `ftlc -std=c23` and `clang -std=c23 -O0`.

---

## Detailed Implementation Plan

Protected counts stay frozen (`.srx/gates.yaml`: `18 + 7`, `.srx/c11-toolchains.yaml`: `6`, `tasks.yaml`: `30`). Phase 0 modifies zero `.sn` grammar, `SRX_ABI_VERSION`, committed `abi/*.h`, or `.c` runtime drivers.

### Phase 0: Pre-`v0.4.0` Hygiene Patch

1. **`crates/srx-sn/src/c11.rs` (Modify):** Define the closed ISO C11/C23 keyword list (`Technical Plan §1`). Reject keyword names on `extern fn`, `pub struct` fields, and `pub enum` payload variants with diagnostic `C11_IDENT_KEYWORD`. Prefix private struct/union fields unconditionally with `sn_f_` across `emit_struct_header`, `emit_tagged_enum_def`, `offsetof`, `Stmt::Assign`, `Stmt::IndexAssign`, `Expr::Call`, `Expr::StructLit`, `Expr::Field`, `Expr::Match`, and `lower_lvalue_ptr`.
2. **`crates/sn-bridge/src/schema.rs` (Modify):** Add a local copy of the closed ISO C11/C23 keyword list (because `srx-sn` is a dev-dependency only). Reject keyword names on `PodField.name`, `PodStructSpec.name`, `BridgeOpSpec.name`, and `BridgeParam.name` inside `validate_seam_spec` with error message `"C11/C23 keyword '{name}' is forbidden in ABI seam '{seam}'"`.
3. **`crates/srx-sn/wave4/selfhost/src/emit.sn` & `crates/srx-sn/wave4/selfhost/sn.lock` (Modify):** Simplify `put_var_ident` to emit `sn_v_` unconditionally (checking original leading `_` byte before prefixing for `ST_LET` `(void)` suppression). Add `put_field_ident` emitting `sn_f_` unconditionally (zero keyword byte table). Route `ST_LET`, `ST_INDEX_ASSIGN`, `ST_ASSIGN`, `ST_FIELD_ASSIGN`, `ST_FIELD_INDEX_ASSIGN`, `ST_FOR_START`, `put_structs`, and `put_expr` tags `4` (`.`), `5` (`.field =`), `11` (`->`). Keep `put_consts` consistent with `EX_VAR` (`cn_mod > 0` keeps `#define SRX_<mod>__<name>`). Verify `OUT_CAP = 16384` headroom on all 34 self-compiled files. Refresh `crates/srx-sn/wave4/selfhost/sn.lock` with the repo lock-refresh command.
4. **`crates/srx-sn/src/cc_driver.rs` (Create) & `crates/srx-sn/src/lib.rs` (Modify):** Pure-`std` `CcDriver { GnuClang, ClangCl, MsvcCl }` matching lowercased `Path::new(bin).file_name()` (`clang-cl`/`clang-cl.exe` before `cl`/`cl.exe`), honoring `SRX_SN_CC` and `SRX_SN_C_STD=c11|c23` (default `c11`; `MsvcCl` returns `Err` for `c23`). Define `SanMode::{None, Ubsan, AsanUbsan, Msan, Tsan}` and `CompileOpts { opt, debug, repro, compile_only, extra_flags, defines }` per `Technical Plan §2` (`GnuClang` keeps `-Wall -Wextra -pedantic-errors -Werror`; `ClangCl` adds `/clang:-pedantic-errors` and uses `/MD` for ASan with `PATH` check for `clang_rt.asan_dynamic-x86_64.dll`). Mark helper transitional for `ADR-0009` retirement.
5. **4 `srx-sn`-dependent harnesses (Modify):** Refactor `crates/srx-sn/tests/conformance.rs` (including all 10 external `if tc.is_msvc` sites and per-test `/experimental:c11atomics`, `/DSN_TRAP_HOST_MOCK=1`, `/Brepro`), `crates/srx-sn/tests/wasm_g10.rs` (`driver != CcDriver::MsvcCl` for `sum_to(-1)`), `crates/srx-sn/tests/g3_lint_shadow.rs`, and `crates/sn-verify/src/soundness.rs` (honor `SRX_SN_CC`, skip cleanly on `MsvcCl`). Add the CUJ 1 keyword-collision test (covering `typeof_unqual` and private fields/locals) compiled under both `-std=c11` and `-std=c23 -pedantic-errors -Werror` via both `c11.rs` and the `wave4/selfhost` driver test (respecting `SRC_CAP=4096`, `OUT_CAP=16384`).
6. **`crates/sn-bridge/tests/bridge_contract.rs` (Modify):** Add a minimal local `CcDriver` helper covering all 5 compile call sites (avoiding adding a new `srx_sn` runtime dependency ahead of `ADR-0009` removing `[dev-dependencies] srx-sn`).
7. **`crates/sn-xtask/src/cc_driver.rs` (Create) & `crates/sn-xtask/src/{lib,sn_diff,bench}.rs` (Modify):** Add permanent pure-`std` `CcDriver` helper inside `sn-xtask` (leaving `g2.rs` untouched beyond optional `find_in_path` reuse). Refactor `sn_diff.rs` (preserving `asan_options_value` and `Verdict::compiler` `"c11:<cc>"`/`"c23:<cc>"` tag; applying `sn_f_` in `emit_random_init`, `emit_type_helpers`, and `ExprParser::parse_postfix`) and `bench.rs` (`run_g0`; never override `arm-none-eabi-gcc` in `eval_rp2350_sram_json` with `SRX_SN_CC`).
8. **`.github/workflows/ci.yml` (Modify):** Add a non-blocking `c23-check` job on `ubuntu-latest` (`continue-on-error: true`, excluded from `bootstrap-3os-parity` `needs:`) using existing SHA-pinned `actions/checkout`, `dtolnay/rust-toolchain`, and `Swatinem/rust-cache`, installing `gcc-14` (`sudo apt-get update && sudo apt-get install -y gcc-14`), and running `--release` conformance tests (skipping `ten_thousand_loc`) with `SRX_SN_C_STD: c23` under `SRX_SN_CC: clang` and `SRX_SN_CC: gcc-14`.
9. **`adr/0010-c23-backend.md` (Create) & `adr/README.md` (Modify):** Author `ADR-0010` with full ASD-STE100 metadata header (`Author`, `Version`, `Status`, `Standard: ASD-STE100 Issue 9`, `Date`, `Scope`), noting `ADR-0009` is reserved for [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md). Keep `adr/0001-stage1-c11.md` unrenamed.

### Phase 1: Post-`v0.4.0` Probed Private-TU C23 Extensions (Prerequisites: `G8` and `SN-DEF-007`)

10. **`crates/srx-sn/src/c11.rs` (Modify; `<stdckdint.h>`):** Recognize checked-overflow patterns from `stdlib/sn-base/src/math.sn` inside `c11.rs` only (zero changes to `frontend.rs`, `ir.rs`, `wasm.rs`, `guide.rs`, or `stdlib/sn-base/abi/sn_base.h`). Guard `#include <stdckdint.h>` with `#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_include) && __has_include(<stdckdint.h>)` and keep the pure-C11 `#else` fallback.
11. **`crates/srx-sn/src/c11.rs` (Modify; `#embed`, Prerequisite: `sn-asset-gen` Track 4):** For `ModuleIr` static byte assets `>= 4096 B`, emit nested `#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)` then `#if __has_embed("...") == __STDC_EMBED_FOUND__`, pass explicit `--embed-dir=<dir>` (GCC `15+` / Clang `19+`), reject `..` traversal, and emit plain C11 byte-array initializers in `#else`. See [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md): standalone `v1` is implemented, and Phase 2A `#embed` waits for Phase 1.5 empirical receipts.

### Verification Plan

* **Workspace & Excluded Tooling Checks:**
  * `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  * `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml -- --check && cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path crates/sn-xtask/Cargo.toml`
  * `cargo fmt --manifest-path crates/sn-verify/Cargo.toml -- --check && cargo clippy --manifest-path crates/sn-verify/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path crates/sn-verify/Cargo.toml`
  * `cargo test --manifest-path crates/sn-site/Cargo.toml`
* **Governance Checks:**
  * `cargo xtask docs check && cargo xtask plan check && cargo xtask agents check && cargo xtask gates check && cargo xtask site check`
* **Phase 0 Compiler Gates:**
  * Keyword-collision fixture (including `typeof_unqual`) passes under `-std=c11` and `-std=c23 -pedantic-errors -Werror` via both `c11.rs` and `wave4/selfhost/src/emit.sn` (`OUT_CAP = 16384` verified) on `clang` and `gcc-14`.
  * Unit tests in both `cc_driver.rs` modules cover `clang-cl`, `clang-cl.exe`, `cl`, `cl.exe`, `CL`, `clang`, `gcc-14`, `SRX_SN_C_STD=c11|c23`, and `MsvcCl` rejecting `c23`.
* **Phase 1 Gates (Post-`v0.4.0`):**
  * Measure `>= 2%` gain (ARM64 `G0` runtime, binary size, or compile time) before enabling each probe by default.
  * Verify `>= 10,000`-program `G10` parity across C11-fallback (`GCC 14.2`, `MSVC`), C23-active (`GCC 15+`, `Clang 19+`), and `wasm32`, plus `G5` `RP2350` SRAM `<= 256 KiB`.

---

*Drafted with EGM*
