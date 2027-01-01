# ADR-0014: Isolated `sn-shader` Verifier and `SRXSPK01` Shader Pack

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2027-01-01`
* **Scope:** `crates/sn-shader`, `SRXSPK01` container, `--pack` / `--verify-pack`, `SN-FF-033`
* **References:** [Shaders RFC](../design/rfc-shaders.md) | [Shaders Review](../design/rfc-shaders-review.md) | [Feature Freeze](../features/freeze.md) | [Sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md) | [Prangri Graphics Brief](https://github.com/Tantrh/prangri/blob/main/design/graphics.md)

## Context

User-authored shaders pose three risks across the Trika runtime: GPU TDR resets, backend divergence, and compiler bloat.
`srx-sn` lacks GPU vector or texture IR, and `sn-verify` checks integer bounds only.
Linking `naga` into runtime binaries breaks `pn-web` bundle limits and expands the attack surface.

Phase 1 delivered the standalone `crates/sn-shader` crate with `--stdio` single-target JSON output.
Wave 2 (`Gfx-M2`) adds a deterministic four-target binary container for release-time and cached delivery.

## Decision

1. **Keep `crates/sn-shader` isolated outside the root workspace.**
   * List `crates/sn-shader` under `exclude` in root `Cargo.toml`.
   * Keep zero Cargo edges from `srx-sn` or `sn-base` to `naga`.
   * Enforce `unsafe_code = "forbid"` and `unwrap_used`/`expect_used = "deny"` in `crates/sn-shader/Cargo.toml [lints]`.
   * Keep dependencies pure Rust (`naga`, `blake3`).

2. **Standardize the deterministic little-endian `SRXSPK01` container.**
   * Start every pack with `magic` (`b"SRXSPK01"`), `schema_ver = 1`, `profile_tier` (`0` or `1`), and `no_fast_math = 1`.
   * Record `compiler_ver`, `source_blake3`, exact `CostReceipt` metrics, and reflected `uniforms` (`<= 64` entries).
   * Store exactly four targets in canonical order: `Wgsl`, `Msl`, `HlslSm5`, and `Spirv`.
   * Store per-target `target_model`, `payload_blake3`, `payload_len` (`<= 65_536`), and raw payload bytes.
   * End every pack with a `pack_blake3` digest over all prior bytes.
   * Cap total pack size at `320 KiB` (`327_680` bytes).
   * Scope note: `pack_blake3` and `payload_blake3` prove integrity only. Untrusted hosts must verify a detached Ed25519 signature or recompile inside a sandbox before GPU submission.

3. **Fail closed inside `verify_shader_pack`.**
   * Reject oversized, truncated, and trailing-byte inputs.
   * Reject unknown magic, unsupported `schema_ver`, invalid `profile_tier`, and `no_fast_math != 1`.
   * Compare `pack_blake3` and every `payload_blake3` in constant time.
   * Reject non-canonical target order, invalid UTF-8, control or bidi characters, and over-budget `CostReceipt` values.

4. **Ship safe CLI modes and keep `--stdio`.**
   * Keep `--stdio` single-target JSON and text output unchanged.
   * Add `--pack` to emit `SRXSPK01` to stdout or `--out <path>`.
   * Refuse symlink targets, symlink ancestors, and directory targets for `--out`, and write via temp file (`0600` on Unix), `sync_all`, and rename.
   * Add `--verify-pack` to validate bounded stdin and emit a canonical JSON summary (exit `0` or `2`).

## Consequences

* **Positive:** One verified compile produces deterministic `wgsl-1.0`, `msl-2.1`, `hlsl-5.0`, and `spv-1.3` payloads.
  Runtime binaries keep zero shader compiler code and verify packs with `blake3` only.
* **Trade-off:** Hosts manage OS sandboxing and wall-clock kill outside `sn-shader`.
  Phase 2 `.sn` shader syntax (`! {}`) remains deferred until a live Prangri GPU consumer exists.
* **Unchanged:** `G1` (`p99 <= 100 ms`), `RP2350` static RAM (`<= 256 KiB`), and `Backend Tier 1` stay unaffected.

## Cross-References

* [design/rfc-shaders.md](../design/rfc-shaders.md)
* [features/freeze.md](../features/freeze.md)
* [ADR-0009](./0009-oracle-retirement.md)
* [ADR-0012](./0012-oq5-backend-tier3.md)
* [ADR-0013](./0013-graph.md)
