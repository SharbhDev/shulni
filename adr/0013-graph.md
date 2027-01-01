# ADR-0013: Content-Addressed Semantic Graph, Proof-Carrying Artifacts, and WASI 0.3 Emission

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2027-01-01`
* **Scope:** `RFC-H4`, `srx-sn::blake3`, `srx-sn::graph`, `srx-sn::depot`, `srx-sn::wasm`, `srx-sn::worker`, `sn-verify`, `sn-lsp`, and `sn-bridge`.
* **References:** [RFC-H4](../design/graph.md) | [ADR-0002](./0002-memory-model.md) | [ADR-0003](./0003-effects-dispatch.md) | [ADR-0004](./0004-wasm-backend.md) | [ADR-0006](./0006-airgap-proximity.md) | [ADR-0009](./0009-oracle-retirement.md) | [Language Spec](../specs/sn.md) | [Wasm Spec](../specs/wasm.md)

## Context

`RFC-H4` ([design/graph.md](../design/graph.md)) specifies three post-`G10` Track B capabilities inside `Tantrh/shulni`:

1. A `BLAKE3` content-addressed semantic graph with byte-deterministic `.sn` and Git generated views.
2. `ProofCertificateV1` bundles that pair `Check Tier 0` results, optional async `cvc5` witnesses, and `SN-ASSURE-01..06` receipts.
3. Capability-scoped `WASI 0.3` WIT emission (`sharbh:core@2.0.0`) with `SN-INV-01` `Secret<T>` export rejection.

Three open questions (`OQ-H4-1..3`) required explicit decisions before code landed.

## Decisions

### `OQ-H4-1`: Standalone Graph Store Format

Store semantic graph shards as a flat sorted canonical file at `.srx-depot/graph-v1.shard`.
Prefix the file with `SRX-GRAPH-V1`, enforce `O_NOFOLLOW`, and write atomically with mode `0600`.
Cap shard size at `16 MiB` and `16,384` nodes with zero external database dependencies.

### `OQ-H4-2`: `sharbh:core@2.0.0` WIT Contract Freeze

Freeze the `Backend Tier 2` contract marker as `SHARBH_CORE_WIT_CONTRACT = "sharbh:core@2.0.0"` (`PROOF_WIT_CONTRACT_V2` in `sn-bridge`).
Map `Effect` rows through `effect_to_wit_bindings`:

* Pure `! {}` emits zero host imports.
* `Alloc` maps to `None` (bounded linear-memory arena, zero `WasmGC`).
* `Io`, `Timer`, `Task`, `Entropy`, `BlockFfi`, `PqcKem`, and `PqcSign` map to their scoped `@0.3.0` WIT interfaces.

### `OQ-H4-3`: Git View Export Layout

Preserve each `Module` node `source_path` directory layout on `srx-sn graph export --format git`.
Fall back to `<module>.sn` when a `Module` node omits `source_path`.

## Implementation Commits

* **`73c329c1`** (`feat(srx-sn)`): Pure-Rust `blake3.rs`, `graph.rs` (`GraphNodeV1`, `GraphShardV1`, `SRX-GRAPH-V1`), deterministic `.sn`/Git views, `SN-ASSURE-01` invisible Unicode rejection, and `srx-sn graph index|export|import --check`.
* **`141c8978`** (`feat(srx-sn,sn-verify)`): `ProofCertificateV1` canonical TOML depot packaging under `.srx-depot/proofs/` (`O_NOFOLLOW`, `0600`) and `sn-verify` JSON summaries.
* **`692e01a9`** (`feat(srx-sn,sn-lsp,sn-bridge)`): `SHARBH_CORE_WIT_CONTRACT`, `effect_to_wit_bindings`, `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`), `worker.rs` `graph_summary`, `sn-lsp.graphSummary`, and `sn-bridge` `ProofBundleRef`.

## Invariants Preserved

* **Zero external crates:** `srx-sn`, `sn-verify`, `sn-lsp`, and `sn-bridge` keep `#![forbid(unsafe_code)]` and zero third-party Cargo dependencies.
* **Memory and effects:** The 3-Stratum Memory Model (`ADR-0002`), `G11` zero effect recursion, and `G12` zero locks across yield stay intact.
* **Differential parity:** `wasm_g10` (`23/23`), `wasm_blood_wit` (`2/2`), `wasm_eval_v1` (`4/4`), and `wasm_wasi03_effects` (`2/2`) pass.
* **Repository boundary:** `Tantrh/sharbh` keeps zero reverse Cargo edges into `Tantrh/shulni`. All interop runs out-of-process via `stdio` JSONL, `LSP 3.18`, or verified `.wasm` artifacts.

## Research Evidence Base

| Paper | Relation | Grounding in This ADR |
| :--- | :--- | :--- |
| [`2111.00169v2`](https://arxiv.org/abs/2111.00169v2) | `threat` | *Trojan Source* grounds BiDi and Unicode Tag rejection inside `graph import --check`. |
| [`2510.19207v2`](https://arxiv.org/abs/2510.19207v2) | `adopt` | *DataFilter* backs strict isolation of untrusted inputs and `Secret<T>` WIT boundaries. |
| [`10.1145/3649835`](https://doi.org/10.1145/3649835) | `adopt` | *Cedar* informs default-deny capability checks on host-facing WIT imports. |
| [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) | `validate` | `PL-Bench` backs zero-SMT `Check Tier 0` verification with optional async `cvc5`. |
| [`2612.22547v1`](https://arxiv.org/abs/2612.22547v1) | `threat` | Unsandboxed plugin risks motivate host-confined `--stdio` and sealed `WASI 0.3` imports. |
| [`10.1145/351240.351266`](https://doi.org/10.1145/351240.351266) | `adopt` | Property-based testing grounds `Gate G10` differential fuzz parity between C11 and Wasm. |
| [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032) | `adopt` | Effect-handler foundations back single-shot algebraic effect lowering (`ADR-0003`). |
| [`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8) | `validate` | Algebraic effect semantics support clean separation of pure `! {}` from host I/O rows. |

## Consequences

* **Positive:** Agents and reviewers gain deterministic `BLAKE3` graph nodes, `ProofCertificateV1` receipts, and compile-time `Secret<T>` export enforcement with zero new dependencies.
* **Trade-off:** Flat `graph-v1.shard` files cap one shard at `16,384` nodes (`16 MiB`), which fits single-package Track B projects without a database.
* **Unchanged:** Existing `srx-sn graph [--json] <file.sn>`, `edit-CAS` sidecars, zero-float `repo-map`, and `Backend Tier 1` ISO C11 stay backward compatible.
