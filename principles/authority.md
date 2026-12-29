# SN-P03: Explicit Capability Effects and Human Authority

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 1 — Hard Boundary
* **Sharbh Mapping:** `P-02`, `P-03`
* **References:** [Principles Index](./README.md) | [Compiler Spec](../specs/sn.md) | [SN-P09 Effects](./effects.md)

## 1. Normative Rule

No public `.sn` function acquires ambient I/O, timer, task, heap, blocking FFI, or cryptographic authority silently. Every `pub fn` declares an explicit `! { ... }` effect row, and widening edits require human approval.

## 2. Mechanism and Current Bindings

* Wave 0 fixes eight effect identifiers: `Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, and `Entropy`.
* `crates/srx-sn/src/ir.rs` enforces `SN-IR-01` (public seam completeness) and rejects undeclared callee effects (`EFF_LEAK`).
* `crates/srx-sn/src/cas.rs` marks `signature_widening`, `capability_change`, and `pqc_unsafe` repairs as `auto_fixable: false` and `requires_human_approval: true`.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Public effect completeness (`SN-IR-01`) | Live | `srx-sn check` and `conformance.rs` |
| Human approval flag on widening fixes (`G15`) | Live | `cas.rs` JSONL policy |
| `RP2350` zero-`Alloc` enforcement (`G5`) | Live | Profile gate on `! {Alloc}` |

## 4. Refused Anti-Patterns

* Ambient global file, network, or clock access inside pure functions.
* Automated agent retries that silently widen `! {}` to `! {Io}` or drop `Secret<T>`.

## 5. Trade-Offs and Precedence

* Explicit public effect signatures add declaration tokens compared to dynamic scripts, but eliminate hidden side effects during review and sandboxing.

## 6. Evidence Base

* **Supporting:** [`10.1145/365230.365252`](https://doi.org/10.1145/365230.365252) (Dennis and Van Horn capability authority); [`10.1145/54289.871709`](https://doi.org/10.1145/54289.871709) (Hardy Confused Deputy flaw).
* **Counter-Evidence:** [`10.1145/362375.362389`](https://doi.org/10.1145/362375.362389) (language capabilities alone do not block host covert channels; OS/`WASI` confinement stays mandatory).

## 7. Cross-References

* [SN-P09 Effects](./effects.md) | [SN-P11 Agentic](./agentic.md) | [ADR-0003](../adr/0003-effects-dispatch.md)
