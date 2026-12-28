# Consolidated Goldfish Review Report: Shulni Oracle Retirement Design

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Resolved
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Oracle Retirement Design](./rfc-oracle-retirement.md) | [C23 Backend Design](./c23-backend.md) | [FTLC Evaluation Brief](./rfc-ftlc-lessons.md) | [Roadmap](./roadmap.md) | [Gates Ledger](../.srx/gates.yaml) | [Toolchains](../.srx/c11-toolchains.yaml)

---

## Review Metadata and Verdict

* **Target:** [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md) (`L1-L330`, `FeatureRange: L1-L238`, `DetailedRange: L239-L330`).
* **Mode:** Uninterrupted Full Flow (`Stages 5–9`: `egm-zoom-out`, `egm-inventive-catalyst`, `egm-comprehension`, `egm-design`, `egm-structural`, `egm-style`, `egm-implementation-readiness`, `egm-codebase-details`).
* **Verdict:** **BLOCK — Major Architectural and Implementation Revisions Required (`8` Blockers, `7` Majors, `3` Nits; `18` `PROPOSE FIX`, `0` `CONTEST`, `0` `ESCALATE`, `0` `DECLINE`).**

---

## Stage 6 Naive-Reader Paraphrase (Verbatim)

**What this proposes**

This design establishes a four-phase migration, parity-cutover, and retirement lifecycle to replace Shulni's pure-Rust bootstrap crates (`sn-base`, `srx-sn`, `sn-verify`, and the non-leaf portions of `sn-sys` and `sn-bridge`) with canonical `.sn` implementations while shrinking `crates/sn-sys` (for constant-time cryptography) and `crates/sn-bridge` (for panic-unwinding and Rust FFI layout assertions) in place as permanent Rust leaves. It simultaneously reorients `Backend Tier 1` from ISO C11 to a dual-lane C23/C++23 compilation architecture targeting the strict common dialect intersection of FTLC, Clang, GCC, and MSVC, paired with a committed `bootstrap/stage0/stage0.cc` seed so Shulni can bootstrap offline without `rustc` or `cargo`. To decouple downstream Rust tools (`sn-lsp`, `sn-site`, `sn-reg`) before deleting Rust `crates/srx-sn`, it introduces a persistent `Content-Length`-framed stdio worker (`srx-sn worker --stdio`), JSON CLI subcommands, and scoped rollback environment variables (`SRX_SN_BACKEND` and `SRX_BACKEND_<CRATE>`) that fail closed with exit code `3` after retirement. Every migrated surface must complete shadow parity with a Rust-oracle feature freeze, default cutover with one-restart rollback, and post-soak deletion gated by multi-compiler Diverse Double-Compiling (DDC) and governance updates across ADRs, gate ledgers, and toolchain manifests.

**How the existing system works, per this document**

Shulni (`sn` / `.sn`) currently maintains dual implementations: pure-Rust bootstrap crates (`crates/sn-base`, `crates/sn-sys`, `crates/srx-sn`, `crates/sn-bridge`, `crates/sn-verify`) alongside native `.sn` packages (`stdlib/sn-base`, `stdlib/sn-sys`) and a statically capped self-host compiler prototype in `crates/srx-sn/wave4/selfhost/`. Today `Backend Tier 1` emits strict ISO C11 under `ADR-0001`, while `crates/sn-sys` and `crates/sn-base` contain constant-time cryptographic primitives and `crates/sn-bridge` uses Rust `std::panic::catch_unwind` and `size_of`/`offset_of!` assertions that `.sn` forbids. Seven other Cargo targets (`sn-verify`, `sn-lsp`, `sn-reg`, `sn-site`, `sn-island`, `fuzz/Cargo.toml`, and `sn-bridge` dev-dependencies) link Rust `crates/srx-sn` directly, and canonical non-Rust assets (`probes/`, `wave1/`–`wave4/`, `bench/llm/tasks.yaml`, and gate evidence files) live inside `crates/srx-sn/`. Repository governance and automation rely on `sn-xtask`, `sn-site`, a `.srx/gates.yaml` ledger (`18 + 7` gates), a `6`-target `.srx/c11-toolchains.yaml` manifest, and a `plan/` task DAG tracking `v0.1.0`–`v1.0.0` milestones.

---

## Prioritized Findings & AI Suggestions

### [B1] [`egm-zoom-out`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 17–18, 26–27, 83–99, 154–157, and 250–264](./rfc-oracle-retirement.md#L17-L27) (`Overview`, `Technical Plan §1, §6`, `Detailed Implementation Plan §2, §4`)
* **Discrepancy Description:** The draft conflicts with [design/c23-backend.md](./c23-backend.md) (`ADR-0010`: strict ISO C23, Windows `clang-cl >= 19`, 2-CC DDC, rejects C++23 and FTLC inside [.srx/c11-toolchains.yaml](../.srx/c11-toolchains.yaml)) and [design/rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) (Blocker 1). One `flags` array cannot mix `-std=c23` and `-std=c++23`. MSVC `/std:c++23preview` needs `19.43` (not `19.40`) and rejects C mode; `/std:clatest` is incomplete C-only; bare-metal MCU C drivers cannot compile `.cc`.
* **Rationale:** Two active design docs cannot define conflicting `ADR-0010` dialects, and the combined `C23 ∩ C++23` flags do not compile cleanly across the 6 pinned targets.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Decoupling `ADR-0009` (oracle retirement) from `ADR-0010` (backend dialect) removes the collision with [design/c23-backend.md](./c23-backend.md), eliminates unbuildable polyglot flags, and preserves out-of-band FTLC Track 1 per [design/rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md). You can override this choice via write-in if you want to supersede `design/c23-backend.md` with C++23 and FTLC instead.
* ***Proposed Edit:***
    * Location: `Overview`, `Goals`, `Technical Plan §1, §3, §6`, `Detailed Implementation Plan §2, §4`.
    * Change: Remove C++23, FTLC dual-lane compilation, MSVC `/std:c++23preview`/`/std:clatest`, and `adr/0010-c23-cpp23-ftlc-backend.md` from `rfc-oracle-retirement.md`. Delegate `Backend Tier 1` dialect (`ISO C23`, Windows `clang-cl >= 19 /clang:-std=c23`, 2-CC `GCC` + `Clang` DDC, and the 6 C-driver harness refactors) to [design/c23-backend.md](./c23-backend.md), keeping FTLC out-of-band per [design/rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) Track 1.

### [B2] [`egm-zoom-out`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 16, 102–112, and 260–284](./rfc-oracle-retirement.md#L102-L112) (`Overview`, `Technical Plan §2`, `Detailed Implementation Plan §4, §7, §8`)
* **Discrepancy Description:** `crates/sn-sys/Cargo.toml` (`line 12`) and `crates/sn-bridge/Cargo.toml` (`line 12`) both runtime-depend on `crates/sn-base` (25+ crypto types and validators including `PqcEngine` and `Secret<T>`, plus `BufLease`, `LeaseError`, `SlabPool`, and `SRX_ABI_VERSION`). `crates/sn-sys/src/vault.rs` (`lines 17, 74`) embeds `crate::entropy::{ConditionedEntropy, SiliconStepping}` (which uses `crate::wipe` for `G17.4` TRNG faults). [.srx/gates.yaml](../.srx/gates.yaml) (`line 96`) anchors `G17` at `crates/sn-base/src/crypto.rs`. `crates/sn-xtask/src/docs.rs` (`lines 623–628`) fails `docs check` if `REUSE.toml` drops `"crates/sn-base/**"`.
* **Rationale:** Deleting `crates/sn-base` and moving `entropy` out of `crates/sn-sys` breaks workspace compilation, `ct_g17_2`, `docs check`, and `gates check`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Verified directly in `Cargo.toml`, `vault.rs`, `runtime.rs`, `.srx/gates.yaml`, and `docs.rs`. Every surviving dependency must relocate before deleting `crates/sn-base`.
* ***Proposed Edit:***
    * Location: `Technical Plan §2` and `Detailed Implementation Plan §4, §7, §8, §12`.
    * Change: Move the full `crates/sn-base/src/crypto.rs` surface (`Secret`, `PqcEngine`, `CryptoSuite`, `CryptoError`, `PqcEnvelopeHeader`, `PqcVersionFloor`, `TargetProfile`, `ct_eq_bytes`, validators, and constants) into `-fno-lto` `crates/sn-sys`. Keep `entropy.rs` inside `crates/sn-sys`. Remove `sn-base` from both `crates/sn-sys/Cargo.toml` and `crates/sn-bridge/Cargo.toml` (inlining minimal lease/status types and `SRX_ABI_VERSION` in `crates/sn-bridge`). Update `G17` `evidence:` to `crates/sn-sys/src/crypto.rs`, and add `REUSE.toml` plus `docs.rs` `check_sovereignty_guards` to Target Files.

### [B3] [`egm-zoom-out`, `egm-comprehension`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 57, 114, 145–148, and 291–304](./rfc-oracle-retirement.md#L114-L114) (`Open Questions`, `Technical Plan §2, §5`, `Detailed Implementation Plan §10, §12`)
* **Discrepancy Description:** `crates/sn-verify/Cargo.toml` (`line 16`) links `srx-sn`, so deleting `crates/srx-sn` post-`v0.4.0` breaks `sn-verify`'s `v0.4.1` soak. In addition, `crates/sn-xtask/src/verify.rs` is only a thin `cargo` forwarder; `cvc5.rs`, `cache.rs`, and `soundness.rs` live inside `crates/sn-verify/`.
* **Rationale:** Following the draft as written breaks the `sn-verify` soak build and deletes `cvc5` Lane V2, `--cache-dir`, and `verify soundness`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Verified in `crates/sn-verify/Cargo.toml` and `crates/sn-xtask/src/verify.rs`. Shrinking `crates/sn-verify` in place matches the `sn-sys`/`sn-bridge` pattern and keeps standalone verification decoupled from `sn-xtask`.
* ***Proposed Edit:***
    * Location: `Technical Plan §2, §5, §7` and `Detailed Implementation Plan §10, §12`.
    * Change: Shrink `crates/sn-verify` in place into a thin standalone Rust CLI runner (`cvc5`, `cache`, `soundness`, CLI) invoking pure `.sn` `tools/sn-verify` (dropping its `srx-sn` Cargo dep). Keep `crates/sn-xtask/src/verify.rs` as a thin repo wrapper. Gate deletion of `crates/srx-sn` on `sn-verify` decoupling and soak completion.

### [B4] [`egm-zoom-out`, `egm-comprehension`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 86, 97, 117, 157, and 296–299](./rfc-oracle-retirement.md#L117-L117) (`Technical Plan §1, §2, §5`, `Detailed Implementation Plan §11`)
* **Discrepancy Description:** `crates/sn-island-sys` is a browser `wasm32-unknown-unknown` `cdylib` that exports the 8 flat C-ABI symbols by wrapping `sn_island::CompilerStudio`; it does not import them from another `.wasm`. FTLC emits `wasm32-wasi` executables and rejects `.a`/`.o` linking. `crates/sn-island/Cargo.toml` (`lines 19–21`) also owns `sn-island-boot` (`.github/workflows/ci.yml:195`).
* **Rationale:** An FTLC `wasm32-wasi` artifact cannot drop into browser `learn/studio/` without a WASI shim or link inside `crates/sn-island-sys`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Shulni already ships `Backend Tier 2` (`sn-emit-wasm` in `crates/srx-sn/src/wasm.rs`). Compiling `studio_wasm.sn` directly to freestanding `wasm32-unknown-unknown` removes both redundant Rust studio crates.
* ***Proposed Edit:***
    * Location: `Technical Plan §1, §2, §5` and `Detailed Implementation Plan §11, §15`.
    * Change: Compile `compiler/srx-sn/src/studio_wasm.sn` directly to freestanding `wasm32-unknown-unknown` via `Backend Tier 2` (`sn-emit-wasm` with DCE) exporting the 8 flat WASM symbols within `<= 204,800 B` gzip. Retire both `crates/sn-island` and `crates/sn-island-sys`, keep `sn-island-boot` without its `srx-sn` Cargo dependency, and update `.github/workflows/ci.yml:190-196`.

### [B5] [`egm-zoom-out`, `egm-comprehension`, `egm-design`, `egm-style`] - Severity: Blocker
* **Affected Scope:** [Lines 26, 71–80, 121–129, and 321](./rfc-oracle-retirement.md#L121-L129) (`The Problem`, `CUJ 2–3`, `Technical Plan §3`, `Verification Plan`)
* **Discrepancy Description:** Four distinct C/C++ compilers across 3 OSes never produce bit-identical native executables. `Stage 0` through `Stage 2c` lack explicit artifact definitions. Seed-refresh text states a C++ file compiles another C++ file and skips initial Phase 2 seeding. Offline zero-`cargo` builds list only `cargo xtask compiler build`.
* **Rationale:** A hash equation comparing native executables fails deterministically across toolchains, and requiring `cargo xtask` contradicts zero-`cargo` offline bootstrap.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Defining each stage artifact and hashing deterministic emitted source fixes DDC validity, seed-refresh mechanics, and offline reproducibility.
* ***Proposed Edit:***
    * Location: `CUJ 2–3`, `Technical Plan §3`, `Detailed Implementation Plan §12`, `Verification Plan`.
    * Change: Define `Stage 0`, `Stage 1`, `Stage 2a` (compiled binary), `Stage 2b_src`, and `Stage 2c_src` (emitted deterministic C source). Update the DDC equation to hash emitted deterministic C23 source (`Stage 2b_src == Stage 2c_src`). Fix seed-refresh text (the compiler binary built from the prior seed compiles `compiler/srx-sn/` to emit the new seed) plus initial Phase 2 bootstrap. Specify a standalone zero-`cargo` `cc` build command for offline checkouts.

### [B6] [`egm-codebase-details`, `egm-implementation-readiness`, `egm-comprehension`] - Severity: Blocker
* **Affected Scope:** [Lines 301–304 and 320–326](./rfc-oracle-retirement.md#L320-L326) (`Detailed Implementation Plan §12`, `Verification Plan`)
* **Discrepancy Description:** Three Verification Plan commands fail or skip tests against the live codebase: (1) `cargo xtask site check --island-dir <dir>` fails `crates/sn-xtask/src/main.rs` (`lines 207–210`, `reject_extra_args`); (2) `cargo test --release -p sn-sys --test ct_g17_2` silently skips all 11 `#[ignore]` Welch t-tests without `-- --ignored --nocapture --test-threads=1`; and (3) `cargo xtask gates check-bootstrap-receipts` omits required `<dir>`, and `crates/sn-xtask/src/gates.rs` (`lines 269–475`) accepts only `schema_version=1` with unique `os` entries.
* **Rationale:** Broken or silently skipping verification commands create false-green CI signals.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Verified directly in `main.rs`, `ct_g17_2.rs`, `.github/workflows/ci.yml:91,218`, and `gates.rs`.
* ***Proposed Edit:***
    * Location: `Detailed Implementation Plan §12` and `Verification Plan`.
    * Change: Pass `--island-dir <dir>` directly to `cargo run --release --manifest-path crates/sn-site/Cargo.toml -- check` (or add `main.rs`/`site.rs` updates). Append `-- --ignored --nocapture --test-threads=1` to `ct_g17_2`. Pass `<dir>` to `cargo xtask gates check-bootstrap-receipts` and specify `BootstrapReceipt` `schema_version=2` in `gates.rs` if multi-compiler entries share an `os`.

### [B7] [`egm-zoom-out`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Blocker
* **Affected Scope:** [Lines 241–319](./rfc-oracle-retirement.md#L241-L319) (`Detailed Implementation Plan §1–§15`)
* **Discrepancy Description:** Seven live couplings are omitted: `crates/sn-xtask/src/{bench.rs, release.rs, sn_diff.rs, main.rs, docs.rs}` (`RELEASE_BINS`, `sn-bridge` smoke tests, `ISO_C11` badge URL, `load_workspace_crates`), `crates/sn-xtask/src/g2.rs` (`edit_tasks.yaml`), `brand/narrative.yaml`, 4 consumer `Cargo.toml` files (`sn-site`, `sn-lsp`, `sn-reg`, `sn-island`), `.github/workflows/ci.yml` (`11` hardcoded `crates/srx-sn/...` steps plus `sn-verify` jobs), `.srx/gates.yaml` `G15` (`crates/srx-sn/src/guide.rs`), and 6 Rust integration-test gates (`G1`, `G3`, `G7`, `G10`, `G17.3`, `G17.6`).
* **Rationale:** Implementing the plan as written breaks `release dist`, `docs check`, `gates check`, and CI.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Every listed file was verified in the repository during Stage 9.
* ***Proposed Edit:***
    * Location: `Detailed Implementation Plan`.
    * Change: Add every omitted file above to Target Files with explicit per-file updates, update `G15` `evidence:` to the `.sn` guide module in `compiler/srx-sn/`, and specify CLI-driven migration for the 6 Rust integration-test gates (`G1`, `G3`, `G7`, `G10`, `G17.3`, `G17.6`).

### [B8] [`egm-design`, `egm-structural`, `egm-zoom-out`] - Severity: Blocker
* **Affected Scope:** [Lines 55 and 180–236](./rfc-oracle-retirement.md#L180-L236) (`Alternatives Considered`, `Non-Functional Requirements`)
* **Discrepancy Description:** The draft omits a dedicated `## Risks & Mitigations` section (required by `feature-spec-standard.md`), leaving seed-refresh auditability, worker crash-loop/DoS limits, compiler-emitted UB surface, and shadow CI cost unaddressed. All 7 rejection rationales in `Alternatives Considered` use unlinked `"Rejected by author:"` attributions.
* **Rationale:** Fails mandatory `feature-spec-standard.md` structural and alternatives rules.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Adding a compact 3-row `Risks & Mitigations` table (plus FTLC risk only if retained under B1) and rewriting rejection rationales around technical trade-offs satisfies the standard without bloating scope.
* ***Proposed Edit:***
    * Location: `## Alternatives Considered` and new `## Risks & Mitigations`.
    * Change: Replace all 7 `"Rejected by author:"` prefixes with concrete technical trade-offs (citing `design/c23-backend.md` and `design/rfc-ftlc-lessons.md` where applicable). Add a compact `## Risks & Mitigations` table covering seed poisoning/miscompilation, LSP worker crash-loop/DoS (reusing `mcp.rs` caps + max-3 restart circuit breaker), and `G1`/`sn-island` cutover regression.

### [M1] [`egm-zoom-out`, `egm-inventive-catalyst`, `egm-comprehension`, `egm-implementation-readiness`] - Severity: Major
* **Affected Scope:** [Lines 131–138, 289, and 298–304](./rfc-oracle-retirement.md#L131-L138) (`Technical Plan §4`, `Detailed Implementation Plan §9, §11, §12`)
* **Discrepancy Description:** `crates/srx-sn/src/mcp.rs` and `crates/sn-lsp/src/transport.rs` already implement bounded `Content-Length` JSON-RPC framing (`8 MiB`, `64` headers, depth `64`, `K-INV-12`). The draft designs a redundant 10-op `srx-sn worker --stdio` protocol mixing batch commands (`inspect_wave`, `guide`, `pkg_resolve`) with LSP queries. It also leaves `"or"` choices (`sn-reg`, `studio_wasm.sn`), exact JSON wire schemas, post-retirement `O_NOFOLLOW` `def_count` integer, and glob filenames unresolved.
* **Rationale:** Reusing existing framing removes duplicate hardening code; closing `"or"` choices satisfies the Zero-Decision Rule.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Verified in `crates/srx-sn/src/mcp.rs` and `crates/sn-lsp/src/transport.rs`.
* ***Proposed Edit:***
    * Location: `Technical Plan §4` and `Detailed Implementation Plan §9, §11, §12`.
    * Change: Reuse `mcp.rs`/`transport.rs` framing and bounds. Keep `inspect-wave --json` and `guide --json` strictly as one-shot CLI commands. Lock `sn-reg` to a local manifest parser. Narrow `srx-sn worker --stdio` to 3 stateful LSP ops (`overlay_update`, `check`, `lsp_query`) with exact JSON request/response schemas (including `id`). Name exact post-retirement `O_NOFOLLOW` `def_count` integer and hand-authored filenames.

### [M2] [`egm-zoom-out`, `egm-inventive-catalyst`, `egm-comprehension`, `egm-design`, `egm-codebase-details`] - Severity: Major
* **Affected Scope:** [Lines 18, 109–114, 139–143, and 248](./rfc-oracle-retirement.md#L139-L143) (`Overview`, `Technical Plan §2, §4`, `Detailed Implementation Plan §1`)
* **Discrepancy Description:** Environment variables cannot roll back statically linked `#![no_std]` code (`sn-base`, `sn-sys`) or `RP2350` firmware in one restart. Exit code `3` collides with `crates/srx-sn/src/main.rs` (`line 1`) and `specs/sn.md` §6 (`3 = I/O error`). Moving `SRX_BACKEND_<CRATE>` routing out of `crates/sn-bridge` into `.sn` creates a dispatch bootstrap cycle.
* **Rationale:** Scripts cannot distinguish retired-oracle rejection from transient I/O failure under exit code `3`.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Verified in `crates/srx-sn/src/main.rs:1` and `crates/sn-bridge/src/runtime.rs:2`.
* ***Proposed Edit:***
    * Location: `Technical Plan §2, §4`, `NFRs`, `Detailed Implementation Plan §1, §9`.
    * Change: Limit runtime env-var rollback switches strictly to executable/seam boundaries (`SRX_SN_BACKEND`, `SRX_BACKEND_SN_VERIFY`, and `BridgeCrate` seams routed inside host `crates/sn-bridge`/`srx-sn`/`sn-xtask`). Use compile-time selection for `#![no_std]` libraries. Assign exit code `4` (or `78`) plus `SRX_ERR_ORACLE_RETIRED` stderr tag as an update to `specs/sn.md` §6, and emit Step 2 soak `stderr` deprecation warnings.

### [M3] [`egm-zoom-out`, `egm-inventive-catalyst`, `egm-design`] - Severity: Major
* **Affected Scope:** [Lines 121–126 and 229–233](./rfc-oracle-retirement.md#L121-L126) (`Technical Plan §3`, `Alternative F`)
* **Discrepancy Description:** A full-compiler `stage0.cc` (`30–60k` LOC generated code) creates high Git churn and weakens human audit on seed-refresh PRs.
* **Rationale:** Using a pruned entrypoint reuses the same dead-function-elimination pass planned for `studio_wasm.sn` without maintaining a second compiler codebase.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Aligns with [design/c23-backend.md](./c23-backend.md) and resolves Stage 5/7/8 auditability findings. You can keep full `stage0.cc` via write-in if you prefer single-hop bootstrap over seed auditability.
* ***Proposed Edit:***
    * Location: `Technical Plan §3`, `Alternative F`, `Detailed Implementation Plan §9`.
    * Change: Specify a pruned ISO C23 seed (`bootstrap/stage0/stage0_min.c`, roughly `8–12k` LOC) emitted from `compiler/srx-sn/src/stage0_entry.sn` (`lex`/`parse`/`ir`/`c23_emit` only, excluding `lsp`/`wasm`/`dwarf`/`guide`).

### [M4] [`egm-zoom-out`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`] - Severity: Major
* **Affected Scope:** [Lines 149–175 and 255–326](./rfc-oracle-retirement.md#L255-L326) (`Technical Plan §6, §7`, `Detailed Implementation Plan`)
* **Discrepancy Description:** Target Files mix Phases 0–3 without phase gates; Phase 0 mutates `.srx/c11-toolchains.yaml` before emitter readiness; concrete test cases are absent; `stdlib/sn-base/sn.toml` lacks a `license` key in `crates/srx-sn/src/pkg.rs`; `design/roadmap.md` ends at `§3`; and `design/shulni.md` `§8` is `Workspace Crates` (backend ladder is `§1`).
* **Rationale:** Unphased edits risk leaving the repository unbuildable between milestones and fail `pkg.rs` strict manifest parsing.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** All anchor and schema checks were verified directly in the repo.
* ***Proposed Edit:***
    * Location: `Technical Plan §6–§7` and `Detailed Implementation Plan`.
    * Change: Partition Target Files into buildable Phases 0–3 with a Mermaid Phase Dependency Gate diagram. Defer `.srx/c11-toolchains.yaml` flag flips until emitter conformance passes. Add concrete unit/integration test cases (worker crash-restart replay, `50 MiB` LRU eviction, `K-INV-12` scrub, seed-poisoning PR pass/fail, retired `=rust` exit code, `studio_wasm.sn` 4-mode parity). Add `license` parsing to `crates/srx-sn/src/pkg.rs`. Correct `design/roadmap.md` (new `§4`) and `design/shulni.md` (`§1` + `§8`).

### [M5] [`egm-comprehension`, `egm-design`, `egm-style`, `egm-zoom-out`] - Severity: Major
* **Affected Scope:** [Lines 24, 35, 37, 71, and 161–179](./rfc-oracle-retirement.md#L161-L179) (`The Problem`, `Goals`, `Technical Plan §7`)
* **Discrepancy Description:** `L35` says `3-compiler DDC` while `L37` says `4-compiler DDC`. `sn-lsp` is missing from §7's numbered 8-item coupling list. Bidirectional `sn-base` drift conflicts with freezing Rust while demanding 1:1 parity, and `PqcEngine` has no disposition. Claims on `L71`, `L77`, `L96`, `L147`, and `L161` outrun codebase/FTLC evidence.
* **Rationale:** Internal contradictions and uncalibrated claims confuse implementers and weaken `SN-P06` empiricism.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Directly verified against the draft text.
* ***Proposed Edit:***
    * Location: `The Problem`, `Goals`, `CUJ 2–3`, `Technical Plan §2, §5, §7`.
    * Change: Standardize DDC count (2-CC `GCC` + `Clang` under `B1`), add `sn-lsp` to §7 coupling list, define exact 1:1 parity scope for non-crypto APIs, assign `PqcEngine` to `-fno-lto` `crates/sn-sys`, and calibrate `L71`, `L77`, `L96`, `L147`, and `L161` to verified evidence.

### [M6] [`egm-comprehension`, `egm-zoom-out`] - Severity: Major
* **Affected Scope:** [Lines 13–167 and 255–286](./rfc-oracle-retirement.md#L13-L38) (document-wide terminology)
* **Discrepancy Description:** Acronyms and repository terms appear without inline definitions (`FTLC`, `DDC`, `SCC`, `V1`, `FoundationBridge`, `G10`, `G11`, `G12`, `G17.3`, `G17.5`, `ADR-0006`, `SN-AF-004`, `SN-DEF-007`, `K-INV-12`, `! {Alloc}`, protected counts `18+7`/`6`/`30`/`24`, `.srx/c11-toolchains.yaml` filename retention). `Track B` collides with `Track 1–3`.
* **Rationale:** Naive readers and new contributors cannot interpret gate IDs or track names without opening external files.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Stage 6 confirmed self-containment gaps across 12+ identifiers.
* ***Proposed Edit:***
    * Location: `Overview` through `Technical Plan §6`.
    * Change: Add brief inline glosses on first use, note why `.srx/c11-toolchains.yaml` keeps its filename, and rename numeric FTLC tracks clearly (`FTLC Track 1–3` vs. `Sharbh Track A/B`).

### [M7] [`egm-style`, `egm-structural`, `egm-zoom-out`] - Severity: Major
* **Affected Scope:** [Lines 5–326](./rfc-oracle-retirement.md#L5-L326) (document-wide style and structure)
* **Discrepancy Description:** Over 35 sentences exceed ASD-STE100 Issue 9 limits (`<= 25` descriptive / `<= 20` procedural words). Multiple clauses use passive voice or present-perfect tense. `Status: Proposed` differs from active sibling drafts (`Status: Draft`). `## Open Questions` repeats already-resolved decisions 4–5 times. `References:` omits `[C23 Backend Design](./c23-backend.md)`.
* **Rationale:** Fails `AGENTS.md` §3 writing rules and structural hygiene.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Mechanical clarity pass improving readability and `egm-style` compliance.
* ***Proposed Edit:***
    * Location: Header and document-wide prose.
    * Change: Set `Status: Draft` while revisions remain open, add `[C23 Backend Design](./c23-backend.md)` to `References:`, condense `## Open Questions` to `None open.`, split sentences exceeding `20`/`25` words, and rewrite passive/present-perfect clauses in active voice simple tense.

### [N1] [`egm-structural`, `egm-style`] - Severity: Nit
* **Affected Scope:** [Lines 14–173, 243, and 289](./rfc-oracle-retirement.md#L172-L173)
* **Discrepancy Description:** Stray horizontal rule (`L79`), bold pseudo-heading `**Phase Sequence:**` (`L172`), missing blank lines before lists (`L17`, `L173`), personal-authority phrases, synonym redundancy (`"one unified"`, `"own separate"`), and ambiguous `(illustrative)` label (`L134`).
* **Rationale:** Minor formatting and copy-editing issues.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Low-risk cleanup alongside M7.
* ***Proposed Edit:***
    * Location: Listed lines.
    * Change: Remove stray `---`, promote `**Phase Sequence:**` to H4, add blank lines before lists, remove personal-authority phrasing and redundant words, and mark the worker schema normative.

### [N2] [`egm-comprehension`, `egm-codebase-details`] - Severity: Nit
* **Affected Scope:** [Lines 24–284 and 319](./rfc-oracle-retirement.md#L284-L319)
* **Discrepancy Description:** Minor mismatches: `McuVault8` vs. `policy McuVault`, `wave1/`–`wave4/` vs. `wave1/3/4`, `C11/C23` vs. `C23/C++23`, `Cargo.toml` `members` vs. `exclude` (`sn-verify`), omitted `crates/sn-bridge/src/{codegen.rs, pqc_mtu.rs, main.rs}`, missing request `id` in worker schema, and unexplained `brand/themes/shulni.toml` mention.
* **Rationale:** Minor factual polish.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Keeps terminology exact across sections.
* ***Proposed Edit:***
    * Location: Listed lines.
    * Change: Align names, distinguish `workspace.members` vs. `workspace.exclude`, list exact `sn-bridge` source files, add request `id`, and briefly justify `brand/themes/shulni.toml` as a protected-path invariant.

### [N3] [`egm-comprehension`] - Severity: Nit
* **Affected Scope:** [Lines 17–297](./rfc-oracle-retirement.md#L17-L71)
* **Discrepancy Description:** Delayed first-use definitions for `DDC`, `sn-island`, `DCE`, `O_NOFOLLOW`, `Backend Tier 1/2`, and `mcp`.
* **Rationale:** Moving definitions to first mention improves flow.
* ***AI Suggestion:*** PROPOSE FIX
* ***Justification:*** Folded cleanly into the M6 gloss pass.
* ***Proposed Edit:***
    * Location: First occurrence of each term.
    * Change: Expand each term on first mention.

---

## Cross-Stage Traceability Matrix

| Action Item | Stage 5 (`Zoom Out`) | Stage 6 (`Comprehension`) | Stage 7 (`Critic`) | Stage 8 (`Int. Zoom Out`) | Stage 9 (`Readiness`) | Affected Lines |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **B1** (`ADR-0010` / C23 vs. C++23+FTLC) | #1, TRIZ-1 | #4 | #1 | #1 | #1 | `L17, L26, L83-L99, L154-L157, L250-L264` |
| **B2** (`sn-base` deps, `entropy`, `REUSE`, `G17`) | #2 | — | #2 | #2 | #2 | `L16, L102-L112, L260-L284` |
| **B3** (`sn-verify` order & `xtask/verify.rs`) | #5, TRIZ-4 | #2 | — | #3, #5 | #4 | `L57, L114, L145-L148, L291-L304` |
| **B4** (`sn-island-sys` & `sn-island-boot`) | #2 | #3 | #4 | #3 | #8 | `L86, L97, L117, L157, L296-L299` |
| **B5** (DDC source hash, seed refresh, offline `cc`) | #3 | #1, #4 | #3, #19 | #7 | — | `L26, L71-L80, L121-L129, L321` |
| **B6** (3 failing/skipping Verification commands) | — | #9 | — | — | #3 | `L301-L304, L320-L326` |
| **B7** (7 omitted couplings, `G15`, 6 test gates) | #7 | — | #10 | — | #5, #10 | `L241-L319` |
| **B8** (`Risks & Mitigations`, `"Rejected by author"`) | — | — | #5, #6 | #8 | — | `L55, L180-L236` |
| **M1** (Reuse `mcp.rs`, drop batch ops, Zero-Decision) | #4, TRIZ-3 | #9 | — | #4 | #6 | `L131-L138, L289, L298-L304` |
| **M2** (Rollback category error & exit code `3`) | #6, #8, TRIZ-5 | #5 | #8 | #6 | #7 | `L18, L109-L114, L139-L143, L248` |
| **M3** (Pruned `stage0_min.c` vs. full `stage0.cc`) | #3, TRIZ-2 | — | #6 | #7 | — | `L121-L126, L229-L233` |
| **M4** (Phasing, anchors, `pkg.rs` `license`, tests) | #7 | — | #10, #15 | #8 | #6, #9 | `L149-L175, L255-L326` |
| **M5** (`3` vs `4` DDC, `sn-lsp`, `PqcEngine`, claims) | — | #6, #9 | #9, #13 | #9 | — | `L24, L35, L37, L71, L161-L179` |
| **M6** (Undefined acronyms & `Track` collision) | — | #7, #8 | — | #9 | — | `L13-L167, L255-L286` |
| **M7** (ASD-STE100 length/voice, `Status`, links) | — | — | #7, #11, #12, #14 | #9 | #11, #12 | `L5-L326` |
| **N1** (Markdown layout, tone, `(illustrative)`) | — | — | #16, #17, #18 | — | #12 | `L14-L173, L243, L289` |
| **N2** (Term/list/manifest minor mismatches) | — | #11 | — | — | #13 | `L24-L284, L319` |
| **N3** (Delayed first-use definitions) | — | #10 | — | — | — | `L17-L297` |

---

## Recommended Simplification Summary (Stage 8)

| Area | Current Draft | Simplified Architecture |
| :--- | :--- | :--- |
| **Backend and Toolchain** | Dual-lane `C23/C++23` + FTLC + MSVC `/std:clatest` + 4-CC DDC | Delegate to [design/c23-backend.md](./c23-backend.md) (`ADR-0010`: strict ISO C23, `clang-cl`, 2-CC DDC); keep FTLC out-of-band |
| **Stage 0 Seed** | Full `30–60k` LOC `stage0.cc`, binary hash, `cargo xtask` offline paradox | Pruned `bootstrap/stage0/stage0_min.c` (`~8–12k` LOC ISO C23), emitted-source hash, direct `cc` offline command |
| **Permanent Leaves** | Broken `sn-sys`/`sn-bridge` -> deleted `sn-base`; `sn-verify` moved into `sn-xtask`; inverted `sn-island-sys` | Self-contained `-fno-lto` `crates/sn-sys` (`crypto.rs` + `entropy.rs`), clean `crates/sn-bridge`, shrink-in-place `crates/sn-verify`, retire `sn-island*` via `sn-emit-wasm` |
| **IPC and Rollback** | New 10-op `worker --stdio` + duplicate CLI + `#![no_std]` env vars + exit code `3` collision | One-shot CLI for batch ops, 3-op LSP worker reusing `mcp.rs`/`transport.rs`, env vars on executables only, exit code `4` or `78` |
