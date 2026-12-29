# SN-P10: Versioned ABI Seams and Backend Ladder

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 3 — Compiler and Runtime
* **Sharbh Mapping:** `P-11`, `P-12`
* **References:** [Principles Index](./README.md) | [ABI Spec](../specs/abi.md) | [WASM Spec](../specs/wasm.md) | [ADR-0004](../adr/0004-wasm-backend.md)

## 1. Normative Rule

Every cross-language boundary exposes a tracked `<crate>/abi/<crate>.h` `ModuleSeam` with `SRX_ABI_VERSION`, `_Static_assert` layout parity, and zero `cbindgen`. External Rust `Foundation` crates sit behind coarse-grained handle-batched `FoundationBridge` seams. Backends evolve strictly along `Backend Tier 1 -> 2 -> 3`.

## 2. Mechanism and Current Bindings

* **`Backend Tier 1` (v0.1–v0.4):** Strict ISO C11 (`sn-emit-core`) targeting Desktop, `512 MiB` SBC, and `RP2350` MCU.
* **`Backend Tier 2` (Shulni `v0.3.0`):** First-class `wasm32`/`WASI 0.3` emitter (`sn-emit-wasm`) serving `Prangri v0.3.0` (`pn-web`) and `Sharbh v0.4.0` (`srx-wasm`).
* **`Backend Tier 3` (post-`v0.4`, `OQ-5`):** Optional direct native emitters (`ARM64`, `x86-64`, `Thumb-2`, `RV32IMAC`) evaluated against permanent ISO C11.
* `FoundationBridge` batches calls (`BufferHandle`, `PolicyBatch`, `StreamFrame`) instead of crossing C-ABI per byte or per character.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Zero `cbindgen`, `SRX_ABI_VERSION = 1u`, `_Static_assert` (`G16`) | Live | `wave1/lint/abi/rules.h`, `wave1/proto/abi/proto.h`, `wave4/stage2/abi/*.h` |
| `Backend Tier 1` vs `Tier 2` fuzz parity (`G10`) | Planned (`v0.3.0`) | `10,000` differential fuzz programs |

## 4. Refused Anti-Patterns

* Generating ABI headers inside gitignored build directories or invoking `cbindgen` (`MPL-2.0`).
* Fine-grained per-character FFI calls across `ropey` or `tree-sitter`.
* Building direct native code generators before `Backend Tier 1` and `Tier 2` pass `G8` and `G10`.

## 5. Trade-Offs and Precedence

* Hand-tracked and compiler-verified `abi/*.h` headers enforce discipline on struct changes, preventing silent ABI drift between `shulni`, `prangri`, and `sharbh`.

## 6. Evidence Base

* **Supporting:** [`10.1145/361598.361623`](https://doi.org/10.1145/361598.361623) (narrow stable module interfaces); [`10.1145/1538788.1538814`](https://doi.org/10.1145/1538788.1538814) (portable intermediate targets lower maintenance risk).
* **Counter-Evidence:** [`2612.06013v1`](https://arxiv.org/abs/2612.06013v1) (divergence between compiler backends hides miscompilations; `G10` differential fuzzing guards `Tier 1` vs `Tier 2`).

## 7. Cross-References

* [SN-P01 Clean-Room](./cleanroom.md) | [SN-P04 Determinism](./determinism.md) | [ADR-0005](../adr/0005-trinity-authority.md)
