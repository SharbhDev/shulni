# Post-`G8` Static Asset Phase 2A (`.rodata`, `wasm32` Interning, `StaticBlobIr`, and `#embed`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Date:** `2026-12-30`
* **Standard:** ASD-STE100 Issue 9
* **References:** [sn-asset-gen RFC](./rfc-sn-asset-gen.md) | [Phase 1.5 Benchmark Receipt](./rfc-sn-asset-gen-bench.md) | [Goldfish Review Report](./rfc-sn-asset-gen-phase2a-review.md) | [C23 Backend Design](./c23-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [ADR-0006](../adr/0006-airgap-proximity.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Language Spec](../specs/sn.md) | [Feature Freeze](../features/freeze.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Overview

This document specifies **Track 4 Phase 2A** for **Shulni (`sn` / `.sn`)**. It follows the **`go`** verdict in [rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md) (`macos-aarch64`, `Apple clang 21.0.0`, `shulni_sha = a32289de`). Implementation starts only after **both** gate `G8` (`SN-DEF-008`, self-hosting bootstrap) and `SN-DEF-007` (hardware/LLM benchmark backlog) close, matching [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md) and [c23-backend.md](./c23-backend.md).

In this repository, `crates/srx-sn/` is the retiring Rust oracle compiler (read-only baseline reference per [ADR-0009](../adr/0009-oracle-retirement.md)). `compiler/srx-sn/` is the post-`G8` self-hosted `.sn` compiler. Today `compiler/srx-sn/src/` contains only four policy/self-check files (`main.sn`, `guide.sn`, `stage0_entry.sn`, `studio_wasm.sn`), and `stage0_entry.sn:37–50` sets `SubWasm => false`. Phase 2A therefore targets logical post-`G8` compiler phases (frontend/IR, dead-code elimination, Tier 1 C emitter, Tier 2 WASM emitter), not existing `.sn` files. `stage0_min.c` stays strictly `mode = "inline"`.

Phase 2A splits into two decoupled slices so the zero-CLI backend wins land independently of stub binding and `#embed`:

* **Slice 2A-1 (Zero new CLI, manifest, or diagnostics):** File-scope `static const` `.rodata` hoisting in `Backend Tier 1` plus plain-old-data (POD) struct-array Section 11 interning and single-element linear-memory loading in `Backend Tier 2`. This removes the `> 20 s` C compile stall and `3.43 MB` `.wasm` CSV bloat for all existing `v1` inline assets.
* **Slice 2A-2 (Opt-in `mode = "blob"` + probed C23 `#embed`):** `StaticBlobIr` binding via explicit `--assets-manifest <path>` (host wrapper I/O seam), canonical stub verification, and probed ISO C23 `#embed` for `RawBytes >= 4,096 B`. `mode = "inline"` remains the default.

Phase 2A preserves `LLGUIDANCE_EBNF`, `.sn` grammar, `stdlib-index` (`<= 2,000` tokens, `G15`), `SRX_ABI_VERSION 1u`, and all frozen counts (`18` primary + `7` PQC gates, `6` toolchains, `30` `G2` tasks). `dossiers/` count is a coordination surface. Dated snapshot (`2026-12-31`): live catalog holds `25` dossiers. It adds zero compiler plugins (`SN-AF-004`) and zero ambient compile-time I/O (`SN-P03`).

### Key Terms

| Term | Meaning |
| :--- | :--- |
| `Tier 0` | In-process check-only compilation (`G1` budget: `p99 <= 100.0 ms`). |
| `Backend Tier 1` | Strict ISO `C11 ∩ C23` emitter (also `-std=c++23` clean per `ADR-0011`). |
| `Backend Tier 2` | `wasm32` linear-memory / `WASI 0.3` emitter (`64 KiB` per page). |
| `G1` / `G5` / `G8` / `G10` / `G15` / `G17.3` | Latency (`100 ms`), `RP2350` SRAM (`<= 256 KiB`), self-host parity, cross-backend digest parity, `stdlib-index` (`<= 2,000` tokens), and PQC secrecy gates. |
| `SN-AF-004` / `SN-AF-010` | Bans on compiler plugins and ambient compile-time filesystem I/O. |
| `SN-P03` / `SN-P04` / `SN-INV-01` | No ambient I/O, deterministic builds, and opaque `Secret<T>` handling. |
| `K-INV-12` | Redaction rule blocking credential prefixes (`AKIA`, `ghp_`, `SRX-SECRET:`, etc.). |
| `McuStaticVault` | `RP2350` microcontroller zero-heap profile (`<= 65,536 B` Flash `.rodata`, `<= 256 KiB` SRAM). |
| `ConstIr` vs. `StaticBlobIr` | Inline AST constant array vs. manifest-bound external blob payload. |
| `TU` / `UB` / `DCE` / `XIP` / `LE` | Translation unit, undefined behavior, dead-code elimination, execute-in-place Flash, little-endian. |
| `sn-verify` | Standalone verifier (`tools/sn-verify` post-`G8`; `crates/sn-verify` worker bridge). |
| `CcToolchain` | Stateful compiler wrapper in `crates/sn-xtask/src/cc_driver.rs` holding driver enum `CcDriver`. |

---

## The Problem (Phase 1.5 Empirical Evidence)

Phase 1.5 ([rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md)) measured `sn-asset-gen` `v1` inline `.sn` arrays on `macos-aarch64` (`Apple clang 21.0.0`, `warmup = 2`, `iters = 10`, `cmd_timeout = 20 s`; `gcc_15` and `msvc` remain `unmeasured`):

| Bottleneck | Measured Evidence (Baseline Code Reference) | Impact |
| :--- | :--- | :--- |
| **`Tier 0` check latency (`G1`)** | `raw_256k` `p99 = 334.157 ms`; `csv_4096x32_bool` (`128 KiB` logical) `p99 = 454.558 ms`; `csv_4096x32_mixed` (`256 KiB` logical) `p99 = 792.204 ms`. | Breaches `G1` (`<= 100.0 ms`). `raw_32k` (`38.046 ms`) and `raw_64k` (`71.005 ms`) pass `G1`. |
| **`Backend Tier 1` stack expansion** | `crates/srx-sn/src/c11.rs:4450–4475` (`Expr::ArrayLit`) emits one store per element on the caller stack (`14.2 MiB` `.c` for `raw_256k`; `c11.rs:3939–3948` recursively re-lowers `ConstIr`). All `sn_c11_o2`/`c23`/`cpp23` compiles timed out past `20 s` (uncapped `raw_32k` ran `> 7m54s` in `clang -cc1`). | Blocks `raw_bytes >= 32 KiB`, `csv_4096x32`, and `RP2350` `65,536 B` Flash assets (`v1` forced `<= 4,096 B`). |
| **Pure C23 `#embed` upside** | On isolated synthetic C files under Apple Clang 21, `static const` C11 took `564.752 ms` on `raw_256k`. Probed C23 `#embed` took `200.164 ms` (`64.56%` faster; `34.66%` faster at `32 KiB`, `50.42%` faster at `64 KiB`). Identical `.o` size. | Exceeds the `>= 2.0%` Phase 1.5 gate. `gcc_15` and `msvc` remain `unmeasured`. |
| **`Backend Tier 2` CSV bloat** | `crates/srx-sn/src/wasm.rs:1929–1971` (`try_const_scalar_array_bytes`) interns scalar arrays (`1` segment) but emits `0` segments for struct arrays. `csv_4096x32_bool` (`128 KiB`) emitted `2,882,858 B` `.wasm` (`22.0×`); `csv_4096x32_mixed` (`256 KiB`) emitted `3,433,814 B` (`13.1×`). | Inflates `.wasm` size and copies full arrays onto the `[0, 524288)` shadow stack (`wasm.rs:4266–4284`). |

---

## Goals

1. **Slice 2A-1:** Hoist pure `ConstIr` composite arrays to file-scope `static const` in `Backend Tier 1` to eliminate caller-stack stores.
2. **Slice 2A-1:** Intern POD struct arrays into `wasm32` Section 11 active data segments and load single elements without full-array copies.
3. **Slice 2A-1:** Lift `v1`'s `<= 4,096 B` `mcu-static-vault` stack caveat to `65,536 B` XIP Flash `.rodata` (leaving `MCU_INLINE_MAX_BYTES = 4096` in `ir.rs:614` for `InlineStr`/`InlineBuf`).
4. **Slice 2A-2:** Restore `Tier 0` `check` latency below `100.0 ms` (`< 10 ms` advisory target) using `<= 25`-line `mode = "blob"` stubs.
5. **Slice 2A-2:** Enable probed ISO C23 `#embed` for `RawBytes >= 4,096 B` with content-addressed `.sn-embed/<sha256>.bin` staging and one C11 fallback array.
6. **Slice 2A-2:** Reject unbound, misplaced, or tampered `srx_blob_*` stubs fail-closed in compiler and verifier flows.
7. Keep strict ISO `C11 ∩ C23` and `ADR-0011` `-std=c++23` parity, `LLGUIDANCE_EBNF`, `G15` (`<= 2,000` tokens), and `SRX_ABI_VERSION 1u` unchanged.

## Non-Goals

* Implementing either slice before `G8` (`SN-DEF-008`) and `SN-DEF-007` close, or editing retiring `crates/srx-sn/` (`ADR-0009`).
* Changing `LLGUIDANCE_EBNF`, `.sn` grammar, `sn.toml`, `sn.lock` (`schema_version = 1`), or `.map.yaml` (`schema_version = 2`).
* Adding `dfa` (deterministic finite automaton), `json`, `toml`, or `sql_schema` kinds (Phase 2B/2C scope).
* Using `#embed` for `csv` POD structs (structs emit portable C11 brace literals for endianness and strict-aliasing safety).
* Running `mode = "blob"` inside `stage0_min.c` (bootstrap seed stays strictly `mode = "inline"`).
* Allowing arbitrary plugins, `__load`, implicit manifest discovery, `Secret<T>`, or `@crypto_leaf` payloads (`SN-INV-01`, `G17.3`).

---

## Critical User Journeys (CUJs)

### CUJ 1: Fast `mode = "blob"` Package Round-Trip (`Slice 2A-2`)

* **Given**: A `host-os-slab` package (`max_total_rodata_bytes = 262144`) sets `mode = "blob"` on `raw_128k` (`131,072 B`) and `csv_2048x32_mixed` (`131,072 B`, sum `= 262,144 B`).
* **When**: The author runs `sn-asset-gen sn.assets.toml`, then `pkg-check --assets-manifest sn.assets.toml`, `pkg-emit-c11 --assets-manifest sn.assets.toml`, and `pkg-emit-wasm --assets-manifest sn.assets.toml`.
* **Then**: Each stub is `<= 25` lines and passes `Tier 0` `check` inside `G1` (`< 10 ms` target). C11, C23 (`#embed` active), C++23, and `wasm32` binaries emit identical checksums (`G10`).

### CUJ 2: Full `65,536 B` `McuStaticVault` Asset on `RP2350` Microcontroller

* **Given**: A `profile = "mcu-static-vault"` package holds a `65,536 B` `raw_bytes` asset (either `inline` in `2A-1` or `blob` in `2A-2`).
* **When**: The package compiles with `arm-none-eabi-gcc -ffreestanding -fstack-usage`.
* **Then**: The byte array lands in XIP Flash `.rodata`, `lut_byte(idx)` uses `<= 64 B` of caller stack frame, and static SRAM stays `<= 256 KiB` (`G5`).

### CUJ 3: Fail-Closed Rejection of Unbound, Misplaced, or Tampered Stubs

* **Given**: A caller runs `pkg-emit-c11`, `pkg-emit-wasm`, single-file `check`/`emit-c11`/`emit-wasm`, or `sn-verify` without `--assets-manifest`, mutates `assets/lut.bin` without regenerating, or places `extern fn srx_blob_*` outside `[[asset]].out`.
* **When**: The compiler or verifier processes the input.
* **Then**: `srx-sn` exits `1` with `BLOB_UNBOUND_STUB` or `BLOB_DIGEST_MISMATCH` before emitting any C or WASM output. `sn-verify` fails closed with its documented error exit code (`2`).

### CUJ 4: `wasm32` CSV Struct-Array Interning (`Slice 2A-1` & `2A-2`)

* **Given**: A package holds `csv_4096x32_mixed` (`262,144 B` logical, `64 B/row` exact).
* **When**: `Backend Tier 2` emits `.wasm` and `node` executes `sn_<name>_row(idx)`.
* **Then**: Section 11 holds one `262,144 B` active data segment. Total `.wasm` stays `<= 270 KiB` (down from `3.43 MB`). Reads load linear memory directly with zero full-array shadow-stack copy.

---

## Technical Plan (Architecture)

### 0. End-to-End Data Flow and Mode × Backend Matrix

```mermaid
flowchart LR
    CONST["Pure ConstIr arrays"] --> IR["ModuleIr (static_blobs + consts)"]
    TOML["sn.assets.toml (mode=blob)"] --> GEN["sn-asset-gen (single parser owner)"]
    SRC["assets/* (raw_bytes / csv)"] --> GEN
    GEN --> STUB["src/gen/**/*.sn (<=25 lines, v2 header)"]
    TOML --> HOST["Host wrapper (--assets-manifest, ! {Io})"]
    SRC --> HOST
    STUB --> HOST
    HOST --> IR
    IR --> VER["pkg_declared_externs + tools/sn-verify"]
    IR --> DCE["DCE phase (reachability prune)"]
    IR --> T1["Backend Tier 1: static const"]
    T1 --> EMB["RawBytes >=4KiB: .sn-embed/<sha256>.bin + #embed"]
    EMB --> CCD["CcToolchain (--embed-dir probe)"]
    IR --> T2["Backend Tier 2: Section 11 + single-elem load"]
```

| Asset Kind & Mode | `Tier 0` Check | `Backend Tier 1` (C11 / C++23) | `Backend Tier 1` (C23 `Clang 19+`/`GCC 15+`) | `Backend Tier 2` (`wasm32`) |
| :--- | :--- | :--- | :--- | :--- |
| `raw_bytes`, `inline` (`v1` default) | Inline array | File-scope `static const` (`2A-1`) | File-scope `static const` (`2A-1`) | Section 11 + scalar load (`2A-1`) |
| `csv`, `inline` (`v1` default) | Inline struct array | File-scope `static const` struct literals (`2A-1`) | File-scope `static const` struct literals (`2A-1`) | Section 11 POD + single-row `sret` (`2A-1`) |
| `raw_bytes`, `blob` (`2A-2`) | `<= 25`-line stub | `static const` `#else` brace array | `#embed "<sha256>.bin"` if `>= 4,096 B` | Section 11 + scalar load |
| `csv`, `blob` (`2A-2`) | `<= 25`-line stub | `static const` struct literals | `static const` struct literals (no `#embed`) | Section 11 POD + single-row `sret` |

`mode = "inline"` stays the default. Switching `inline` → `blob` is a **breaking API change**: `blob` stubs export `<NAME>_LEN`/`<NAME>_ROW_COUNT` and `<name>_byte`/`<name>_row` only, removing direct `pub const <NAME>_BYTES` and `pub const <NAME>_ROWS` arrays. Rolling back `blob` → `inline` is backward-compatible.

---

### 1. Slice 2A-1A — File-Scope `static const` `.rodata` Lowering (`Backend Tier 1`)

Today `crates/srx-sn/src/c11.rs:4450–4475` expands every `Expr::ArrayLit` into per-element stack stores. `c11.rs:3939–3948` recursively re-lowers `ConstIr` references inside functions. Slice 2A-1A hoists eligible arrays at module scope inside the post-`G8` Tier 1 C emitter:

1. **Eligible items:** Every `StaticBlobIr` (`2A-2`) and every `ConstIr` of type `IrTy::Array(elem, len)` whose value tree holds only constant scalars, unit enums, arrays, or POD structs. Reject calls, effects, and `Secret<T>`.
2. **Fixed-length identifiers:** Emit `static const <cty> sn_const_<mod_tag>_<idx> = { ... };` (for `ConstIr`) and `static const <cty> sn_blob_<mod_tag>_<idx> = { ... };` (for `StaticBlobIr`). Derive `<mod_tag>` as the 6-hex `mod_tag_24` (`c11.rs:925`). Fixed-length names stay `<= 24` chars, well inside ISO C11 §5.2.4.1's `63`-char internal/macro limit, and avoid collisions between `ConstIr` and blobs.
3. **Line-length and literal hygiene:** Wrap brace-list initializers at `16` bytes per line (`<= 4,095` chars/line, ISO C11 §5.2.4.1). Keep `pub struct <PascalName>Row` fields unprefixed per [c23-backend.md](./c23-backend.md). Format nested `[U8; K]` fields as `{ { 0x61u, ... } }` and `I64::MIN` as `(-9223372036854775807LL - 1LL)`.
4. **Access and borrow lowering:** Lower `Expr::Index` on a hoisted `ConstIr` array to `sn_const_<mod_tag>_<idx>.data[idx]`. Lower `srx_blob_<pkg>_<name>_*` calls to `sn_blob_<mod_tag>_<idx>[idx]`. If a caller takes `&CONST_ARR` or copies a whole `ConstIr` array by value, pass the `static const` object directly or copy into a local temp only at that call site. Preserve `requires` and bounds checks verbatim.
5. **Stack and Flash note:** `static const` tables land in XIP Flash `.rodata` on `RP2350`, removing `v1`'s `<= 4,096 B` stack limit for `raw_bytes` and narrow structs. Returning a wide `CsvPodStruct` (up to `2,048 B` for `32 × [U8; 64]`) by value still uses `elem_sz` bytes on the caller frame. Note that `65,536 B` and `262,144 B` exceed ISO C11 §5.2.4.1's `65,535 B` minimum hosted object size, though GCC, Clang, MSVC, and `arm-none-eabi-gcc` accept them.

---

### 2. Slice 2A-1B — `Backend Tier 2` (`wasm32`) POD Interning and Single-Element Loads

Today `crates/srx-sn/src/wasm.rs:1929–1971` (`try_const_scalar_array_bytes`) interns scalar arrays only. `wasm.rs:4266–4284` copies the entire array onto the `[0, 524288)` shadow stack via `emit_memcpy`. Slice 2A-1B updates the post-`G8` Tier 2 WASM emitter:

1. **Single POD serializer (`try_const_pod_array_bytes`):**
   * Accept `IrTy::Named(struct_name)` whose fields are recursively scalar (`Bool`, `U8`–`U64`, `I8`–`I64`, `F32`, `F64`, unit `enum`), fixed array of POD, or nested POD struct. Reject `Ref`, `Handle`, `Secret`, `Str`, `Bytes`, and non-POD tagged unions.
   * Allocate a zeroed byte vector of size `count * elem_sz` (`elem_sz` from `layout_of`, matching `crates/sn-asset-gen/src/csv.rs:24–31`). Write each field in little-endian byte order (`Bool` = `0x00`/`0x01`) so padding bytes stay `0x00`.
   * Reuse this same serializer for `StaticBlobIr` `CsvPodStruct` bytes (`2A-2`) so there is one canonical layout encoder.
2. **Absolute address and alignment (`intern_rodata`):**
   * `ModuleCtx::intern_rodata` (`crates/srx-sn/src/wasm.rs:249–266`) **already adds `DATA_SEGMENT_BASE` (`524,288`)** and returns the absolute linear-memory address `data_off`. Emit `i32.const data_off` directly (never `DATA_SEGMENT_BASE + data_off`).
   * Pad `intern_rodata` to `elem_align.max(8)` bytes so `I64`/`F64` loads align naturally.
3. **Unconditional bounds check and single-element access:**
   * Even under `--contracts=erase`, emit an unsigned bounds check (`idx >= count -> unreachable`, preventing `i32.mul` wraparound into `[0, 524288)` shadow stack for wide structs) and add `idx * elem_sz` in `i64`/`i32` checked arithmetic.
   * For `RawBytes` (`U8`), emit `i32.load8_u` directly (zero shadow-stack copy).
   * For `CsvPodStruct`, copy **one row (`elem_sz` bytes)** via `emit_memcpy(sret_or_slot, src_addr, elem_sz)` so callers returning or mutating a row never alias the `.rodata` data segment.
4. **Dynamic page and `studio_wasm` limits:**
   * Keep `wasm.rs:703–736` unchanged (`min_pages = MIN_MEM_PAGES.max(needed_pages)` with `DIAG_WASM_RODATA_TOO_LARGE` above `host_preset.max_mem_pages()`). Note `HostPreset::SbcTight` caps at `128` pages (`8 MiB`) and `DesktopCli` at `256` pages (`16 MiB`).
   * `raw_256k` (`262,144 B`) + `csv_4096x32_mixed` (`262,144 B`) + `DATA_SEGMENT_BASE` (`524,288 B`) equals `1,048,576 B` (`16` pages exact), leaving zero spare bytes before `min_pages` grows to `17+`.
   * Reject `static_blobs` or check overlap against `studio_layout` (`wasm.rs:706–713`, `STUDIO_IN_PTR = 786,432` in `compiler/srx-sn/src/studio_wasm.sn:33`) under `studio_v1` mode.
   * Note `csv` schemas allow `4,096 × 32` up to `8 MiB` (`32 × [U8; 64]`); only schemas averaging `<= 64 B/row` fit `HOST_MAX_RODATA_BYTES = 262,144`.

---

### 3. Slice 2A-2A — `StaticBlobIr` Binding and Single Parser Owner

#### Manifest Extension (`sn.assets.toml`)

Add `"mode"` to the allowed `[[asset]]` keys (`crates/sn-asset-gen/src/manifest.rs:429–437`):

* `mode`: optional `"inline"` (default) or `"blob"`. Other values fail closed with `ASSET_INVALID_SPEC`.
* Computed input bytes (`raw_bytes`) or aligned rodata bytes (`csv`) must satisfy `1 <= rodata_bytes <= max_rodata_bytes` (`65,536 B` MCU / `262,144 B` host). Reject `0`-byte and `0`-row inputs.
* Reject `|`, `=`, and whitespace inside `src` when `mode == "blob"` (prevents comment-header field injection; `security.rs:274–305` currently permits them).

#### Stub `.sn` Format (`<= 25` lines, Unchanged Grammar)

`sn-asset-gen` writes a `v2` stub header line (header format version, distinct from repo `VERSION = 0.0.1`). `srx-sn fmt` preserves line 1 verbatim when it starts with `// sn-asset-gen v2 |`.

```text
// sn-asset-gen v2 | name=lut | kind=raw_bytes | mode=blob | src=assets/lut.bin | src_sha256=<64-hex> | blob_sha256=<64-hex> | elem_size=1 | elem_align=1 | count=262144 | rodata_bytes=262144

pub const LUT_LEN: U32 = 262144

@trusted_extern @no_trap
extern fn srx_blob_pkg_lut_byte(idx: U32) -> U8 ! {}

@no_trap
pub fn lut_byte(idx: U32) -> U8 ! {} requires idx < LUT_LEN else 0 {
    srx_blob_pkg_lut_byte(idx)
}
```

For `csv`, `sn-asset-gen` writes the same 11-key header (`elem_size=<N> | elem_align=<M> | count=<R> | rodata_bytes=<R*N>`) where natural C11 alignment follows `align = min(size, 8)` (`LP64`, `AAPCS`, `wasm32`):

```text
// sn-asset-gen v2 | name=tbl | kind=csv | mode=blob | src=assets/tbl.csv | src_sha256=<64-hex> | blob_sha256=<64-hex> | elem_size=64 | elem_align=8 | count=4096 | rodata_bytes=262144

pub struct TblRow {
    ...
}

pub const TBL_ROW_COUNT: U32 = 4096

@trusted_extern @no_trap
extern fn srx_blob_pkg_tbl_row(idx: U32) -> TblRow ! {}

@no_trap
pub fn tbl_row(idx: U32) -> TblRow ! {} requires idx < TBL_ROW_COUNT else srx_blob_pkg_tbl_row(0) {
    srx_blob_pkg_tbl_row(idx)
}
```

* **Package-qualified symbol:** `srx_blob_<pkg_tag>_<name>_byte|row` (using the package's `mod_tag_24` or canonical pkg tag) prevents cross-package aliasing/conflicts because `crates/srx-sn/src/pkg.rs:1786–1834` keeps `extern fn` names unmangled.
* **Fallback contract verification:** Stage 2 must verify (and test) `fallback_expr_matches_ty` (`ir.rs:6900–6950`) and `sn-verify`'s `analyzer.rs` accept `srx_blob_*` calls inside `requires ... else`.

#### Single Parser Owner & Host I/O Seam

Because `.sn` compiler code cannot perform ambient filesystem I/O (`SN-P03`) or assume Rust `std` primitives (`O_NOFOLLOW`, `Vec<u8>`), **the host wrapper invokes `sn-asset-gen` as the single canonical parser** (zero duplicated TOML/RFC-4180 CSV parsers across Rust and `.sn`):

1. `sn-asset-gen` opens `--assets-manifest <path>` and each `src` via `open_regular_confined` (`crates/sn-asset-gen/src/security.rs`, `O_NOFOLLOW | O_NONBLOCK`, ancestor symlink walk, `fstat` `(dev, ino)` match, capped read), runs `scan_k_inv_12` (noting binary `AKIA`/`ASIA` false-positive risk per `tables.rs:124–125`) and `scan_no_crypto_leaf`, and produces one verified in-memory/temp binary bundle (or typed row stream for `csv`).
2. `ModuleIr` (in post-`G8` `compiler/srx-sn/`, mirroring `crates/srx-sn/src/ir.rs:591`) adds `pub static_blobs: Vec<StaticBlobIr>`. Each `StaticBlobIr` stores **one canonical representation** (`BlobPayload::RawBytes(Vec<u8>)` or `BlobPayload::CsvRows(Vec<BlobRow>)`, where `CsvPodStruct` feeds both C11 literals and `try_const_pod_array_bytes` for `blob_sha256`/`wasm32` — zero duplicate serializers). Fields use fixed widths: `name`, `stub_symbol`, `src_rel_path`, `out_rel_path`, `mod_tag`, `elem_ty`, `elem_size: U32`, `elem_align: U32`, `count: U32`, `src_sha256`, `blob_sha256`, `payload`.

#### Binding, Pre-Merge Confinement, `allow_extern`, and Verifier Rules

All binding steps run inside `check_package_with_overlays` (post-`G8` equivalent) **before** `check_package_capabilities` (`crates/srx-sn/src/pkg.rs:2777`):

1. **Pre-merge confinement:** Before merging modules (`pkg.rs:163–169`), record each `extern fn`'s origin relative path. Reject any `srx_blob_*` declared without `--assets-manifest`, outside exact `[[asset]].out` match (canonical relative path under `src/gen/**.sn`, rejecting `..` and handling case folding), or called outside its wrapper function with `BLOB_UNBOUND_STUB`.
2. **Header + AST + digest check:** Parse line 1 strictly (exact 11 keys, fixed order, no duplicates/unknowns). Match `[[asset]]` by `(name, out)`. Recompute `src_sha256` and `blob_sha256` from verified bytes. Also verify the **parsed AST**: `LEN`/`ROW_COUNT` literal `== count`, exact `@trusted_extern @no_trap` attrs, exact `extern fn` signature, and exact struct field names/types/order. Reject header/AST/digest drift with `BLOB_DIGEST_MISMATCH`.
3. **Layout check:** Reject `layout_of(elem_ty) != (elem_size, elem_align)` with `BLOB_LAYOUT_MISMATCH`. Validate `count >= 1` and `bytes.len() == count.checked_mul(elem_size)`.
4. **`allow_extern = false` and trust accounting:** Filter bound `srx_blob_*` symbols out of **both** `cap_meta.pkg_declared_externs` (`pkg.rs:1790–1794, 2621–2633`) **and** `ModuleIr.externs` (plus `extern_effects` / `extern_attrs_hash`) on root and dependency packages. Thus `allow_extern = false` passes and `trusted_extern = 0`.
5. **Verifier & zero-oracle worker (`tools/sn-verify` + `crates/sn-verify`):**
   * Extend `VerifyWorkerRequest` (`crates/sn-verify/src/worker_bridge.rs:64–76`, keeping `assets_manifest: Option<PathBuf>` optional in schema `v1` or bumping to `v2`), `VerifyConfig` (`lib.rs:451–460`), and `sn-verify` CLI (`pkg-check`, `emit-smt2`). Single-file `sn-verify check` fails closed on `srx_blob_*`.
   * Give bound `srx_blob_*` calls an explicit verifier summary in `analyzer.rs` (pure total `@no_trap` lookup when `idx < count`; fallback/trap semantics for `idx >= count` matching emitted unconditional bounds checks).
6. **Dead-code elimination (`dce.rs:101`):** Retain a `StaticBlobIr` only if a reachable function calls its `stub_symbol`. Prune unused blobs before staging `.sn-embed/` or writing WASM data segments.

#### CLI Coverage & Ecosystem Tool Compatibility

| Command / Tool | `--assets-manifest` | Behavior with `mode = "blob"` |
| :--- | :--- | :--- |
| `pkg-check`, `pkg-emit-c11`, `pkg-emit-wasm` | Supported (relative to `sn.toml` parent; reject duplicate flag) | Binds & verifies blobs. `--locked` pins `src/gen/*.sn` only (run `sn-asset-gen --check` in CI). |
| Single-file `check`, `emit-c11`, `emit-wasm` | Not supported | Unconditionally rejects `srx_blob_*` with `BLOB_UNBOUND_STUB` (exit `1`). |
| `sn-verify pkg-check` / `emit-smt2` | Supported (passes through `worker_bridge.rs`) | Binds via worker; fails closed (`exit 2`) if missing/unbound. |
| `sn-reg pack` | Not supported in Phase 2A | Rejects `mode = "blob"` packages until a future `SN-BUNDLE-V2` RFC adds binary assets. |
| `sn-lsp` / `worker.rs` | Optional follow-up flag | Requires `--assets-manifest` in workspace config; otherwise reports `BLOB_UNBOUND_STUB`. |
| `cas-index` / `cas-patch` | Not supported | `src/gen/*.sn` stubs are read-only for `edit-CAS`; patching fails with `BLOB_UNBOUND_STUB`. |

#### New Diagnostics (`crates/srx-sn/src/catalog.rs` + `.srx/reference-facts.yaml`)

All diagnostic text passes through `sanitize_stderr_text` before printing. `FixKind` uses `srx-sn` snake_case wire strings (`mechanical`, `pqc_unsafe`; note `pqc_unsafe` sets `requires_human_approval() == true` in `frontend.rs:84–92`).

| Code | FixKind | `srx-sn` Exit | `sn-verify` Exit | Trigger |
| :--- | :--- | ---: | ---: | :--- |
| `BLOB_UNBOUND_STUB` | `mechanical` | `1` | `2` | `srx_blob_*` without `--assets-manifest`, outside exact `[[asset]].out`, missing from manifest, or called outside wrapper. |
| `BLOB_DIGEST_MISMATCH` | `mechanical` | `1` | `2` | Recomputed `src_sha256`/`blob_sha256` or parsed AST differs from stub header (matches `ASSET_STALE_OUTPUT` severity). |
| `BLOB_LAYOUT_MISMATCH` | `mechanical` | `1` | `2` | Compiler `layout_of(elem_ty)` differs from header `elem_size` / `elem_align`. |
| `BLOB_EMBED_STAGE_FAIL` | `mechanical` | `3` | — | I/O error creating `0o700` `.sn-embed/` dir or writing `<sha256>.bin` atomically. |

---

### 4. Slice 2A-2B — Probed ISO C23 `#embed` (`RawBytes >= 4,096 B` Only)

Slice 2A-2B activates `#embed` only for `StaticBlobIr` with `kind == RawBytes` and `count >= 4,096` (threshold inherited from [c23-backend.md](./c23-backend.md); Phase 1.5 swept `32`/`64`/`256 KiB` only). `CsvPodStruct` stays C11 struct literals for endianness and strict-aliasing safety.

#### Exact Emitted C Guard (`ISO C11 ∩ C23` + `ADR-0011` `-std=c++23`)

```c
#define SN_USE_EMBED_b0a1b2c_0 0
#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L && defined(__has_embed) && defined(__STDC_EMBED_FOUND__)
#if __has_embed("13e1764862c2541779640bc83a0a6eb1f8b6ba78965ebc772bc1254fb7c522da.bin") == __STDC_EMBED_FOUND__
#undef SN_USE_EMBED_b0a1b2c_0
#define SN_USE_EMBED_b0a1b2c_0 1
#endif
#endif

static const uint8_t sn_blob_0a1b2c_0[262144u] = {
#if SN_USE_EMBED_b0a1b2c_0
#embed "13e1764862c2541779640bc83a0a6eb1f8b6ba78965ebc772bc1254fb7c522da.bin"
#else
    0x0du, 0x32u, /* ... wrapped at 16 bytes/line ... */
#endif
};
```

* `SN_USE_EMBED_b<6hex>_<idx>` stays `<= 24` chars (well inside C11's `63`-char limit).
* Under **C11**, **C++23** (`__STDC_VERSION__` undefined), or direct `clang -std=c23` without `--embed-dir`, it selects the `#else` C11 brace array with zero warnings under `-pedantic-errors -Werror`.
* Under **C23 with `--embed-dir`** (`Clang 19+`, `GCC 15+`, `clang-cl`), `#embed` activates (`34.66%`–`64.56%` faster compile `p50` on Apple Clang 21).

#### Content-Addressed Staging & `CcToolchain` Probing

1. **Staging directory:** `pkg-emit-c11` creates `<out-dir>/.sn-embed/` (adding `#[cfg(unix)]` `DirBuilderExt::mode(0o700)` and verifying existing dir `mode & 0o077 == 0`; Windows uses private per-user ACLs). Note `<out-dir>/.sn-embed/<64-hex>.bin` adds `78` chars toward Windows `MAX_PATH`. Write each active `RawBytes >= 4,096 B` blob atomically (`O_NOFOLLOW | O_NONBLOCK`), re-hashing pre-existing files and pruning stale `<old_sha256>.bin` files.
2. **Driver-specific probing (`CcToolchain`):** Put the cached probe (`OnceLock`/map keyed by `(bin, c_std)`) on **`CcToolchain`** (`crates/sn-xtask/src/cc_driver.rs:116–120`), not stateless enum `CcDriver` (`cc_driver.rs:19–26`). Run the probe **only** when `c_std == CStd::C23 && driver != CcDriver::MsvcCl`:
   * `GnuClang`: `cc -std=c23 --embed-dir=<empty_0700_tmp> -x c -E -` on stdin `#if !defined(__has_embed)\n#error no_embed\n#endif`.
   * `ClangCl`: `clang-cl /clang:-std=c23 /clang:--embed-dir=<empty_0700_tmp> /Tc /E -` (per `cc_driver.rs:422–432`).
   * Pass `--embed-dir=<abs_dir>` (`GnuClang`) or `/clang:--embed-dir=<abs_dir>` (`ClangCl`) only when probe exits `0`.
3. **Zero `.map.yaml` v2 drift:** Do not modify `.map.yaml` (`schema_version = 2`, frozen in `c23-backend.md`). `pkg-emit-c11` prints the basename-only staged file count in its summary output.

---

## Risks and Mitigations

| Risk | Impact | Likelihood | Mitigation |
| :--- | :--- | :--- | :--- |
| **TOCTOU between emit hash check and `cc` `#embed` read.** | High | Low | Stage verified bytes in `<out-dir>/.sn-embed/<sha256>.bin` (`0o700` Unix dir, `O_NOFOLLOW`). Never pass `assets/` as `--embed-dir`. |
| **Unbound `srx_blob_*` compiles to silent zeros.** | High | Low | Reserve `srx_blob_*` prefix pre-merge; fail closed with `BLOB_UNBOUND_STUB` in compiler and `sn-verify`. |
| **Duplicate `ConstIr`/blob layout drift across Rust & `.sn`.** | High | Medium | Single canonical `CsvRows` + shared `try_const_pod_array_bytes`; verify `layout_of` (`BLOB_LAYOUT_MISMATCH`) + cross-crate layout test in `sn-xtask`. |
| **`wasm32` `idx * elem_sz` wraparound under `--contracts=erase`.** | High | Medium | Emit unconditional unsigned `idx >= count -> unreachable` before offset multiply/load even when contracts are erased. |
| **Header comment vs. AST tampering or `|` injection.** | High | Low | Reject `|`, `=`, whitespace in `src` under `mode = "blob"`, parse 11 fixed keys strictly, and verify parsed AST matches manifest and digests. |
| **Unmeasured `GCC 15` and `MSVC` `#else` fallback latency.** | Medium | Medium | Benchmark both in CI before making `mode = "blob"` default for `csv`. |
| **Big-endian or strict-aliasing UB from `#embed` on structs.** | High | Low | Restrict `#embed` strictly to `RawBytes` (`uint8_t[]`). |
| **`K-INV-12` false positives on binary blobs (`AKIA`/`ASIA`).** | Medium | Medium | Fail closed with `ASSET_SECRET_LEAK` matching `v1` (`tables.rs:124–125`); document for binary review. |

## Alternatives Considered

* **Binary bytes inside `.sn` `U64` arrays:** Rejected. Phase 1.5 measured `raw_256k_u64` at `688,637 B` `.sn` (`130.703 ms` `p99`, breaching `G1`) and `1.94 MB` `.c` (`> 20 s` timeout).
* **Implicitly read `sn.assets.toml` without `--assets-manifest`:** Rejected. Violates `SN-P03` / `SN-AF-010` and `ADR-0006`.
* **`#embed` on `CsvPodStruct` with `memcpy` cast:** Rejected. Breaks big-endian targets and risks compiler padding mismatch.
* **Retrofit `StaticBlobIr` into retiring `crates/srx-sn/`:** Rejected. Violates `ADR-0009` and risks delaying `G8`.
* **Bump `.map.yaml` to `schema_version = 3` for staged `.sn-embed/` paths:** Rejected. `.sn-embed/<sha256>.bin` is content-addressed and self-describing.

---

## Non-Functional Requirements

* **Determinism (`SN-P04`, `ADR-0006`):** Content-addressed `.sn-embed/<sha256>.bin`, zero-filled padding, sorted `[[asset]]`, and explicit `--assets-manifest`.
* **Security (`SN-INV-01`, `K-INV-12`):** `O_NOFOLLOW | O_NONBLOCK`, ancestor walk, `fstat` `(dev, ino)` check, Unix `0o700`/`0o600`, sanitized stderr, zero `Secret<T>`/`@crypto_leaf`.
* **Budgets:**
  * `Tier 0` `G1` gate: `p99 <= 100.0 ms` (`< 10 ms` advisory target for `mode = "blob"` stubs).
  * `McuStaticVault` `G5`: `<= 64 B` caller frame for `raw_bytes` / narrow structs, `<= 65,536 B` Flash, `<= 256 KiB` SRAM.
  * `wasm32`: `csv_4096x32_mixed` `<= 270 KiB` (down from `3.43 MB`); `studio_v1` capped at `262,144 B` combined rodata.
  * `stdlib-index` (`G15`): `<= 2,000` tokens.
* **Rollback:** Switch `mode = "inline"` and re-run `sn-asset-gen` + `pkg-lock`. `SRX_ABI_VERSION` stays `1u`.

## Detailed Implementation Plan (Post-`G8` & Post-`SN-DEF-007`)

All items preserve frozen counts (`.srx/gates.yaml`: `18 + 7`, `.srx/c11-toolchains.yaml`: `6`, `bench/llm/tasks.yaml`: `30`, `SRX_ABI_VERSION 1u`). `dossiers/` count is a coordination surface. Dated snapshot (`2026-12-31`): live catalog holds `25` dossiers.

### Slice 2A-1 (Zero New CLI, Manifest, or Diagnostics)

* **Post-`G8` Tier 1 C emitter (planned `compiler/srx-sn/` module):** Hoist pure `ConstIr` arrays to `static const sn_const_<mod_tag>_<idx>` (`16` bytes/line, `<= 4,095` chars/line, `I64::MIN` + nested `[U8; K]` formatting). Rewrite `Expr::Index` directly.
* **Post-`G8` Tier 2 WASM emitter (planned `compiler/srx-sn/` module):** Add `try_const_pod_array_bytes` (zeroed LE padding), `elem_align.max(8)` alignment in `intern_rodata`, absolute `data_off` loads, unconditional `idx >= count -> unreachable`, `i32.load8_u` for `RawBytes`, single-row `sret` copy for `CsvPodStruct`, and `studio_v1` overlap check.

### Slice 2A-2 (`mode = "blob"`, `StaticBlobIr`, and Probed C23 `#embed`)

* **`crates/sn-asset-gen/src/{manifest,raw_bytes,csv,emit,security}.rs` (Modify):** Add `AssetMode { Inline, Blob }`, `"mode"` key allowlist, `|`/`=`/whitespace rejection in `src` under `Blob`, canonical LE `CsvRows` serializer, 11-key `v2` header, package-qualified `srx_blob_<pkg>_<name>_*` stub emission, and `DirBuilderExt::mode(0o700)` helper. Update `crates/sn-asset-gen/tests/asset_gen.rs`.
* **Post-`G8` frontend/IR/host-wrapper/DCE (planned `compiler/srx-sn/` modules):** Add `StaticBlobIr` (`BlobPayload::RawBytes | CsvRows`), pre-merge `[[asset]].out` confinement, strict 11-key header + AST + digest check, `BLOB_*` diagnostics (`catalog.rs` + `.srx/reference-facts.yaml`), pre-`check_package_capabilities` filtering from `pkg_declared_externs` + `ModuleIr.externs`, `fmt` line-1 preservation, `requires ... else` extern-call check, and DCE blob pruning.
* **`tools/sn-verify` & `crates/sn-verify/src/{lib,main,worker_bridge,analyzer}.rs` (Modify):** Add optional `assets_manifest: Option<PathBuf>` to `VerifyWorkerRequest` and `VerifyConfig`, pure total `@no_trap` summary for bound `srx_blob_*`, fail-closed unbound rejection.
* **Post-`G8` Tier 1 C emitter & `crates/sn-xtask/src/cc_driver.rs` (Modify):** Emit `SN_USE_EMBED_b<6hex>_<idx>` guard + `#embed "<sha256>.bin"` + `#else` fallback for `RawBytes >= 4,096 B`. Stage `.sn-embed/<sha256>.bin` (`0o700` Unix, `O_NOFOLLOW`, orphan GC). Add cached driver-native `--embed-dir` probe on `CcToolchain` (`c_std == C23` only; `/clang:--embed-dir=...` for `ClangCl`).
* **`crates/sn-xtask/src/bench_asset_gen.rs` & cross-crate layout test (Modify):** Add `mode = "blob"` benchmark fixtures and cross-crate `CsvPodStruct` layout parity tests.

### Verification Plan

* `cargo test --manifest-path crates/sn-asset-gen/Cargo.toml` (`inline` compat, `blob` stubs, `|` injection reject, `0`-row reject, `blob_sha256` stability).
* `cargo test --manifest-path crates/sn-verify/Cargo.toml` and `--no-default-features` (worker bridge `--assets-manifest`, `trusted_extern = 0`, unbound stub reject).
* `cargo test --manifest-path crates/sn-xtask/Cargo.toml` (cross-crate layout parity, `CcToolchain` probe unit tests for `GnuClang`/`ClangCl`/`MsvcCl`/`Cpp23`).
* Negative/boundary matrix: `BLOB_UNBOUND_STUB` (missing manifest, wrong dir, direct call outside wrapper, single-file mode), `BLOB_DIGEST_MISMATCH` (tampered asset + header-vs-AST desync), `BLOB_LAYOUT_MISMATCH`, `BLOB_EMBED_STAGE_FAIL` (symlink `.sn-embed/`), `allow_extern = false`, DCE pruning, `4,095 B` vs `4,096 B` `#embed` threshold, `I64::MIN` + `[U8; 64]` + `Bool` parity, and `wasm32` `idx >= count` trap under `--contracts=erase`.
* `cargo xtask bench asset-gen --iters 10 --warmup 2` confirming `G1` (`p99 <= 100 ms`), `sn_c11_o2 < 1 s` on `raw_256k`, `#embed` active on `Clang 19+`/`GCC 15+` (fallback on `GCC 14`/`MSVC`/`C++23`), and `csv_4096x32_mixed` `.wasm <= 270 KiB`.
* `RP2350` `arm-none-eabi-gcc -ffreestanding -fstack-usage` (`<= 64 B` frame on `65,536 B` `raw_bytes`) and `10,000`-sample `G10` parity across C11, C23, C++23, MSVC, and `wasm32`.
* `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask docs check`, `plan check`, `agents check`, `gates check`, `gates check-oracle-soak`, `site check`, and `hook pre-commit`.

## Additional Resources

* [sn-asset-gen RFC (`v1`)](./rfc-sn-asset-gen.md) — Implemented offline generator and `sn.assets.toml` baseline.
* [Phase 1.5 Benchmark Receipt](./rfc-sn-asset-gen-bench.md) — Empirical `macos-aarch64` receipt backing the `go` verdict.
* [Phase 2A Goldfish Review Report](./rfc-sn-asset-gen-phase2a-review.md) — Consolidated 5-stage review and resolution ledger.
* [C23/C++23 Backend Design](./c23-backend.md) — `ADR-0011` polyglot rules and probed C23 `#embed` baseline.

---

*Drafted and remediated with EGM*
