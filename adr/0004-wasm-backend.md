# ADR-0004: Backend Tier 2 (`wasm32`/`WASI 0.3`) and `OQ-5` Native Evaluation

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** 2026-12-22
* **Scope:** Backend ladder (`Tier 1`, `Tier 2`, `Tier 3`), `pn-web`, `srx-wasm`, `G10`, `OQ-5`

## Context

Previous docs called target code generators `Stage 1/2/3`, colliding with self-hosting bootstrap (`Stage 1` / `Stage 2a` / `Stage 2b` in `G8`). Additionally, `Prangri v0.3.0` (`pn-web`) and `Sharbh v0.4.0` (`srx-wasm`) require compact `wasm32`/`WASI 0.3` outputs without bundling `LLVM`.

## Decision

1. **Disambiguate naming:** Name target backends **`Backend Tier 1` (ISO C11, `sn-emit-core`)**, **`Backend Tier 2` (`wasm32`/`WASI 0.3`, `sn-emit-wasm`)**, and **`Backend Tier 3` (direct native emitters, `OQ-5`)**. Keep `Stage 1/2a/2b` strictly for compiler self-hosting (`G8`).
2. **Schedule:** Ship **`Backend Tier 2` in Shulni `v0.3.0`** ahead of `Sharbh v0.4.0` (`srx-wasm`) so `pn-web` (`<= 2.0 MiB` gzip) and `srx-wasm` both consume it cleanly.
3. **Differential parity (`G10`):** Verify `>= 10,000` differential fuzz programs match deterministic trap semantics between `Backend Tier 1` and `Backend Tier 2`.
4. **Native deferral (`OQ-5`):** Evaluate `Backend Tier 3` (`ARM64`, `x86-64`, `Thumb-2`, `RV32IMAC`) strictly after `v0.4.0` `Stage 2a == Stage 2b` passes.

## Consequences

* Eliminates backend-vs-bootstrap terminology confusion across docs.
* Keeps `pn-web` free of `wgpu` bloat and C-to-WASM linker drag.
* Bounds compiler maintenance until `Backend Tier 1` and `Tier 2` mature.

## Cross-References

* [ADR Index](./README.md) | [WASM Spec](../specs/wasm.md) | [SN-P10 Seams](../principles/seams.md)
