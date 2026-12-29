# SN-P04: Deterministic Arithmetic and Reproducible Builds

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 2 — Epistemic and Soundness
* **Sharbh Mapping:** `P-04`, `P-05`
* **References:** [Principles Index](./README.md) | [Compiler Spec](../specs/sn.md) | [Toolchains](../.srx/c11-toolchains.yaml)

## 1. Normative Rule

Identical `.sn` inputs produce identical semantics, traps, ABI headers, and bootstrap digests across macOS, Linux, and Windows. Undefined behavior, silent integer wrap, and platform-dependent floating-point contraction are forbidden.

## 2. Mechanism and Current Bindings

* `Backend Tier 1` lowers integer arithmetic to unsigned `uintN_t` modular math with explicit trap checks and shift traps (`>= 64`).
* Compiler flags enforce `-std=c11 -pedantic-errors -Werror -ffp-contract=off` (MSVC `/std:c11 /W4 /WX /permissive- /fp:strict /Brepro`).
* Canonical formatter sorts effect rows alphabetically and enforces LF endings and 4-space indentation.
* `Stage 2a == Stage 2b` SHA-256 parity (`G8`) verifies self-hosting determinism across 3 OSes.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| 3-OS strict C11 conformance (`G9`) | Live | `crates/srx-sn/tests/conformance.rs` |
| Deterministic source maps (`G7`) | Live | `srx-sn map-trap` tests |
| `Backend Tier 1` vs `Tier 2` fuzz parity (`G10`) | Planned (`v0.3.0`) | `10,000` differential fuzz programs |

## 4. Refused Anti-Patterns

* Signed C overflow, uninitialized local variables, or strict-aliasing pointer casts.
* `setjmp`/`longjmp`, GNU label-as-value extensions, or non-deterministic hash-map iteration in emitted C11.

## 5. Trade-Offs and Precedence

* Disabling fused multiply-add contraction (`-ffp-contract=off`) can reduce raw throughput slightly on numerical loops, but preserves cross-OS bit identity.

## 6. Evidence Base

* **Supporting:** [`10.1145/1538788.1538814`](https://doi.org/10.1145/1538788.1538814) (CompCert demonstrates deterministic verified C lowering); [`10.1145/351240.351266`](https://doi.org/10.1145/351240.351266) (QuickCheck grounds differential fuzzing).
* **Counter-Evidence:** [`2612.06013v1`](https://arxiv.org/abs/2612.06013v1) (compiler and prover toolchains still contain soundness bugs; Shulni cross-checks GCC, Clang, and MSVC).

## 7. Cross-References

* [SN-P05 Soundness](./soundness.md) | [SN-P10 Seams](./seams.md) | [ADR-0001](../adr/0001-stage1-c11.md)
