# Verification and Compiler Soundness Research Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Index](./README.md) | [Catalog YAML](./catalog.yaml) | [Roadmap](../design/roadmap.md)

This brief bounds Shulni's verification architecture using evidence from verified compilers, linear ghost types, SMT solvers, and soundness audits.

## 1. Key Evidence

* **Verified compilation:** CompCert ([DOI `10.1145/1538788.1538814`](https://doi.org/10.1145/1538788.1538814)) proves full compiler verification is achievable but high-cost; Shulni scopes `Tier 0` checks to fast deterministic IR invariants plus `G9` strict C11 / UBSan conformance.
* **Linear ghost verification:** Verus ([arXiv:2303.05491v2](https://arxiv.org/abs/2303.05491v2)) and `cvc5` ([DOI `10.1007/978-3-030-99524-9_24`](https://doi.org/10.1007/978-3-030-99524-9_24)) inform Shulni's optional async `Tier 1/2` verification layer kept strictly outside the `p99 <= 100 ms` save loop.
* **Property testing:** QuickCheck ([DOI `10.1145/351240.351266`](https://doi.org/10.1145/351240.351266)) grounds `G10` differential fuzzing between `Backend Tier 1` (C11) and `Backend Tier 2` (`WASI 0.3`).
* **Auditing limits:** `PL-Bench` ([arXiv:2612.24169v1](https://arxiv.org/abs/2612.24169v1)), `FerroLens` ([arXiv:2612.15912v1](https://arxiv.org/abs/2612.15912v1)), and verification soundness bug studies ([arXiv:2612.06013v1](https://arxiv.org/abs/2612.06013v1)) confirm that executable tests, fuzzing, and Miri remain mandatory even when formal proofs exist.
* **Auto-active LLM verification:** `Vericoding` ([arXiv:2509.22908](https://arxiv.org/abs/2509.22908)), `DafnyPro` ([arXiv:2601.05385](https://arxiv.org/abs/2601.05385)), `AutoVerus` ([arXiv:2409.13082](https://arxiv.org/abs/2409.13082)), and `AlphaVerus` ([arXiv:2412.06176](https://arxiv.org/abs/2412.06176)) show declarative contracts plus structured repair let `7B`–`14B` models compete with larger models while blocking vacuous `assume` shortcuts.
* **Cost and context slicing:** `VeruSAGE` ([arXiv:2512.18436](https://arxiv.org/abs/2512.18436)) highlights solver-cost growth on systems tasks, while `KVerus` ([arXiv:2605.03822](https://arxiv.org/abs/2605.03822)) confirms dependency-aware context slicing cuts tokens in half.
* **Low-resource proof repair:** Proof-Oriented Programmer (`F*`) ([arXiv:2502.11901](https://arxiv.org/abs/2502.11901)) shows error-log-driven repair overcomes severe pretraining data scarcity.

## 2. Design Implications

* Never block interactive agent edits on SMT solver calls.
* Pair static checks with executable GCC/Clang UBSan conformance (`G9`), `cargo-fuzz` (`fuzz/`), and nightly Miri (`.github/workflows/miri.yml`).
