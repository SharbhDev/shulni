# Goldfish Annotated Review Report: Shulni Rust-to-.sn Migration Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Resolved
* **Date:** `2026-12-27`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Migration Brief](./rfc-rust-to-shulni-migration.md) | [Roadmap](./roadmap.md) | [Gates Ledger](../.srx/gates.yaml)

**Target:** `design/rfc-rust-to-shulni-migration.md` (`L1-L136`)

## Prioritized Findings & AI Suggestions

### [Issue 1] [`egm-codebase-details`, `egm-design`, `egm-structural`] - Severity: Blocker
* **Affected Scope:** [Lines 33 and 134](./rfc-rust-to-shulni-migration.md#L33-L33) (`Critical Findings and Blockers`, `Open Decisions for Author Confirmation`)
* **Discrepancy Description:** `crates/sn-sys/src/lib.rs` exports constant-time PQC and crypto modules (`aead`, `digest`, `ed25519`, `mldsa65`, `mlkem768`, `sha3`, `slhdsa`, `x25519`, `wipe`, `McuStaticVault` raw `[u8; 32]` secrets) and `crates/sn-base/src/crypto.rs` holds `ct_eq_bytes`. The brief leaves the permanent crypto leaf crate name ambiguous (`crates/sn-crypto-leaf` or `srx-pqc-sys`) as an open decision.
* **Rationale:** Whole-crate migration of `sn-sys` violates `SN-INV-01` and breaks `G17.1`–`G17.4`, while [.srx/gates.yaml](../.srx/gates.yaml) (`G17.6`) already references `srx-pqc-sys`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Codebase evidence in `crates/sn-sys/src/lib.rs`, `crates/sn-base/src/crypto.rs`, and [.srx/gates.yaml](../.srx/gates.yaml) (`G17.6`) confirms the split is mandatory. Locking `crates/sn-crypto-leaf` as the permanent in-repo `-fno-lto` leaf that backs the `srx-pqc-sys` archive boundary removes the naming ambiguity.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (matrix rows `sn-base` and `sn-sys`, and `### Open Decisions for Author Confirmation`, lines 111–112 and 134).
    * Change: Lock `crates/sn-crypto-leaf` (backing `G17.6`'s external `srx-pqc-sys` `-fno-lto` archive boundary) as the permanent Rust/C leaf for `aead`, `digest`, `ed25519`, `mldsa65`, `mlkem768`, `sha3`, `slhdsa`, `x25519`, `wipe`, `McuStaticVault`, `HostOsSlab`, and `ct_eq_bytes`. Remove Open Decision 1.

### [Issue 2] [`egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 34, 114, and 134](./rfc-rust-to-shulni-migration.md#L34-L34) (`Critical Findings and Blockers`, `Crate-by-Crate Matrix`, `Open Decisions`)
* **Discrepancy Description:** `crates/sn-bridge/src/runtime.rs` implements `std::panic::catch_unwind` in `dispatch_checked` and compile-time Rust `size_of`/`offset_of!` assertions mandated by `G16`. Shulni forbids unwinding exceptions, yet the brief keeps the `crates/sn-bridge-host` split under Open Decisions without exact module ownership.
* **Rationale:** Without an explicit permanent Rust host guard boundary, `ADR-0009` cannot retire `crates/sn-bridge` while preserving `G16`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** `crates/sn-bridge/src/runtime.rs` and [.srx/gates.yaml](../.srx/gates.yaml) (`G16`) prove the split is required. Naming exact module ownership prepares Phase 0 implementation.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (lines 114 and 134).
    * Change: Lock permanent thin Rust crate `crates/sn-bridge-host` owning `dispatch_checked` (`catch_unwind`) and Rust `#[repr(C)]` `size_of`/`offset_of!` assertions. Assign `schema.rs`, C11 `abi/*.h` codegen, granularity linter, `pqc_mtu`, and route policies to `stdlib/sn-bridge`.

### [Issue 3] [`egm-codebase-details`, `egm-design`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 35, 62, and 136](./rfc-rust-to-shulni-migration.md#L35-L35) (`Critical Findings and Blockers`, `Inventive Contradictions`, `Open Decisions`)
* **Discrepancy Description:** `crates/sn-lsp/src/analysis.rs` (`4,914` LOC) traverses `srx_sn` internals directly; cold CLI spawns per edit violate `G1` (`p99 <= 100 ms`). The brief proposes `srx-sn worker --stdio` as an open decision without specifying wire framing, cache retention, or crash recovery.
* **Rationale:** `sn-lsp` cannot decouple from Rust `srx-sn` before retirement unless the worker protocol is pinned as a concrete contract.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** A persistent stdio worker preserves `unsafe_code = "forbid"`, meets `G1 <= 100 ms`, works behind `SRX_SN_BACKEND=rust|sn`, and also serves `sn-site` and agent harnesses.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (Phase 1 line 125 and Open Decisions line 136).
    * Change: Lock `srx-sn worker --stdio` using `Content-Length`-framed JSON messages over stdin/stdout, bounded warm SCC and package overlay caches, and automatic restart supervision inside `sn-lsp`. Remove the worker portion of Open Decision 3.

### [Issue 4] [`egm-design`, `egm-implementation-readiness`, `egm-zoom-out`, `egm-inventive-catalyst`] - Severity: Blocker
* **Affected Scope:** [Lines 36, 61, and 135](./rfc-rust-to-shulni-migration.md#L36-L36) (`Critical Findings and Blockers`, `Inventive Contradictions`, `Open Decisions`)
* **Discrepancy Description:** Full-compiler `stage0.c` emits roughly `30–60k` LOC of generated C11 with high PR churn; `Stage 2b == Stage 2c` proves idempotence rather than David Wheeler's DDC; and `wave4/selfhost/` static buffers (`SRC_CAP=4096`) cannot handle `16 MiB` inputs or `10k LOC` `G1`. The brief leaves `stage0_min.c` as an open decision.
* **Rationale:** Leaving Stage 0 seed scope open blocks `ADR-0009` and Phase 2 CI design.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Splitting a frozen minimal C11-only kernel (`bootstrap/stage0/stage0_min.c`, roughly `8–12k` LOC C11) with separate seed-refresh PRs, 3-CC (`GCC`, `Clang`, `MSVC`) DDC against signed tag `v0.4.0-rust-oracle-eol`, C11 `libFuzzer`, and `! {Alloc}` host scaling resolves auditability, DDC trust, and `G1` performance together.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (Phase 2 line 126 and Open Decisions line 135).
    * Change: Lock `bootstrap/stage0/stage0_min.c`, block editing `stage0_min.c` in the same PR as compiler `.sn` logic, mandate `! {Alloc}` host-arena scaling passing `G1 <= 100 ms` across 3 OSes, mandate 3-CC DDC plus signed tag `v0.4.0-rust-oracle-eol` and C11 `libFuzzer`, and remove Open Decision 2.

### [Issue 5] [`egm-codebase-details`, `egm-structural`] - Severity: Major
* **Affected Scope:** [Lines 37, 111–112, and 124](./rfc-rust-to-shulni-migration.md#L37-L37) (`Critical Findings`, `Matrix`, `Phase 0`)
* **Discrepancy Description:** `stdlib/sn-base` (`0.2.0`) and `crates/sn-base` (`0.0.1`) already diverge (`InlineBuf`/`InlineStr`/fixed arenas vs generic `FrameArena<N>`/`trap_*_i64`/`PqcEngine`), and Phase 0 says "close API drift" without specifying canonical direction or automated enforcement.
* **Rationale:** Without a feature-freeze rule and automated symbol-parity gate, drift continues during Phases 0–1.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Making `.sn` canonical for non-crypto APIs and freezing non-crypto additions in Rust oracle crates upon `ADR-0009` acceptance prevents recurring drift.
* ***Proposed Edit:***
    * Location: `### 4-Phase Non-Blocking Staging Sequence` (Phase 0, line 124).
    * Change: Add an explicit rule freezing new non-crypto features in Rust `crates/sn-base` and `crates/sn-sys` upon `ADR-0009` acceptance and requiring a CI 1:1 exported-symbol parity suite (covering `trap_*_i64`, `FrameArena`, `SlabPool`, `InlineBuf`, and `InlineStr`) before Step 2 default flip.

### [Issue 6] [`egm-codebase-details`, `egm-implementation-readiness`] - Severity: Major
* **Affected Scope:** [Lines 38, 53, and 125](./rfc-rust-to-shulni-migration.md#L38-L38) (`Critical Findings`, `Codebase Couplings`, `Phase 1`)
* **Discrepancy Description:** `crates/sn-site/src/verify.rs` enforces `ISLAND_WASM_GZIP_HARD_CAP = 204_800 B`, while minimal `wave4/selfhost` already emits `260,709 B` raw (`stage2_core.wasm`). The brief requires meeting the cap without naming the size-reduction design.
* **Rationale:** Full `srx-sn` compiled naively to WASM risks exceeding `204,800 B` gzip and stalling Rust `srx-sn` retirement.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Defining a dedicated studio entrypoint (`compiler/srx-sn/src/studio_wasm.sn`) that omits CLI, `wasm`, `dwarf`, `mcp`, and filesystem `pkg` passes plus dead-function elimination in `sn-emit-wasm` gives an actionable path under `204,800 B` gzip.
* ***Proposed Edit:***
    * Location: `### 4-Phase Non-Blocking Staging Sequence` (Phase 1, line 125).
    * Change: Specify a dedicated `compiler/srx-sn/src/studio_wasm.sn` entrypoint with dead-function elimination in `sn-emit-wasm`, gated on `<= 204,800 B` gzip and `sn-site check --island-dir`.

### [Issue 7] [`egm-codebase-details`, `egm-implementation-readiness`] - Severity: Major
* **Affected Scope:** [Lines 39, 50, and 115](./rfc-rust-to-shulni-migration.md#L39-L39) (`Critical Findings`, `Codebase Couplings`, `Matrix`)
* **Discrepancy Description:** The brief leaves external `cvc5` and C11+UBSan subprocess orchestration ambiguous ("in `sn-xtask` or a thin host shim").
* **Rationale:** Leaving the host-process owner undecided creates design ambiguity for `ADR-0009` and Phase 3 `sn-verify` cutover.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** `crates/sn-xtask/src/verify.rs` already runs pure Rust `std` process control with `unix_o_nofollow()` and `sn-xtask` stays permanently in Rust. Assigning process orchestration and disk cache to `sn-xtask` keeps `.sn` `tools/sn-verify` pure.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (matrix row `sn-verify` line 115 and Phase 3 line 127).
    * Change: Assign external `cvc5` / C11+UBSan subprocess execution and `O_NOFOLLOW` disk caching explicitly to `crates/sn-xtask/src/verify.rs`. Keep pure `V1` abstract interpretation, `SMT-LIB 2.6` emission, counterexample shrinking, and `SARIF 2.1.0` rendering in `.sn` `tools/sn-verify`.

### [Issue 8] [`egm-comprehension`, `egm-structural`] - Severity: Nit
* **Affected Scope:** [Lines 40, 79, and 136](./rfc-rust-to-shulni-migration.md#L40-L40) (`Critical Findings`, `Failure Scenarios`, `Open Decisions`)
* **Discrepancy Description:** `SRX_SN_BACKEND=rust|sn` versus `SRX_BACKEND_<CRATE>=rust|sn` (aligned with [.srx/gates.yaml](../.srx/gates.yaml) `SRX_BACKEND_SRX_LINT=rust`) and fail-closed exit code `3` remain listed as Open Decision 3.
* **Rationale:** Locking the naming convention prevents future environment-variable collision across staggered crate retirements.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** This minimal edit removes ambiguity and matches [.srx/gates.yaml](../.srx/gates.yaml) conventions.
* ***Proposed Edit:***
    * Location: `## Key Decisions & Staging for Next Steps` (lines 132–136).
    * Change: Promote `SRX_SN_BACKEND=rust|sn` (compiler binary) and `SRX_BACKEND_<CRATE>=rust|sn` (per-crate transitions, fail-closed exit code `3` after retirement) into locked decisions. Remove `### Open Decisions for Author Confirmation` once all items resolve.
