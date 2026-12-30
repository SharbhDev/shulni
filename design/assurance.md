# Preventive Compiler and Verifier Assurance for Shulni

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [design/README.md](./README.md) | [design/shulni.md](./shulni.md) | [design/rfc-zero-churn-hardening.md](./rfc-zero-churn-hardening.md) | [design/rfc-contracts-verify.md](./rfc-contracts-verify.md) | [design/rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) | [design/c23-backend.md](./c23-backend.md) | [AGENTS.md](../AGENTS.md) | [Sharbh Assurance](https://github.com/Tantrh/sharbh/blob/main/design/assurance.md)

## Overview

This document defines six preventive assurance controls (`SN-ASSURE-01..06`) for **Shulni (`sn` / `.sn`)**.
These controls align Shulni compiler and verifier guarantees with Sharbh `Track A` controls (`SRX-ASSURE-01..03`, `05..08`).
All six controls keep Shulni inside `15` workspace crates with zero new external Cargo dependencies.
They preserve `G1` (`<= 100 ms` warm `Tier 0`), `G9` (zero trap elision), and `G15` (`<= 2,000`-token `stdlib-index`).
They preserve `SN-AF-009` (zero `Backend Tier 1` ISO C11 crypto) and `SN-AF-012` (zero solvers in `srx-sn`).
Protected counts in `.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, and `tasks.yaml` stay unchanged.

### Clean-Room Boundary

All controls, schemas, and tests in this document are clean-room `Apache-2.0` work (`Apache-2.0 WITH LLVM-exception` for `crates/sn-base`).
No proprietary or copyleft code, prompts, templates, or schemas enter `Tantrh/shulni`.

### Mapping to Sharbh `Track A`

| Shulni Control | Sharbh Control | Primary Crates | Enforcement Point |
| :--- | :--- | :--- | :--- |
| `SN-ASSURE-01` | `SRX-ASSURE-01` | `srx-sn`, `sn-reg` | Lexer and manifest parse |
| `SN-ASSURE-02` | `SRX-ASSURE-02`, `03` | `srx-sn` | Typed IR effect check |
| `SN-ASSURE-03` | `SRX-ASSURE-01`, `08` | `srx-sn`, `sn-reg` | Third-party package merge |
| `SN-ASSURE-04` | `SRX-ASSURE-06` | `sn-verify` | `SARIF 2.1.0` report export |
| `SN-ASSURE-05` | `SRX-ASSURE-07` | `srx-sn` | `Backend Tier 2` Wasm emit |
| `SN-ASSURE-06` | `SRX-ASSURE-08` | `sn-verify`, `sn-xtask` | Verifier self-test and CI |

## The Problem

Six gaps weaken preventive assurance across the Shulni compiler and verifier pipeline:

1. Source lexing and manifest parsing accept invisible BiDi overrides, Unicode Tags, Variation Selectors, and duplicate keys (`SN-ASSURE-01`).
2. `Secret<T>` blocks secret leaks, yet untrusted non-secret inputs lack a compile-time taint qualifier before `! {Io, BlockFfi}` sinks (`SN-ASSURE-02`).
3. `allowed_effects` and `allow_extern` default to unrestricted unless the caller passes `--strict-caps` (`SN-ASSURE-03`).
4. `sn-verify` exports unsigned `SARIF 2.1.0` reports that Sharbh `srx verify gate` caps at `UnverifiedCandidate` (`SN-ASSURE-04`).
5. `Backend Tier 2` Wasm output lacks explicit parity checks against the Sharbh `SRX-ASSURE-07` section allowlist (`SN-ASSURE-05`).
6. Verifier liveness fixtures do not yet emit a shared `DetectorInert` exit `1` contract across `sn-verify` and `sn-xtask` (`SN-ASSURE-06`).

## Goals

* **G-1 (`SN-ASSURE-01`):** Reject forbidden Unicode format characters and duplicate manifest keys before AST construction.
* **G-2 (`SN-ASSURE-02`):** Add a zero-GC, lifetime-free `TaintRank` qualifier that blocks untrusted data at sensitive sinks.
* **G-3 (`SN-ASSURE-03`):** Enable default-strict `allowed_effects` and `allow_extern` ceilings for third-party depot packages.
* **G-4 (`SN-ASSURE-04`):** Emit `SHARBH_SARIF_PREDICATE_V1`-compatible `SARIF 2.1.0` metadata from `sn-verify`.
* **G-5 (`SN-ASSURE-05`):** Enforce strict section ordering, custom section caps, and export limits in `crates/srx-sn/src/wasm.rs`.
* **G-6 (`SN-ASSURE-06`):** Run clean-twin and planted-positive liveness fixtures with `DetectorInert` exit `1` parity (`V-INV-04`).

## Non-Goals

* Adding SMT solvers or external crates inside `crates/srx-sn`.
* Compiling `@crypto_leaf`, `subtle`, or `zeroize` code through `Backend Tier 1` ISO C11.
* Adding GC, unwinding exceptions, or `'a` lifetime syntax to Shulni.
* Changing protected counts in `.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, or `tasks.yaml`.

## Technical Plan

```mermaid
flowchart LR
  Src["Source and Manifests"] --> Ing["SN-ASSURE-01 Ingress Guard"]
  Ing --> Cap["SN-ASSURE-03 Strict Caps"]
  Cap --> IR["SN-ASSURE-02 TaintRank IR"]
  IR --> C11["Backend Tier 1 C11"]
  IR --> Wasm["SN-ASSURE-05 Wasm Allowlist"]
  IR --> Ver["SN-ASSURE-04 Signed SARIF"]
  Ver --> Gate["SN-ASSURE-06 Liveness Gate"]
```

### `SN-ASSURE-01` — Source and Manifest Ingress Guard

Extend `crates/srx-sn/src/frontend.rs`, `crates/srx-sn/src/pkg.rs`, and `crates/sn-reg` with one shared pure-Rust scanner.

* Reject BiDi overrides (`U+202A..=U+202E`, `U+2066..=U+2069`), Unicode Tags (`U+E0000..=U+E007F`), and invisible controls (`U+00AD`, `U+200B`, `U+FEFF`, `U+2060..=U+2065`).
* Reject Variation Selectors (`U+FE00..=U+FE0E`, `U+E0100..=U+E01EF`) everywhere.
* Allow `U+200C`, `U+200D`, and `U+FE0F` strictly inside string literals, never inside identifiers, comments, or manifest keys.
* Reject duplicate keys inside `sn.toml`, `sn.depot.yaml`, and `sn.lock` at any nesting depth up to `MAX_PARSE_DEPTH = 64`.
* Keep warm `Tier 0` parsing below `100 ms` at `10k` LOC (`G1`).

### `SN-ASSURE-02` — Compile-Time `TaintRank` and Affine `Secret<T>`

Extend typed IR checking inside `crates/srx-sn/src/ir.rs` without heap allocation or `'a` lifetimes.

* Define an ordered lattice `TaintRank`: `UntrustedInput < Sanitized < Trusted`.
* Propagate `min(input_ranks)` across arithmetic, tuple, struct, and call-graph expressions.
* Reject `UntrustedInput` values passed to `! {Io, BlockFfi}` sinks or `extern fn` calls without explicit `@sanitize` or `declassify()`.
* Preserve existing affine `Secret<T>` opacity (`SN-INV-01`) so secret values never print or serialize implicitly.
* Add zero tokens to the `G15` `stdlib-index` budget by keeping qualifiers opt-in on existing signatures.

### `SN-ASSURE-03` — Default-Strict Dependency Capability Ceilings

Promote `--strict-caps` from [rfc-zero-churn-hardening.md](./rfc-zero-churn-hardening.md) to default-on for third-party depot dependencies in `crates/srx-sn/src/pkg.rs` and `crates/sn-reg`.

* Require explicit `allowed_effects` and `allow_extern` entries for every non-local depot package.
* Fail closed when a dependency requests an effect outside its manifest ceiling or shadows an `extern fn` declaration.
* Keep `stdlib/` files untouched and keep local single-package programs compatible during migration.

### `SN-ASSURE-04` — Signed `SARIF 2.1.0` Attestation for `sn-verify`

Update `crates/sn-verify/src/report.rs` (`to_sarif` and `to_sarif_multi`) so exported reports match Sharbh `SRX-ASSURE-06`.

* Set `tool.driver.name` to `"sn-verify"` on every run entry.
* Include deterministic lowercase SHA-256 report digest, `target_tree_oid`, expiry timestamp, and single-use `replay_nonce` metadata.
* Keep `sn-verify` isolated from the `srx-sn` compiler trusted computing base (`SN-AF-012`).
* Let Sharbh `srx verify gate` verify detached Ed25519 DSSE envelopes against an external pinned `TrustRoot`.

### `SN-ASSURE-05` — `Backend Tier 2` Wasm Section Allowlist Parity

Align `crates/srx-sn/src/wasm.rs` (`ADR-0004`) with Sharbh `SRX-ASSURE-07`.

* Emit canonical section order with at most `16` custom sections and `64 KiB` combined custom payload.
* Export only functions (`0x00`) and declared linear `"memory"` (`0x02`, index `0`) in the MVP subset.
* Conform to Sharbh `SRX-ASSURE-07` (`14cd6fb65`) `wasmparser` validation (`WasmFeatures::WASM1`) and its section, custom, and export caps.

### `SN-ASSURE-06` — Verifier Liveness and Pure-Rust `sn-xtask` Gate

Add clean-twin and planted-positive liveness fixtures to `crates/sn-verify` and pure-Rust checks to `crates/sn-xtask`.

* Pair every active check with one clean fixture and one planted defect fixture.
* Return `DetectorInert` with exit code `1` on failed self-tests (`V-INV-04` parity).
* Keep `crates/sn-xtask` `std`-only with zero external crates and zero shell or script interpreters.

## Alternatives Considered

| Alternative | Benefit | Drawback | Decision |
| :--- | :--- | :--- | :--- |
| Add a runtime taint tracker in `sn-base`. | Catches dynamic flows. | Adds heap cost and violates `G5` embedded SRAM limits. | Reject; use compile-time `TaintRank` in `ir.rs`. |
| Embed SMT solver checks in `srx-sn`. | Single binary build. | Breaks `G1` (`<= 100 ms`) and violates `SN-AF-012`. | Reject; keep checks inside `sn-verify`. |
| Permit implicit unrestricted depot packages. | Faster onboarding. | Allows silent effect and `extern fn` escalation. | Reject; default strict caps on third-party packages. |
| Skip Wasm custom section caps. | Smaller emitter diff. | Fails Sharbh `SRX-ASSURE-07` gate checks. | Reject; enforce `16` sections and `64 KiB` cap. |

## Implementation Roadmap

| Phase | Scope | Status | Commit | Exit Criterion |
| :--- | :--- | :--- | :--- | :--- |
| `S1` | `SN-ASSURE-01`, `SN-ASSURE-03` | Implemented | `80f5d3d8` | Ingress scanner and default-strict depot caps (`CompileConfig::default()`, `verify_depot()`) pass under `100 ms` (`G1`). |
| `S2` | `SN-ASSURE-02`, `SN-ASSURE-05` | Implemented | `9c2ff144` | `TaintRank` rejects untrusted sinks; `wasm.rs` enforces the Wasm section and export allowlist. |
| `S3` | `SN-ASSURE-04`, `SN-ASSURE-06` | Implemented | `f26cc743` | `sn-verify` exports `SHARBH_SARIF_PREDICATE_V1` metadata and passes `cargo xtask verify self-test --json`. |

Note: `CompileConfig::default()`, `srx-sn pkg-check`, `sn_reg::verify_depot()`, and `sn-reg verify-depot` enforce `strict_caps = true` by default.
Explicit legacy opt-out uses `with_legacy_permissive_caps()`, `--legacy-permissive-caps`, or `verify_depot_with_strict_caps(..., false)`.
`cargo xtask gates check` verifies `SN-ASSURE-06` liveness wiring on every run.

## Verification Plan

* Reject BiDi overrides, Unicode Tags, non-VS16 Variation Selectors, and duplicate keys in `frontend.rs`, `pkg.rs`, and `sn-reg`.
* Confirm `TaintRank` rejects `UntrustedInput` at `! {Io, BlockFfi}` sinks and accepts explicit `@sanitize` / `declassify()`.
* Confirm third-party depot packages without `allowed_effects` or `allow_extern` fail closed.
* Confirm Sharbh `srx verify gate --sarif` accepts `sn-verify` output with pinned Ed25519 DSSE proof.
* Confirm `srx-wasm --validate-module` accepts `Backend Tier 2` fixtures from `crates/srx-sn/src/wasm.rs`.
* Run `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask agents check`, `cargo xtask gates check`, and `cargo xtask site check`.

## SWOT Analysis

* **Strengths:** Zero new crates, compile-time enforcement with zero runtime heap cost, and strict parity with Sharbh `Track A`.
* **Weaknesses:** Third-party depot authors must declare explicit effect and `extern fn` ceilings.
* **Opportunities:** Enables signed `sn-verify` proofs to raise Sharbh verification confidence to `DeterministicProof`.
* **Threats:** Unmaintained legacy manifests may stall until authors add `allowed_effects` declarations.

## STRIDE Threat Model

| Threat | Control | Scenario | Mitigation |
| :--- | :--- | :--- | :--- |
| Spoofing | `SN-ASSURE-01`, `04` | Hidden BiDi alters review; forged `SARIF` claims clean build. | Reject BiDi/Tags; bind `SARIF` digest to pinned `TrustRoot`. |
| Tampering | `SN-ASSURE-01`, `03` | Duplicate manifest keys shadow capability ceilings. | Reject duplicate keys across TOML, YAML, and lock parsers. |
| Repudiation | `SN-ASSURE-04`, `06` | Operator skips failed verifier check silently. | Emit signed `SARIF` nonce and exit `1` on `DetectorInert`. |
| Information Disclosure | `SN-ASSURE-02` | Secret or tainted data leaks over `! {Io}` or `extern fn`. | Preserve affine `Secret<T>` and block untrusted sinks. |
| Denial of Service | `SN-ASSURE-01`, `05` | Deep manifest nesting or custom Wasm section flood. | Cap parse depth at `64` and custom Wasm sections at `16` / `64 KiB`. |
| Elevation of Privilege | `SN-ASSURE-03` | Dependency requests unapproved effect or overrides `extern fn`. | Enforce default-strict `allowed_effects` and `allow_extern` ceilings. |

## Competitive Positioning and TCO

Compile-time `TaintRank` and default-strict package caps remove separate external lint pipelines and runtime sandbox overhead.
Zero GC and zero added Cargo crates keep build times short and `RP2350` SRAM within `256 KiB` (`G5`).
Teams share one `SARIF 2.1.0` contract across `sn-verify` and Sharbh `srx verify gate`, which lowers audit maintenance cost.

## Jobs-to-be-Done, Personas, and Switching Costs

* **Compiler Engineer:** Needs fast `Tier 0` checks (`<= 100 ms`) with clear diagnostics and zero solver coupling.
* **Library Maintainer:** Needs explicit `allowed_effects` and `allow_extern` ceilings that document package authority.
* **Security Reviewer:** Needs verified `sn-verify` `SARIF 2.1.0` proofs accepted directly by Sharbh `srx verify gate`.
* **Switching Cost:** Existing local packages remain valid; only third-party depot imports add explicit capability keys.

## Failure-Mode and Effects Analysis (FMEA)

| Failure Mode | Effect | Severity | Detection | Mitigation |
| :--- | :--- | :--- | :--- | :--- |
| False positive in emoji string | Valid string literal rejected. | Low | Lexer fixture test | Allow `U+200C`, `U+200D`, and `U+FE0F` inside string literals only. |
| Missing `allowed_effects` key | Third-party import fails build. | Medium | Package merge error | Print minimal suggested ceiling block in diagnostic output. |
| Inert `sn-verify` detector | Defect passes verification silently. | Critical | Clean-twin + planted fixture | Return `DetectorInert` and exit `1` (`V-INV-04`). |
| Unbounded Wasm custom payload | Sharbh gate rejects module. | Medium | `srx-wasm --validate-module` | Enforce `16` sections and `64 KiB` cap inside `wasm.rs`. |

## Go-to-Market (GTM) Strategy

Ship `SN-ASSURE-01..06` behind Shulni `v0.2.0`–`v0.4.0` release notes with zero extra configuration for new packages.
Use signed `sn-verify` `SARIF 2.1.0` proofs as an auditable differentiator for C11 leaf and embedded teams.
Publish self-test receipts alongside `G1`, `G5`, and `G15` benchmark artifacts on the Shulni portal.

## Research Evidence Base

| Paper | Relation | Grounding in This Design |
| :--- | :--- | :--- |
| [`2111.00169v2`](https://arxiv.org/abs/2111.00169v2) | `threat` | *Trojan Source* grounds BiDi, Tag, and Variation Selector rejection in `SN-ASSURE-01`. |
| [`2510.19207v2`](https://arxiv.org/abs/2510.19207v2) | `adopt` | *DataFilter* motivates strict isolation between untrusted inputs and sensitive sinks (`SN-ASSURE-02`). |
| [`10.1145/3649835`](https://doi.org/10.1145/3649835) | `adopt` | *Cedar* informs default-deny capability ceiling design (`SN-ASSURE-03`). |
| [`W2967772953`](https://openalex.org/W2967772953) | `adopt` | *in-toto* grounds signed `SARIF 2.1.0` attestation metadata (`SN-ASSURE-04`). |
