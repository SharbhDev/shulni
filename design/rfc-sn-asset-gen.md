# Manifest-Pinned Static Asset Pre-Lowering (`sn-asset-gen`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [Phase 1.5 Receipt](./rfc-sn-asset-gen-bench.md) | [Phase 2A RFC](./rfc-sn-asset-gen-phase2a.md) | [C23 Backend Design](./c23-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [ADR-0006](../adr/0006-airgap-proximity.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [ADR-0010 (Superseded)](../adr/0010-c23-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Architecture](./shulni.md) | [Language Spec](../specs/sn.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Overview

This document specifies **`sn-asset-gen`**, a post-`v0.4.0` offline static asset generator for **Shulni (`sn` / `.sn`)**. The name `sn-asset-gen` covers both Track 4 (`Contradiction C2` in [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)) and its standalone CLI binary. Work starts only after gate `G8` (self-hosting bootstrap, `SN-DEF-008`) and `SN-DEF-007` ([DEFERRED.md](../DEFERRED.md)) close.

In `v1`, `sn-asset-gen` ships as a standalone pure-Rust `std`-only crate (`crates/sn-asset-gen`). It has zero external Cargo dependencies and enforces `unsafe_code = "forbid"`. It reads `sn.assets.toml`, checks paths and secret prefixes, and writes standalone `.sn` modules into `src/gen/`. Because it emits plain `.sn`, it survives [ADR-0009](../adr/0009-oracle-retirement.md) retirement of `crates/srx-sn/` (the Rust oracle compiler). It leaves `bootstrap/stage0/stage0_min.c` (the audited bootstrap C seed) untouched.

`v1` supports two asset kinds: `raw_bytes` and `csv`. It leaves `sn.toml`, `sn.lock` (`schema_version = 1`), `crates/srx-sn/`, `crates/sn-reg/`, `crates/sn-lsp/`, and `crates/sn-bridge/` unchanged.

Generated `.sn` modules compile through `Backend Tier 1` (C emission) with strict **ISO `C11 ∩ C23`** constructs. This RFC introduces zero C++23-only syntax and zero compiler plugins. `ADR-0011` (`-std=c++23` polyglot compilation) accepts the output because `sn-asset-gen` rejects all `109` combined C11, C23, and C++23 keywords in `ISO_C_KEYWORDS`. Phase 2A (`StaticBlobIr` IR table and C23 `#embed`) waits for Phase 1.5 benchmarks. Any Phase 2A `#embed` guards require `defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed)` and `__has_embed(...) == __STDC_EMBED_FOUND__`.

## The Problem

Systems and embedded Shulni packages need static lookup tables without heap allocation (`! {Alloc}`). Target hardware includes `RP2350` microcontrollers under `McuStaticVault` (`<= 256 KiB` static RAM, gate `G5`). Runtime parsing wastes RAM, flash, and boot time.

Fused native compiler plugins—such as `FTLC` (studied in [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)) using `__load("file")`—break four Shulni invariants:

* `SN-AF-004` ([features/freeze.md](../features/freeze.md)): Shulni forbids procedural macros and user compiler plugins.
* `SN-P03` / `SN-AF-010`: Shulni forbids ambient filesystem I/O during compilation.
* `SN-P04` / [ADR-0006](../adr/0006-airgap-proximity.md): Shulni requires air-gapped, `SHA-256`-pinned deterministic builds.
* `SN-P12` / `G2` (LLM generation benchmark) / `G15`: Shulni keeps `1:1` `LLGUIDANCE_EBNF` grammar parity and `<= 2,000` tokens in `stdlib-index`.

Hand-written `.sn` tables drift from source files during edits. Adding `StaticBlobIr` and C23 `#embed` to `crates/srx-sn/` before measuring plain `.sn` creates throwaway code inside a retiring crate (`ADR-0009`).

## Goals

1. Keep `LLGUIDANCE_EBNF`, `.sn` grammar, and `stdlib-index` (`<= 2,000` tokens, `G15`) unchanged.
2. Ship standalone pure-Rust `crates/sn-asset-gen` with zero external dependencies and `unsafe_code = "forbid"`.
3. Lower `raw_bytes` and `csv` assets deterministically from `sn.assets.toml` into `src/gen/`.
4. Verify drift with `sn-asset-gen --check <manifest-path>` through in-memory regeneration and byte comparison.
5. Keep strict ISO `C11 ∩ C23` output with zero C++23-only syntax and `109`-keyword `ADR-0011` safety.
6. Reject traversal, symlinks, reserved Windows names, `K-INV-12` secrets, and `Secret<T>` / `@crypto_leaf` (`SN-INV-01`).
7. Gate `StaticBlobIr` and probed C23 `#embed` on Phase 1.5 receipts (`G1` failure and `>= 2%` gain).
8. Preserve frozen counts: `18` primary + `7` PQC gates, `6` toolchains, `30` `G2` tasks, and `SRX_ABI_VERSION 1u`. Dated snapshot (`2026-12-31`): `dossiers/` count is a coordination surface.

## Non-Goals

* User compiler plugins, procedural macros, custom backtick syntax, or `__load` intrinsics (`SN-AF-004`).
* Editing `crates/srx-sn/`, `crates/sn-reg/`, `crates/sn-lsp/`, `crates/sn-bridge/`, `sn.toml`, or `sn.lock` in `v1`.
* Shipping `dfa`, `json`, `toml`, or `sql_schema` asset kinds or `Reserved*` enum variants in `v1`.
* C++23-only asset lowering, C++ `constexpr` parsers, or `FTLC` toolchain integration.
* Pre-`v0.4.0` implementation before `G8` (`SN-DEF-008`) and `SN-DEF-007` close.
* Runtime JSON, TOML, CSV, or regex parsers in `sn-base` (core stdlib), or network-fetched assets (`ADR-0006`).
* Embedding cryptographic keys, post-quantum cryptography (PQC) keys, or `Secret<T>` opaque secret values (`SN-INV-01`, gate `G17.3`).

## Open Questions

All three initial architectural questions have settled resolutions for `v1`:

* **Q1 — How should large `raw_bytes` assets lower without breaking `G1`?**
  * *Resolution:* `v1` emits standalone plain `.sn` byte arrays wrapped at `16` bytes per line. Phase 1.5 benchmarks `Tier 0` `srx-sn check` latency (`G1`, `p99 <= 100 ms`). Only a measured `G1` breach plus `>= 2%` `#embed` gain triggers Phase 2A `StaticBlobIr` in `compiler/srx-sn/` (the post-`G8` self-hosted `.sn` compiler).
* **Q2 — Where do asset declarations and integrity digests live?**
  * *Resolution:* `v1` uses standalone `sn.assets.toml` plus a canonical `src_sha256` header comment in `src/gen/*.sn`. This keeps `sn.toml` and `sn.lock` (`schema_version = 1`) untouched and avoids `sn-reg`/`sn-lsp` coupling.
* **Q3 — Which built-in asset kinds belong in `v1`?**
  * *Resolution:* `v1` ships `raw_bytes` and `csv` with inline typed headers only. `dfa`, `json`, `toml`, and `sql_schema` move to demand-gated Phase 2B/2C RFCs with zero `Reserved*` enums.

## Critical User Journeys (CUJs)

### CUJ 1: Deterministic Static Generation and Drift Check

* **Given**: A package declares a `raw_bytes` asset and a `csv` asset in `sn.assets.toml` with explicit `max_rodata_bytes` limits.
* **When**: The author runs `sn-asset-gen sn.assets.toml`, commits `src/gen/*.sn`, and edits one source file without regenerating.
* **Then**: The first `sn-asset-gen --check sn.assets.toml` exits `0`. After the edit, `sn-asset-gen --check sn.assets.toml` exits `1` and names the stale file.

### CUJ 2: Zero-Heap `@no_trap` Lookup Under `McuStaticVault`

* **Given**: A package uses `profile = "mcu-static-vault"` and declares `csv` and `raw_bytes` assets within stack-safe or `.rodata` caps.
* **When**: The author runs `sn-asset-gen sn.assets.toml` and compiles with `srx-sn check` and `Backend Tier 1`.
* **Then**: Generated modules hold `const` data with zero `! {Alloc}` effects and pass `@no_trap` checking. Cumulative `.rodata` stays `<= 65,536 B` and SRAM stays `<= 256 KiB` (`G5`) once `static const` `.rodata` lowering lands.

### CUJ 3: Strict ISO `C11 ∩ C23` and `wasm32` Runtime Output Parity (`G10`)

* **Given**: A package generates a `raw_bytes` module (`>= 4,096 B`, non-crypto) and a `csv` module.
* **When**: CI compiles through `Backend Tier 1` (`GCC`, `Clang`, `MSVC` under `SRX_SN_C_STD=c11`, plus Linux/macOS `SRX_SN_C_STD=c23`) and `Backend Tier 2` (`wasm32`/`WASI 0.3`).
* **Then**: All compiled binaries emit identical runtime stdout checksums (`G10`). Output also builds under `ADR-0011` `-std=c++23` with zero C++23-only syntax in `.sn` or C output.

### CUJ 4: Fail-Closed Security and Validation Rejection

* **Given**: An `sn.assets.toml` entry specifies a symlink, `..` path, empty `raw_bytes` file, `Secret<T>` CSV column, `K-INV-12` secret prefix, or unknown `kind`.
* **When**: The author runs `sn-asset-gen sn.assets.toml` or `sn-asset-gen --check sn.assets.toml`.
* **Then**: The tool rejects the input before writing any output file. It redacts matched secret text from stderr and exits `3`.

## Technical Plan (Architecture)

### 1. Offline Pre-Lowering Data Flow

`sn-asset-gen` runs offline before compilation. `srx-sn check` and `srx-sn pkg-check` (package lock verifier) read only plain `.sn` files under `src/gen/` (`SN-P03`).

```mermaid
flowchart LR
    TOML["sn.assets.toml"] --> GEN["sn-asset-gen (offline pure Rust)"]
    SRC["assets/* (raw_bytes / csv)"] --> GEN
    GEN --> OUT["src/gen/*.sn (standalone .sn)"]
    TOML --> CHK["sn-asset-gen --check (CI drift gate)"]
    SRC --> CHK
    OUT --> CHK
    SN["sn.toml + src/*.sn"] --> COMP["srx-sn / compiler/srx-sn (Tier 0)"]
    OUT --> COMP
    COMP --> T1["Backend Tier 1 (strict ISO C11/C23)"]
    COMP --> T2["Backend Tier 2 (wasm32 data segment)"]
```

**Important Pinning Note:** `srx-sn pkg-check --locked` pins `src/gen/*.sn` only, not `sn.assets.toml` or `assets/*`. CI must run `sn-asset-gen --check` to detect source drift. `sn.assets.toml`'s `profile` field is not cross-checked against `srx-sn check --profile`.

### 2. Standalone Manifest Schema (`sn.assets.toml`)

All relative paths (`src`, `out`) resolve against the **parent directory of `<manifest-path>`**. Unknown sections or keys fail closed with `ASSET_INVALID_SPEC`.

```toml
[limits]
profile = "mcu-static-vault" # or "host-os-slab" (default)
max_total_rodata_bytes = 65536

[[asset]]
name = "boot_lut"
kind = "raw_bytes"
src = "assets/boot_lut.bin"
out = "src/gen/boot_lut.sn"
max_rodata_bytes = 32768
```

* `[limits].profile`: optional (`"mcu-static-vault"` or `"host-os-slab"`, default `"host-os-slab"` for host OS builds).
* `[limits].max_total_rodata_bytes`: optional unsigned integer ceiling. Defaults: `65,536 B` (`mcu-static-vault`, XIP Flash) and `262,144 B` (`256 KiB`, `host-os-slab`). Values above the profile ceiling fail closed with `ASSET_RODATA_CAP`.
* `MAX_STATIC_ASSETS`: maximum `64` `[[asset]]` entries per `sn.assets.toml`.
* `name`: unique snake_case matching `[a-z][a-z0-9_]*`, length `<= 20` characters. This limit keeps `<NAME>_ROW_COUNT` (`+10` chars) within ISO C11 §5.2.4.1's `31`-character significance limit. Rejects prefixes `sn_`, `srx_`, `_`, colliding `<PascalName>` values, crypto tokens (mirroring `c11.rs:463,489` `scan_name_for_crypto_token`), and all `109` entries in `ISO_C_KEYWORDS` (`crates/srx-sn/src/c11.rs:302–412`, the combined C11, C23, and C++23 reserved-word set).
* `kind`: required `"raw_bytes"` or `"csv"`. Zero `Reserved*` variants exist; other values fail closed with `ASSET_UNSUPPORTED_KIND`.
* `src`: required safe relative path outside `src/gen/`.
* `out`: required safe relative path inside `src/gen/` with `.sn` extension. Forbids `src == out` and duplicate `out`.
* `max_rodata_bytes`: required unsigned integer `>= 1`, capped at `65,536` (`mcu-static-vault`) or `262,144` (`host-os-slab`). Keeping `host-os-slab` at `256 KiB` leaves `256 KiB` of headroom inside `crates/srx-sn/src/wasm.rs:97–99` (`DATA_SEGMENT_BASE = 524_288`, `MIN_MEM_PAGES = 16`).
* **Current Backend Stack Constraint:** Today `crates/srx-sn/src/c11.rs:3500–3512, 3972–3993` expands `const` arrays onto the caller's stack, and `crates/srx-sn/src/wasm.rs:1192–1236, 3219–3233` copies scalar arrays onto the shadow stack without interning struct arrays. Until `static const` `.rodata` lowering lands in `compiler/srx-sn/` (post-`G8`), `mcu-static-vault` packages stay `<= 4,096 B` per array on the stack.

### 3. Deterministic Header, Multi-File Atomicity, and `--check`

Every generated file opens with a canonical header line before `.sn` declarations:

```text
// sn-asset-gen v1 | name=<name> | kind=<kind> | src=<rel_path> | src_sha256=<64-lower-hex> | rodata_bytes=<N>
```

* `src_sha256` hashes exact raw input bytes as lowercase `[0-9a-f]{64}` hex. For cross-OS `csv` reproducibility, configure `.gitattributes` with `*.csv text eol=lf`.
* `sn-asset-gen` sorts `[[asset]]` entries ascending by `name`. It validates and lowers **every** asset in memory before writing any file.
* `sn-asset-gen --check <manifest-path>` regenerates every output in memory, compares bytes against disk, and reports orphaned `.sn` files in `src/gen/`. It writes zero files.
* **Exit codes:** `0` (success / up-to-date), `1` (stale, missing, or orphan output under `--check`), `2` (CLI argument error), `3` (validation, security, cap, or I/O error).

### 4. `v1` Asset Formats and Exact `.sn` Output

Both `v1` kinds emit standalone `.sn` syntax compatible with unchanged `LLGUIDANCE_EBNF` and `NoTrapCtx` (`crates/srx-sn/src/ir.rs:6470–6618, 6913–6940, 7547–7551`).

| Kind | Release | Limits and Emitted `.sn` Contract |
| :--- | :--- | :--- |
| `raw_bytes` | `v1` | Requires `1 <= byte_len <= max_rodata_bytes` (rejects `0`-byte files with `ASSET_INVALID_SPEC`). Emits `pub const <NAME>_LEN: U32 = <N>`, `pub const <NAME>_BYTES: [U8; <N>] = [ ... ]` (`16` bytes/line, `0xXX`), and `@no_trap pub fn <name>_byte(idx: U32) -> U8 ! {} requires idx < <NAME>_LEN else 0 { ... }`. |
| `csv` | `v1` | RFC-4180 UTF-8 subset (no BOM, optional trailing newline) with inline header row. Bounds: `1 <= cols <= 32`, `1 <= data_rows <= 4,096` (excluding row 1), field `<= 256 B`, raw file `<= 1,048,576 B`, aligned `.rodata <= max_rodata_bytes`. Supports LF/CRLF, `"..."` quoting, `""` escapes. Unquoted `,` is the delimiter; unquoted `"`, CR, or LF inside fields fail. |

`raw_bytes` and `csv` accessors use `requires ... else ...` guards because `NoTrapCtx` seeds bounds from `requires` clauses rather than `if` branches. An optional `Option<T>` accessor (`SN-FF-021`) avoids silent sentinel aliasing at the cost of a tag word; `v1` uses explicit `requires ... else` defaults while callers can still index `pub const` arrays directly.

`csv` row 1 declares comma-separated `<col_name>:<Type>` headers:

* Each `<col_name>` is unique, matches `[a-z][a-z0-9_]*`, length `<= 20`, rejects prefixes `sn_`, `srx_`, `_`, rejects crypto tokens, and rejects all `109` `ISO_C_KEYWORDS`.
* Allowed `<Type>` values: `U32` (decimal, no whitespace/`+`/`0x`/`_`), `I64` (decimal including `-9223372036854775808`, no `+`/`0x`/`_`), `Bool` (lowercase `true` or `false`), and `[U8; K]` (`1 <= K <= 64`, UTF-8 bytes right-padded with `0`, emitted as `[0xXX, ...]`). Unquoted empty fields fail; `""` is empty string only for `[U8; K]`.
* Emits `pub struct <PascalName>Row`, `pub const <NAME>_ROW_COUNT: U32 = <R>`, `pub const <NAME>_ROWS: [<PascalName>Row; <R>] = [ ... ]`, and `@no_trap pub fn <name>_row(idx: U32) -> <PascalName>Row ! {} requires idx < <NAME>_ROW_COUNT else <NAME>_ROWS[0] { ... }`.
* `<PascalName>` converts snake_case `name` to PascalCase (`boot_lut` -> `BootLut`).
* Aligned `.rodata` size computes natural C11 field alignment (`Bool`/`U8` = `1`, `U32` = `4`, `I64` = `8`) plus trailing struct padding multiplied by `data_rows`.

### 5. Security, Secret Hygiene, and Codebase Reuse

`crates/sn-asset-gen` stays zero-dep pure `std` with `unsafe_code = "forbid"`. It mirrors proven repository helpers:

* **Safe relative paths:** Mirror `depot::validate_safe_rel_path` (`crates/srx-sn/src/depot.rs:959`) and `bundle::validate_safe_rel_path` (`crates/sn-reg/src/bundle.rs:59,90`). Reject empty paths, absolute paths, `..`, backslashes, trailing dots/spaces, and Windows reserved names. Reject control and bidi characters (mirroring `crates/srx-sn/src/backend_common.rs:177`).
* **Safe regular-file opens:** Apply the safe pure-`std` pattern from `crates/srx-sn/src/depot.rs:25–120` to `<manifest-path>` and every `src` file. Check ancestors with `symlink_metadata` (handling macOS `/var`, `/tmp`, `/etc` root symlinks). Open with `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC` on Unix and `symlink_metadata` plus canonical prefix checks on Windows. Verify `S_ISREG` and `(dev, ino)` post-open, then read at most `max_file_bytes + 1` bytes.
* **Secret scan (`K-INV-12`):** `K-INV-12` forbids leaking credential prefixes in compiler inputs and diagnostics. Scan `sn.assets.toml` and every source file before emitting output. Match raw ASCII bytes and lossy UTF-8 text after stripping terminal escapes and invisible/bidi characters (`escape-split scrubbing`, mirroring `backend_common.rs:177,228` and `c11.rs:153` `SECRET_DIAGNOSTIC_PREFIXES`). Emit `ASSET_SECRET_LEAK` (`PqcUnsafe`, security-critical failure) with redacted stderr text.
* **Secrecy boundary (`SN-INV-01`):** Reject `Secret<T>` in `csv` headers. Run a case-insensitive, bidi-stripped defense-in-depth scan rejecting `@crypto_leaf` text in emitted output.
* **Atomic writes:** Mirror `backend_common::write_regular_atomic` (`crates/srx-sn/src/backend_common.rs:449`). Create `src/gen/` only after checking ancestors are non-symlinks.
* **Strict ISO `C11 ∩ C23` output:** Generated `.sn` flows through existing `Backend Tier 1`. Note that `crates/srx-sn/src/c11.rs` owns C11 array line wrapping (`<= 4,095` chars/line) independently of `.sn` wrapping. Rejecting all `109` `ISO_C_KEYWORDS` preserves `ADR-0011` `-std=c++23` compatibility.
* **Drift-check guard:** A small test in `crates/sn-xtask` checks that copied `ISO_C_KEYWORDS` (`109`) and `SECRET_DIAGNOSTIC_PREFIXES` stay identical across `c11.rs`, `sn-bridge/src/schema.rs`, and `sn-asset-gen`.

### 6. Phase 1.5 Empirical Gate and Phase 2 Extensions

No compiler, IR, ABI, or lockfile changes land in `v1`. Before Phase 2A, run **Phase 1.5** using a dedicated asset benchmark fixture (not `gates_conformance.rs`'s synthetic `fn f{i}` fixture):

1. Measure `Tier 0` `srx-sn check` latency (`G1`, `p99 <= 100 ms`) on `32 KiB`, `64 KiB`, and `256 KiB` `raw_bytes` plus max-size `csv` (`4,096 × 32`).
2. Measure `Backend Tier 1` compile time, binary size, and ARM64 `G0` (performance baseline gate) runtime under `GCC 15+`, `Clang 19+`, and `MSVC` (`SRX_SN_C_STD=c11`). Also test compact chunked literals (`put_bytes_u64`-style, `DEFERRED.md:14`) before committing to `#embed`.
3. Measure `Backend Tier 2` (`wasm32`) linear-memory headroom (`G10` parity) and compressed gzip output size.

**Track 4 Kill / Deferral Criteria** ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md)): Halt Phase 2 if changes alter `LLGUIDANCE_EBNF`, exceed `2,000` `stdlib-index` tokens (`G15`), breach `G1` (`> 100 ms`), exceed `G5` (`256 KiB` SRAM), break `G10` parity, or add plugins or ambient compile-time I/O.

**Evidence-Gated Follow-Ons (Separate RFCs):**

* **Phase 2A (`StaticBlobIr` + probed C23 `#embed`):** Starts only if Phase 1.5 proves inline `.sn` breaks `G1` AND `#embed` delivers `>= 2%` gain ([c23-backend.md](./c23-backend.md)). Targets `compiler/srx-sn/` (post-`G8`), carries verified `bytes: Vec<u8>` in IR, emits one `#define SN_USE_EMBED_<symbol>` guard with one wrapped C11 fallback array, and stages blobs in a narrow embed dir. Probes `--embed-dir` support (`GCC 15+`, `Clang 19+`, `clang-cl`; never `GCC 14` or `MSVC`). Updates `wasm32` dynamic pages, `dce.rs` (dead-code elimination pass), and standalone `emit-c11`/`sn-verify` stub rejection.
* **Phase 2B (`dfa` kind):** Starts only for a concrete `RP2350`, `Prangri`, or `Sharbh` consumer. Specifies regex dialect, anchoring, parameter type, NFA cap, and subset-step cap.
* **Phase 2C (`json`, `toml`, `sql_schema`):** Adds one kind per demand-gated RFC (`sql_schema` emits typed `FoundationBridge` FFI query descriptors).

---

## Risks and Mitigations

| Risk | Impact | Likelihood | Mitigation |
| :--- | :--- | :--- | :--- |
| Current `c11.rs` / `wasm.rs` inline `const` arrays onto stack instead of `.rodata`. | High | High | Document `<= 4,096 B` stack limit under `mcu-static-vault` until `static const` `.rodata` lowering lands in `compiler/srx-sn/` (post-`G8`). |
| Inline `.sn` hex arrays inflate Git/`sn-lsp` size (`~1.57 MiB` at `256 KiB`) and slow `Tier 0` (`G1`). | High | Medium | Cap `host-os-slab` at `256 KiB`; run Phase 1.5 benchmark before enabling Phase 2A `#embed` or chunked literals. |
| Safe `std` ancestor walk leaves a small intermediate-dir TOCTOU window. | Medium | Low | Mirror `depot.rs:25–120` (`symlink_metadata` + `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC` + `fstat` dev/ino); note residual window explicitly. |
| `K-INV-12` prefix scan misses compressed secrets or false-positives random `AKIA`/`ASIA` bytes. | Medium | Medium | Document both limits clearly; scan manifest and raw/lossy UTF-8 bytes; review binary blobs in PRs. |
| Copied `ISO_C_KEYWORDS` / `SECRET_DIAGNOSTIC_PREFIXES` drift from `crates/srx-sn/`. | Medium | Low | Add pure-Rust drift-check test in `crates/sn-xtask`. |
| Cross-OS CRLF checkout changes `csv` `src_sha256`. | Low | Medium | Hash exact bytes and document `*.csv text eol=lf` in `.gitattributes`. |
| Rust oracle deletion (`ADR-0009`) invalidates tool code. | High | Low | Isolate `v1` in standalone `crates/sn-asset-gen` with zero `crates/srx-sn/` dependency. |

## Alternatives Considered

### Alternative A: Fused Native Compiler Plugins (`__load("file")` and Backtick Literals)

* **Pros:** Allows arbitrary compile-time parsing and custom syntax inside one compiler binary.
* **Cons:** Violates `SN-AF-004` (no plugins), `SN-P03` (no ambient compile-time I/O), `SN-P04` (air-gapped determinism), and `SN-P12` (`LLGUIDANCE_EBNF` parity and `G15` `<= 2,000` tokens).
* **Reason for Rejection:** Breaks four permanent Shulni invariants ([rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) Blocker 4).

### Alternative B: Build `asset-gen`, `StaticBlobIr`, and `#embed` Inside `crates/srx-sn/` in `v1`

* **Pros:** Integrates one CLI and enables C23 `#embed` immediately.
* **Cons:** Targets retiring `crates/srx-sn/` (`ADR-0009`). Adds non-standalone `.sn` stubs, duplicated `#else` arrays, `--embed-dir` shadowing/TOCTOU, `GCC 14` flag failures, `wasm.rs` overflow, and `SUBCOMMANDS` golden-test churn (`catalog.rs:1395`) before measuring inline `.sn`.
* **Reason for Rejection:** Premature complexity inside a retiring crate. Phase 1.5 gates Phase 2A `#embed` inside `compiler/srx-sn/`.

### Alternative C: Extend `sn.toml` and `sn.lock` Across `srx-sn`, `sn-reg`, and `sn-lsp`

* **Pros:** Consolidates declarations inside existing package manifests and lockfiles.
* **Cons:** `crates/sn-lsp/src/manifest_local.rs` ignores `sn.lock` and unknown sections. `crates/sn-reg/src/bundle.rs` rejects non-UTF-8 files and ignores `[[asset]]`. `schema_version = 1` changes trigger generic `"Unknown key"` errors on older parsers; `schema_version = 2` forces permanent dual-version parsing.
* **Reason for Rejection:** Cross-crate churn adds zero `v1` value for standalone `.sn` files.

### Alternative D: Bundle `dfa`, `json`, `toml`, `sql_schema`, and `Reserved*` Variants in `v1`

* **Pros:** Covers the full Track 4 scope in one release.
* **Cons:** Expands parser surface without validating the core pipeline. Adds `dfa` regex-dialect and `2^n` subset-blowup risk without a named consumer. `Reserved*` creates dead code when unknown `kind` strings already fail closed.
* **Reason for Rejection:** Staging `raw_bytes` and `csv` keeps `v1` small and auditable.

### Alternative E: Runtime Parsers in `sn-base` or C++23 `constexpr` Asset Lowering

* **Pros:** Avoids an offline generation step.
* **Cons:** Runtime parsers violate `G5` (`RP2350` zero-heap `256 KiB` SRAM). C++23 `constexpr` parsers drop pure C11/C23 `abi/*.h` and MCU toolchain compatibility.
* **Reason for Rejection:** Conflicts with `G5` and the strict ISO `C11 ∩ C23` constraint.

---

## Non-Functional Requirements

* **Security & Secrecy (`SN-INV-01`, `K-INV-12`, `ADR-0006`):** `unsafe_code = "forbid"`, ancestor symlink checks, `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC`, Windows reparse checks, capped reads, redacted `K-INV-12` scanning, and zero `Secret<T>` or `@crypto_leaf` output.
* **Performance & Memory (`G1`, `G5`, `G10`, `G15`):** Zero `LLGUIDANCE_EBNF` or `stdlib-index` token growth (`G15`). `mcu-static-vault` caps aligned `.rodata` at `65,536 B`; `host-os-slab` caps at `262,144 B` (`256 KiB` headroom in `wasm.rs`).
* **Zero Impact & Rollback:** Packages without `sn.assets.toml` see zero changes. Roll back by deleting `sn.assets.toml` and `src/gen/*.sn` and removing imports. `SRX_ABI_VERSION` (FFI ABI version constant) stays `1u`.

## Additional Resources

* [FTLC Architectural Lessons Brief](./rfc-ftlc-lessons.md) — Track 4 (`Contradiction C2`) source analysis and kill criteria.
* [C23 Backend Design](./c23-backend.md) — Phase 1 probed ISO C23 `#embed` specification and `>= 2%` gain gate.
* [Oracle Retirement Design](./rfc-oracle-retirement.md) — `ADR-0009` authority and `crates/srx-sn/` retirement schedule.
* [Goldfish Review Report](./rfc-sn-asset-gen-review.md) — Consolidated 5-stage review and resolution ledger.
* [Phase 1.5 Benchmark Receipt](./rfc-sn-asset-gen-bench.md) — Empirical `macos-aarch64` timings, `Tier 1`/`Tier 2` findings, and Gate A/B/C `go` verdict.

## Future Improvements

* **Phase 2A (`StaticBlobIr` + probed C23 `#embed`):** Starts only after Phase 1.5 receipts show `G1` failure and `>= 2%` gain.
* **Phase 2B (`dfa`) and Phase 2C (`json`, `toml`, `sql_schema`):** Demand-gated RFCs per concrete `RP2350`, `Prangri`, or `Sharbh` consumer.

## Detailed Implementation Plan

Implementation starts only after `G8` (`SN-DEF-008`) and `SN-DEF-007` close. All changes add zero external Cargo dependencies. They preserve frozen counts (`.srx/gates.yaml`: `18 + 7`, `.srx/c11-toolchains.yaml`: `6`, `bench/llm/tasks.yaml`: `30`, `SRX_ABI_VERSION 1u`). Dated snapshot (`2026-12-31`): `dossiers/` count is a coordination surface.

`crates/sn-asset-gen` joins `workspace.exclude` in `Cargo.toml:11–22` (matching `sn-xtask`, `sn-verify`, and `sn-site` — excluded standalone pure-Rust crates).

### Phase 1: Crate Skeleton, Diagnostics, and Manifest Parser

* **`Cargo.toml` (Modify):** Add `"crates/sn-asset-gen"` to `workspace.exclude`.
* **`crates/sn-asset-gen/Cargo.toml` (Create):** Add `[workspace]`, `version = "0.0.1"`, `edition = "2024"`, `rust-version = "1.92"`, `license = "Apache-2.0"`, `publish = false`, zero `[dependencies]`, and `[lints]` matching `crates/sn-xtask/Cargo.toml:13–21` (`unsafe_code = "forbid"`, `unwrap_used`/`expect_used`/`await_holding_lock`/`undocumented_unsafe_blocks = "deny"`).
* **`REUSE.toml` (Modify):** Add SPDX license coverage entry for `crates/sn-asset-gen/**` if needed.
* **`crates/sn-asset-gen/src/diagnostics.rs` (Create):** Define `Diagnostic { code, fix_kind, path, message }` (stderr format: `<code> (<fix_kind>): <path>: <message>`), exit codes (`0`, `1`, `2`, `3`), and codes:
  * `ASSET_INVALID_SPEC` (`Mechanical`, mechanical fix): bad TOML, duplicate/unknown key, bad `name`, `byte_len == 0`, bad `out` path.
  * `ASSET_UNSUPPORTED_KIND` (`CapabilityChange`, scope change): `kind` outside `raw_bytes` and `csv`.
  * `ASSET_PATH_UNSAFE` (`PqcUnsafe`, security fix): symlink, reparse point, `..`, reserved Windows name, non-regular file.
  * `ASSET_SECRET_LEAK` (`PqcUnsafe`, security fix): `K-INV-12` prefix match (redacted message).
  * `ASSET_RODATA_CAP` (`Mechanical`, mechanical fix): per-asset or cumulative `.rodata` limit exceeded.
  * `ASSET_STALE_OUTPUT` (`Mechanical`, mechanical fix): `--check` mismatch, missing file, or orphan file in `src/gen/`.
* **`crates/sn-asset-gen/src/manifest.rs` (Create):** Implement a zero-dep TOML subset parser (comments, basic `"..."` strings with escapes, decimal `u64` with overflow check, duplicate-key/duplicate-name rejection). Parse `[limits]` and `[[asset]]` (`MAX_STATIC_ASSETS = 64`). Enforce `name <= 20`, prefixes `sn_`/`srx_`/`_`, unique `<PascalName>`, crypto tokens, `109` `ISO_C_KEYWORDS` (`c11.rs:302–412`), `src`/`out` rules, and profile caps (`65,536` / `262,144`).
* **Checkpoint 1:** `cargo test --manifest-path crates/sn-asset-gen/Cargo.toml manifest` passes.

### Phase 2: Path Safety, Secret Scanning, and Atomic I/O

* **`crates/sn-asset-gen/src/security.rs` (Create):**
  * Mirror `depot::validate_safe_rel_path` (`crates/srx-sn/src/depot.rs:959`) and `bundle::validate_safe_rel_path` (`crates/sn-reg/src/bundle.rs:59,90`).
  * Implement `open_regular_confined` matching `crates/srx-sn/src/depot.rs:25–120` (safe ancestor walk, macOS root symlinks, `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC`, Windows `symlink_metadata`/canonical prefix, `fstat` `S_ISREG` + `(dev, ino)` check, capped read).
  * Implement `scan_k_inv_12` mirroring `backend_common.rs:177,228` and `c11.rs:153` `SECRET_DIAGNOSTIC_PREFIXES`.
  * Implement `write_regular_atomic` mirroring `crates/srx-sn/src/backend_common.rs:449` and FIPS 180-4 `sha256_lower_hex`.
* **`crates/sn-xtask` (Modify):** Add a drift-check test verifying `ISO_C_KEYWORDS` (`109`) and `SECRET_DIAGNOSTIC_PREFIXES` match across `c11.rs`, `sn-bridge/src/schema.rs`, and `sn-asset-gen`.
* **Checkpoint 2:** `cargo test --manifest-path crates/sn-asset-gen/Cargo.toml security` passes.

### Phase 3: Lowerers, Emitter, CLI, and Integration Tests

* **`crates/sn-asset-gen/src/raw_bytes.rs` (Create):** Enforce `1 <= len <= max_rodata_bytes`. Emit `<NAME>_LEN`, `<NAME>_BYTES` (`16` bytes/line, `0xXX`), and `@no_trap pub fn <name>_byte(idx: U32) -> U8 ! {} requires idx < <NAME>_LEN else 0 { ... }`.
* **`crates/sn-asset-gen/src/csv.rs` (Create):** Parse RFC-4180 UTF-8 subset (no BOM, strict decimal `U32`/`I64`, lowercase `Bool`, `[U8; K]` hex arrays, unique `<col_name>`, `data_rows` `1..=4,096`). Compute aligned C11 struct bytes. Emit `<PascalName>Row`, `<NAME>_ROW_COUNT`, `<NAME>_ROWS`, and `@no_trap pub fn <name>_row(idx: U32) -> <PascalName>Row ! {} requires idx < <NAME>_ROW_COUNT else <NAME>_ROWS[0] { ... }`.
* **`crates/sn-asset-gen/src/emit.rs` (Create):** Lower all assets in memory first. Prepend canonical header, run case-insensitive bidi-stripped `@crypto_leaf` check, enforce `max_total_rodata_bytes`, create `src/gen/` after ancestor checks, write atomically, or flag stale/missing/orphan `.sn` files under `--check`.
* **`crates/sn-asset-gen/src/lib.rs` and `src/main.rs` (Create):** Parse `<manifest-path> [--check]` with UTF-8, control/bidi, duplicate-flag, and stderr-redaction guards. Return exit codes `0`/`1`/`2`/`3`.
* **`crates/sn-asset-gen/tests/asset_gen.rs` (Create):** Cover CUJ 1–4. Locate `srx-sn` via `SRX_SN_BIN` (built by CI/developer) and `node` for `wasm32` `G10` parity. Skip toolchain-specific checks cleanly with a diagnostic when absent locally.
* **Checkpoint 3:** `cargo test --manifest-path crates/sn-asset-gen/Cargo.toml` passes.

### Phase 4: Docs, CI Matrix, and Phase 1.5 Benchmark Receipt

* **`design/README.md` (Modify):** Update `rfc-sn-asset-gen.md` status from `Proposed` to `Implemented` once `v1` lands.
* **`design/rfc-ftlc-lessons.md` (Modify):** Sync Track 4 summary (`line 72`) from `sn.toml`/`sn.lock` to standalone `crates/sn-asset-gen` + `sn.assets.toml`.
* **`design/c23-backend.md` (Modify):** Cross-reference `rfc-sn-asset-gen.md` from Phase 1 `#embed` item 11 (`line 245`).
* **`specs/sn.md` §6.1 (Modify):** Document standalone `sn-asset-gen` flags and exit-code difference (`exit 2` = CLI arg error vs. `srx-sn` stale `edit-CAS`).
* **`.github/workflows/ci.yml` (Modify):** Add `crates/sn-asset-gen` `fmt`, `clippy`, and `test` on both Linux and Windows (exercising reserved-name and reparse-point checks).
* **Phase 1.5 Benchmark Receipt:** Recorded in [rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md) (`macos-aarch64` Gate A/B/C `go`; `gcc_15` and `msvc` `unmeasured`).

### Verification Plan

* **Standalone Crate:**
  * `cargo fmt --manifest-path crates/sn-asset-gen/Cargo.toml -- --check && cargo clippy --manifest-path crates/sn-asset-gen/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path crates/sn-asset-gen/Cargo.toml`
* **Workspace & Excluded Crates:**
  * `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  * `cargo test --manifest-path crates/sn-xtask/Cargo.toml`
  * `cargo test --manifest-path crates/sn-verify/Cargo.toml`
  * `cargo test --manifest-path crates/sn-site/Cargo.toml`
  * `cargo test --manifest-path tests/compiler/Cargo.toml`
* **Backend Standard & Parity Matrix:**
  * `cargo build -p srx-sn && SRX_SN_BIN=target/debug/srx-sn SRX_SN_C_STD=c11 cargo test --manifest-path crates/sn-asset-gen/Cargo.toml --test asset_gen`
  * `cargo build -p srx-sn && SRX_SN_BIN=target/debug/srx-sn SRX_SN_C_STD=c23 cargo test --manifest-path crates/sn-asset-gen/Cargo.toml --test asset_gen`
* **Baseline `G1` & Governance Checks:**
  * `cargo test --release --manifest-path tests/compiler/Cargo.toml --test gates_conformance g1_ten_thousand_loc_check_runs_without_smt -- --test-threads=1`
  * `cargo xtask docs check && cargo xtask plan check && cargo xtask agents check && cargo xtask gates check && cargo xtask site check`
  * Confirm `LLGUIDANCE_EBNF` is untouched and `stdlib-index <= 2,000` tokens (`G15`) via `tests/compiler`.

---

*Drafted and remediated with EGM*
