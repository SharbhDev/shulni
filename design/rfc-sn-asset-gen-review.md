# Consolidated 5-Stage Goldfish Review Report: `design/rfc-sn-asset-gen.md`

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Resolved (reconciled to standalone `crates/sn-asset-gen` ISO `C11 ∩ C23` core)
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Asset-Gen RFC](./rfc-sn-asset-gen.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [C23 Backend Design](./c23-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Feature Freeze](../features/freeze.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Resolution Status (`2026-12-29`)

All action items (`A-01`–`A-27`) are resolved by redesigning [design/rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md) around standalone pure-Rust `std`-only `crates/sn-asset-gen` with `sn.assets.toml`, `raw_bytes`/`csv` `v1` scope, strict ISO `C11 ∩ C23` compatibility, and a Phase 1.5 empirical gate before any `StaticBlobIr`/C23 `#embed` extension inside post-`G8` `compiler/srx-sn/`.

### Second-Pass Re-Audit Delta (`2026-12-29`, Fixed In-Place)

* **Stage 5 (`egm-zoom-out`, `egm-inventive-catalyst`):** Confirmed all `5` prior architectural blockers (`A-01`, `A-02`, `A-03`, `A-14`, `A-20`) resolved. Fixed `R5-1` (replaced raw `openat` with safe pure-`std` `depot.rs:25–120` pattern honoring `unsafe_code = "forbid"`), `R5-2` (`host-os-slab` capped at `256 KiB` for `wasm.rs` headroom; noted `c11.rs` owns line wrapping), `R5-3` (aligned C11 `csv` struct byte calculation), `R5-4` (`requires ... else` `NoTrapCtx` guard + `Option<T>` note), `R5-5` (`crates/sn-xtask` drift-check test for `ISO_C_KEYWORDS`/`SECRET_DIAGNOSTIC_PREFIXES`), `R5-6` (`pkg-check --locked` pinning note + `rfc-ftlc-lessons.md` sync), `R5-7`–`R5-10` (exact citations, `REUSE.toml`, exit-code disambiguation, chunked-literal benchmark option).
* **Stage 6 (`egm-comprehension`):** `PASS WITH REVISIONS`, `0` Blockers. Fixed `R6-1` (explained `ISO_C_KEYWORDS` holds `109` combined C11/C23/C++23 words), `R6-2` (separated `max_file_bytes` from aligned `max_rodata_bytes`), `R6-3` (glossed `K-INV-12`, `host-os-slab`, `G0`, `G2`, `G17.3`, `Tier 0`, `FoundationBridge`, `SRX_ABI_VERSION`, `dossiers`, `PqcUnsafe`/`Mechanical`/`CapabilityChange`, `escape-split scrubbing`, `compiler/srx-sn/`), `R6-4`–`R6-5` (manifest-relative base, CSV quoting/delimiter rules, orphan `--check`, `gzip` vs `G10`).
* **Stage 7 (`egm-design`, `egm-structural`, `egm-style`):** `PASS WITH REVISIONS`, `0` Blockers. Fixed `R7-1` (`name <= 20`, unique `<PascalName>`, aligned `csv`, `= [ ... ]`), `R7-2` (`<manifest-path>` safe-open, macOS roots, `scan_name_for_crypto_token`, binary false-positive risk, all-in-memory-before-write), `R7-3` (verified `ISO_C_KEYWORDS` is `109` entries in `c11.rs:302–412`; fixed `,` wording, CSV literal rules, fail-closed `max_total_rodata_bytes`), `R7-4` (ASD-STE100 sentence splits, active voice, removed `"cleanly"`), `R7-5` (`defined(__STDC_VERSION__) &&`, `.sn` expansion risk, `O_CLOEXEC`, `backend_common.rs:449`).
* **Stage 9 (`egm-implementation-readiness`, `egm-codebase-details`, `egm-style`):** Fixed `R9-1` (documented `c11.rs`/`wasm.rs` current stack-array behavior + `<= 4,096 B` `mcu-static-vault` limit until `.rodata` lowering lands), `R9-2` (`requires ... else` syntax matching `NoTrapCtx`), `R9-3` (safe `depot.rs:25–120` pattern), `R9-4` (`[workspace]`, `version = "0.0.1"`, `publish = false`, `[lints]`), `R9-5` (verified `ISO_C_KEYWORDS` count = `109` via `sed`/`grep -c`), `R9-6` (`design/README.md` status sync), `R9-7` (Windows CI, `SRX_SN_BIN`, `node`, separate Phase 1.5 fixture), `R9-8` (zero-dep TOML/CSV/diagnostic/`emit.rs` specs), `R9-9`–`R9-12` (exact line citations, `specs/sn.md` `§6.1`, receipt path, STE100 polish).

---

## Executive Verdict

* **Initial Pass Verdict (Superseded by `2026-12-29` Resolution & Re-Audit):** **FAIL — Revise Architecture and Remediate Blockers Before Implementation.**
* **Semantic Split Reviewed:** `FeatureRange: 1..264`, `DetailedRange: 265..355` in the initial draft of [design/rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md).
* **Author Constraint Kept:** Asset lowering stays strictly inside ISO `C11 ∩ C23` with zero C++23-only syntax and zero compiler plugins.
* **Consolidated Deduplicated Counts:** `11` Blockers (`A-01` to `A-11`), `10` Majors (`A-12` to `A-21`), `6` Nits (`A-22` to `A-27`).

| Stage | Reviewers | Raw Findings | Initial Verdict |
| :--- | :--- | :--- | :--- |
| **Stage 5 (Initial Zoom Out)** | `egm-zoom-out`, `egm-inventive-catalyst` | `1` Blocker, `6` Major, `2` Nit | Revise: `ADR-0009` layer conflict and `#embed` duplication |
| **Stage 6 (Comprehension)** | `egm-comprehension` | `1` Blocker, `9` Major, `3` Nit | Fail: missing input contracts and undefined terms |
| **Stage 7 (Critic Review)** | `egm-design`, `egm-structural`, `egm-style` | `6` Blocker, `10` Major, `5` Nit | Fail: stub, `N == 0`, `#embed`, symlink, and risks gaps |
| **Stage 8 (Intermediate Zoom Out)** | `egm-zoom-out` | `2` Blocker, `6` Major, `2` Nit | Revise: reset to minimal standalone `crates/sn-asset-gen` |
| **Stage 9 (Implementation Readiness)** | `egm-implementation-readiness`, `egm-codebase-details`, `egm-style` | `9` Blocker, `7` Major, `4` Nit | Blocked: real API, `bundle.rs`, `wasm.rs`, and flag mismatches |

---

## Stage 6 Naive-Reader Paraphrase (Initial Draft, Verbatim)

### What this proposes

This RFC proposes `srx-sn asset-gen`, a post-`v0.4.0` command (deferred until `G8` / `SN-DEF-008` and `SN-DEF-007` close) that lowers package-declared static assets from `sn.toml` (`[[static_assets]]`) into canonical `.sn` modules before compilation. Running `srx-sn asset-gen` validates paths and secret-hygiene rules, pins `SHA-256` digests in additive `[[asset]]` blocks inside `sn.lock` (`schema_version = 1`), and emits `.sn` `const` tables, `@no_trap` `! {}` lookup/DFA functions, or small descriptor stubs backed by a new `ModuleIr.static_blobs` (`StaticBlobIr`) table. Staged delivery puts `raw_bytes`, `csv`, and `dfa` in `v1` and reserves `json`, `toml`, and `sql_schema` for `v1.1`. During offline checks, `srx-sn pkg-check` verifies `src_sha256` and `out_sha256` without re-parsing assets. For `raw_bytes` assets meeting `embed_threshold_bytes` (default `4096`), `Backend Tier 1` emits strict ISO `C11 ∩ C23` code using probed C23 `#embed` with a deterministic C11 byte-array fallback, and `Backend Tier 2` (`wasm32`/`WASI 0.3`) emits matching linear-memory `.rodata` data segments.

### How the existing system works, per this document

Shulni (`sn` / `.sn`) is a pure-Rust compiler and package toolchain (`srx-sn`, `sn-reg`, `sn-lsp`, `sn-base`, `sn-xtask`) that forbids procedural macros and compiler plugins (`SN-AF-004`), ambient compile-time filesystem I/O (`SN-P03` / `SN-AF-010`), and runtime heap parsing for constrained targets such as `RP2350` (`McuStaticVault`, `<= 256 KiB` SRAM, `G5`). Packages use `sn.toml` manifests and air-gapped, `SHA-256`-pinned `sn.lock` (`schema_version = 1`) lockfiles parsed independently by `crates/srx-sn/src/pkg.rs`, `crates/sn-reg/src/pkg_local.rs`, and `crates/sn-lsp/src/manifest_local.rs`. Currently, large static payloads must be hand-written as `.sn` byte-array literals, which inflates lexer/parser input past the `Tier 0` `srx-sn check` latency budget (`G1`, `p99 <= 100 ms`), drifts from source schemas, and prevents C23 `#embed` loading on `GCC 15+` and `Clang 19+`. The grammar (`LLGUIDANCE_EBNF` in `crates/srx-sn/src/guide.rs`), `stdlib-index` (`<= 2,000` tokens, `G15`), single-TU `Backend Tier 1` C emitter (`crates/srx-sn/src/c11.rs`), `Backend Tier 2` `wasm32` emitter (`crates/srx-sn/src/wasm.rs`), and repository frozen counts (`18 + 7` gates, `6` toolchains, `30` `G2` tasks, `24` dossiers, `SRX_ABI_VERSION 1u`) are already established and must remain unchanged.

---

## Consolidated Action Items (Deduplicated by Severity)

### Blockers (`A-01` to `A-11`)

* **`A-01` — Resolve `ADR-0009` target-layer contradiction (`Stages 5, 8`):** Retargeted `v1` to standalone pure-Rust `crates/sn-asset-gen` leaving `crates/srx-sn/` and `bootstrap/stage0/stage0_min.c` untouched.
* **`A-02` — Restore `>= 2%` `#embed` gate and Track 4 kill criteria (`Stages 5, 7, 8`):** Deferred `StaticBlobIr`, `#embed`, and `--embed-dir` to Phase 2A behind Phase 1.5 benchmarks and Track 4 kill criteria.
* **`A-03` — Align with accepted `ADR-0011` (`109` keywords, `C++23` fallback) (`Stages 5, 7, 8, 9`):** Kept strict ISO `C11 ∩ C23` output and rejected all `109` combined `ISO_C_KEYWORDS` entries (`c11.rs:302–412`).
* **`A-04` — Specify valid `.sn` stub syntax and fail-closed standalone checks (`Stages 5, 7`):** Eliminated non-standalone stubs in `v1` by emitting plain `.sn` with `requires ... else` `NoTrapCtx` guards.
* **`A-05` — Fix illegal zero-length `raw_bytes` ISO `C11 ∩ C23` arrays (`Stages 5, 6, 7, 9`):** Rejected `byte_len == 0` with `ASSET_INVALID_SPEC`.
* **`A-06` — Fix `--embed-dir` scope, TOCTOU, shadowing, and `GCC 14` flag crash (`Stages 5, 6, 7, 9`):** Deferred `--embed-dir` to Phase 2A with narrow staging and compiler version probing (`GCC 15+`, `Clang 19+`, `clang-cl`).
* **`A-07` — Close intermediate-directory symlinks, Windows reparse points, and FIFO reads (`Stages 6, 7`):** Applied safe pure-`std` `depot.rs:25–120` ancestor checks, `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC`, Windows checks, `S_ISREG`, `(dev, ino)`, and capped reads.
* **`A-08` — Pin `schema` and fix `sn-reg/src/bundle.rs` packing and UTF-8 limits (`Stages 5, 6, 7, 9`):** Dropped sidecar `schema` and `sn.lock` coupling in `v1`; used inline typed `csv` headers and `sn.assets.toml` + `--check`.
* **`A-09` — Fix `sn-lsp`, `pkg.rs`, `MSVC`, and `SUBCOMMANDS` count mismatches (`Stages 5, 8, 9`):** Kept `sn-lsp`, `pkg.rs`, `sn-reg`, and `SUBCOMMANDS` (`24`) untouched in `v1`.
* **`A-10` — Carry verified bytes in `StaticBlobIr` and fix `wasm.rs` `512 KiB` overflow (`Stages 5, 6, 9`):** Capped `host-os-slab` at `262,144 B` (`256 KiB` headroom in `wasm.rs`); Phase 2A carries verified bytes in IR.
* **`A-11` — Close zero-decision format gaps and add `## Risks and Mitigations` (`Stages 5, 6, 7, 8, 9`):** Specified `raw_bytes`, `csv`, `--check`, TOML subset, diagnostics, and added `## Risks and Mitigations`.

### Majors (`A-12` to `A-21`)

* **`A-12` — Deduplicate C11 fallback array and wrap lines (`Stages 5, 6, 7, 9`):** Deferred `#embed` to single-guard Phase 2A; wrapped `.sn` at `16` bytes/line and noted `c11.rs` owns C11 wrapping.
* **`A-13` — Fix wrong or private helper references (`Stages 5, 9`):** Cited exact lines (`backend_common.rs:177,228,449`, `depot.rs:25,959`, `bundle.rs:59,90`, `c11.rs:153,302,463,489`).
* **`A-14` — Fix `v1` vs. `v1.1` contradictions and drop `Reserved*` enums (`Stages 5, 6, 7, 8`):** Limited `v1` to `raw_bytes` and `csv` with zero `Reserved*` variants.
* **`A-15` — Add lock cross-field checks, symbol qualification, and `G1` aggregate caps (`Stage 7`):** Capped `name <= 20`, checked `<PascalName>` collisions, forbade `src == out` / duplicates, and capped cumulative `.rodata`.
* **`A-16` — Tighten `K-INV-12` scope and precise `SN-INV-01` checks (`Stages 6, 7`):** Scanned manifest + inputs with escape-split scrubbing, documented binary limits/false positives, and added `scan_name_for_crypto_token`.
* **`A-17` — Add omitted files, `FixKind::PqcUnsafe`, and `specs/sn.md` §6 (`Stage 9`):** Added `PqcUnsafe` codes, `REUSE.toml`, `sn-xtask` drift test, and `specs/sn.md` `§6.1`.
* **`A-18` — Fix Verification Plan excluded crates, `G1` command, and phasing (`Stage 9`):** Split into Phases 1–4 with checkpoints, excluded-crate tests, Windows CI, `SRX_SN_BIN`, and separate Phase 1.5 receipt.
* **`A-19` — Fix `Alternatives Rule` attributions (`Stage 7`):** Replaced bare author attributions with technical trade-offs.
* **`A-20` — Evaluate minimal `sn.assets.toml` design and define terms inline (`Stages 6, 8`):** Adopted minimal `crates/sn-asset-gen` design and glossed project terms inline.
* **`A-21` — Fix ASD-STE100 Issue 9 sentence-length violations (`Stages 7, 9`):** Split over-limit sentences across the document.

### Nits (`A-22` to `A-27`)

* **`A-22` — Trim premature weeds, note `schema_version = 1` skew UX, and fix `design/README.md` (`Stages 5, 8, 9`):** Removed premature compiler weeds and synced `design/README.md`.
* **`A-23` — Preserve `CompileOpts` `Copy` and add `MAX_STATIC_ASSETS` / exit codes (`Stage 9`):** Added `MAX_STATIC_ASSETS = 64` and exit codes `0`/`1`/`2`/`3`.
* **`A-24` — Fix voice, tense, wording, and `Stage` column collision (`Stages 7, 8`):** Renamed `Stage` to `Release`, converted passive/future clauses, and removed `"cleanly"`.
* **`A-25` — Fix Mermaid edges, `#embed` summary, and `References` links (`Stages 6, 7`):** Updated Mermaid edges, added `defined(__STDC_VERSION__) &&`, and completed `References`.
* **`A-26` — Restore `Open Questions` text and clarify naming / `Draft` status (`Stages 6, 7`):** Restored Q1–Q3 questions, clarified `sn-asset-gen` naming, and set `Status: Proposed`.
* **`A-27` — Gloss internal helpers and tighten minor details (`Stage 6`):** Fixed `CUJ 3`, `CUJ 4`, `csv` alignment, rollback, and verification commands.

---

## Traceability Matrix

| Action ID | Severity | Raw Stage Findings Mapped |
| :--- | :--- | :--- |
| `A-01` | Blocker | `S5-1`, `S8-1` |
| `A-02` | Blocker | `S5-2`, `S7-9`, `S8-2`, `S8-7` |
| `A-03` | Blocker | `S5-5`, `S7-7`, `S8-6`, `S9-9` |
| `A-04` | Blocker | `S5-4`, `S7-1` |
| `A-05` | Blocker | `S5-8`, `S6-10`, `S7-2`, `S9-7` |
| `A-06` | Blocker | `S5-4`, `S6-3`, `S6-5`, `S7-3`, `S9-1` |
| `A-07` | Blocker | `S6-8`, `S7-4` |
| `A-08` | Blocker | `S5-7`, `S6-1`, `S6-4`, `S7-5`, `S9-2` |
| `A-09` | Blocker | `S5-3`, `S8-3`, `S9-3`, `S9-5`, `S9-8` |
| `A-10` | Blocker | `S5-6`, `S6-3`, `S9-6` |
| `A-11` | Blocker | `S5-8`, `S6-1`, `S6-7`, `S6-9`, `S7-6`, `S7-15`, `S8-4`, `S9-7` |
| `A-12` | Major | `S5-2`, `S6-10`, `S7-8`, `S9-13` |
| `A-13` | Major | `S5-3`, `S9-4` |
| `A-14` | Major | `S5-7`, `S6-2`, `S7-13`, `S8-4` |
| `A-15` | Major | `S7-10`, `S7-12` |
| `A-16` | Major | `S6-9`, `S7-11` |
| `A-17` | Major | `S9-10`, `S9-12`, `S9-15`, `S9-16` |
| `A-18` | Major | `S9-11`, `S9-14` |
| `A-19` | Major | `S7-14` |
| `A-20` | Major | `S6-6`, `S8-5`, `S8-8` |
| `A-21` | Major | `S7-16`, `S9-18` |
| `A-22` | Nit | `S5-9`, `S8-9`, `S9-17` |
| `A-23` | Nit | `S9-19`, `S9-20` |
| `A-24` | Nit | `S7-17`, `S7-18`, `S8-10` |
| `A-25` | Nit | `S6-13`, `S7-19`, `S7-20` |
| `A-26` | Nit | `S6-12`, `S7-21` |
| `A-27` | Nit | `S6-11`, `S6-13` |
