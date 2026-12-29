# ADR-0007: Seam Contracts (`requires ... else`), `@no_trap`, and Fault Telemetry

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-24`
* **Scope:** Shulni (`.sn`) executable `requires ... else <err>` guards, repeatable `@ident` attributes, linear `O(AST)` `@no_trap` lint, `edit-CAS` `Sidecar` `schema v3`, `SnFaultKind` (`1..=11`), and `RP2350` `.noinit` fault telemetry.

## Context

Untrusted C-ABI callers invoke exported `abi/*.h` functions (`G16`). Declarative `requires` clauses either erase under `--contracts=erase` or trap under `--contracts=trap`. Neither mode returns a typed error value without body duplication.

Bare-metal `RP2350` kernels (`G5`) cannot tolerate unrecoverable runtime traps from division, unmasked shifts, or unchecked indexing. Local `7B`–`14B` models struggle with dependent-type proofs (`SN-P06`).

Zero-argument `sn_trap()` gives no fault class or source site across multi-TU builds and watchdog resets (`G7`).

## Decision

1. **Executable `requires ... else <err>` guards:**
   * Allow `else <err>` on `requires` clauses for non-`Unit` functions only. Reject `else` on `ensures` and contracts on `extern fn`.
   * Run guards top-to-bottom at entry under both `--contracts=erase` and `--contracts=trap`.
   * Bypass `ensures` on fallback return. Run guards before yielding `Frame_<fn>` state dispatch.
2. **Unified repeatable `@ident` attributes and linear `O(AST)` `@no_trap` lint:**
   * Support sorted repeatable `@allow_secret`, `@crypto_leaf`, `@no_trap`, and `@trusted_extern` attributes.
   * Check `@no_trap` in linear `O(AST)` time with `O(1)` callee lookups and zero SMT solver (`G1`).
   * Keep modular `+`, `-`, `*`, masked shifts, unsigned mask/modulo bindings, and `sn_base::math::trap_*` helpers legal.
3. **`edit-CAS` `Sidecar` `schema v2 -> v3`:**
   * Advance `SIDECAR_SCHEMA_VERSION` from `2` to `3`. Add top-level `extern_attrs_hash` and per-function `contract_hash`.
   * Fail closed on drift under `cas-patch --lock-contracts` with exit code `2` and `K-INV-12`-redacted JSONL diagnostics on `stdout`.
4. **`SnFaultKind` (`1..=11`) and opt-in multi-TU fault telemetry (`G7`):**
   * Keep `crates/sn-base/src/math.rs::TrapKind` (`7` variants) unchanged.
   * Define `u8` `SnFaultKind` (`1..=11`) in `crates/srx-sn/src/fault.rs`. Map `1..=7` to `TrapKind`; use `8..=11` for `RequiresFailed`, `EnsuresFailed`, `InvalidState`, and `TryUnwrap`.
   * Keep `--trap-sink=inline` as the standalone host default. Omit `sn_trap`, `sn_platform_trap`, `<stdlib.h>`, and `<string.h>` on zero-trap-site modules.
   * Default `--profile rp2350` to `--trap-sink=platform` with a `48`-bit `(mod_tag_24, fn_tag_24)` namespace, `255` sites per function (`C11_TRAP_SITE_LIMIT`), `.map.yaml` `schema_version: 2`, and `map-trap --map-dir`.
   * Provide the freestanding `16 B` `.noinit` `RP2350` shim in `crates/srx-sn/probes/rp2350/sn_trap_rp2350.c`.
5. **Protected ledgers unchanged:**
   * Keep `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), `crates/srx-sn/bench/llm/tasks.yaml` (`30`), `features/freeze.md`, `brand/themes/shulni.toml`, and `principles/*.md` untouched.

## Consequences

* Exported `abi/*.h` seams return typed errors cleanly without altering `SRX_ABI_VERSION 1u`.
* Local agents and `RP2350` kernels get deterministic trap-freedom feedback inside the `100 ms` `G1` budget.
* Watchdog resets preserve fault kind and source site across linked translation units.
* Stage 2 self-host `CasLeasePod` parity stays deferred to `t-v04-selfhost` (`G8`).

## Cross-References

* [ADR Index](./README.md) | [ADR-0001](./0001-stage1-c11.md) | [ADR-0004](./0004-wasm-backend.md)
* [RFC Seam Contracts](../design/rfc-seam-contracts.md)
* [specs/sn.md](../specs/sn.md) | [specs/abi.md](../specs/abi.md) | [specs/wasm.md](../specs/wasm.md)
