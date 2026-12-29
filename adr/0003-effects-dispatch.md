# ADR-0003: Single-Shot Algebraic Effects and Static/Capability Dispatch

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** 2026-12-22
* **Scope:** `srx-sn` IR/lowering, `sn-sys` reactor, `Prangri` & `Sharbh` dispatch seams

## Context

Split sync/async function colors double stdlib surface area and confuse small models. Conversely, multi-shot continuations and unannotated function pointers break deterministic `RP2350` stack bounds (`G11`).

## Decision

1. **Single-shot effects only:** Handlers resume callers at most once using hoisted C11/`WASI` state machines (`0` `setjmp`/`longjmp`).
2. **Eight wave-0 effects:** `Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, and `Entropy`.
3. **Partitioned blocking pools:** `BlockFfi` isolates uninterruptible OS calls across `Net`, `Fs`, and `Db` pools.
4. **Two-tier dispatch:** MCU profiles enforce closed-enum and monomorphized static dispatch (`G11`). Host and `WASI` profiles (`v0.3.0+`) add explicit capability-bounded dispatch tables for `v1.0` packages and `srx-agent` tool registries.

## Consequences

* One function signature serves host async I/O and bare-metal `RP2350` loops.
* No native backtracking syntax inside v1.0.
* Static SRAM bounds stay exact on `RP2350`.

## Cross-References

* [ADR Index](./README.md) | [SN-P09 Effects](../principles/effects.md) | [Compiler Spec](../specs/sn.md)
