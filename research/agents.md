# Agentic Coding Benchmarks and Legibility Research Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Index](./README.md) | [Catalog YAML](./catalog.yaml) | [Agentic Feature Spec](../features/agentic.md)

This brief explains how LLM coding benchmarks and controlled-language studies shape Shulni's syntax, context budget, and `G2` evaluation harness.

## 1. Key Evidence

* **Low-resource language penalty:** `MultiPL-E` ([DOI `10.1109/TSE.2023.3267446`](https://doi.org/10.1109/TSE.2023.3267446)) proves neural models drop sharply on unfamiliar syntax; Shulni deliberately keeps `.sn` Rust-adjacent and plain-text in Git rather than inventing De Bruijn tokens or JSON AST source files.
* **Benchmark rigor:** `SWE-bench` ([arXiv:2310.06770](https://arxiv.org/abs/2310.06770)), `AI Agents That Matter` ([arXiv:2407.01502v1](https://arxiv.org/abs/2407.01502v1)), `UTBoost` ([arXiv:2506.09289v1](https://arxiv.org/abs/2506.09289v1)), and test-overfitting studies ([arXiv:2511.16858v3](https://arxiv.org/abs/2511.16858v3)) show coding benchmarks fail without cost accounting, strong tests, and blind verification.
* **Controlled prose overhead:** Controlled natural language research ([DOI `10.1145/1982185.1982510`](https://doi.org/10.1145/1982185.1982510)) confirms strict prose rules need automated tool checking (`sn-xtask docs check`) rather than manual review alone.
* **Reasoning vs. grammar windows:** `CRANE` ([arXiv:2502.09061](https://arxiv.org/abs/2502.09061)) shows alternating unconstrained reasoning and constrained grammar windows outperforms always-on masking.
* **Edit-format accuracy:** `Diff-XYZ` ([arXiv:2510.12487](https://arxiv.org/abs/2510.12487)) shows small open models struggle with unified text diffs, backing Shulni's `@fn:k` `edit-CAS` protocol.
* **FSM and effect orchestration:** `FASTRIC` ([arXiv:2512.18940](https://arxiv.org/abs/2512.18940)), `Quasar` ([arXiv:2506.12202](https://arxiv.org/abs/2506.12202)), and Di Wang's composable effect handling study ([arXiv:2507.22048](https://arxiv.org/abs/2507.22048)) support explicit state machines and effect-typed agent tools.

## 2. Design Implications

* Run `G2` across `30` tasks with 3 arms (`Rust baseline`, `constrained Rust`, `Shulni`) and measure token cost plus pass rate honestly.
* Ship compact `G15` stdlib indexing (`<= 2,000` target tokens) and `LLGuidance` EBNF grammars directly from `srx-sn`.
* Keep every diagnostic hash-free JSONL with explicit `FixKind` approval flags.
