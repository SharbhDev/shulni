# SN-P11: Hash-Free Edit-CAS and Token-Bounded Context

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 4 — Human and Agent
* **Sharbh Mapping:** `P-10`, `P-13`
* **References:** [Principles Index](./README.md) | [Compiler Spec](../specs/sn.md) | [Vision](../design/vision.md)

## 1. Normative Rule

Local `7B`–`14B` models patch `.sn` functions through harness-side `@fn:k` `edit-CAS` leases with zero raw hashes in prompts or diagnostics. The complete core stdlib index stays within `<= 2,000` tokens to maximize KV-cache reuse and minimize retries.

## 2. Mechanism and Current Bindings

* `crates/srx-sn/src/cas.rs` stores full 5-tuple hashes in gitignored `target/sn-cache/` (`<= 50 MiB` LRU cap) and returns 1-line JSONL diagnostics carrying `fix_kind` and minimal `delta`.
* `crates/srx-sn/src/guide.rs` enforces `MAX_STDLIB_INDEX_TOKENS = 2,000` and keeps `sn-base-crypto` within `260` tokens.
* Atomic `K <= 4` batch rules roll back all edits on any failure and reject larger coupled refactors with exit code `2`.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| Stdlib index `<= 2,000` tokens (`G15`) | Live | `srx-sn stdlib-index` & `sn-site` verify |
| Concurrent `@fn:k` stale lease rejection (`G15`) | Live | `crates/srx-sn/tests/conformance.rs` |
| 3-arm local `7B`/`14B` benchmark (`G2`) | Harness ready | `bench/llm/tasks.yaml` |

## 4. Refused Anti-Patterns

* Printing raw 64-character SHA-256/BLAKE3 hashes into LLM repair prompts.
* Expanding the core stdlib past the `2,000`-token KV-cached index budget.
* Silent partial application of multi-function signature patches.

## 5. Trade-Offs and Precedence

* Bounding the core stdlib index limits convenience helpers inside `sn-base`, yet keeps local `7B`–`14B` context packets inside `<= 4,000` tokens per turn.

## 6. Evidence Base

* **Supporting:** [`2310.06770`](https://arxiv.org/abs/2310.06770) (`SWE-bench` grounds repository-level patch loops); [`2407.01502v1`](https://arxiv.org/abs/2407.01502v1) (token/cost-controlled agent evaluation).
* **Counter-Evidence:** [`10.1109/TSE.2023.3267446`](https://doi.org/10.1109/TSE.2023.3267446) (`MultiPL-E` reveals sharp accuracy drops on low-resource languages; Shulni transfers Rust-subset syntax and validates via `G2`).

## 7. Cross-References

* [SN-P03 Authority](./authority.md) | [SN-P06 Empiricism](./empiricism.md) | [SN-P12 Legibility](./legibility.md)
