# Manifest-Pinned Static Asset Pre-Lowering (`sn-asset-gen`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Draft
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [C23 Backend Design](./c23-backend.md) | [ADR-0010 (Superseded)](../adr/0010-c23-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Architecture](./shulni.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Overview

This document specifies `srx-sn asset-gen`, a post-`v0.4.0` manifest-pinned static asset pre-lowering command for **Shulni (`sn` / `.sn`)**. It implements Track 4 (`Contradiction C2`) from [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) and starts only after `G8` (`SN-DEF-008`) and `SN-DEF-007` close.

Packages declare static asset inputs in `sn.toml` under `[[static_assets]]`. An explicit `srx-sn asset-gen` run validates each input, pins `SHA-256` digests in `sn.lock`, and writes canonical plain-text `.sn` modules containing `const` tables, `@no_trap` `! {}` DFAs, and typed `FoundationBridge` SQL schema descriptors, plus optional raw read-only byte blobs.

Backend lowering stays strictly inside **ISO `C11 ∩ C23`**. `Backend Tier 1` emits probed ISO C23 `#embed` (`#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)`) with a deterministic ISO C11 byte-array fallback. `Backend Tier 2` (`wasm32`/`WASI 0.3`) emits matching static data segments for `G10` parity. This design excludes C++23-only constructs, C++ `constexpr` parsers, and compiler plugins.

## The Problem

Systems and embedded Shulni packages need validated static data tables without runtime heap allocation (`! {Alloc}`). Common inputs include configuration schemas, protocol lookup tables, compiled regular-expression DFAs, SQL query descriptors, and binary read-only blobs. On `RP2350` (`McuStaticVault`, `256 KiB` SRAM, `G5`), runtime parsing wastes RAM, flash, and boot time.

Fused native compiler plugins (such as FTLC plugins with `__load("file")` and backtick literals) break four permanent Shulni invariants:

* `SN-AF-004`: Shulni forbids procedural macros and user compiler plugins.
* `SN-P03` / `SN-AF-010`: Shulni forbids ambient filesystem I/O during compilation.
* `SN-P04` / `ADR-0006`: Shulni requires air-gapped, `SHA-256`-pinned `sn.lock` determinism.
* `SN-P12` / `G2` / `G15`: Shulni requires `1:1` `LLGUIDANCE_EBNF` grammar parity and `<= 2,000` tokens in `stdlib-index`.

Hand-written large `.sn` byte-array literals cause a separate failure mode. They inflate lexer and parser input size, threaten the `Tier 0` `srx-sn check` budget (`G1`, `p99 <= 100 ms`), drift from source schemas, and prevent `GCC 15+` and `Clang 19+` from loading `.rodata` blobs via ISO C23 `#embed`.

## Goals

1. Keep `LLGUIDANCE_EBNF`, `.sn` grammar, and `stdlib-index` (`<= 2,000` tokens, `G15`) unchanged, with zero compiler plugins and zero ambient compile-time I/O (`SN-AF-004`, `SN-P03`).
2. Ship a closed, deterministic pure-Rust `srx-sn asset-gen` command supporting bounded built-in kinds (`raw_bytes`, `json`, `toml`, `csv`, `dfa`, `sql_schema`) with explicit `max_rodata_bytes` caps and `O_NOFOLLOW | O_NONBLOCK` path containment.
3. Verify `sn.lock` `SHA-256` digests only during `srx-sn pkg-check` without re-parsing assets, keeping `Tier 0` `srx-sn check` within `100 ms` (`G1`).
4. Keep `Backend Tier 1` output strictly inside **ISO `C11 ∩ C23`**: emit probed C23 `#embed` for static byte blobs `>= 4,096 B` with a byte-identical ISO C11 array fallback and matching `wasm32` (`G10`) data segments.
5. Reject secret leaks (`K-INV-12` `SECRET_DIAGNOSTIC_PREFIXES` scan on every asset input) and forbid `Secret<T>` references in generated assets (`SN-INV-01`).
6. Keep `srx-sn/src/pkg.rs`, `sn-reg/src/pkg_local.rs`, and `sn-lsp/src/manifest_local.rs` backward-compatible with existing `sn.toml` and `sn.lock` files.
7. Add zero cost to packages without `[[static_assets]]` and preserve frozen counts (`18 + 7` gates, `6` toolchains, `30` `G2` tasks, `24` dossiers, `SRX_ABI_VERSION 1u`).

## Non-Goals

* User-supplied compiler plugins, procedural macros, custom backtick syntax, or `__load` intrinsics (`SN-AF-004`).
* C++23-only asset lowering, C++ `constexpr` metaprogramming, or FTLC toolchain integration.
* Pre-`v0.4.0` implementation before `G8` (`SN-DEF-008`) and `SN-DEF-007` close.
* Runtime JSON, TOML, CSV, or regex parsers inside `sn-base`, or network-fetched remote assets (`ADR-0006`).
* Embedding cryptographic keys, PQC key material, or `Secret<T>` values (`SN-INV-01`, `G17.3`).

## Open Questions

None. All three architectural questions are resolved and recorded in [Technical Plan (Architecture)](#technical-plan-architecture):

* **Question 1 (Resolved):** Manifest-backed `StaticBlobIr` table on `ModuleIr` with a small `.sn` descriptor stub and raw checked-in asset file.
* **Question 2 (Resolved):** Additive `[[asset]]` blocks inside `sn.lock` `schema_version = 1`, synchronized across `srx-sn`, `sn-reg`, and `sn-lsp`.
* **Question 3 (Resolved):** Staged delivery with `v1` core (`raw_bytes`, `csv`, `dfa`) first, followed by `v1.1` (`json`, `toml`, `sql_schema`).

## Critical User Journeys (CUJs)

### CUJ 1: Deterministic Static Table Generation and Air-Gapped Lock Verification

* **Given**: A package declares a `csv` or `json` asset in `sn.toml` under `[[static_assets]]` with an explicit `max_rodata_bytes` limit.
* **When**: The author runs `srx-sn asset-gen`, commits the generated `.sn` file and updated `sn.lock`, and later modifies the source asset without re-running `srx-sn asset-gen`.
* **Then**: The first `srx-sn pkg-check` succeeds offline in `<= 100 ms` (`G1`). After the edit, `srx-sn pkg-check` fails closed with `fix_kind: Mechanical` reporting the `SHA-256` mismatch.

### CUJ 2: Zero-Heap `@no_trap` `! {}` DFA Matching on `RP2350`

* **Given**: A package targeting `McuStaticVault` (`RP2350`) declares a `dfa` asset compiled from a bounded pattern specification.
* **When**: The author runs `srx-sn asset-gen`, checks the package with `--profile mcu-static-vault`, and builds the `Backend Tier 1` C output.
* **Then**: The generated transition table uses pure `const` storage, emits zero `! {Alloc}` effects, passes `@no_trap` linting, and stays inside `max_rodata_bytes` and `G5` (`<= 256 KiB` SRAM).

### CUJ 3: Large Binary Asset Parity Across C23 `#embed`, C11 Fallback, and `wasm32`

* **Given**: A package declares a `raw_bytes` asset of `>= 4,096 B` (`non-crypto`).
* **When**: CI builds `Backend Tier 1` with `GCC 15+` or `Clang 19+` (`-std=c23`), builds `Backend Tier 1` with `MSVC` or `GCC 14` (`-std=c11` fallback), and builds `Backend Tier 2` (`wasm32`/`WASI 0.3`).
* **Then**: All three binaries produce byte-identical output checksums (`G10`), with `#embed` active only under `__STDC_VERSION__ >= 202311L && defined(__has_embed)`.

### CUJ 4: Fail-Closed Secret and Path Traversal Rejection

* **Given**: An asset entry points to a symlink, uses `..` traversal, contains a `SECRET_DIAGNOSTIC_PREFIXES` token (`K-INV-12`), or references `Secret<T>`.
* **When**: The author runs `srx-sn asset-gen` or `srx-sn pkg-check`.
* **Then**: The command rejects the asset before writing output files, sanitizes diagnostics to prevent leaking matched secret text, and exits non-zero.

## Technical Plan (Architecture)

### 1. End-to-End Pre-Lowering and Verification Flow

Asset lowering runs as an explicit offline step (`srx-sn asset-gen`). Compilation (`srx-sn check` and `srx-sn pkg-check`) never parses source assets or invokes plugins.

```mermaid
flowchart LR
    TOML["sn.toml ([[static_assets]])"] --> GEN["srx-sn asset-gen (O_NOFOLLOW + K-INV-12)"]
    GEN --> OUT["src/gen/*.sn + raw blob"]
    GEN --> LOCK["sn.lock ([[asset]], schema_version = 1)"]
    OUT --> CHK["srx-sn pkg-check (SHA-256 verify, G1 <= 100 ms)"]
    LOCK --> CHK
    CHK --> IR["ModuleIr.static_blobs (StaticBlobIr)"]
    IR --> T1["Backend Tier 1 (ISO C23 #embed / C11 fallback)"]
    IR --> T2["Backend Tier 2 (wasm32 data segment)"]
```

### 2. Manifest (`sn.toml`) and Lockfile (`sn.lock`) Schemas

Packages declare static assets in `sn.toml` using additive `[[static_assets]]` tables:

```toml
[[static_assets]]
name = "boot_lut"
kind = "raw_bytes"
src = "assets/boot_lut.bin"
out = "src/gen/boot_lut.sn"
max_rodata_bytes = 32768
embed_threshold_bytes = 4096
# schema = "assets/table_schema.toml" # optional for structured kinds
```

* `name`: unique snake_case identifier matching `[a-z][a-z0-9_]*`. It cannot match ISO C11/C23 keywords.
* `kind`: `raw_bytes`, `csv`, or `dfa` in `v1`; `json`, `toml`, and `sql_schema` are reserved for `v1.1`.
* `src` and `out`: safe package-relative paths passing `is_safe_rel_path`.
* `max_rodata_bytes`: required unsigned integer ceiling (`<= 65,536` default on `McuStaticVault`, `<= 1,048,576` on `HostOsSlab`).
* `embed_threshold_bytes`: optional unsigned integer defaulting to `4096`.

`sn.lock` retains `schema_version = 1` and adds optional `[[asset]]` blocks sorted by `name`:

```toml
[[asset]]
name = "boot_lut"
kind = "raw_bytes"
src_path = "assets/boot_lut.bin"
src_sha256 = "<64-hex>"
out_path = "src/gen/boot_lut.sn"
out_sha256 = "<64-hex>"
rodata_bytes = 8192
```

Packages without `[[static_assets]]` emit byte-identical `sn.lock` files. All three independent parsers (`crates/srx-sn/src/pkg.rs`, `crates/sn-reg/src/pkg_local.rs`, and `crates/sn-lsp/src/manifest_local.rs`) accept optional `[[asset]]` blocks together and fail closed on unknown keys, duplicate `name` values, or invalid `SHA-256` strings. `crates/sn-reg/src/bundle.rs` includes declared `src` files for `raw_bytes` assets inside deterministic package bundles and verifies both `src_sha256` and `out_sha256` on unpack.

### 3. Manifest-Backed `StaticBlobIr` and `.sn` Stubs

`ModuleIr` gains one additive field:

```rust
pub struct StaticBlobIr {
    pub symbol: String,
    pub fn_name: String,
    pub len_const: String,
    pub rel_path: String,
    pub sha256: String,
    pub byte_len: u32,
    pub max_rodata_bytes: u32,
}
```

* `pkg.rs` verifies `src_sha256` and `out_sha256` against `sn.lock`, then populates `ModuleIr.static_blobs`.
* For `raw_bytes` assets with `byte_len >= embed_threshold_bytes`, `srx-sn asset-gen` writes a compact `.sn` stub:
  * `pub const <NAME>_LEN: U32 = <byte_len>`
  * `@no_trap pub fn <name>_byte(idx: U32) -> U8 ! {}`
* The stub uses existing `.sn` syntax only, so `LLGUIDANCE_EBNF`, parser rules, and `stdlib-index` (`G15`) stay unchanged.
* `srx-sn check` lexes only the small stub, keeping `Tier 0` checks within `100 ms` (`G1`) regardless of blob size.
* For `raw_bytes` below `embed_threshold_bytes`, `csv`, and `dfa`, `srx-sn asset-gen` emits canonical formatted `.sn` `const` tables and `@no_trap` `! {}` lookup functions directly.

### 4. Strict ISO `C11 ∩ C23` Lowering and `wasm32` Parity

`Backend Tier 1` stays strictly inside **ISO `C11 ∩ C23`**. It emits zero C++23-only syntax for static assets.

* For each `StaticBlobIr` entry, `crates/srx-sn/src/c11.rs` emits:
  ```c
  static const uint8_t sn_blob_<symbol>[<N>] = {
  #if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)
  #if __has_embed("<rel_path>") == __STDC_EMBED_FOUND__
  #embed "<rel_path>"
  #else
      /* deterministic ISO C11 byte-array initializer */
  #endif
  #else
      /* deterministic ISO C11 byte-array initializer */
  #endif
  };
  SRX_STATIC_ASSERT(sizeof(sn_blob_<symbol>) == <N>u, "static blob size");
  ```
* `c11.rs` lowers `<name>_byte(idx)` to a bounds-checked read that returns `0u` when `idx >= <N>u`, matching `@no_trap` semantics.
* `cc_driver.rs` appends `--embed-dir=<pkg_root>` only when `c_std == CStd::C23` (`GCC 15+` or `Clang 19+`), after validating `<pkg_root>` with `validate_cc_path`.
* `crates/srx-sn/src/wasm.rs` reads the exact same verified bytes into linear-memory `.rodata` data segments and lowers `<name>_byte(idx)` to bounds-checked `i32.load8_u`. This yields byte-identical `G10` parity across C23 `#embed`, C11 fallback, and `wasm32`.

### 5. Staged Built-In Kinds (`v1` Core and `v1.1` Reserved)

All `v1` lowerers live in pure stable Rust with zero new external dependencies:

| Kind | Stage | Constraints and Output |
| :--- | :--- | :--- |
| `raw_bytes` | `v1` | Copies zero bytes into `.sn` when `byte_len >= embed_threshold_bytes`. Enforces `max_rodata_bytes`. Emits `StaticBlobIr` stub plus byte accessor. |
| `csv` | `v1` | RFC-4180 subset with explicit typed header schema (`U32`, `I64`, `Bool`, fixed `[U8; K]`). Emits `pub struct`, `pub const` arrays, and `@no_trap` `! {}` lookup functions. |
| `dfa` | `v1` | Bounded Thompson/subset DFA compiler (max `256` states, ASCII byte classes, zero backtracking, zero `! {Alloc}`). Emits flat `const` tables and `@no_trap` `pub fn <name>_matches(...) -> Bool ! {}`. |
| `json` | `v1.1` | Reserved in manifest parsing. Rejected in `v1` with `DIAG_ASSET_UNSUPPORTED_KIND` (`fix_kind: CapabilityChange`). |
| `toml` | `v1.1` | Reserved in manifest parsing. Rejected in `v1` with `DIAG_ASSET_UNSUPPORTED_KIND` (`fix_kind: CapabilityChange`). |
| `sql_schema` | `v1.1` | Reserved in manifest parsing. Will emit typed `FoundationBridge` query descriptors with zero runtime SQL string concatenation. |

### 6. Security, Secret Hygiene, and Determinism Controls

* **Path containment:** Reject empty paths, absolute paths, `..` traversal, Windows reserved names, control/bidi characters, and symlinks via `is_safe_rel_path`, lexical root checks, and `O_NOFOLLOW | O_NONBLOCK` opens.
* **Secret scanning (`K-INV-12`):** Scan every source asset file (including invisible and escape-split scrubbing) against `SECRET_DIAGNOSTIC_PREFIXES` before lowering. Sanitize all error messages so matched secret text never prints.
* **Secrecy boundary (`SN-INV-01`):** Forbid `Secret<T>` fields, `@crypto_leaf` references, and PQC key blobs inside `[[static_assets]]`.
* **Atomic deterministic writes:** Write generated `.sn` files through `frontend::format_module` and `write_atomic_nofollow`. Sort `[[asset]]` entries lexicographically by `name`.
* **Offline verification:** `srx-sn pkg-check` checks `src_sha256` and `out_sha256` against `sn.lock` without re-running lowerers. Any mismatch fails closed with `fix_kind: Mechanical`.

## Alternatives Considered

### Alternative A: Fused Native Compiler Plugins (`__load("file")` and Backtick DSL Literals)

* **Pros:** Allows arbitrary compile-time parsing, type generation, and custom syntax literals inside one compiler binary.
* **Cons:** Violates `SN-AF-004` (no procedural macros or plugins), `SN-P03` (ambient compile-time filesystem I/O), `SN-P04` (air-gapped `SHA-256` determinism), and `SN-P12` (`1:1` `LLGUIDANCE_EBNF` parity and `G15` `<= 2,000` token `stdlib-index`).
* **Reason for Rejection:** Breaks four permanent Shulni invariants ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) Blocker 4).

### Alternative B: Inline `[U8; N]` Byte Arrays Inside Generated `.sn` Files

* **Pros:** Avoids adding `ModuleIr.static_blobs` and keeps `srx-sn check`, `sn-verify`, and `wasm.rs` on existing AST paths.
* **Cons:** Expands binary payloads `16–64x` in text form, pushes `frontend::lex` and parser latency past the `100 ms` `G1` budget, and produces noisy git diffs.
* **Reason for Rejection:** Rejected by author in Open Question 1: manifest-backed `StaticBlobIr` keeps `.sn` stubs small and feeds both C23 `#embed` and `wasm32` from one verified source.

### Alternative C: Separate Sidecar C/WASM Blob Artifacts Linked via `extern fn`

* **Pros:** Leaves `ModuleIr` and `crates/srx-sn/src/c11.rs` untouched.
* **Cons:** Breaks Shulni's single-TU `emit-c11` model, complicates `G10` `wasm32` differential parity, and requires external C linkage even for pure `.sn` packages.
* **Reason for Rejection:** Rejected by author in Open Question 1: breaks single-TU emission and `G10` parity simplicity.

### Alternative D: Conditional `sn.lock` `schema_version = 2` or Separate `sn.assets.lock` Sidecar

* **Pros:** `schema_version = 2` signals binary skew with an explicit version error; a sibling `sn.assets.lock` avoids touching `sn-reg` or `sn-lsp`.
* **Cons:** `schema_version = 2` forces permanent dual-version parsing across `srx-sn`, `sn-reg`, and `sn-lsp`. A sibling `sn.assets.lock` creates split-brain state where `sn.lock` passes while asset pins drift or miss bundle packing.
* **Reason for Rejection:** Rejected by author in Open Question 2: additive `[[asset]]` blocks inside `schema_version = 1` keep asset-free packages byte-identical while still failing closed on older unmodified parsers.

### Alternative E: Ship All Six Asset Kinds in `v1` or `raw_bytes` Only

* **Pros:** Shipping all six kinds delivers full Track 4 scope immediately. Shipping `raw_bytes` only minimizes initial code size.
* **Cons:** All six kinds expand initial pure-Rust parser surface (`json`, `toml`, `sql_schema` DDL) before validating `StaticBlobIr` and C23 `#embed` end to end. `raw_bytes` only leaves typed static tables and `@no_trap` DFAs unproven.
* **Reason for Rejection:** Rejected by author in Open Question 3: staging `v1` (`raw_bytes`, `csv`, `dfa`) validates the full pipeline cleanly before adding `v1.1` (`json`, `toml`, `sql_schema`).

### Alternative F: Runtime Parsers in `sn-base` or C++23 `constexpr` Asset Lowering

* **Pros:** Avoids pre-lowering build steps for dynamic inputs.
* **Cons:** Runtime parsers violate `G5` (`RP2350` zero-heap `256 KiB` SRAM) and move schema errors to runtime. C++23 `constexpr` parsers drop pure C11/C23 `abi/*.h` and MCU C toolchain compatibility.
* **Reason for Rejection:** Conflicts with `G5`, strict ISO `C11 ∩ C23` scope, and the static-validation goals of this RFC.

---

## Non-Functional Requirements

* **Security & Secrecy (`SN-INV-01`, `K-INV-12`, `ADR-0006`):** Every asset open uses `is_safe_rel_path` and `O_NOFOLLOW | O_NONBLOCK`. `K-INV-12` scanning runs before parsing or codegen and scrubs diagnostics. `Secret<T>` and `@crypto_leaf` remain forbidden (`G17.3`).
* **Performance (`G1`, `G5`, `G10`):** `srx-sn pkg-check` hashes declared files only (`G1`, `<= 100 ms`). `McuStaticVault` caps `max_rodata_bytes` at `<= 65,536` default and keeps `G5` SRAM `<= 256 KiB`. Probed ISO C23 `#embed` eliminates large text byte-array parsing on `GCC 15+` and `Clang 19+`.
* **Backward Compatibility & Rollback:** Packages without `[[static_assets]]` see zero `sn.lock`, IR, or codegen changes. Revert by removing `[[static_assets]]` entries and generated `src/gen/*.sn` files; `SRX_ABI_VERSION` stays `1u`.

## Additional Resources

* [FTLC Architectural Lessons Brief](./rfc-ftlc-lessons.md) — Source evaluation of Track 4 (`Contradiction C2`).
* [C23 Backend Design](./c23-backend.md) — Phase 1 probed ISO C23 `#embed` specification.
* [Oracle Retirement Design](./rfc-oracle-retirement.md) — `ADR-0009` authority and `sn-sys`/`sn-bridge` leaf boundaries.

## Future Improvements

* **`v1.1` structured kinds:** Implement pure-Rust `json`, `toml`, and `sql_schema` (`FoundationBridge` query descriptors) using the reserved manifest names.
* **GCC `15` / Clang `19` cross-toolchain promotion:** Re-evaluate making C23 `#embed` baseline on bare-metal ARM/RISC-V once cross-compilers standardize in CI.
* **Incremental asset cache:** Skip regenerating unchanged `src/gen/*.sn` files inside `srx-sn asset-gen` when `src_sha256` and `out_sha256` already match `sn.lock`.

## Detailed Implementation Plan

Implementation starts only after `v0.4.0` `G8` (`SN-DEF-008`) and `SN-DEF-007` close. All changes preserve frozen counts (`.srx/gates.yaml`: `18 + 7`, `.srx/c11-toolchains.yaml`: `6`, `bench/llm/tasks.yaml`: `30`, `dossiers/`: `24`, `SRX_ABI_VERSION 1u`) and add zero external Cargo dependencies.

### Target Files to Create/Modify

#### 1. `crates/srx-sn/src/asset_gen.rs` (Create)

* **Type / Scope:** Pure-Rust `std`-only module implementing `srx-sn asset-gen`.
* **Proposed Changes:** Define `StaticAssetKind { RawBytes, Csv, Dfa, ReservedJson, ReservedToml, ReservedSqlSchema }`, `StaticAssetSpec`, and `run_asset_gen(manifest_path: &Path, check_only: bool) -> Result<AssetGenReport, Vec<Diagnostic>>`. Reuse `is_safe_rel_path`, `O_NOFOLLOW | O_NONBLOCK` regular-file opens, `SECRET_DIAGNOSTIC_PREFIXES` (`K-INV-12`) scanning, `write_atomic_nofollow`, and `frontend::format_module`. Implement `raw_bytes` stub/inline emission, typed RFC-4180 `csv` table lowering, and bounded ASCII `dfa` compilation (`<= 256` states, zero `! {Alloc}`). Reject `json`, `toml`, and `sql_schema` with `DIAG_ASSET_UNSUPPORTED_KIND`.

#### 2. `crates/srx-sn/src/lib.rs` (Modify)

* **Type / Scope:** Crate root module registry.
* **Proposed Changes:** Export `pub mod asset_gen;` alongside `pkg`, `c11`, and `wasm`.

#### 3. `crates/srx-sn/src/catalog.rs` (Modify)

* **Type / Scope:** Closed diagnostic code catalog.
* **Proposed Changes:** Register `DIAG_ASSET_INVALID_SPEC`, `DIAG_ASSET_UNSUPPORTED_KIND`, `DIAG_ASSET_SECRET_LEAK`, `DIAG_ASSET_RODATA_CAP`, `DIAG_ASSET_STALE_LOCK`, and `DIAG_ASSET_PATH_UNSAFE` with pipe-safe descriptions and `fix_kind` classifications (`Mechanical` or `CapabilityChange`).

#### 4. `crates/srx-sn/src/main.rs` (Modify)

* **Type / Scope:** `srx-sn` CLI dispatcher.
* **Proposed Changes:** Add subcommand `srx-sn asset-gen <manifest-path> [--check]` matching existing argument-count, UTF-8, control/bidi, and stderr-sanitization guards.

#### 5. `crates/srx-sn/src/pkg.rs` (Modify)

* **Type / Scope:** Package manifest parser, lockfile writer/verifier, and module merger.
* **Proposed Changes:** Add `static_assets: Vec<StaticAssetSpec>` to `PackageManifest` and `assets: Vec<LockAssetEntry>` to `PackageLock` (staying `schema_version = 1`, omitting `[[asset]]` when empty for byte-identical existing locks). Parse `[[static_assets]]` and `[[asset]]` with duplicate-key, unknown-key, keyword-collision, `is_safe_rel_path`, and `max_rodata_bytes` validation. During `check_package_with_config`, verify `src_sha256` and `out_sha256` without re-parsing source assets, and populate `ModuleIr.static_blobs` for `raw_bytes` assets meeting `embed_threshold_bytes`.

#### 6. `crates/srx-sn/src/ir.rs` (Modify)

* **Type / Scope:** Typed SSA IR definition.
* **Proposed Changes:** Add `StaticBlobIr` (`symbol`, `fn_name`, `len_const`, `rel_path`, `sha256`, `byte_len`, `max_rodata_bytes`) and `pub static_blobs: Vec<StaticBlobIr>` on `ModuleIr` (default empty). Reject any `Secret<T>` or `@crypto_leaf` binding touching static asset symbols (`SN-INV-01`).

#### 7. `crates/srx-sn/src/c11.rs` (Modify)

* **Type / Scope:** `Backend Tier 1` strict **ISO `C11 ∩ C23`** emitter.
* **Proposed Changes:** For each `StaticBlobIr`, emit `static const uint8_t sn_blob_<symbol>[<N>]` guarded by `#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)` and nested `#if __has_embed("<rel_path>") == __STDC_EMBED_FOUND__` invoking `#embed "<rel_path>"`, with deterministic ISO C11 byte-array fallback in both `#else` branches and `SRX_STATIC_ASSERT(sizeof(sn_blob_<symbol>) == <N>u, ...)`. Lower `<name>_byte(idx)` to a bounds-checked read returning `0u` when `idx >= <N>u`. Emit zero C++23-only syntax.

#### 8. `crates/srx-sn/src/cc_driver.rs` and `crates/sn-xtask/src/cc_driver.rs` (Modify)

* **Type / Scope:** Compiler flag builders.
* **Proposed Changes:** Add optional `embed_dirs: &[&Path]` to `CompileOpts` (default empty). Pass `--embed-dir=<dir>` only when `self.c_std == CStd::C23` (`GnuClang` and `ClangCl` via `/clang:--embed-dir=<dir>`), after validating each path with `validate_cc_path`. Do not emit `--embed-dir` under `CStd::C11` or `MsvcCl`.

#### 9. `crates/srx-sn/src/wasm.rs` (Modify)

* **Type / Scope:** `Backend Tier 2` (`wasm32`/`WASI 0.3`) emitter.
* **Proposed Changes:** Load each verified `StaticBlobIr` byte payload into linear-memory `.rodata` data segments with deterministic alignment and lower `<name>_byte(idx)` to bounds-checked `i32.load8_u` returning `0` when `idx >= <N>`.

#### 10. `crates/sn-reg/src/pkg_local.rs` and `crates/sn-reg/src/bundle.rs` (Modify)

* **Type / Scope:** Registry local manifest/lock parser and deterministic bundle packer.
* **Proposed Changes:** Parse optional `[[static_assets]]` and `[[asset]]` blocks inside `sn.lock` `schema_version = 1` with identical duplicate/unknown-key, safe-path, and `SHA-256` validation. Pack declared `raw_bytes` `src` files into deterministic bundles and verify both `src_sha256` and `out_sha256` during `verify_and_unpack_bundle`.

#### 11. `crates/sn-lsp/src/manifest_local.rs` (Modify)

* **Type / Scope:** Standalone LSP manifest/lock reader.
* **Proposed Changes:** Accept optional `[[static_assets]]` and `[[asset]]` blocks in `schema_version = 1` with identical fail-closed bounds checks so LSP workspace loading handles asset-bearing packages without falling back to parse errors.

#### 12. `crates/srx-sn/tests/asset_gen.rs` and `crates/sn-reg/tests/registry_contract.rs` (Create / Modify)

* **Type / Scope:** Integration and differential parity test suites.
* **Proposed Changes:** Add `crates/srx-sn/tests/asset_gen.rs` covering CUJ 1 (deterministic generation + stale-hash `fix_kind: Mechanical` rejection), CUJ 2 (`McuStaticVault` `dfa` zero-`! {Alloc}`, `@no_trap`, `max_rodata_bytes`), CUJ 3 (`raw_bytes >= 4,096 B` byte-identical `G10` parity across `GCC 15+`/`Clang 19+` C23 `#embed`, `GCC 14`/`MSVC` C11 fallback, and `wasm32`), CUJ 4 (symlink, `..`, Windows reserved names, `K-INV-12` secret scan with scrubbed diagnostics, `Secret<T>` rejection, reserved `v1.1` kinds), and `G1` `10k LOC` latency check with a `64 KiB` `raw_bytes` blob. Extend `crates/sn-reg/tests/registry_contract.rs` with bundle pack/unpack round-trip and tampered-asset rejection tests.

#### 13. Documentation and Governance Updates (Modify)

* `design/README.md`: register [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md) in the design index once finalized.
* `design/c23-backend.md`: cross-reference `rfc-sn-asset-gen.md` from Phase 1 `#embed` item 11.
* `specs/sn.md`: document `[[static_assets]]` and `[[asset]]` lockfile fields without modifying `LLGUIDANCE_EBNF`.
* `crates/srx-sn/src/guide.rs`: keep `LLGUIDANCE_EBNF` untouched; confirm `stdlib-index` remains `<= 2,000` tokens (`G15`).

### Verification Plan

* **Workspace & Excluded Crates:**
  * `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  * `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml -- --check && cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path crates/sn-xtask/Cargo.toml`
* **Asset, C23 `#embed`, and `G10` Parity Tests:**
  * `cargo test -p srx-sn --test asset_gen`
  * `SRX_SN_C_STD=c23 cargo test -p srx-sn --test asset_gen` (verifies `#embed` active path on `GCC 15+` / `Clang 19+` and C11 fallback path on `GCC 14` / `MSVC`)
  * `cargo test -p srx-sn --test wasm_g10` (verifies `G10` parity including `StaticBlobIr` data segments)
  * `cargo test -p sn-reg --test registry_contract`
* **Latency, Memory, and Governance Gates:**
  * `cargo test --release -p srx-sn --test conformance ten_thousand_loc -- --test-threads=1` (`G1`, `<= 100 ms` with `64 KiB` `raw_bytes` stub)
  * `cargo xtask docs check && cargo xtask plan check && cargo xtask agents check && cargo xtask gates check && cargo xtask site check`
  * Confirm `stdlib-index` token count `<= 2,000` (`G15`) and `RP2350` `McuStaticVault` SRAM `<= 256 KiB` (`G5`).

---

*Drafted with EGM*
