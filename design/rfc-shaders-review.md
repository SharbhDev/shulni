# Shulni Shaders RFC — Consolidated 5-Stage Review Report

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Date:** 2027-01-01
* **Version:** `0.0.1`
* **Status:** Resolved
* **Standard:** ASD-STE100 Issue 9
* **References:** [Shaders RFC](./rfc-shaders.md) | [Design Index](./README.md) | [Shulni Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Prangri Graphics Review](https://github.com/Tantrh/prangri/blob/main/design/graphics-review.md) | [Sharbh Graphics Review](https://github.com/Tantrh/sharbh/blob/main/design/graphics-review.md)

## Executive Verdict

**GO — All Findings Resolved in Place:** `8` Blockers, `6` Majors, `4` Nits resolved in [Shaders RFC](./rfc-shaders.md).

This report consolidates all findings from Stages 5 (Initial Zoom Out and Inventive Catalyst), 6 (Comprehension), 7 (Design Critique, Structural, and Style), 8 (Intermediate Zoom Out), and 9 (Implementation Readiness and Codebase Details) across [Shaders RFC](./rfc-shaders.md) (`FeatureRange: 1..222`, `DetailedRange: 223..286`).

## Blockers

### `SN-B1` — Redundant Custom WGSL Parser / `FxModule` IR and Premature Phase-2 Target Files
* **Stages:** 5, 8, 9
* **Lines:** `L13–17`, `L40–52`, `L103–139`, `L222–249`, `L275–278`
* **Defect:** `crates/sn-shader` already links `naga`, yet proposes a bespoke `frontend_wgsl.rs` and `FxModule`/`FxExpr` IR that re-lowers into `naga`. `FxTy` omits texture, sampler, and binding types. `ir/recursion.rs` (`ModuleIr`-coupled) and `ir/float_check.rs` (private `mod` for C11/Wasm rules) cannot be imported without a forbidden `srx-sn` dependency. Phase-2 `frontend_sn.rs` and `specs/sn.md` appear in Target Files despite zero live GPU consumers today.
* **Fix:** Delete `frontend_wgsl.rs` and custom `FxModule` IR in Phase 1. Pre-check WGSL nesting depth (`<= 32`), parse with `naga::front::wgsl`, validate with `naga::valid::Validator`, and walk `naga::Module` directly. Drop `ir/recursion.rs`/`ir/float_check.rs` import claims. Move Phase 2 (`frontend_sn.rs`, `specs/sn.md`) to Future Work.

### `SN-B2` — Static Cost Verifier TDR and Compiler-DoS Bypasses
* **Stages:** 5, 6, 7, 9
* **Lines:** `L32–35`, `L42`, `L54–59`, `L104–137`, `L255`
* **Defect:** Four concrete bypasses defeat TDR protection: (a) constant loops `0..K` (`K <= 16`) allow unbounded nesting (`16^N` iterations); (b) loop-body ops and texture fetches are not multiplied by `K`; (c) non-recursive helper DAGs (`f20 -> 2x f19`) cause `O(2^D)` naive-inlining blowup; (d) banning `iChannel0` by identifier name is bypassed by renaming the WGSL binding. In addition, `NaN`/`Inf` output pixels poison HDR targets.
* **Fix:** Compute bottom-up saturating function costs in topological order before inlining (abort on `> 256`). Restrict loop nesting depth to `1` and multiply body ops/taps by `K` (cumulative trip product `<= 16`). Ban resources by WGSL type/binding allowlist (`0` textures/samplers/storage in `layer0_bg_v1`). Append a finite-value clamp epilogue on `layer0_bg_v1` outputs. Skip speculative lane-width weighting (Stage 8).

### `SN-B3` — Unclosed Pack Attestation (`OQ2`) and Premature 4-Backend TLV `SRXSPK01`
* **Stages:** 5, 6, 7, 8, 9
* **Lines:** `L44`, `L54`, `L64`, `L89–94`, `L145–179`, `L260–264`
* **Defect:** `attestation = "<optional-ed25519-sig>"` permits tampering raw payloads while keeping fake `cost_receipt` metadata. Putting a signing key inside the untrusted-input subprocess exposes it to parser bugs. Showing TOML for raw binary `spv = "<bytes>"` leaves the wire format unimplementable and omits `[uniforms]` reflection. Bundling 4 OS targets in a custom TLV format on every local save adds premature complexity.
* **Fix:** Split trust by provenance tier: (a) `layer0_bg_v1` user shaders stream **single-target** output plus flat JSON receipt over host-owned `--stdio` pipe with zero local signing keys; (b) `builtin_post_fx_v1` release-signed multi-target packs defer to Prangri `Gfx-M2`.

### `SN-B4` — Impossible Self-Confinement Under `#![forbid(unsafe_code)]` with `{naga, blake3}`
* **Stages:** 6, 7, 8, 9
* **Lines:** `L60`, `L142`, `L152`, `L198`, `L228–237`, `L261–269`
* **Defect:** `crates/sn-shader/Cargo.toml` enforces `#![forbid(unsafe_code)]` with only `naga` and `blake3`, yet `main.rs` claims `RLIMIT_CPU`, `RLIMIT_AS`, zero network egress, read-only access, and a `<= 250 ms` hard kill. Rust `std` exposes no `setrlimit` or sandbox syscall, and `RLIMIT_*` do not exist on Windows.
* **Fix:** Make `sn-shader` a pure safe stdin-to-stdout filter (`--stdio`) with cooperative stage budget checks. Assign OS process confinement (reusing Sharbh's existing `SandboxTier` launcher) and the `<= 250 ms` hard kill strictly to the host process.

### `SN-B5` — False `shulni/deny.toml` Claim for `naga` Transitive Dependencies
* **Stages:** 7, 9
* **Lines:** `L38`, `L134`, `L198`, `L223–286`
* **Defect:** The RFC claims `naga` is "already allowlisted in `deny.toml`", but `shulni/deny.toml:15-28` carries only a `ring` exception—zero `Zlib` (`foldhash`) or `Unicode-3.0` (`unicode-ident`) exceptions that `naga` pulls transitively. Verification Plan also omits `cargo deny check`.
* **Fix:** Qualify that `naga` itself is `MIT OR Apache-2.0`, pin `default-features = false` with minimal features (`wgsl-in`, `msl-out`, `hlsl-out`, `spv-out`, `wgsl-out`), add `deny.toml`/`NOTICE` to Target Files if needed, and add `cargo deny --config deny.toml --manifest-path crates/sn-shader/Cargo.toml check`.

### `SN-B6` — Unclosed Windows DX11/DX12 Compilation Path (`OQ1`)
* **Stages:** 5, 7, 9
* **Lines:** `L12`, `L23–26`, `L53`, `L60`, `L165`, `L170–173`, `L259`
* **Defect:** `naga` emits HLSL UTF-8 text, not DXBC/DXIL bytecode. Windows DX11 needs `d3dcompiler_47.dll` (FXC) and DX12 rejects unsigned DXIL (`dxil.dll`). Leaving `OQ1` open blocks `emit_naga.rs` and conflicts with the `0 B` runtime compiler claim.
* **Fix:** Lock Phase 1 Windows payloads to deterministic `naga` HLSL SM 5.0 UTF-8 text (compiled on Windows hosts out of process via OS-bundled `d3dcompiler_47.dll` and cached locally, or Vulkan SPIR-V). Defer DX12 `dxil.dll` to `Gfx-M3`.

### `SN-B7` — Cross-Repo `ADR-0009` Collision and Invalid ADR Filename
* **Stages:** 7, 9
* **Lines:** `L24`, `L51`, `L273`
* **Defect:** Inside `shulni/`, `ADR-0009` refers to `adr/0009-oracle-retirement.md`, not Sharbh `adr/0009-shulini.md` (zero Track B Cargo dependency). Line 273 writes `adr/ADR-NNNN-shaders.md` instead of `adr/NNNN-shaders.md` (`shulni/adr/README.md:8`).
* **Fix:** Replace bare `ADR-0009` with `[Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md)` where Sharbh isolation is meant, and rename `adr/ADR-NNNN-shaders.md` to `adr/NNNN-shaders.md`.

### `SN-B8` — Banned ASD-STE100 Verb `terminates`, Overlong Sentences, and Missing Glossary
* **Stages:** 6, 7
* **Lines:** `L12–14`, `L24–26`, `L30–41`, `L54–56`, `L72`, `L82`, `L149`, `L209`, `L251`, `L271`
* **Defect:** Line 82 uses banned term `terminates` (replace with `stops`). Multiple sentences exceed `25`/`20` words (`L12` = 43w, `L24` = 39w, `L25` = 45w, `L251` = 39w), use non-TN `-ing` forms, or use informal idiom `misery floor`. Terms `G0`/`G2`/`G14`, `! {}`, `builtin_post_fx_v1`, and forward reference `Option B` are undefined.
* **Fix:** Rewrite flagged lines under ASD-STE100 limits and add `## Glossary and Cross-Trika Authority` (with 3-row Single-Authority table and `Phase 1`/`Phase 2` -> `Gfx-M2`/`Gfx-M3` crosswalk).

## Majors

* **`SN-M1` (Stage 9 — Missing `[workspace]`, `[lints]`, and `src/lib.rs`):** Excluded standalone crates in Shulni (`sn-verify`, `sn-asset-gen`) require explicit `[workspace]` (`resolver = "3"`), `edition = "2024"`, and `[lints]` blocks in `Cargo.toml`. Also add missing `crates/sn-shader/src/lib.rs` so `tests/two_halves.rs` can import `sn_shader::*`.
* **`SN-M2` (Stage 9 — Missing CLI Flags, `E_FX_*` Codes, Op Weights, and Exit Codes):** Specify `--target`, `--profile`, `--stdio`, `--format text|json`, `--timeout-ms 250`, exit codes (`0` ok, `1` I/O/CLI, `2` verify fail, `3` emit fail, `124` timeout), complete WGSL op-weight table, and `E_FX_*` diagnostic codes.
* **`SN-M3` (Stages 5, 7 — `layer0_bg_v1` vs. `builtin_post_fx_v1` Budgets and Register/Payload Caps):** `max_texture_samples <= 4` conflicts with Dual Kawase 5-tap/8-tap passes unless separated. Set `layer0_bg_v1` to `0` texture samples (separate `builtin_post_fx_v1` caps), and add `max_local_bytes <= 1_024` and `max_payload_bytes <= 65_536`.
* **`SN-M4` (Stage 8 — Collapse 4-Method Trait):** Collapse `ShaderBackendEmitter`'s four methods into one `emit(&self, module: &naga::Module, target: ShaderTarget) -> Result<Vec<u8>, ShaderError>`.
* **`SN-M5` (Stage 9 — Executable `G1`/`RP2350` Commands and Boundary Tests):** Replace prose tail on `L285` with `cargo xtask bench g0`, `cargo xtask bench sram`, and `cargo xtask version check`. Add boundary assertions (`K=16` vs `17`, loop-multiplied overflow, `uniform_bytes=256` vs `257`, `@compute`, storage buffer, timeout exit `124`).
* **`SN-M6` (Stages 5, 7 — Close `OQ3`):** Lock Phase-2 `vec2/3/4` and `mat2/3/4` as library structs inside an opt-in `fx` module excluded from core `G15` (`<= 2,000` tokens), adding zero new core `.sn` keywords.

## Nits

* **`SN-N1` (Stage 7):** Use canonical paths `.srx/gates.yaml` (`18 + 7`) and `.srx/c11-toolchains.yaml` (`6`), and add `cargo xtask plan check` and `cargo xtask agents check` to Verification Plan.
* **`SN-N2` (Stage 6):** Fix `"without CSE elimination"` -> `"without CSE"`, expand `TDR`/`WDDM`/`Tarjan SCC`/`FXC`/`DXIL`/`ICDs`/`iChannel0`/`bidi`, and drop `exclude`-guarantees-zero-edges wording.
* **`SN-N3` (Stage 8):** Require exact `schema_ver = 1` match in Phase 1 (defer `N-1` forward-skipping until `schema_ver = 2` exists).
* **`SN-N4` (Stage 7):** Include `compiler_ver` and backend shader-model target versions in future `Gfx-M2` packs.

## Stage 8 Intermediate Zoom Out Disposition

| Proposed Stage 5–7 Mitigation | Disposition | Rationale |
| :--- | :---: | :--- |
| Walk `naga::Module` directly (drop custom `frontend_wgsl.rs` + `FxModule`) | **KEEP** | Removes redundant WGSL parser and prevents parser-divergence bugs. |
| Multiplicative loop cost, topological fn cost, WGSL type-based bans | **KEEP** | Eliminates real TDR and `O(2^D)` inlining DoS bypasses. |
| Host-confined `--stdio` single-target pipe + split trust | **KEEP** | Fixes `#![forbid(unsafe_code)]` self-confinement and removes local signing keys. |
| Custom little-endian binary TLV `SRXSPK01` in Phase 1 | **CUT/DEFER** | Zero live multi-target consumers today; emit flat JSON receipt + payload on `--stdio`. |
| Lane-width scaling (`vec4 = 4x`) in static cost model | **CUT** | Speculative micro-architecture modeling without proven TDR accuracy. |
| Bespoke OS sandbox launcher inside `sn-shader` | **CUT** | Reuse Sharbh's existing `SandboxTier` launcher; keep `sn-shader` pure safe filter. |
| Phase-2 `frontend_sn.rs` and `specs/sn.md` in Target Files | **DEFER** | Move to Future Work until Phase 1 has a live Prangri GPU consumer. |

## Traceability Matrix

| Consolidated ID | Source Stage Findings |
| :--- | :--- |
| `SN-B1` | Stage 5 ZO-1, ZO-3; Stage 8 KEEP-1, NIT-1; Stage 9 IR-4, CD-6 |
| `SN-B2` | Stage 5 IC-1; Stage 6 C-2; Stage 7 D-2, D-6; Stage 8 KEEP-1, MAJ-1 |
| `SN-B3` | Stage 5 ZO-2, IC-2; Stage 6 C-4; Stage 7 D-1, D-4; Stage 8 KEEP-2, BLK-1; Stage 9 IR-2 |
| `SN-B4` | Stage 5 IC-4; Stage 6 C-1; Stage 7 D-5; Stage 8 KEEP-2, MAJ-2; Stage 9 IR-3, CD-2 |
| `SN-B5` | Stage 7 D-7; Stage 9 CD-1 |
| `SN-B6` | Stage 5 IC-3; Stage 6 C-6; Stage 7 D-3; Stage 9 IR-1 |
| `SN-B7` | Stage 7 ST-1, ST-2; Stage 9 IR-7, CD-4 |
| `SN-B8` | Stage 6 C-5, C-7, C-8, C-9; Stage 7 ST-3, STY-1..16 |
| `SN-M1` | Stage 9 IR-5, CD-3 |
| `SN-M2` | Stage 9 IR-3, IR-4 |
| `SN-M3` | Stage 5 ZO-5; Stage 7 D-4, D-6 |
| `SN-M4` | Stage 5 ZO-5; Stage 8 MAJ-2 |
| `SN-M5` | Stage 9 IR-6, CD-5 |
| `SN-M6` | Stage 5 IC-5; Stage 7 D-8; Stage 9 IR-1 |
| `SN-N1`..`SN-N4` | Stage 5 ZO-6; Stage 6 C-9, C-10; Stage 7 ST-4, D-9; Stage 8 BLK-1 |

## Resolution Ledger

| ID | Status | Resolution Applied in `rfc-shaders.md` |
| :--- | :---: | :--- |
| `SN-B1` | Resolved | Deleted custom `frontend_wgsl.rs` and `FxModule` IR; walked `naga::Module` directly and moved Phase 2 to Future Work. |
| `SN-B2` | Resolved | Added topological bottom-up function cost (`<= 256`), loop nesting `<= 1` with `K * body`, type-based resource bans, and finite clamp epilogue. |
| `SN-B3` | Resolved | Split trust: Phase 1 `layer0_bg_v1` emits single-target flat JSON over `--stdio` with zero local signing keys; deferred TLV `SRXSPK01`. |
| `SN-B4` | Resolved | Kept `crates/sn-shader` pure `#![forbid(unsafe_code)]`; assigned OS confinement and `<= 250 ms` kill to host launcher. |
| `SN-B5` | Resolved | Corrected `deny.toml` claim, pinned minimal `naga` features, added `deny.toml`/`NOTICE` to targets, and added `cargo deny` check. |
| `SN-B6` | Resolved | Closed `OQ1`: Windows Phase 1 emits HLSL SM 5.0 text (compiled via OS `d3dcompiler_47.dll` or SPIR-V); deferred `dxil.dll`. |
| `SN-B7` | Resolved | Qualified cross-repo `Sharbh ADR-0009` via HTTPS link and renamed `adr/NNNN-shaders.md`. |
| `SN-B8` | Resolved | Replaced `terminates`/`misery floor`, tightened ASD-STE100 style, and added `## Glossary and Cross-Trika Authority`. |
| `SN-M1` | Resolved | Required `[workspace]` (`resolver = "3"`), `edition = "2024"`, `[lints]`, and `src/lib.rs`. |
| `SN-M2` | Resolved | Specified CLI flags, exit codes (`0`/`1`/`2`/`3`/`124`), op-weight table, and `E_FX_*` codes. |
| `SN-M3` | Resolved | Split `layer0_bg_v1` (`0` samples) from `builtin_post_fx_v1` (`<= 8` samples) and added `local_bytes`/`payload_bytes` caps. |
| `SN-M4` | Resolved | Collapsed `ShaderBackendEmitter` to one `emit(&self, module: &naga::Module, target: ShaderTarget)` method. |
| `SN-M5` | Resolved | Added concrete boundary assertions in `two_halves.rs` and executable `cargo xtask bench g0`/`sram`/`version check` commands. |
| `SN-M6` | Resolved | Closed `OQ3`: Phase-2 `vec2/3/4` and `mat2/3/4` as opt-in `fx` library structs outside core `G15`. |
| `SN-N1`..`SN-N4` | Resolved | Fixed `.srx/gates.yaml`/`.srx/c11-toolchains.yaml` paths, expanded acronyms, enforced exact `schema_ver == 1`, and added `compiler_ver`/`target_model`. |
