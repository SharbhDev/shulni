# SN-P06: Evidence-Gated Evolution and Honest Gaps

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 2 — Epistemic and Soundness
* **Sharbh Mapping:** `P-06`
* **References:** [Principles Index](./README.md) | [DEFERRED.md](../DEFERRED.md) | [Research Protocol](../research/protocol.md)

## 1. Normative Rule

Every performance claim, competitive verdict, and migration wave rests on reproducible measurements or verified `T1`–`T5` sources. Unimplemented specifications live openly in `DEFERRED.md`, and unmeasured comparisons stay marked `Unmeasured`.

## 2. Mechanism and Current Bindings

* Gate `G2` compares raw Rust, harness-matched constrained Rust, and minimal Shulni on `30` pinned tasks (`N >= 3`, 95% confidence interval).
* `DEFERRED.md` logs every current `v0.0.1` spec-to-compiler gap (`SN-DEF-001` to `SN-DEF-008`) honestly.
* Language dossiers record live-verified upstream snapshots and forbid `T0` model memory.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Deferred register present | Live | `cargo xtask docs check` |
| `30`-task `G2` benchmark manifest | Live | `cargo xtask gates check` |
| `G0`/`G2`/`G14` hardware & LLM runs | Planned | Physical SBC, `RP2350`, and local `7B`/`14B` models |

## 4. Refused Anti-Patterns

* Comparing Shulni's constrained `edit-CAS` harness against unconstrained raw Rust to fake a win.
* Marking stubbed compiler lowering as complete before full multi-block tests pass.

## 5. Trade-Offs and Precedence

* Publicly listing `v0.0.1` compiler gaps slows marketing claims, yet keeps the `v0.1.0`–`v1.0.0` engineering roadmap trustworthy.

## 6. Evidence Base

* **Supporting:** [`2407.01502v1`](https://arxiv.org/abs/2407.01502v1) (cost-controlled reproducible agent evals); [`2506.09289v1`](https://arxiv.org/abs/2506.09289v1) (`UTBoost` exposes weak test suites).
* **Counter-Evidence:** [`2511.16858v3`](https://arxiv.org/abs/2511.16858v3) (static benchmarks suffer overfitting; pair public suites with blind holdout checks).

## 7. Cross-References

* [Vision](../design/vision.md) | [Roadmap](../design/roadmap.md) | [GTM Strategy](../design/gtm.md)
