# RFC-H4: Post-G10 Content-Addressed Semantic Graph, Proof-Carrying Artifacts, and WASI 0.3 Emission

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented (`ADR-0013`, commits `73c329c1`, `141c8978`, `692e01a9`)
* **Date:** `2027-01-01`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Design Index](./README.md) | [Shulni Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Assurance](./assurance.md) | [Contracts Verify](./rfc-contracts-verify.md) | [Seam Contracts](./rfc-seam-contracts.md) | [ADR-0002: Memory Model](../adr/0002-memory-model.md) | [ADR-0003: Effects](../adr/0003-effects-dispatch.md) | [ADR-0004: Wasm Backend](../adr/0004-wasm-backend.md) | [ADR-0005: Authority](../adr/0005-trinity-authority.md) | [ADR-0006: Air-Gap](../adr/0006-airgap-proximity.md) | [ADR-0013: Semantic Graph](../adr/0013-graph.md) | [Language Spec](../specs/sn.md) | [Wasm Spec](../specs/wasm.md) | [Memory Spec](../specs/memory.md) | [ABI Spec](../specs/abi.md) | [Core Principles](../principles/README.md) | [Workspace Rules](../AGENTS.md) | [Sharbh HAVO Umbrella](https://github.com/Tantrh/sharbh/blob/main/design/havo.md)

---

## Glossary

| Term | Definition |
| :--- | :--- |
| `Backend Tier 2` | Pure-Rust, zero-dependency `wasm32` and `WASI 0.3` emitter inside [wasm.rs](../crates/srx-sn/src/wasm.rs) (`sn-emit-wasm`). |
| `content store` | Immutable `BLAKE3`-addressed store that holds semantic graph nodes, proofs, and `.srx-depot/` bundles. |
| `edit-CAS` | Compare-And-Swap sidecar in [cas.rs](../crates/srx-sn/src/cas.rs) that patches up to `K <= 4` coupled functions (`MAX_BATCH_FUNCTIONS = 4`). |
| `Effect-to-WIT Mapping` | Deterministic table that converts single-shot effect rows into capability-scoped `WASI 0.3` WIT imports. |
| `Gate G10` | Adoption gate that checks `10,000` differential fuzz programs between `Backend Tier 1` C11 and `Backend Tier 2` Wasm. |
| `Generated View` | Byte-deterministic `.sn` source file or Git diff projected from canonical `content store` nodes. |
| `Proof-Carrying Artifact` | Compiled `.sn` or `.wasm` bundle with `Check Tier 0` checks, optional `cvc5` witnesses, and `SN-ASSURE-01..06` receipts. |
| `Semantic Graph Node` | Typed content-addressed node that holds canonical IR, effect row, contract digests, and proof links. |

---

## Overview

`RFC-H4` specifies three post-`G10` Track B capabilities that `Tantrh/shulni` owns inside the **Sharbh Vyuha** roadmap ([Sharbh HAVO Umbrella](https://github.com/Tantrh/sharbh/blob/main/design/havo.md)):

1. **Content-addressed semantic graph (`#9`):** Store code, contracts, proofs, and decisions as immutable `BLAKE3` nodes in `.srx-depot/graph-v1.shard`. Generate deterministic `.sn` and Git views for current tools.
2. **Proof-carrying `.sn` artifacts (`#10`):** Ship deterministic `Check Tier 0` checks, optional asynchronous `cvc5` witnesses, and `SN-ASSURE-01..06` receipts beside compiled outputs. Reviewers inspect intent and invariants first.
3. **`Backend Tier 2` `WASI 0.3` emission (`#6`):** Compile pure and effect-typed Shulni modules to capability-scoped `WASI 0.3` WIT contracts (`sharbh:core@2.0.0`). Pure modules emit zero host imports.

Track A enablement in `Tantrh/sharbh` remains behind **`Gate G10`**, [Sharbh ADR-0007](https://github.com/Tantrh/sharbh/blob/main/adr/0007-sandbox.md), [Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md), and [Sharbh ADR-0040](https://github.com/Tantrh/sharbh/blob/main/adr/0040-convergence.md). `Tantrh/sharbh` keeps zero Cargo dependencies on `shulni` and invokes Shulni out-of-process.

---

## The Problem

Text files and unverified binaries create three limits for agentic engineering:

1. **Text-first fragility:** Agents mutate whitespace and format tokens instead of typed semantic meaning. That causes noisy diffs and avoidable conflicts.
2. **Manual diff review:** Reviewers read raw implementation lines because artifacts lack machine-checkable proof certificates.
3. **Ambient host authority:** Runtime-policy sandboxes check permissions during execution instead of declaring them in component imports.

`RFC-H4` addresses these limits and is designed to preserve compatibility with `.sn` files, Git workflows, `edit-CAS`, and `Backend Tier 1` / `Backend Tier 2` invariants.

---

## Goals

* Represent modules, functions, contracts, and proof receipts as canonical `BLAKE3` nodes inside the `content store`.
* Project byte-deterministic `.sn` and Git views with `srx-sn graph export`.
* Verify round-trip identity with `srx-sn graph import --check`.
* Preserve compatibility with `edit-CAS` ([cas.rs](../crates/srx-sn/src/cas.rs)) and zero-float `srx-sn repo-map` ([repomap.rs](../crates/srx-sn/src/repomap.rs)).
* Emit `ProofCertificateV1` bundles inside `.srx-depot/proofs/` that combine `Check Tier 0` (`SN-P05`), optional `cvc5` witnesses, and `SN-ASSURE-01..06` receipts.
* Map single-shot effect rows to `WASI 0.3` WIT imports in `Backend Tier 2` ([wasm.rs](../crates/srx-sn/src/wasm.rs)) with zero external crates and zero `WasmGC`.
* Emit every declared interface in `render_wit` for multi-effect `extern fn` declarations such as `! {Io, Timer}`.
* Keep the `3-Stratum Memory Model`, `G11` zero recursion, `G12` zero locks across yield, `SN-INV-01`, and `@crypto_leaf` exclusion intact.

## Non-Goals

* Do not enable `WASI 0.3` inside `Tantrh/sharbh` Track A before `Gate G10` passes.
* Do not remove `.sn` files or Git interoperability for human editors and external tools.
* Do not add `WasmGC` or `LLVM` inside `Backend Tier 2`.
* Do not add floating-point arithmetic (`SN-P04`) inside `repomap.rs` or compiler determinism paths. Guest `f32`/`f64` values remain valid in `Backend Tier 2`.
* Do not run `cvc5` SMT queries on the synchronous `Check Tier 0` hot path.
* Do not compile `@crypto_leaf`, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` code through `Backend Tier 1` ISO C11 or `Backend Tier 2` (`DIAG_WASM_NO_CRYPTO`).
* Do not add reverse Cargo edges from `Tantrh/sharbh` into `Tantrh/shulni`.

## Open Questions (Resolved in `ADR-0013`)

* **`OQ-H4-1` (Resolved — Graph storage backend):** Store the index as a flat sorted shard at `.srx-depot/graph-v1.shard` (`SRX-GRAPH-V1`, `O_NOFOLLOW`, atomic `0600` write, zero external database).
* **`OQ-H4-2` (Resolved — WIT stability):** Freeze `SHARBH_CORE_WIT_CONTRACT = "sharbh:core@2.0.0"` (`PROOF_WIT_CONTRACT_V2` in `sn-bridge`) with scoped `@0.3.0` WIT bindings.
* **`OQ-H4-3` (Resolved — Git view granularity):** Preserve each `Module` node `source_path` layout on `srx-sn graph export --format git`. Fall back to `<module>.sn`.

### Delivery Status

All three Track B capabilities landed on `Tantrh/shulni` `main` under [ADR-0013](../adr/0013-graph.md):

* **`73c329c1`:** Pure-Rust `blake3.rs`, `graph.rs` (`GraphNodeV1`, `GraphShardV1`, `SRX-GRAPH-V1`), deterministic `.sn`/Git views, `SN-ASSURE-01` Unicode guard, and `srx-sn graph index|export|import --check`.
* **`141c8978`:** `ProofCertificateV1` canonical TOML bundles in `.srx-depot/proofs/` (`O_NOFOLLOW`, `0600`) and `sn-verify` proof summaries.
* **`692e01a9`:** `SHARBH_CORE_WIT_CONTRACT`, `effect_to_wit_bindings`, `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`), `worker.rs` `graph_summary`, `sn-lsp.graphSummary`, and `sn-bridge` `ProofBundleRef`.

---

## Critical User Journeys (CUJs)

### CUJ 1: Semantic Graph Mutation With Deterministic Views

* **Given:** A Shulni project indexed inside `.srx-depot/graph-v1.shard`.
* **When:** An agent submits a typed node edit and runs `srx-sn graph export --format sn|git`.
* **Then:** `srx-sn` writes byte-deterministic `.sn` files and Git diffs that match `srx-sn graph import --check`. Both `edit-CAS` sidecars (`K <= 4` coupled functions) and integer-ranked `srx-sn repo-map` stay valid.

### CUJ 2: Intent Review via Proof-Carrying Artifacts

* **Given:** A Shulni module with contracts and effect annotations.
* **When:** `srx-sn` and `sn-verify` build a `.srx-depot/proofs/` bundle.
* **Then:** The bundle carries a `ProofCertificateV1` with `Check Tier 0` checks (`SN-P05`), optional `cvc5` witnesses, and `SN-ASSURE-01..06` receipts. Reviewers check intent and invariants before they read diffs.

### CUJ 3: Capability-Sealed `WASI 0.3` Component Emission

* **Given:** `Gate G10` passes (`10,000` differential fuzz programs pass).
* **When:** `Backend Tier 2` compiles a pure `! {}` module or an effect-typed `! {Io, Timer}` module.
* **Then:** Pure modules emit zero host imports. Multi-effect `extern fn` declarations emit every declared WIT capability import. Any `Secret<T>` leak across an untrusted export fails compilation with `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`).

### CUJ 4: Out-of-Process `Tantrh/sharbh` `Interop`

* **Given:** `Tantrh/sharbh` queries a Shulni project or loads a compiled `.wasm` artifact.
* **When:** Sharbh invokes `srx-sn worker --stdio`, `sn-lsp`, `sn-bridge`, or its isolated `srx-wasm` worker.
* **Then:** Exchanges use framed JSONL with `K-INV-12` error scrubbing, `LSP 3.17` (`sn-lsp.graphSummary`), or verified `.wasm` bytes with zero `Cargo.toml` edge between repositories.

---

## Technical Plan (Architecture)

```mermaid
flowchart LR
    subgraph SH["Tantrh/shulni (Track B, ADR-0013)"]
        IR["srx-sn::ir (Typed SSA + Effects)"]
        GR["srx-sn::graph (SRX-GRAPH-V1 + blake3.rs)"]
        ECAS["srx-sn::cas (edit-CAS Sidecars)"]
        MAP["srx-sn::repomap (Zero-Float Index)"]
        DEP["srx-sn::depot (.srx-depot content store)"]
        WSM["srx-sn::wasm (Backend Tier 2, WASI 0.3)"]
        VER["sn-verify (Attested SARIF + Async cvc5)"]
        WRK["srx-sn worker --stdio"]
        LSP["sn-lsp (LSP 3.17)"]
        BRG["sn-bridge (ProofBundleRef)"]
    end
    VIEW["Generated Views (.sn Files + Git Diffs)"]
    SRX["Tantrh/sharbh (Out-of-Process Interop, Zero Cargo Edge)"]
    IR --> GR
    GR --> DEP
    IR --> ECAS
    IR --> MAP
    IR --> VER
    VER --> DEP
    IR --> WSM
    DEP --> VIEW
    VIEW -. "srx-sn graph import --check" .-> GR
    DEP --> WRK
    DEP --> LSP
    DEP --> BRG
    WSM -. "MVP .wasm + .wit" .-> SRX
    WRK -. "stdio JSONL (graph_summary)" .-> SRX
    LSP -. "LSP 3.17 (sn-lsp.graphSummary)" .-> SRX
    BRG -. "SRX_ABI_VERSION" .-> SRX
```

### 1. Content-Addressed Semantic Graph and Generated Views

Reuse `crates/srx-sn/src/ir.rs`, `cas.rs`, `repomap.rs`, `depot.rs` (`ADR-0006`), `blake3.rs`, and `graph.rs`. Store immutable nodes inside `.srx-depot/graph-v1.shard`:

* **`GraphNodeV1` fields:** `node_blake3`, `kind` (`Module | Fn | Type | Contract | Proof | Decision`), `ir_bytes`, `effect_row`, `contract_digests`, `proof_receipt_blake3`, and `parent_nodes`.
* **Round-trip projection:** `srx-sn graph export --format sn|git` writes byte-deterministic `.sn` files and Git diffs from canonical nodes. `srx-sn graph import --check` rejects manual drift and invisible Unicode control characters (`SN-ASSURE-01`).
* **Zero-float ranking:** Keep `repomap.rs` integer-only (`SN-P04`). Keep `edit-CAS` at `K <= 4` coupled functions (`MAX_BATCH_FUNCTIONS = 4` in `cas.rs`).

### 2. Proof-Carrying `.sn` Artifacts

Use `crates/sn-verify` and `crates/srx-sn/src/depot.rs` to package `ProofCertificateV1` canonical TOML bundles inside `.srx-depot/proofs/` (`O_NOFOLLOW`, `0600`):

* **`Check Tier 0` (mandatory, synchronous, zero SMT in `srx-sn check`):** Type checks, 3-Stratum ownership checks (`ADR-0002`), single-shot effect-row closure (`ADR-0003`), `G11` zero recursion, `G12` zero locks across yield, and bounds checks (`SN-P05`).
* **Optional asynchronous `cvc5` witness:** Attached out-of-band by `crates/sn-verify/src/cvc5.rs` (`DEFAULT_RLIMIT`, `DEFAULT_TIMEOUT_MS`) so `Check Tier 0` does not wait.
* **Assurance receipts:** `SN-ASSURE-01..06` verification digests live in `.srx-depot/proofs/` alongside `AttestedSarifBundle` (`SHARBH_SARIF_PREDICATE_V1`).
* **`K-INV-12` boundary:** `inspect::scrub_secret_text` scrubs secrets and host paths in diagnostic stderr text and `--stdio` error fields. Structured `GraphNodeV1` and `ProofCertificateV1` digest fields remain intact.

### 3. `Backend Tier 2` `WASI 0.3` Emission (`ADR-0004`, `ADR-0013`)

`crates/srx-sn/src/wasm.rs` preserves `#![forbid(unsafe_code)]`, zero external crates, and zero `WasmGC`. It emits linear-memory core MVP `.wasm` modules and sidecar `.wit` files stamped with `// sharbh-core: sharbh:core@2.0.0`. `render_wit` iterates `effect_to_wit_bindings(ex.effects)` and emits every declared WIT interface for multi-effect `extern fn` rows. Core MVP `.wasm` binary `(module, field)` imports retain `wit_namespace_for_effects` for compatibility with `wasm_g10.rs` and `wasm_blood_wit.rs`.

| Shulni Effect Row | `WASI 0.3` / WIT Import Surface | Security Rule |
| :--- | :--- | :--- |
| `! {}` (pure) | Zero host or WASI imports | Safe for sealed deterministic evaluation (`srx_eval_v1` parity). |
| `! {Alloc}` | None (bounded linear-memory arena) | Zero hidden GC, zero `WasmGC`. |
| `! {Io}` | `wasi:io/streams@0.3.0` | Zero ambient filesystem or network authority. |
| `! {Timer}` | `wasi:clocks/monotonic-clock@0.3.0` | Deterministic replay stubs are permitted. |
| `! {Task}` | `wasi:cli/environment@0.3.0` | Single-shot cooperative yield frame; `G11` zero recursion, `G12` zero locks across yield. |
| `! {BlockFfi}` | `srx:block-ffi/host@0.3.0` | Signed host capability grant required. |
| `! {PqcKem}` | `srx:pqc-kem/ops@0.3.0` | Routed PQC KEM handle; excluded from `Backend Tier 1` C11 and `Backend Tier 2` crypto leaves (`SN-INV-01`). |
| `! {PqcSign}` | `srx:pqc-sign/ops@0.3.0` | Routed PQC Sign handle; excluded from `Backend Tier 1` C11 and `Backend Tier 2` crypto leaves (`SN-INV-01`). |
| `! {Entropy}` | `wasi:random/random@0.3.0` | Scoped host entropy handle. |

### 4. Out-of-Process `Tantrh/sharbh` `Interop` Contract

* Maintain strict [Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md) isolation (distinct from Shulni `ADR-0009: Oracle Retirement`): zero `Cargo.toml` path or git edges from `Tantrh/sharbh` to `Tantrh/shulni`.
* Expose graph summaries and proof inspection through `srx-sn worker --stdio` (`graph_summary`, `K-INV-12` scrubbed error fields) and `crates/sn-lsp` (`LSP 3.17`, `sn-lsp.graphSummary`).
* Route `FoundationBridge` ABI calls and `ProofBundleRef` through `crates/sn-bridge` that pins to `SRX_ABI_VERSION` and `PROOF_WIT_CONTRACT_V2`.

---

## Alternatives Considered

### Alternative A: Drop `.sn` Files and Git Support Immediately

* **Pros:** Single-representation semantic database.
* **Cons:** Breaks standard editors, code-review tools, CI pipelines, and contributor setup.
* **Decision (`ADR-0013`):** Keep `.sn` files and Git diffs as byte-deterministic generated views with round-trip verification (`srx-sn graph import --check`).

### Alternative B: Link `shulni` Directly Into `sharbh` Track A

* **Pros:** In-process access to Shulni graph and WIT types inside Sharbh.
* **Cons:** Violates [Sharbh ADR-0007](https://github.com/Tantrh/sharbh/blob/main/adr/0007-sandbox.md), [Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md), and [Sharbh ADR-0040](https://github.com/Tantrh/sharbh/blob/main/adr/0040-convergence.md).
* **Decision (`ADR-0009` / `ADR-0013`):** Keep Track A and Track B strictly out-of-process over `srx-sn worker --stdio`, `LSP 3.17`, `sn-bridge`, and `.wasm` artifacts.

### Alternative C: Adopt `WasmGC` or Embed `LLVM` in `Backend Tier 2`

* **Pros:** Reuses external optimizer passes and garbage-collected layouts.
* **Cons:** Violates zero-GC 3-Stratum memory guarantees (`ADR-0002`), increases binary size and memory use, and drops zero external crate dependencies.
* **Decision (`ADR-0004`):** Retain pure-Rust linear-memory `.wasm` and sidecar `.wit` emission with zero external crates.

### Alternative D: Run `cvc5` SMT Checks Synchronously on `Check Tier 0`

* **Pros:** Full SMT proof on every edit.
* **Cons:** Introduces unpredictable solver timeouts on the synchronous edit path (`SN-P05`).
* **Decision (`ADR-0013`):** Keep `Check Tier 0` deterministic and zero-SMT; attach `cvc5` witnesses asynchronously via `sn-verify`.

---

## Strategic Analysis Frameworks

### 1. SWOT Analysis

* **Strengths:** Implemented `cas.rs`, `repomap.rs`, `wasm.rs`, `depot.rs`, `blake3.rs`, `graph.rs`, and `SN-ASSURE-01..06` use zero external crates.
* **Weaknesses:** Track A activation in `Tantrh/sharbh` still requires `Gate G10` sign-off and `Gate G2` parity evidence.
* **Opportunities:** Unifies semantic editing, proof-carrying review, and capability-scoped execution under one algebraic effect system.
* **Threats:** Round-trip drift between generated `.sn` views and `content store` nodes, or breaking `WASI 0.3` ABI churn.

### 2. STRIDE Threat Model

| Threat | Surface | Mitigation |
| :--- | :--- | :--- |
| **Spoofing** | Forged graph node or proof bundle in `.srx-depot/`. | `BLAKE3` content addressing plus signed receipts. |
| **Tampering** | BiDi or hidden edit alters generated `.sn` view. | `SN-ASSURE-01` reject plus `srx-sn graph import --check`. |
| **Repudiation** | Unrecorded proof downgrade or effect widening. | Immutable `ProofCertificateV1` and `parent_nodes` chain. |
| **Disclosure** | `Secret<T>` leaks across WIT export or JSONL log. | `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`) plus `K-INV-12` error scrub. |
| **DoS** | SMT hang or unbounded effect recursion. | Zero-SMT `Check Tier 0`, `G11` zero recursion, bounded `edit-CAS`. |
| **EoP** | Pure module acquires ambient I/O or crypto access. | Effect-to-WIT table grants zero imports to `! {}`. |

### 3. Competitive Positioning and TCO

* **Differentiation:** Runtime-policy sandboxes check untyped files during execution. Shulni compiles declared single-shot effects into scoped WIT imports and `ProofCertificateV1` artifacts.
* **TCO impact:** Zero `LLVM` dependency and zero-SMT `Check Tier 0` remove LLVM build overhead and synchronous SMT latency.

### 4. Jobs-to-be-Done, Personas, and Switching Costs

* **Compiler and safety engineer:** Wants provable memory and effect bounds without Rust lifetime annotations or GC pauses.
* **Sharbh reviewer:** Wants machine-checked proof certificates and intent summaries rather than raw line diffs.
* **Switching costs:** Deterministic `.sn` and Git export views keep standard VCS migration open.

### 5. Failure-Mode and Effects Analysis (FMEA)

| Failure Mode | Severity | Mitigation |
| :--- | :--- | :--- |
| Non-deterministic `.sn` view export | High | Canonical sorted traversal plus `srx-sn graph import --check` round-trip test. |
| Multi-effect `extern fn` drops secondary WIT import | High | `render_wit` iterates `effect_to_wit_bindings` plus `multi_effect_extern_emits_all_declared_wit_imports` test. |
| `WASI 0.3` emitter diverges from `Backend Tier 1` C11 | Critical | `Gate G10` checks `10,000` differential fuzz programs (`wasm_g10.rs`). |
| `Secret<T>` crosses WIT boundary | Critical | Compile-time `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`) plus negative escape test. |

### 6. Go-to-Market (GTM) Strategy

* `RFC-H4` is implemented on Track B (`Tantrh/shulni`, `ADR-0013`). Track A out-of-process `.wasm` and proof-bundle consumption in `Tantrh/sharbh` unlocks after `Gate G10` and `Gate G2` pass (`Shulni v0.3.0+` / `Sharbh v0.4.0+`).

---

## Research Evidence Base

| Paper | Relation | Grounding in This RFC |
| :--- | :--- | :--- |
| [`2111.00169v2`](https://arxiv.org/abs/2111.00169v2) | `threat` | *Trojan Source* grounds invisible BiDi and Unicode Tag rejection during `srx-sn graph import --check`. |
| [`2510.19207v2`](https://arxiv.org/abs/2510.19207v2) | `adopt` | *DataFilter* supports isolation of untrusted inputs and `Secret<T>` WIT boundaries. |
| [`10.1145/3649835`](https://doi.org/10.1145/3649835) | `adopt` | *Cedar* informs default-deny capability checks on host WIT imports. |
| [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) | `validate` | `PL-Bench` backs zero-SMT `Check Tier 0` verification with optional asynchronous `cvc5`. |
| [`2612.22547v1`](https://arxiv.org/abs/2612.22547v1) | `threat` | Unsandboxed plugin risks motivate host-confined `srx-sn worker --stdio` and scoped `WASI 0.3` imports. |
| [`10.1145/351240.351266`](https://doi.org/10.1145/351240.351266) | `adopt` | Property-based testing grounds `Gate G10` differential fuzz parity between C11 and Wasm. |
| [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032) | `adopt` | Effect-handler foundations back single-shot algebraic effect lowering (`ADR-0003`). |
| [`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8) | `validate` | Algebraic effect semantics support separation of pure `! {}` from host I/O rows. |

---

## Detailed Implementation Plan

### Implemented Files (`Tantrh/shulni` `ADR-0013`)

1. `crates/srx-sn/src/blake3.rs`, `crates/srx-sn/src/graph.rs`, `crates/srx-sn/src/lib.rs`, `crates/srx-sn/src/main.rs`, and `crates/srx-sn/src/catalog.rs` (`73c329c1`): Implemented `GraphNodeV1`, `GraphShardV1` (`SRX-GRAPH-V1`), deterministic `.sn`/Git views, `SN-ASSURE-01` guards, and `srx-sn graph index|export|import --check`.
2. `crates/srx-sn/src/depot.rs`, `crates/sn-verify/src/lib.rs`, and `crates/sn-verify/src/report.rs` (`141c8978`): Packaged `ProofCertificateV1` TOML bundles in `.srx-depot/proofs/` (`O_NOFOLLOW`, `0600`) with `Check Tier 0` and asynchronous `cvc5` receipts.
3. `crates/srx-sn/src/wasm.rs` (`692e01a9` + multi-effect `render_wit` fix): Implemented `SHARBH_CORE_WIT_CONTRACT`, `effect_to_wit_bindings`, `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`), and multi-effect `.wit` import emission.
4. `crates/srx-sn/src/worker.rs`, `crates/sn-lsp/src/server.rs`, and `crates/sn-bridge/src/schema.rs` (`692e01a9`): Added `worker --stdio` `graph_summary`, `LSP 3.17` `sn-lsp.graphSummary`, and `ProofBundleRef` (`PROOF_WIT_CONTRACT_V2`).
5. `specs/wasm.md`, `specs/sn.md`, `adr/0013-graph.md`, and `adr/README.md` (`66a7b83a`): Recorded normative `SRX-GRAPH-V1`, `ProofCertificateV1`, and `sharbh:core@2.0.0` contracts.

### Verification Plan

* Run `cargo test --manifest-path crates/srx-sn/Cargo.toml --test graph_roundtrip --test proof_certificate --test wasm_wasi03_effects --test wasm_g10`.
* Run `cargo test --manifest-path crates/sn-verify/Cargo.toml --test proof_certificate`.
* Run `cargo xtask docs check`.
* Run `cargo xtask gates check`.
* Run `cargo xtask plan check`.
* Confirm zero `shulni` entries in `Tantrh/sharbh/Cargo.toml`.
