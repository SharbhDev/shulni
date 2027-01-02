# Shulni Bounded Shader Language and Compiler (`Shulni-FX`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Date:** 2027-01-01
* **Version:** `0.0.1`
* **Status:** Implemented ([ADR-0014](../adr/0014-shaders.md), `SN-FF-033`)
* **Standard:** ASD-STE100 Issue 9
* **References:** [Design Index](./README.md) | [Shulni Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Feature Freeze](../features/freeze.md) | [ADR-0014](../adr/0014-shaders.md) | [Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md) | [Prangri Graphics Brief](https://github.com/Tantrh/prangri/blob/main/design/graphics.md) | [Sharbh Host Policy](https://github.com/Tantrh/sharbh/blob/main/design/graphics.md) | [Review Report](./rfc-shaders-review.md)

## Overview

This document defines **`Shulni-FX`**, an isolated pure-safe shader verifier and offline `naga` (`MIT OR Apache-2.0`) compiler filter in `crates/sn-shader`. Shulni owns syntax rules, static TDR cost checks, and backend emission via offline `naga`. Runtime binaries in Prangri, Sharbh, and Web keep `0 B` of shader compiler code.

Phase 1 accepts a verified `.wgsl` subset and walks `naga::Module` directly (zero custom WGSL parser or intermediate IR). Phase 2 moves `.sn` pure-effect (`! {}`) shader kernels to Future Work after a live Prangri GPU consumer exists.

## Glossary and Cross-Trika Authority

| Scope | Authoritative Document | Milestone Crosswalk |
| :--- | :--- | :--- |
| Shader syntax, static cost verifier, offline `naga` CLI | This document | Phase 1 -> `Gfx-M2`; Phase 2 -> `Gfx-M3` |
| GPU render graph, backdrop leaf, `SrxShaderPack` runtime | [Prangri Graphics Brief](https://github.com/Tantrh/prangri/blob/main/design/graphics.md) | `Gfx-M1` -> `Gfx-M2` -> `Gfx-M3` |
| Host sandbox launcher, `INV-SURF-02`, Track A policy | [Sharbh Host Policy](https://github.com/Tantrh/sharbh/blob/main/design/graphics.md) | Track A `Gfx-M1`; `Interop` `Gfx-M2`+ |

### Terms and Acronyms

* `Option B`: Architecture that isolates `crates/sn-shader` with offline `naga` emission, keeping `srx-sn` untouched.
* `G0`, `G1`, `G2`, `G14`, `G15`: Shulni release gates (`G1`: `p99 <= 100 ms` compile latency; `G15`: `<= 2,000` stdlib-index tokens).
* `! {}`: Shulni pure-effect block syntax reserved for Phase 2 shaders.
* `layer0_bg_v1`: User generative background shader profile with zero textures, samplers, or storage buffers.
* `builtin_post_fx_v1`: Release-signed multi-target post-effect profile (`<= 8` texture samples, deferred to `Gfx-M2`).
* `TDR`: Timeout Detection and Recovery GPU reset (~`2 s` on Windows WDDM).
* `WDDM`: Windows Display Driver Model.
* `Tarjan SCC`: Strongly connected components algorithm used to reject recursion.
* `FXC`: Windows `d3dcompiler_47.dll` HLSL Shader Model 5.0 compiler for DX11.
* `DXIL`: Signed DirectX Intermediate Language bytecode required by DX12 (`dxil.dll`).
* `ICDs`: Vendor Vulkan Installable Client Drivers.
* `iChannel0`: Screen-readback texture input banned in user shaders.
* `bidi`: Unicode bidirectional control characters blocked to prevent Trojan Source attacks.
* `CSE`: Common Subexpression Elimination.
* `embedded resource floor`: `512 MiB` SBC and `256 KiB` RP2350 static RAM budget.

## The Problem

Five verified gaps block safe user-authored shaders across the Trika:

1. **No GPU IR in `srx-sn`:** No `crates/sn-c` exists. `IrTy` in `crates/srx-sn/src/ir.rs` holds scalars, arrays, structs, and enums only—zero vector, matrix, texture, sampler, or stage types.
2. **Integer-only `sn-verify`:** `crates/sn-verify` checks `i128` intervals and difference bounds only. It cannot verify GPU floats, loops, or texture costs.
3. **TDR and compiler-DoS risk:** Loop-free shaders can trigger `2 s` WDDM TDR resets via exponential helper DAGs (`f20 -> 2x f19`) or nested constant loops (`16^N`). Non-finite `NaN`/`Inf` outputs also poison HDR targets.
4. **Four-backend clean-room cost:** Building bespoke `MSL`, `HLSL`, `SPIR-V`, and `WGSL` emitters costs `1.5–3` person-years and risks `G0`/`G2`/`G14` stop-losses ([Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md)).
5. **Runtime bloat:** Linking `naga` inside `pn-web` `wasm32` (`<= 2.0 MiB` gzip) or Track A `srxd`/`srx-sys` breaks bundle budgets and widens attack surface.

## Goals

* **Isolate `crates/sn-shader`:** Exclude `crates/sn-shader` from root `Cargo.toml` with zero Cargo edges from `srx-sn` or `sn-base`. Preserve `G1` (`p99 <= 100 ms`) and the embedded resource floor.
* **Walk `naga::Module` directly (Phase 1):** Run UTF-8, zero-bidi, `<= 16 KiB`, and bracket-nesting (`<= 32`) pre-checks. Parse with `naga::front::wgsl::parse_str`, validate with `naga::valid::Validator`, and verify directly on `naga::Module` without a bespoke WGSL parser or `FxModule` IR.
* **Enforce hardened static cost verification:**
  * Compute bottom-up saturating function costs in topological order before inlining (abort above `256` to stop `O(2^D)` blowup).
  * Allow constant loops `0..K` (`K <= 16`) at max nesting depth `1`; multiply body ops and taps by `K` (cumulative product `<= 16`).
  * Enforce WGSL type/binding allowlists: `layer0_bg_v1` allows `0` textures, samplers, storage buffers, atomics, `@compute`, or workgroup memory. `builtin_post_fx_v1` allows `<= 8` texture samples (for Dual Kawase 5-tap/8-tap passes).
  * Enforce `max_source_bytes <= 16_384`, `max_uniform_bytes <= 256`, `max_local_bytes <= 1_024`, and `max_payload_bytes <= 65_536`.
  * Append a finite-value clamp epilogue on `layer0_bg_v1` outputs to block `NaN`/`Inf`.
* **Pure safe `--stdio` filter:** Keep `#![forbid(unsafe_code)]` inside `crates/sn-shader` with cooperative `--timeout-ms` checks. Assign OS sandboxing and `<= 250 ms` hard kill to the host launcher (reusing Sharbh `SandboxTier`).
* **Split trust by provenance:** Stream single-target Phase 1 `layer0_bg_v1` JSON envelope plus payload over `--stdio` with zero local signing keys. Defer multi-target release-signed TLV `SRXSPK01` packs for `builtin_post_fx_v1` to `Gfx-M2`.
* **Minimal `naga` features:** Pin `default-features = false` with `wgsl-in`, `msl-out`, `hlsl-out`, `spv-out`, and `wgsl-out`. Audit transitive `Zlib`/`Unicode-3.0` exceptions in `deny.toml` and `NOTICE`.

## Non-Goals

* Zero MLIR, LLVM, or GPU driver linkage inside `srx-sn` or `sn-base`.
* Zero bespoke `MSL`, `HLSL`, `SPIR-V`, or `WGSL` codegen emitters.
* Zero runtime shader compiler inside Prangri, `pn-web`, or Track A Sharbh.
* Zero direct Cargo dependency from Track A Sharbh onto Shulni ([Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md)).
* Zero OS `setrlimit` or `unsafe` sandbox syscalls inside `crates/sn-shader`.
* Zero edits to protected `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), or `brand/themes/shulni.toml`.
* Zero Phase-2 `frontend_sn.rs` or `specs/sn.md` edits before a live Prangri GPU consumer exists.

## Resolved Design Decisions

* **Decision 1 (`OQ1` — Windows compilation path):** Phase 1 emits deterministic `naga` HLSL SM 5.0 UTF-8 text (compiled out of process on Windows hosts via OS-bundled `d3dcompiler_47.dll` FXC and cached locally, or Vulkan SPIR-V). Defer DX12 `dxil.dll` to `Gfx-M3`.
* **Decision 2 (`OQ2` — Tamper attestation and wire format):** Split trust by provenance tier. `layer0_bg_v1` user shaders stream one target plus a flat JSON receipt over a host-owned `--stdio` pipe with zero local signing keys. Multi-target release-signed TLV `SRXSPK01` (with `compiler_ver` and shader-model target versions) defers to `Gfx-M2` `builtin_post_fx_v1`.
* **Decision 3 (`OQ3` — Phase-2 `.sn` types and `G15`):** Model `vec2/3/4` and `mat2/3/4` as library structs inside an opt-in `fx` module outside core `G15` (`<= 2,000` tokens). Add zero new core `.sn` keywords.

## Critical User Journeys (CUJs)

### CUJ 1: Valid Phase-1 `.wgsl` Compiles Over `--stdio`

* **Given:** A developer saves a `4 KiB` `layer0_bg_v1` `.wgsl` shader with `1` uniform struct (`64 B`), `0` textures, and `80` weighted ops.
* **When:** The host launcher spawns `sn-shader --stdio --target wgsl --profile layer0_bg_v1 --format json --timeout-ms 250`.
* **Then:** `sn-shader` exits `0` within `<= 250 ms` and writes a deterministic JSON envelope (`schema_ver = 1`, `compiler_ver`, `target_model`, `source_blake3`, `payload_blake3`, `cost_receipt`, `uniforms`, and clamped payload).

### CUJ 2: Static Cost Verifier Blocks Bypass Attempts

* **Given:** Adversarial `.wgsl` files plant nested loops (`K = 16` inside `K = 2`), helper DAG blowup (`f20 -> 2x f19`), renamed `iChannel0` texture binding, `@compute`, or `uniform_bytes = 257`.
* **When:** The host runs `sn-shader` on each file.
* **Then:** Each file exits `2`, writes zero payload bytes, and emits `ShaderDiagnostic` with `file`, `line`, `col`, `E_FX_*` code, `bound`, and `actual`.

### CUJ 3: Host Launcher Hard-Kills Timeout Without Crash

* **Given:** A pathological `.wgsl` input stalls past `250 ms`.
* **When:** The host launcher monitors the `--stdio` subprocess.
* **Then:** The host stops the subprocess at `<= 250 ms` (exit `124` on cooperative stop), keeps the prior valid shader, and displays the timeout diagnostic.

### CUJ 4: Zero Regression on `Backend Tier 1`, `G1`, and `RP2350`

* **Given:** `crates/sn-shader` sits in root `Cargo.toml` `exclude`.
* **When:** CI runs `G0`, `G1`, `RP2350`, and `cargo tree -p srx-sn -p sn-base`.
* **Then:** `srx-sn` C11/Wasm outputs stay bit-identical, `G1` stays `p99 <= 100 ms`, `RP2350` stays `<= 256 KiB` static RAM, and zero `naga` edges enter `srx-sn` or `sn-base`.

## Technical Plan (Architecture — Phase 1 Only)

### 1. Direct `naga::Module` Pipeline

```mermaid
flowchart LR
  Stdin["Host --stdio Input"] --> Pre["Pre-Check (UTF-8, Bidi, Depth <= 32)"]
  Pre --> Naga["naga::front::wgsl + Validator"]
  Naga --> Ver["verify.rs (Direct naga::Module Walk)"]
  Ver --> Clamp["Finite Clamp Epilogue"]
  Clamp --> Emit["emit_naga.rs (Single Target)"]
  Emit --> Env["JSON Envelope (schema_ver = 1)"]
```

### 2. CLI Flags, Exit Codes, and Pure-Safe Boundary

`crates/sn-shader` compiles with `#![forbid(unsafe_code)]` and zero OS sandbox syscalls. The host process applies OS confinement (`SandboxTier`) and enforces wall-clock kill at `<= 250 ms`.

* **Flags:** `--stdio`, `--target <msl|hlsl|spv|wgsl>`, `--profile <layer0_bg_v1|builtin_post_fx_v1>`, `--format <text|json>`, `--timeout-ms <u32>` (default `250`).
* **Exit codes:** `0` ok, `1` I/O or CLI error, `2` static verify fail, `3` `naga` emit fail, `124` cooperative timeout.

### 3. Hardened Static Cost Model and `E_FX_*` Codes

`verify.rs` runs standalone Tarjan SCC recursion rejection and float guards directly over `naga::Module` (zero imports from `srx-sn`).

| WGSL Operation Class | Weight | Limit / Rule |
| :--- | :---: | :--- |
| Arithmetic, compare, select, swizzle, cast | `1` | Summed without CSE |
| Transcendental (`sin`, `cos`, `pow`, `exp`, `log`, `atan2`, `sqrt`) | `4` | Summed without CSE |
| Texture sample / fetch (`builtin_post_fx_v1` only) | `16` | `0` in `layer0_bg_v1`; `<= 8` in `builtin_post_fx_v1` |
| Constant loop `0..K` | `K × body` | Max nesting depth `1`; cumulative trip product `<= 16` |

Diagnostic codes:

* `E_FX_SIZE`: `source_bytes > 16_384` or `payload_bytes > 65_536`.
* `E_FX_BIDI`: invisible Unicode bidi control character.
* `E_FX_DEPTH`: raw bracket or expression nesting `> 32`.
* `E_FX_RECURSION`: cycle detected by Tarjan SCC.
* `E_FX_LOOP`: dynamic loop, nesting depth `> 1`, or `K > 16`.
* `E_FX_RESOURCE`: disallowed binding, texture/sampler in `layer0_bg_v1`, storage buffer, atomic, `@compute`, or workgroup memory.
* `E_FX_COST`: post-inline bottom-up weighted ops `> 256` (saturating add aborts early).
* `E_FX_UNIFORM` / `E_FX_LOCAL`: `uniform_bytes > 256` or `local_bytes > 1_024`.
* `E_FX_TIMEOUT`: cooperative budget expired (`exit 124`).

### 4. Single-Method `ShaderBackendEmitter` Trait

```rust
pub enum ShaderTarget { Msl, HlslSm5, Spirv, Wgsl }

pub trait ShaderBackendEmitter {
    fn emit(&self, module: &naga::Module, target: ShaderTarget) -> Result<Vec<u8>, ShaderError>;
}
```

### 5. Phase-1 Single-Target JSON Envelope (`schema_ver = 1` Exact Match)

Phase 1 requires exact `schema_ver == 1` (defer `N-1` forward-skipping until `schema_ver = 2` exists).

```json
{
  "schema_ver": 1,
  "compiler_ver": "0.0.1",
  "profile_tier": "layer0_bg_v1",
  "target": "wgsl",
  "target_model": "wgsl-1.0",
  "source_blake3": "<hex-64>",
  "payload_blake3": "<hex-64>",
  "uniforms": [{ "name": "time_s", "ty": "f32", "offset_bytes": 0 }],
  "cost_receipt": {
    "source_bytes": 4096,
    "weighted_ir_ops": 80,
    "texture_samples": 0,
    "uniform_bytes": 64,
    "local_bytes": 32,
    "max_loop_trip": 0
  },
  "payload_utf8": "<clamped-wgsl-or-base64-spv>"
}
```

### 6. License Audit Status

`naga` itself is `MIT OR Apache-2.0`. However, `shulni/deny.toml` currently lists only a `ring` exception and zero `Zlib` (`foldhash`) or `Unicode-3.0` (`unicode-ident`) exceptions. Pin `naga` with `default-features = false` and minimal features, verify with `cargo deny`, and add required transitive exceptions plus `NOTICE` attribution before merging.

## Future Work (Phase 2 — Post-`Gfx-M2`)

* Add `frontend_sn.rs` lowering pure-effect `.sn` (`! {}`) shader kernels with `vec2/3/4` and `mat2/3/4` library structs in an opt-in `fx` module (zero new core `.sn` keywords; outside `G15` `<= 2,000` tokens).
* Add multi-target release-signed TLV `SRXSPK01` packs with `compiler_ver` and backend shader-model target versions for `builtin_post_fx_v1`.
* Update `specs/sn.md` once Phase 2 enters implementation.
* Evaluate DX12 `dxil.dll` `Interop` for `Gfx-M3`.

## Alternatives Considered

### Alternative A: Custom `frontend_wgsl.rs` and `FxModule` IR

* **Pros:** Controls every AST node inside Shulni types.
* **Cons:** Duplicates `naga`'s WGSL parser, invites parser-divergence bugs, and adds unneeded types before Phase 2 exists.
* **Decision:** Walk `naga::Module` directly behind a bracket-depth (`<= 32`) pre-check.

### Alternative B: Bespoke Four-Backend Emitters Inside `srx-sn` (Option C)

* **Pros:** Removes offline `naga`.
* **Cons:** Costs `1.5–3` person-years and still needs Windows `d3dcompiler_47.dll` or `dxil.dll`.
* **Decision:** Wrap offline `naga` behind one single-method trait inside excluded `crates/sn-shader`.

### Alternative C: In-Process Self-Confinement (`RLIMIT_*`) Inside `sn-shader`

* **Pros:** Keeps sandbox logic inside the binary.
* **Cons:** Impossible under `#![forbid(unsafe_code)]`, and `RLIMIT_*` do not exist on Windows.
* **Decision:** Keep `sn-shader` a pure safe `--stdio` filter; run OS confinement in the host launcher.

### Alternative D: Custom Binary TLV `SRXSPK01` and Lane-Width Cost Scaling in Phase 1

* **Pros:** Packs four targets into one binary artifact early.
* **Cons:** Zero live multi-target consumers exist yet, and lane-width weighting adds speculative hardware assumptions.
* **Decision:** Emit single-target flat JSON on `--stdio` in Phase 1; omit lane-width scaling; defer TLV `SRXSPK01` to `Gfx-M2`.

## Non-Functional Requirements

* **Security and Determinism:** Reject invalid UTF-8, bidi controls, nesting `> 32`, recursion, dynamic loops, loop nesting `> 1`, `K > 16`, storage buffers, `@compute`, atomics, workgroup memory, `uniform_bytes > 256`, `local_bytes > 1_024`, and `payload_bytes > 65_536`. Append a finite clamp epilogue on `layer0_bg_v1` outputs. Use zero local signing keys in `--stdio` mode.
* **Isolation and Performance:** Keep zero Cargo edges from `srx-sn` or `sn-base` to `crates/sn-shader`. Preserve `G1` (`p99 <= 100 ms`), `RP2350` (`<= 256 KiB` static RAM), and `512 MiB` SBC limits.
* **License Compliance:** Verify all transitive `naga` dependencies with `cargo deny` before merge. Update `deny.toml` and `NOTICE` for any `Zlib` or `Unicode-3.0` crates.
* **Diagnostics:** Exit non-zero with zero payload output and emit `ShaderDiagnostic` (`file`, `line`, `col`, `E_FX_*`, `bound`, `actual`) on every violation.

## Research Evidence Base

| Paper | Relation | Grounding in This Document |
| :--- | :--- | :--- |
| [`2111.00169v2`](https://arxiv.org/abs/2111.00169v2) | `threat` | Trojan Source justifies rejecting invisible bidi control characters. |
| [`2612.22547v1`](https://arxiv.org/abs/2612.22547v1) | `threat` | Unsandboxed plugin risk grounds host-confined `--stdio` execution. |
| [`10.1145/1073204.1073303`](https://doi.org/10.1145/1073204.1073303) | `baseline` | Programmable shader rendering grounds safe bounded expression evaluation. |
| [`10.1145/344949.344959`](https://doi.org/10.1145/344949.344959) | `counterpoint` | Toolkit survey supports wrapping offline `naga` behind one narrow trait. |

## Detailed Implementation Plan (Phase 1 Only)

### Target Files to Create/Modify

#### 1. `Cargo.toml`, `deny.toml`, and `NOTICE` (Modify)

* **Type / Scope:** Workspace exclusion and transitive license audit.
* **Proposed Changes:** Add `"crates/sn-shader"` to `exclude` in `Cargo.toml`. Add scoped `Zlib` or `Unicode-3.0` exceptions in `deny.toml` and attribution in `NOTICE` if `cargo deny` reports them for `naga`.

#### 2. `crates/sn-shader/Cargo.toml` (Create)

* **Type / Scope:** Standalone crate manifest (`[workspace]` with `resolver = "3"`, `edition = "2024"`, `[lints]`).
* **Proposed Changes:** Depend only on `naga` (`default-features = false`, features `["wgsl-in", "msl-out", "hlsl-out", "spv-out", "wgsl-out"]`) and `blake3`. Keep `#![forbid(unsafe_code)]`, zero `wgpu`, and zero `srx-sn` dependency.

#### 3. `crates/sn-shader/src/lib.rs` (Create) and `crates/sn-shader/src/types.rs` (Create)

* **Type / Scope:** Library root and pure-data DTOs.
* **Proposed Changes:** Export modules from `src/lib.rs` for `tests/two_halves.rs`. Define `ShaderTarget`, `ProfileTier`, `CostReceipt`, `UniformField`, `ShaderDiagnostic`, `ShaderError`, and `EnvelopeV1`.

#### 4. `crates/sn-shader/src/verify.rs` (Create)

* **Type / Scope:** Direct `naga::Module` static cost and safety verifier.
* **Proposed Changes:** Run UTF-8, zero-bidi, `<= 16_384` B, and nesting `<= 32` pre-checks. Run standalone Tarjan SCC, loop nesting `<= 1`, multiplicative `K * body` cost, topological bottom-up saturating function cost (`<= 256`), type-based resource allowlist, local/uniform/payload caps, and finite-value clamp epilogue insertion.

#### 5. `crates/sn-shader/src/emit_naga.rs` (Create) and `crates/sn-shader/src/envelope.rs` (Create)

* **Type / Scope:** Single-method `naga` adapter and JSON envelope writer.
* **Proposed Changes:** Implement `ShaderBackendEmitter::emit(&self, module: &naga::Module, target: ShaderTarget)`. Emit deterministic `schema_ver = 1` JSON envelopes with `source_blake3`, `payload_blake3`, `compiler_ver`, `target_model`, `uniforms`, and `cost_receipt`.

#### 6. `crates/sn-shader/src/main.rs` (Create)

* **Type / Scope:** Pure safe `--stdio` filter CLI.
* **Proposed Changes:** Parse `--stdio`, `--target`, `--profile`, `--format`, and `--timeout-ms` with cooperative budget checks and exit codes `0`, `1`, `2`, `3`, and `124`.

#### 7. `crates/sn-shader/tests/two_halves.rs` (Create)

* **Type / Scope:** Boundary and adversarial `two-halves` test suite.
* **Proposed Changes:** Assert pass/fail boundaries: `K = 16` passes and `K = 17` fails; loop-multiplied overflow fails; `f20 -> 2x f19` helper DAG aborts early; `uniform_bytes = 256` passes and `257` fails; renamed texture binding fails in `layer0_bg_v1`; `@compute` and storage buffers fail; bidi fails; timeout returns exit `124`.

#### 8. `adr/NNNN-shaders.md` (Create at merge time), `adr/README.md` (Modify), and `features/freeze.md` (Modify)

* **Type / Scope:** Governance records.
* **Proposed Changes:** Recorded as [ADR-0014](../adr/0014-shaders.md) (`adr/0014-shaders.md`) and `SN-FF-033` in [features/freeze.md](../features/freeze.md).

### Verification Plan

* **Format, Lint, Test, and License:**
  * `cargo fmt --manifest-path crates/sn-shader/Cargo.toml -- --check`
  * `cargo clippy --manifest-path crates/sn-shader/Cargo.toml --all-targets -- -D warnings`
  * `cargo test --manifest-path crates/sn-shader/Cargo.toml`
  * `cargo deny --config deny.toml --manifest-path crates/sn-shader/Cargo.toml check`
* **Isolation:** `cargo tree -p srx-sn -p sn-base` confirms zero `naga` edges.
* **Repo Gates and Baselines:** `cargo xtask docs check`, `cargo xtask gates check`, `cargo xtask site check`, `cargo xtask plan check`, `cargo xtask agents check`, `cargo xtask version check`, `cargo xtask bench g0`, and `cargo xtask bench sram`.

### Delivery Status

Phase-1 `sn-shader`, `SRXSPK01` pack tools, and detached Ed25519 attestation are complete:

* **Wave 1 (`48d5367b`):** Added standalone `crates/sn-shader` verifier, offline `naga` `--stdio` filter, and `ADR-0014` (`SN-FF-033`).
* **Wave 2 (`c5555281`):** Added deterministic `SRXSPK01` pack builder and verifier for four targets.
* **Wave 3 (`509b583d`):** Added detached Ed25519 attestation, Phase-2 `.sn` frontend, and safe `--out` file I/O.
* **Waves 4–5:** No `Tantrh/shulni` changes were required.
* **Wave 6 (`5ae97f49`):** Enforced SPIR-V 1.3 header checks and rejected all-zero `BLAKE3` digests.
* **Wave 7:** Added shared `is_all_zero_bytes`, rejected all-zero Ed25519 signatures, and tested all four payload slots.

---

*Wave 7 status synced.*
