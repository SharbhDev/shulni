# Shulni Verified Literature Corpus

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Protocol](./protocol.md) | [Catalog YAML](./catalog.yaml) | [Core Principles](../principles/README.md) | [Vision](../design/vision.md)

This index tracks verified academic papers, standards, and technical reports that ground Shulni (`sn` / `.sn`). Every citation uses `T1`–`T5` sources; `T0` model memory is banned.

```mermaid
flowchart LR
    V["Verification and Soundness"] --> P["Shulni Constitution (SN-P01 to SN-P12)"]
    M["Memory, Regions, and Borrows"] --> P
    E["Algebraic Effects and Reuse"] --> P
    S["Capabilities and Confinement"] --> P
    A["LLM Coding Benchmarks"] --> P
    L["Controlled Technical Language"] --> P
```

## Verified Corpus Summary (`37` Records)

| Domain | Key Citations | How It Grounds Shulni |
| :--- | :--- | :--- |
| **Memory & Regions** | [`10.1006/inco.1996.2613`](https://doi.org/10.1006/inco.1996.2613), [`10.1145/3371109`](https://doi.org/10.1145/3371109), [`10.1145/3735592`](https://doi.org/10.1145/3735592), [`10.1145/3798277`](https://doi.org/10.1145/3798277) | Grounds the 3-Stratum Memory Model (arenas, non-storable borrows, `Handle<T>`) and `#![forbid(unsafe_code)]`. |
| **Algebraic Effects** | [`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8), [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032), [MSR-TR-2016-29](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/), [`2507.22048`](https://arxiv.org/abs/2507.22048) | Grounds single-shot row-typed effects and motivates avoiding heap RC on `RP2350`. |
| **Verification & Soundness** | [`10.1145/1538788.1538814`](https://doi.org/10.1145/1538788.1538814), [`2303.05491v2`](https://arxiv.org/abs/2303.05491v2), [`10.1007/978-3-030-99524-9_24`](https://doi.org/10.1007/978-3-030-99524-9_24), [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1), [`2612.15912v1`](https://arxiv.org/abs/2612.15912v1), [`2612.06013v1`](https://arxiv.org/abs/2612.06013v1), [`2509.22908`](https://arxiv.org/abs/2509.22908), [`2601.05385`](https://arxiv.org/abs/2601.05385), [`2409.13082`](https://arxiv.org/abs/2409.13082), [`2412.06176`](https://arxiv.org/abs/2412.06176), [`2512.18436`](https://arxiv.org/abs/2512.18436), [`2605.03822`](https://arxiv.org/abs/2605.03822), [`2502.11901`](https://arxiv.org/abs/2502.11901) | Bounds compiler verification cost, keeps SMT outside `Tier 0`, and requires executable checks over prose. |
| **Capabilities & Security** | [`10.1109/PROC.1975.9939`](https://doi.org/10.1109/PROC.1975.9939), [`10.1145/365230.365252`](https://doi.org/10.1145/365230.365252), [`10.1145/54289.871709`](https://doi.org/10.1145/54289.871709), [`10.1145/362375.362389`](https://doi.org/10.1145/362375.362389), [`10.1145/361598.361623`](https://doi.org/10.1145/361598.361623) | Grounds capability effect rows, `SN-INV-01` opacity, `FoundationBridge` hiding, and honest confinement disclosure. |
| **LLM Coding & Evals** | [`10.1109/TSE.2023.3267446`](https://doi.org/10.1109/TSE.2023.3267446), [`2310.06770`](https://arxiv.org/abs/2310.06770), [`2407.01502v1`](https://arxiv.org/abs/2407.01502v1), [`2506.09289v1`](https://arxiv.org/abs/2506.09289v1), [`2511.16858v3`](https://arxiv.org/abs/2511.16858v3), [`2502.09061`](https://arxiv.org/abs/2502.09061), [`2510.12487`](https://arxiv.org/abs/2510.12487), [`2512.18940`](https://arxiv.org/abs/2512.18940), [`2506.12202`](https://arxiv.org/abs/2506.12202) | Exposes the `MultiPL-E` low-resource penalty and grounds the 3-arm `G2` benchmark with blind checks. |
| **Testing & Legibility** | [`10.1145/351240.351266`](https://doi.org/10.1145/351240.351266), [`10.1145/1982185.1982510`](https://doi.org/10.1145/1982185.1982510) | Grounds `G10` differential property fuzzing and tool-borne ASD-STE100 checking. |

All metadata fields live in [catalog.yaml](./catalog.yaml). BibTeX entries live in [references.bib](./references.bib). PRISMA-S search receipts live in [receipts.jsonl](./receipts.jsonl). Read [protocol.md](./protocol.md) before adding records.

## Domain Research Briefs (`5`)

* [memory.md](./memory.md) — Regions, aliasing models, and unsafe encapsulation (`3-Stratum` grounding).
* [effects.md](./effects.md) — Row-typed effects, Perceus RC trade-offs, and single-shot lowering.
* [verification.md](./verification.md) — CompCert, Verus, `cvc5`, QuickCheck, and soundness audits.
* [agents.md](./agents.md) — `MultiPL-E`, `SWE-bench`, `UTBoost`, overfitting, and STE-100 tooling.
* [security.md](./security.md) — Information hiding, capabilities, Confused Deputy, and confinement.
