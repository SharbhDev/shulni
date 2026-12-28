# Backend Tier 1 ISO C23 Dialect Design

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Draft
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Architecture](./shulni.md) | [Oracle Retirement](./rfc-oracle-retirement.md) | [Oracle Review](./rfc-oracle-retirement-review.md) | [ADR-0001](../adr/0001-stage1-c11.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [Compiler Spec](../specs/sn.md) | [ABI Spec](../specs/abi.md) | [Toolchains](../.srx/c11-toolchains.yaml) | [Gates](../.srx/gates.yaml)

This draft owns `Backend Tier 1` dialect selection for Shulni (`sn` / `.sn`). It fills the missing contract that [design/shulni.md](./shulni.md), [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md), and [ADR-0009](../adr/0009-oracle-retirement.md) already cite. Live code still emits ISO C11. This document does not flip compiler flags.

## 1. Problem

`Backend Tier 1` currently emits strict ISO C11 from `crates/srx-sn/src/c11.rs` (`sn-emit-core`). The live contract is:

* CLI commands `emit-c11` and `pkg-emit-c11`.
* Flags `-std=c11 -pedantic-errors -Werror -ffp-contract=off` on GCC and Clang.
* Flags `/std:c11 /W4 /WX /permissive- /fp:strict` on MSVC `cl`.
* Gate `G9` text that still names `-std=c11`.
* Accepted [ADR-0001](../adr/0001-stage1-c11.md) that freezes ISO C11 across Waves 0-4.

Later governance split dialect choice from oracle retirement. `ADR-0009` delegates `Backend Tier 1` dialect work to planned `ADR-0010` and this file. The oracle RFC already writes as if Tier 1 emits ISO C23. The design file, the ADR, and the emitter change never landed.

`ADR-0010` in this repository names the Shulni backend dialect. Sharbh `ADR-0010` names Track A PQC policy. Keep those two records distinct.

## 2. Decision

1. **Dialect:** `Backend Tier 1` moves from strict ISO C11 to strict ISO C23 (`ISO/IEC 9899:2024`).
2. **Reject C++23:** Do not emit C++23. Do not mix `-std=c23` and `-std=c++23` in one toolchain `flags` array.
3. **Reject FTLC in this contract:** Keep Faster Than Light Compiler evaluation out of band.
4. **Keep the C ABI:** Tracked `abi/*.h` headers stay C. External C and Rust consumers keep a C calling convention.
5. **Keep crypto exclusion:** `@crypto_leaf`, `subtle`, `zeroize`, `HostOsSlab`, and `McuStaticVault` stay outside `Backend Tier 1`.
6. **Keep bootstrap names separate:** `Stage 0`, `Stage 1`, `Stage 2a`, `Stage 2b_src`, and `Stage 2c_src` remain self-host stages. They are not backend tiers.
7. **Keep live C11 until cutover:** The repository stays buildable under ISO C11 until this draft passes review and a later change flips flags.

```mermaid
flowchart LR
    IR["Typed SSA IR"] --> T1["Backend Tier 1 sn-emit-core"]
    T1 --> C11["Live path: ISO C11"]
    T1 --> C23["Cutover path: ISO C23"]
    C23 --> ABI["Tracked abi/*.h C headers"]
    C23 --> DDC["GCC plus Clang DDC"]
    IR --> T2["Backend Tier 2 WASI 0.3"]
    IR --> T3["Backend Tier 3 native OQ-5"]
```

## 3. Why C23, and why not C++23

ISO C23 is a dialect bump on the same portable C substrate. It keeps MCU C drivers, `newlib-nano`, and freestanding probes on one language.

C++23 fails the six-target matrix:

* One `.srx/c11-toolchains.yaml` `flags` array cannot carry both C and C++ dialect flags.
* MSVC `/std:c++23` is a C++ mode. It rejects C translation units.
* Bare-metal `RP2350` C drivers cannot compile `.cc` sources.
* `cl.exe` still has no `/std:c23` switch. `/std:clatest` is incomplete and experimental.
* Dual-lane C23/C++23 plus FTLC collides with this single-dialect contract.

The oracle-retirement review already rejected that dual-lane alternative. This draft records the same rejection as the dialect decision.

## 4. Live C11 emitter baseline

The current emitter already uses a conservative C11 subset:

| Live construct | Current spelling | C23 action |
| :--- | :--- | :--- |
| Fixed-width integers | `<stdint.h>` `uintN_t` | Keep |
| Layout guards | `_Static_assert` | Keep `_Static_assert` in Phase 1. Allow `static_assert` only after all 6 targets accept it. |
| Boolean lowering | `uint8_t` with `0u` / `1u` | Keep. Do not switch ABI fields to `bool`. |
| Helpers | `static inline` | Keep |
| Type punning | `sn_memcpy` | Keep |
| Hosted trap | `abort()` | Keep |
| Freestanding trap | `volatile` spin loop | Keep |
| GNU extensions | Banned | Keep the ban |
| `setjmp` / `longjmp` | Banned | Keep the ban |

Phase 1 is a flag and compiler-floor change plus a conformance rebuild. It is not a rewrite of IR lowering.

## 5. Allowed C23 subset

Use only features that all six cutover compilers accept under strict mode.

**Allowed after cutover:**

* `-std=c23` on GCC and Clang.
* C23 keyword spellings only when the emitter needs them: `static_assert`, `nullptr`, `bool`, `true`, `false`.
* `nullptr` for null pointer constants in emitted helpers. Do not use `NULL` from hosted headers on freestanding targets.
* Existing C11 spellings remain legal. `_Static_assert` stays valid in C23.

**Banned in emitted Shulni C:**

* `#embed`, `constexpr` objects, `_BitInt`, decimal floating types, and `auto` type inference.
* C++ features of any edition.
* GNU C extensions, statement expressions, and `&&label`.
* Hosted-only library calls on `RP2350` freestanding profiles.
* Any C23 library that the MCU toolchains do not ship in the freestanding subset.

This subset keeps the emitter auditable. It also avoids a second dialect inside `wave4/selfhost/`.

## 6. Six-target toolchain matrix

Keep exactly `6` targets. Keep the filename `.srx/c11-toolchains.yaml` so `sn-xtask` and `sn-site` parsers stay stable. Change `flags`, `cc`, and `version_min` only at cutover. Do not change the target count.

| Target | Live compiler | Live flags | Cutover compiler | Cutover flags |
| :--- | :--- | :--- | :--- | :--- |
| `aarch64-apple-darwin` | Clang `>= 17.0` | `-std=c11 ...` | Clang `>= 18.0` | `-std=c23 -pedantic-errors -Werror -ffp-contract=off` |
| `x86_64-unknown-linux-gnu` | Clang `>= 19.0` | `-std=c11 ...` | Clang `>= 19.0` | `-std=c23 -pedantic-errors -Werror -ffp-contract=off` |
| `aarch64-unknown-linux-gnu` | GCC `>= 14.0` | `-std=c11 ...` | GCC `>= 14.0` | `-std=c23 -pedantic-errors -Werror -ffp-contract=off` |
| `x86_64-pc-windows-msvc` | `cl >= 19.40` | `/std:c11 ...` | `clang-cl >= 19.0` | `/clang:-std=c23 /W4 /WX /fp:strict` |
| `thumbv8m.main-none-eabi` | `arm-none-eabi-gcc >= 14.2` | `-std=c11 ... -ffreestanding` | same GCC floor | `-std=c23 -pedantic-errors -Werror -ffreestanding -fstack-usage` |
| `riscv32imac-unknown-none-elf` | `riscv32-unknown-elf-gcc >= 14.2` | `-std=c11 ... -ffreestanding` | same GCC floor | `-std=c23 -pedantic-errors -Werror -ffreestanding -fstack-usage` |

Compiler-floor notes:

* Clang accepts `-std=c23` from Clang 18. The live Apple floor of Clang 17 is too low for the official C23 flag.
* GCC 14 accepts `-std=c23`. GCC 15 makes C23 the default. Keep the explicit `-std=c23` flag.
* Windows cutover leaves `cl.exe`. `clang-cl` is the C23 compiler on that target.
* MCU GCC 14.2 already accepts `-std=c23`. Keep freestanding flags.

All six `sha256` fields remain `unpinned-host-dev` until CI pins runner digests. Dialect cutover does not close that pin gap.

## 7. ABI, sanitizers, and DDC

`ModuleSeam` rules stay in force:

* Emit `#define SRX_ABI_VERSION 1u`.
* Emit fixed-width POD structs only.
* Keep `sizeof` and `offsetof` layout guards.
* Keep Rust `size_of` / `offset_of!` parity tests.
* Keep `catch_unwind` on Rust FFI entry points.

`G9` sanitizer coverage stays the same after the dialect flag change: UBSan, ASan, TSan, and MSan on Linux Clang. MSVC and MCU targets keep their current sanitizer limits.

Diverse Double-Compiling uses two independent C23 compilers: GCC and Clang. Hash deterministic emitted C23 source (`Stage 2b_src == Stage 2c_src`). Do not hash compiler binaries for that equality check.

Oracle retirement consumes this contract. It does not redefine it. `stage0_min.c` must compile as ISO C23 after cutover.

## 8. CLI and artifact names

Phase 1 keeps the live command names `emit-c11` and `pkg-emit-c11`. Those names describe the historical backend. A later change may add aliases `emit-c23` and `pkg-emit-c23`. Do not remove the C11 command names in the first cutover commit.

Keep these artifact rules:

* Ephemeral `.c` and `.map.yaml` files stay under gitignored `target/sn/<crate>/`.
* Tracked headers stay under `<crate>/abi/<crate>.h`.
* Source maps stay `(file, line, col, fn_path, body_hash)`.

`G10` still compares `Backend Tier 1` with `Backend Tier 2`. After cutover, Tier 1 means ISO C23. The 10,000-program differential suite must rerun.

## 9. Cutover sequence

Do not flip flags in the same change that lands this draft.

1. **Draft freeze:** Review this file. Keep `ADR-0001` accepted and live.
2. **ADR-0010:** Write `adr/0010-c23-backend.md`. Mark `ADR-0001` superseded for dialect only. Keep crypto exclusion.
3. **Spec sync:** Update `specs/sn.md` §4 and §7, `specs/abi.md` layout-guard wording, `G9` text, and `.srx/c11-toolchains.yaml` flags.
4. **Emitter smoke:** Rebuild probes, stdlib packages, and wave modules under the six C23 toolchains.
5. **Self-host smoke:** Rebuild `wave4/selfhost/` under ISO C23 with UBSan on host targets.
6. **Oracle handoff:** Allow `ADR-0009` Stage 0 seed work to emit C23 only after steps 3-5 pass.

Rollback keeps the C11 flags in `.srx/c11-toolchains.yaml` and the `emit-c11` path. One revert restores the live dialect.

## 10. Honest gaps

* This draft does not change the live compiler.
* `design/rfc-ftlc-lessons.md` remains unwritten. FTLC stays out of this contract.
* Physical `G14` Pi Zero 2 W evidence remains open under `SN-DEF-007`.
* Toolchain `sha256` pins remain `unpinned-host-dev`.
* Windows C23 support depends on `clang-cl`, not `cl.exe`.

## 11. Open questions

1. Keep `emit-c11` as the stable CLI name after C23 cutover, or add `emit-c23` aliases in the same release?
2. Raise the Apple Clang floor to `18.0`, or require Apple Clang 21 to match current G0 receipts?
3. Accept C23 `static_assert` in tracked headers in Phase 1, or keep `_Static_assert` through `v0.4.0`?

Until those questions close, live `Backend Tier 1` remains ISO C11.
