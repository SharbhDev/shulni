# Goldfish Review Report — `design/rfc-sn-asset-gen-phase2a.md`

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Resolved
* **Date:** `2026-12-30`
* **Standard:** ASD-STE100 Issue 9
* **Target:** [rfc-sn-asset-gen-phase2a.md](./rfc-sn-asset-gen-phase2a.md) (promoted `Draft` -> `Proposed`)

---

## Summary

Five parallel Goldfish reviewers audited `design/rfc-sn-asset-gen-phase2a.md` against the live repository (`1a4ecfb0`). Every Blocker, Major, and Nit is resolved directly inside the RFC.

| Stage | Reviewer Role | Blockers | Majors | Nits | Status |
| :--- | :--- | ---: | ---: | ---: | :--- |
| Stage 5 | Zoom Out | 2 | 5 | 6 | Resolved |
| Stage 6 | Comprehension | 3 | 5 | 2 | Resolved |
| Stage 7 | Hostile Critic | 5 | 7 | 4 | Resolved |
| Stage 8 | Intermediate Zoom Out | 3 | 7 | 5 | Resolved |
| Stage 9 | Implementation Readiness | 6 | 8 | 5 | Resolved |

Deduplicated total after cross-stage consolidation: **`9` Blockers**, **`11` Majors**, **`7` Nits** — all resolved.

---

## Resolved Blockers (`9`)

| ID | Stages | Finding | Resolution in `rfc-sn-asset-gen-phase2a.md` |
| :--- | :--- | :--- | :--- |
| **B1** | S5, S6, S8, S9 | `compiler/srx-sn/src/{ir,dce,emit_c11,emit_wasm}.sn` do not exist today; `stage0_entry.sn:37–50` sets `SubWasm => false`. | Overview and Implementation Plan explicitly clarify `crates/srx-sn/` (read-only oracle) vs. planned post-`G8` `compiler/srx-sn/` modules, and keep `stage0_min.c` strictly `mode = "inline"`. |
| **B2** | S5, S6 | Duplicated TOML/CSV parsing and host I/O assumed inside `.sn` compiler code. | §3 designates `sn-asset-gen` (via explicit host wrapper under `! {Io}`) as the single canonical parser owner, and stores one canonical representation (`BlobPayload::RawBytes | CsvRows`). |
| **B3** | S7, S8, S9 | Stripping `ModuleIr.externs` does not satisfy `allow_extern = false` (`pkg.rs:1790–1794, 2621–2633` checks `cap_meta.pkg_declared_externs`). | §3 step 4 binds inside `check_package_with_overlays` before `check_package_capabilities` and filters bound `srx_blob_*` from both `pkg_declared_externs` and `ModuleIr.externs`. |
| **B4** | S7, S9 | Unmangled `srx_blob_*` risks cross-package aliasing/conflict (`pkg.rs:1786–1834`), and `src/gen/` prefix check is weaker than exact `[[asset]].out`. | §3 mandates package-qualified `srx_blob_<pkg>_<name>_*`, pre-merge origin tracking, exact `[[asset]].out` match, and wrapper-only call confinement. |
| **B5** | S5, S7, S8, S9 | `crates/sn-verify` zero-oracle worker (`worker_bridge.rs:64–76`) lacks `assets_manifest` and `analyzer.rs` lacks `srx_blob_*` summary. | §3 step 5 extends `VerifyWorkerRequest`, `VerifyConfig`, and `tools/sn-verify` with explicit pure total `@no_trap` summary and fail-closed unbound rejection. |
| **B6** | S7 | WASM `intern_rodata` (`wasm.rs:249–266`) already adds `DATA_SEGMENT_BASE`; RFC double-added `DATA_SEGMENT_BASE`. | §2 specifies emitting absolute `data_off` directly (plus `elem_align.max(8)` alignment). |
| **B7** | S6, S9 | `v2` stub header omitted `elem_size`, `elem_align`, and `count`; target ABI alignment was unstated; `StaticBlobIr` lacked typed row storage. | §3 specifies exact 11-key `v2` header (`align = min(size, 8)` matching `LP64`/`AAPCS`/`wasm32`) and complete fixed-width `StaticBlobIr` + `BlobPayload`. |
| **B8** | S5, S7, S8, S9 | Wrong `CcDriver` type (stateless enum vs. `CcToolchain`) and raw GNU flags passed to `clang-cl`. | §4 puts cached probing on `CcToolchain` (`OnceLock`/map), gates on `c_std == CStd::C23 && driver != CcDriver::MsvcCl`, and specifies `/clang:` flags for `ClangCl`. |
| **B9** | S7, S8, S9 | Wrong `srx-sn` exit codes (`3` instead of `1` for compile errors) and `FixKind` casing mismatch. | §3 Diagnostics table aligns `srx-sn` compile errors to exit `1` (`3` for `BLOB_EMBED_STAGE_FAIL` I/O), `sn-verify` to exit `2`, and snake_case `FixKind` (`mechanical`). |

---

## Resolved Majors (`11`)

| ID | Stages | Finding | Resolution |
| :--- | :--- | :--- | :--- |
| **M1** | S5 | Phase 2A bundled zero-CLI backend wins with riskier `StaticBlobIr` + `#embed`. | Split into **Slice 2A-1** (zero new CLI/manifest/diagnostics) and **Slice 2A-2** (`mode = "blob"` + probed `#embed`). |
| **M2** | S5, S8, S9 | `mode = "inline"` → `"blob"` removes `<NAME>_BYTES` and `<NAME>_ROWS`. | Explicitly documented as a breaking API change in §0 and Rollback (`blob` → `inline` is compatible). |
| **M3** | S5, S7, S8, S9 | `.map.yaml` `schema_version = 2` is frozen (`c23-backend.md`) and `ParsedSourceMap` has no embed field. | Dropped `.map.yaml` v2 mutation; staged files are content-addressed and counted in CLI summary. |
| **M4** | S5, S7, S9 | `ensure_safe_dir_all` (`security.rs:549–605`) does not enforce `0o700`, and `0o700` is Unix-only. | §4 specifies `#[cfg(unix)]` `DirBuilderExt::mode(0o700)`, existing dir permission check, Windows ACL note, `78`-char `MAX_PATH` note, re-hash, and orphan GC. |
| **M5** | S7 | Comment-header vs. AST desync and `|`/`=`/whitespace header injection (`security.rs:274–305`). | §3 rejects `|`, `=`, and whitespace in `src` under `mode = "blob"`, parses 11 fixed keys strictly, preserves line 1 in `fmt`, and checks the parsed AST. |
| **M6** | S7 | `wasm32` `idx * elem_sz` wraps modulo `2^32` under `--contracts=erase`, risking shadow-stack OOB. | §2 mandates unconditional unsigned `idx >= count -> unreachable` even under `--contracts=erase`, plus single-row `sret` copy for `CsvPodStruct`. |
| **M7** | S7 | Potential `63`-char C11 macro limit overflow and `ConstIr`/blob symbol collision. | §1 and §4 use fixed-length `sn_const_<mod_tag>_<idx>`, `sn_blob_<mod_tag>_<idx>`, and `SN_USE_EMBED_b<6hex>_<idx>` (`<= 24` chars). |
| **M8** | S5 | CUJ 1 summed `raw_256k` + `csv_4096x32_mixed` = `524,288 B`, exceeding `HOST_MAX_RODATA_BYTES` (`262,144 B`). | Sized CUJ 1 to `raw_128k` + `csv_2048x32_mixed` (`= 262,144 B`). |
| **M9** | S8 | `SN-DEF-007` entry gate omitted (present in `rfc-sn-asset-gen.md` and `c23-backend.md`). | Added `SN-DEF-007` alongside `G8` (`SN-DEF-008`) in Overview, Non-Goals, and Implementation Plan. |
| **M10** | S8, S9 | Ecosystem tool compatibility (`sn-reg`, `sn-lsp`, `cas-patch`, `pkg-lock`, single-file CLI) unstated. | Added explicit **CLI Coverage & Ecosystem Tool Compatibility** table in §3. |
| **M11** | S6, S9 | Verification Plan omitted negative/boundary tests, `bench_asset_gen.rs` updates, cross-crate layout tests, and `sn-verify`/`sn-xtask` checks. | Expanded Verification Plan and Implementation Plan to cover every negative case, `4,095 B` vs. `4,096 B` threshold, `clippy`, `sn-verify`, `sn-xtask`, and layout parity. |

---

## Resolved Nits (`7`)

1. **Stale `wasm.rs` and `c11.rs` line numbers (S5, S7, S8, S9):** Updated `wasm.rs` (`1929–1971`, `4266–4284`, `703–736`) and clarified `c11.rs:3939–3948` vs. `4450–4475`.
2. **Undefined terms, acronyms, and Mode × Backend matrix (S6, S8):** Added **Key Terms** table, **Mode × Backend Matrix**, expanded Mermaid diagram (`ConstIr`, `.sn-embed/`, `CcToolchain`, `sn-verify`), and expanded `XIP`, `TU`, `UB`, `DCE`, `LE`, `dfa`, and `RP2350`.
3. **`FixKind` severity for `BLOB_DIGEST_MISMATCH` (S5, S6, S9):** Aligned to `mechanical` (matching `ASSET_STALE_OUTPUT`).
4. **Phase 1.5 scope caveats & `#embed` threshold note (S5, S6, S8):** Noted Apple Clang 21 isolation, `gcc_15`/`msvc` `unmeasured`, `"64.56% faster"` phrasing, logical CSV sizes (`128 KiB`/`256 KiB`), and `4,096 B` inherited threshold.
5. **Defender guard & C11 object size note (S7):** Added `&& defined(__STDC_EMBED_FOUND__)` and noted C11's `65,535 B` minimum hosted object size.
6. **`studio_v1` & `MCU_INLINE_MAX_BYTES` notes (S5, S8):** Added `studio_v1` `262,144 B` ceiling (`STUDIO_IN_PTR = 786,432`), `<= 64 B` frame scope (`raw_bytes`/narrow structs), and `MCU_INLINE_MAX_BYTES = 4096` scope (`InlineStr`/`InlineBuf`).
7. **ASD-STE100 sentence length & wording hygiene (S6, S7):** Split long sentences, replaced `size_bytes` with computed input/aligned rodata bytes, removed informal adverbs (`cleanly`, `tiny`), and clarified `sn-asset-gen` `v2` header versioning.

---

*Reviewed and resolved with EGM*
