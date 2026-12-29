# SN-P12: Canonical Plain Text and Controlled Diagnostics

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 4 — Human and Agent
* **Sharbh Mapping:** `P-14`, `P-15`
* **References:** [Principles Index](./README.md) | [AGENTS.md](../AGENTS.md) | [Brand Design](../brand/DESIGN.md)

## 1. Normative Rule

Canonical plain-text `.sn` files remain authoritative in Git for human review, `git diff`, and `git blame`. Procedural macros are banned. All shipped documentation, specs, ADRs, help text, and compiler error messages follow ASD-STE100 Issue 9.

## 2. Mechanism and Current Bindings

* `srx-sn fmt` enforces one canonical formatting style (4 spaces, LF, sorted effect rows, deterministic item ordering).
* Sidecar AST/hash indexes live only in regenerable gitignored `target/sn-cache/`.
* `cargo xtask docs check` enforces required headers, valid relative links, zero banned filler verbs, zero contractions, clickable arXiv links, and clean Mermaid labels.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Canonical formatter parity | Live | `srx-sn fmt --check` |
| ASD-STE100 doc & link checks | Live | `cargo xtask docs check` |
| Visible site copy STE-100 check | Live | `crates/sn-site/src/verify.rs` |

## 4. Refused Anti-Patterns

* Replacing plain-text `.sn` source in Git with a binary-only or JSON-only AST database.
* Adding procedural macros that obscure types, effects, or stack frames from humans and LLMs.
* Bundling copyrighted ASD dictionary files inside the repository.

## 5. Trade-Offs and Precedence

* Controlled prose and strict formatting constrain expressive style, yet cut review ambiguity for both humans and small language models.

## 6. Evidence Base

* **Supporting:** [`10.1145/361598.361623`](https://doi.org/10.1145/361598.361623) (legible module boundaries); [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) (clear specs aid machine reasoning).
* **Counter-Evidence:** [`10.1145/1982185.1982510`](https://doi.org/10.1145/1982185.1982510) (controlled natural language creates authoring overhead; Shulni pairs short rules with fast automated `sn-xtask` checks).

## 7. Cross-References

* [SN-P11 Agentic](./agentic.md) | [Brand Design](../brand/DESIGN.md) | [Workflows](../design/workflows.md)
