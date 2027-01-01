# RFC-H4: Post-G10 Content-Addressed Semantic Graph, Proof-Carrying Artifacts, and WASI 0.3 Emission

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented (`ADR-0013`, commits `73c329c1`, `141c8978`, `692e01a9`)
* **Date:** `2027-01-01`
* **Standard:** ASD-STE100 Issue 9 (Simplified Technical English)
* **References:** [Design Index](./README.md) | [Shulni Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Assurance](./assurance.md) | [Contracts Verify](./rfc-contracts-verify.md) | [Seam Contracts](./rfc-seam-contracts.md) | [ADR-0002: Memory Model](../adr/0002-memory-model.md) | [ADR-0003: Effects](../adr/0003-effects-dispatch.md) | [ADR-0004: Wasm Backend](../adr/0004-wasm-backend.md) | [ADR-0005: Authority](../adr/0005-trinity-authority.md) | [ADR-0006: Air-Gap](../adr/0006-airgap-proximity.md) | [Language Spec](../specs/sn.md) | [Wasm Spec](../specs/wasm.md) | [Memory Spec](../specs/memory.md) | [ABI Spec](../specs/abi.md) | [Core Principles](../principles/README.md) | [Workspace Rules](../AGENTS.md) | [Sharbh HAVO Umbrella](https://github.com/Tantrh/sharbh/blob/main/design/havo.md)

---

## Glossary

| Term | Definition |
| :--- | :--- |
| `Backend Tier 2` | Pure-Rust, zero-dependency `wasm32` and `WASI 0.3` emitter inside [wasm.rs](../crates/srx-sn/src/wasm.rs) (`sn-emit-wasm`). |
| `content store` | Immutable `BLAKE3`-addressed store holding typed semantic graph nodes, proofs, and `.srx-depot/` bundles. |
| `edit-CAS` | Compare-And-Swap function patching sidecar in [cas.rs](../crates/srx-sn/src/cas.rs) using locked `K <= 4` byte spans. |
| `Effect-to-WIT Mapping` | Deterministic table converting Shulni single-shot effect rows into capability-scoped `WASI 0.3` WIT imports. |
| `Gate G10` | Adoption gate requiring `10,000` differential fuzz programs, `G2` parity, and `WASI 0.3` escape tests. |
| `Generated View` | Byte-deterministic `.sn` source file or Git diff projected from canonical `content store` graph nodes. |
| `Proof-Carrying Artifact` | Compiled `.sn` or `.wasm` bundle paired with `Check Tier 0` checks, optional `cvc5` witnesses, and `SN-ASSURE-01..06` receipts. |
| `Semantic Graph Node` | Typed content-addressed node holding canonical IR, effect row, contract digests, and proof links. |

---

## Overview

`RFC-H4` specifies three post-`G10` Track B capabilities owned by `Tantrh/shulni` inside the **Sharbh Vyuha** roadmap ([Sharbh HAVO Umbrella](https://github.com/Tantrh/sharbh/blob/main/design/havo.md)):

1. **Primary content-addressed semantic graph (`#9`):** Store code, contracts, proofs, and decisions as immutable `BLAKE3` nodes inside the `content store`, while generating deterministic `.sn` and Git views for existing tools.
2. **Proof-carrying `.sn` artifacts (`#10`):** Ship deterministic `Check Tier 0` checks, optional async `cvc5` witnesses, and `SN-ASSURE-01..06` receipts alongside compiled outputs so reviewers inspect intent and invariants.
3. **`Backend Tier 2` `WASI 0.3` emission (`#6`):** Compile pure and effect-typed Shulni modules into capability-sealed `WASI 0.3` components (`sharbh:core@2.0.0`) with zero ambient host imports.

All three capabilities remain gated behind **`Gate G10`** (`10,000` differential fuzz programs + `G2` parity + `WASI 0.3` escape suite) and `Sharbh` `ADR-0007`, `ADR-0009`, and `ADR-0040`. `Tantrh/sharbh` keeps zero Cargo dependencies on `shulni` and invokes Shulni strictly out-of-process.

---

## The Problem

Text files and unverified binaries create three long-term limits for agentic engineering:

1. **Text-first fragility:** Agents mutate whitespace and formatting instead of typed semantic meaning, causing noisy diffs and accidental conflicts.
2. **Manual diff review:** Reviewers read raw implementation lines because artifacts lack machine-checkable proof certificates.
3. **Ambient host authority:** Traditional sandboxes hope a runtime policy stops leaks instead of sealing permissions directly inside component imports.

`RFC-H4` solves these limits while keeping full compatibility with `.sn` files, Git workflows, `edit-CAS` patching, and `Backend Tier 1` / `Backend Tier 2` safety invariants.

---

## Goals

* Represent modules, functions, contracts, and proof receipts as canonical `BLAKE3` nodes inside the `content store`.
* Project byte-deterministic `.sn` and Git views via `srx-sn graph export` and verify round-trip identity with `srx-sn graph import --check`.
* Preserve compatibility with `edit-CAS` ([cas.rs](../crates/srx-sn/src/cas.rs)) and zero-float `srx-sn repo-map` ([repomap.rs](../crates/srx-sn/src/repomap.rs)).
* Emit `ProofCertificateV1` bundles combining `Check Tier 0` deterministic checks (`SN-P05`), optional async `cvc5` witnesses, and `SN-ASSURE-01..06` receipts inside `.srx-depot/`.
* Map Shulni single-shot effect rows directly to `WASI 0.3` WIT imports inside pure-Rust `Backend Tier 2` ([wasm.rs](../crates/srx-sn/src/wasm.rs)) with zero external crates and zero `WasmGC`.
* Keep `3-Stratum Memory Model`, zero effect recursion (`G11`), zero locks across yield (`G12`), zero proc-macros, affine `Secret<T>` opacity (`SN-INV-01`), and `@crypto_leaf` C11 exclusion intact.

## Non-Goals

* Enabling `WASI 0.3` inside `Tantrh/sharbh` Track A before `Gate G10` passes.
* Removing `.sn` files or Git interoperability for human editors and external tools.
* Adding `WasmGC`, `LLVM`, or floating-point arithmetic (`SN-P04`) inside `Backend Tier 2` or `repomap.rs`.
* Running `cvc5` SMT solving on the synchronous `Check Tier 0` hot path.
* Compiling `@crypto_leaf`, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` code through `Backend Tier 1` ISO C11.
* Adding reverse Cargo edges from `Tantrh/sharbh` into `Tantrh/shulni`.

## Open Questions (Resolved in `ADR-0013`)

* **`OQ-H4-1` (Resolved — Graph storage backend):** Store the standalone index as a flat sorted canonical shard at `.srx-depot/graph-v1.shard` (`SRX-GRAPH-V1`, `O_NOFOLLOW`, atomic `0600` write, zero external database).
* **`OQ-H4-2` (Resolved — WIT stability):** Freeze `SHARBH_CORE_WIT_CONTRACT = "sharbh:core@2.0.0"` (`PROOF_WIT_CONTRACT_V2` in `sn-bridge`) with scoped `@0.3.0` WIT bindings.
* **`OQ-H4-3` (Resolved — Git view granularity):** Preserve each `Module` node `source_path` directory layout on `srx-sn graph export --format git`, falling back to `<module>.sn`.

### Delivery Status

All three Track B capabilities landed on `Tantrh/shulni` `main` under [ADR-0013](../adr/0013-graph.md):

* **`73c329c1`:** Pure-Rust `blake3.rs`, `graph.rs` (`GraphNodeV1`, `GraphShardV1`, `SRX-GRAPH-V1`), deterministic `.sn`/Git views, `SN-ASSURE-01` Unicode guard, and `srx-sn graph index|export|import --check`.
* **`141c8978`:** `ProofCertificateV1` canonical TOML bundles in `.srx-depot/proofs/` (`O_NOFOLLOW`, `0600`) and `sn-verify` proof summaries.
* **`692e01a9`:** `SHARBH_CORE_WIT_CONTRACT`, `effect_to_wit_bindings`, `E_SN_SECRET_WIT_EXPORT` (`SN-INV-01`), `worker.rs` `graph_summary`, `sn-lsp.graphSummary`, and `sn-bridge` `ProofBundleRef`.

---

## Critical User Journeys (CUJs)

### CUJ 1: Semantic Graph Mutation With Deterministic Views

* **Given:** A Shulni project indexed inside the `BLAKE3` `content store`.
* **When:** An agent submits a typed node edit and runs `srx-sn graph export --format sn|git`.
* **Then:** Sharbh writes byte-deterministic `.sn` files and Git diffs matching `srx-sn graph import --check`, while `edit-CAS` sidecars (`K <= 4` byte spans) and integer-ranked `srx-sn repo-map` stay valid.

### CUJ 2: Intent Review via Proof-Carrying Artifacts

* **Given:** A Shulni module carrying contracts and effect annotations.
* **When:** `srx-sn` and `sn-verify` build a `.srx-depot/` bundle.
* **Then:** The bundle carries a `ProofCertificateV1` pairing `Check Tier 0` deterministic checks (`SN-P05`), optional async `cvc5` witnesses, and `SN-ASSURE-01..06` receipts so reviewers check intent and invariants before reading diffs.

### CUJ 3: Capability-Sealed `WASI 0.3` Component Emission

* **Given:** `Gate G10` is green (`10,000` differential fuzz programs passed).
* **When:** `Backend Tier 2` compiles a pure `! {}` module or an effect-typed `! {Io, Timer}` module.
* **Then:** Pure modules emit zero host imports, effect-typed modules emit only declared WIT capability imports, and any `Secret<T>` leak across an untrusted export fails compilation (`SN-INV-01`).

### CUJ 4: Out-of-Process `Tantrh/sharbh` `Interop`

* **Given:** `Tantrh/sharbh` queries a Shulni project or loads a compiled `.wasm` artifact.
* **When:** Sharbh invokes `srx-sn --stdio`, `sn-lsp`, or its isolated `srx-wasm` worker.
* **Then:** All exchanges use `K-INV-12`-scrubbed JSONL, `LSP 3.18`, or verified `.wasm` bytes with zero `Cargo.toml` dependency between repositories.

---

## Technical Plan (Architecture)

```mermaid
flowchart LR
    subgraph SH["Tantrh/shulni (Track B, Post-G10)"]
        IR["srx-sn::ir (Typed SSA + Effects)"]
        ECAS["srx-sn::cas (edit-CAS Sidecars)"]
        MAP["srx-sn::repomap (Zero-Float Index)"]
        DEP["srx-sn::depot (.srx-depot Content Store)"]
        WSM["srx-sn::wasm (Backend Tier 2, WASI 0.3)"]
        VER["sn-verify (Check Tier 0 + Async cvc5)"]
        LSP["sn-lsp and sn-bridge (Interop)"]
    end
    VIEW["Generated Views (.sn Files + Git Diffs)"]
    SRX["Tantrh/sharbh (Out-of-Process Interop, Zero Cargo Edge)"]
    IR --> DEP
    IR --> VER
    VER --> DEP
    IR --> WSM
    ECAS --> DEP
    MAP --> DEP
    DEP --> VIEW
    DEP --> LSP
    WSM -. "Sealed .wasm Component" .-> SRX
    LSP -. "stdio JSONL / LSP 3.18" .-> SRX
```

### 1. Content-Addressed Semantic Graph and Generated Views

Reuse `crates/srx-sn/src/ir.rs`, `cas.rs`, `repomap.rs`, and `depot.rs` (`ADR-0006`). Store immutable nodes inside the `BLAKE3` `content store`:

* **`GraphNodeV1` fields:** `node_blake3`, `kind` (`Module | Fn | Type | Contract | Proof | Decision`), `ir_bytes`, `effect_row`, `contract_digests`, `proof_receipt_blake3`, and `parent_nodes`.
* **Round-trip projection:** `srx-sn graph export --format sn|git` renders byte-deterministic `.sn` source files and Git diffs from canonical nodes. `srx-sn graph import --check` rejects any manual drift or invisible Unicode control characters (`SN-ASSURE-01`).
* **Zero-float ranking:** Keep `repomap.rs` integer-only (`SN-P04`) and preserve `edit-CAS` `K <= 4` byte-span patching (`cas.rs`).

### 2. Proof-Carrying `.sn` Artifacts

Extend `crates/sn-verify` and `crates/srx-sn/src/depot.rs` to package `ProofCertificateV1` alongside every compiled artifact:

* **`Check Tier 0` (mandatory, synchronous, zero SMT):** Type checking, 3-Stratum ownership checks (`ADR-0002`), single-shot effect-row closure (`ADR-0003`), `G11` zero recursion, `G12` zero locks across yield, and bounds checks (`SN-P05`).
* **Optional async `cvc5` witness:** Attached out-of-band per [rfc-contracts-verify.md](./rfc-contracts-verify.md) without delaying `Check Tier 0`.
* **Assurance receipts:** Bundle `SN-ASSURE-01..06` verification digests inside `.srx-depot/` with `K-INV-12` secret scrubbing.

### 3. `Backend Tier 2` `WASI 0.3` Component Emission (`ADR-0004`)

Extend `crates/srx-sn/src/wasm.rs` strictly after `Gate G10` passes. Keep `#![forbid(unsafe_code)]`, zero external crates, and zero `WasmGC`. Coexist cleanly alongside linear-memory `srx_eval_v1` MVP modules.

| Shulni Effect Row | `WASI 0.3` / WIT Import Surface | Security Rule |
| :--- | :--- | :--- |
| `! {}` (pure) | Zero host or WASI imports | Safe for sealed deterministic evaluation (`srx_eval_v1` parity). |
| `! {Io}` | `wasi:io` / `sharbh:core@2.0.0` scoped handle | Zero ambient filesystem or network authority. |
| `! {Timer}` | `wasi:clocks` scoped monotonic/wall handle | Deterministic replay stubbing allowed. |
| `! {Task}` | Explicit single-shot cooperative yield frame | Zero effect recursion (`G11`), zero locks across yield (`G12`). |
| `! {Alloc}` | Bounded arena/linear-memory allocator | Zero hidden GC, zero `WasmGC`. |
| `! {BlockFfi}` | Host-explicit capability import | Requires signed host capability grant. |
| `! {PqcKem, PqcSign, Entropy}` | Routed capability host handle only | Excluded from `Backend Tier 1` ISO C11; affine `Secret<T>` cannot cross untrusted export (`SN-INV-01`). |

### 4. Out-of-Process `Tantrh/sharbh` `Interop` Contract

* Maintain strict `ADR-0009` isolation: zero `Cargo.toml` path or git edges from `Tantrh/sharbh` to `Tantrh/shulni`.
* Expose graph queries, proof inspection, and `edit-CAS` diffs through `srx-sn --stdio` (`K-INV-12` scrubbed JSONL) and `crates/sn-lsp` (`LSP 3.18`).
* Route `FoundationBridge` ABI calls through `crates/sn-bridge` pinned to `SRX_ABI_VERSION`.

---

## Alternatives Considered

### Alternative A: Drop `.sn` Files and Git Support Immediately

* **Pros:** Pure single-representation semantic database.
* **Cons:** Breaks standard editors, code-review tools, CI pipelines, and contributor onboarding.
* **Reason for Rejection:** Rejected by author: keep `.sn` files and Git diffs as byte-deterministic generated views with round-trip checks.

### Alternative B: Enable `WASI 0.3` Before `Gate G10` or Link `shulni` Into `sharbh` Track A

* **Pros:** Faster access to WIT components inside Sharbh.
* **Cons:** Violates `Sharbh` `ADR-0007`, `ADR-0009`, and `ADR-0040`, and couples Track A stability to an unproven backend.
* **Reason for Rejection:** Rejected by author: wait for `Gate G10` and keep strictly out-of-process `Interop`.

### Alternative C: Adopt `WasmGC` or Embed `LLVM` in `Backend Tier 2`

* **Pros:** Reuses external optimizer passes and garbage-collected layouts.
* **Cons:** Violates zero-GC 3-Stratum memory guarantees (`ADR-0002`), bloats compiler footprint, and drops zero-dependency purity.
* **Reason for Rejection:** Rejected by author: stay pure-Rust linear-memory and WIT emission with zero external crates.

### Alternative D: Run `cvc5` SMT Checks Synchronously on `Check Tier 0`

* **Pros:** Full SMT proof on every edit.
* **Cons:** Introduces unpredictable solver timeouts on the hot edit loop (`SN-P05`).
* **Reason for Rejection:** Rejected by author: keep `Check Tier 0` deterministic and zero-SMT; attach `cvc5` witnesses asynchronously.

---

## Strategic Analysis Frameworks

### 1. SWOT Analysis

* **Strengths:** Existing `cas.rs`, `repomap.rs`, `wasm.rs`, `depot.rs`, and `SN-ASSURE-01..06` supply strong building blocks with zero external crates.
* **Weaknesses:** Requires `Gate G10` (`10,000` differential fuzz tests) and `G2` parity before activating `WASI 0.3`.
* **Opportunities:** Unifies semantic editing, proof-carrying review, and capability-sealed execution under one algebraic effect system.
* **Threats:** Round-trip drift between generated `.sn` views and `content store` nodes, or subtle `WASI 0.3` ABI churn.

### 2. STRIDE Threat Model

| Threat | Surface | Mitigation |
| :--- | :--- | :--- |
| **Spoofing** | Forged graph node or proof bundle in `.srx-depot/`. | `BLAKE3` content addressing plus signed receipts. |
| **Tampering** | BiDi or hidden edit alters generated `.sn` view. | `SN-ASSURE-01` reject plus `graph import --check`. |
| **Repudiation** | Unrecorded proof downgrade or effect widening. | Immutable `ProofCertificateV1` and `parent_nodes` chain. |
| **Disclosure** | `Secret<T>` leaks across WIT export or JSONL log. | Affine `SN-INV-01` compile block plus `K-INV-12` scrub. |
| **DoS** | SMT hang or unbounded effect recursion. | Zero-SMT `Check Tier 0`, `G11` zero recursion, bounded `edit-CAS`. |
| **EoP** | Pure module acquires ambient I/O or crypto access. | Effect-to-WIT table grants zero imports to `! {}`. |

### 3. Competitive Positioning and TCO

* **Differentiation:** Most systems rely on runtime sandboxes over untyped files. Shulni compiles declared single-shot effects directly into sealed WIT imports and `ProofCertificateV1` artifacts.
* **TCO impact:** Zero `LLVM` dependency and zero-SMT `Check Tier 0` keep CI build times and host RAM small.

### 4. Jobs-to-be-Done, Personas, and Switching Costs

* **Compiler and safety engineer:** Wants provable memory and effect bounds without Rust lifetime annotations or GC pauses.
* **Sharbh reviewer:** Wants machine-checked proof certificates and intent summaries rather than raw line diffs.
* **Switching costs:** Deterministic `.sn` and Git export views keep standard VCS migration open.

### 5. Failure-Mode and Effects Analysis (FMEA)

| Failure Mode | Severity | Mitigation |
| :--- | :--- | :--- |
| Non-deterministic `.sn` view export | High | Canonical sorted traversal + `graph import --check` round-trip test. |
| `WASI 0.3` emitter diverges from `Backend Tier 1` C11 | Critical | `Gate G10` requires `10,000` differential fuzz programs before enablement. |
| `Secret<T>` crosses WIT boundary | Critical | Compile-time `SN-INV-01` affine opacity check plus negative escape test. |

### 6. Go-to-Market (GTM) Strategy

* Keep `RFC-H4` behind `Gate G10` as a Track B milestone (`Shulni v0.3.0+` / `Sharbh v0.4.0+`). Ship out-of-process `.wasm` and proof-bundle consumption into `Sharbh` after `G10`, `G2`, and `WASI 0.3` escape tests pass.

---

## Research Evidence Base

| Paper | Relation | Grounding in This RFC |
| :--- | :--- | :--- |
| [`2111.00169v2`](https://arxiv.org/abs/2111.00169v2) | `threat` | *Trojan Source* grounds invisible BiDi and Tag rejection during `graph import --check`. |
| [`2510.19207v2`](https://arxiv.org/abs/2510.19207v2) | `adopt` | *DataFilter* supports strict isolation of untrusted inputs and `Secret<T>` WIT boundaries. |
| [`10.1145/3649835`](https://doi.org/10.1145/3649835) | `adopt` | *Cedar* informs default-deny capability checks on host-facing WIT imports. |
| [`2612.24169v1`](https://arxiv.org/abs/2612.24169v1) | `validate` | `PL-Bench` backs zero-SMT `Check Tier 0` verification with optional async `cvc5`. |
| [`2612.22547v1`](https://arxiv.org/abs/2612.22547v1) | `threat` | Unsandboxed plugin risks motivate host-confined `--stdio` and sealed `WASI 0.3` imports. |
| [`10.1145/351240.351266`](https://doi.org/10.1145/351240.351266) | `adopt` | Property-based testing grounds `Gate G10` differential fuzz parity between C11 and Wasm. |
| [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032) | `adopt` | Effect-handler foundations back single-shot algebraic effect lowering (`ADR-0003`). |
| [`10.4204/EPTCS.153.8`](https://doi.org/10.4204/EPTCS.153.8) | `validate` | Algebraic effect semantics support clean separation of pure `! {}` from host I/O rows. |

---

## Detailed Implementation Plan

### Target Files to Create or Modify (`Tantrh/shulni` Only)

1. `crates/srx-sn/src/graph.rs` (`Create`), `ir.rs` (`Modify`), `main.rs` (`Modify`): `GraphNodeV1`, `content store` indexing, `srx-sn graph export --format sn|git`, and `srx-sn graph import --check`.
2. `crates/srx-sn/src/cas.rs` (`Modify`) and `repomap.rs` (`Modify`): Preserve `K <= 4` `edit-CAS` patching and integer-only `repo-map` references over exported nodes.
3. `crates/srx-sn/src/depot.rs` (`Modify`) and `crates/sn-verify/src/` (`Modify`): Package `ProofCertificateV1` (`Check Tier 0` + optional async `cvc5` + `SN-ASSURE-01..06`).
4. `crates/srx-sn/src/wasm.rs` (`Modify`): Post-`G10` `Backend Tier 2` `WASI 0.3` component emission and Effect-to-WIT table with `Secret<T>` export deny.
5. `crates/sn-lsp/src/` and `crates/sn-bridge/src/` (`Modify`): Out-of-process `LSP 3.18`, `--stdio` JSONL (`K-INV-12`), and `SRX_ABI_VERSION` proof-bundle inspection.
6. `specs/wasm.md` and `specs/sn.md` (`Modify`): Record normative `GraphNodeV1`, `ProofCertificateV1`, and `sharbh:core@2.0.0` WIT signatures after `Gate G10`.

### Verification Plan

* Pass `Gate G10` (`10,000` differential fuzz programs comparing `Backend Tier 1` C11 and `Backend Tier 2` Wasm) and `G2` parity.
* Add round-trip tests verifying `graph export --format sn|git` -> `graph import --check` yields byte-identical nodes and rejects invisible Unicode controls.
* Add negative compile tests verifying `! {}` emits zero imports and `Secret<T>` cannot cross untrusted WIT exports.
* Run `cargo xtask docs check`, `cargo xtask gates check`, `cargo xtask plan check`, and verify zero reverse Cargo edges in `Tantrh/sharbh`.
