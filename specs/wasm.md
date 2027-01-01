# Normative Specification: `Backend Tier 2` (`wasm32` / `WASI 0.3`) (`specs/wasm.md`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active (`Backend Tier 2` Implemented)
* **Standard:** ASD-STE100 Issue 9
* **References:** [Specs Index](./README.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [SN-P10 Seams](../principles/seams.md) | [RFC Blood Matrix](../design/rfc-blood-matrix.md)

This specification defines `sn-emit-wasm` (`Backend Tier 2`, `crates/srx-sn/src/wasm.rs`), closed ahead of `Sharbh v0.4.0` (`srx-wasm`) and `Prangri v0.3.0` (`pn-web`).

## 1. Target Requirements

* **Linear-memory `wasm32` / `WASI 0.3` Component Model:** Emit deterministic pure MVP WASM modules without `WasmGC` so standard hosts run guests directly.
* **`pn-web` bundle budget:** Keep compiled `pn-web` gzip output `<= 2.0 MiB` (`<= 1.5 MiB` target) with zero `wgpu` or `naga` dependency.
* **Effect mapping:** Map declared `extern fn` effects strictly onto `WIT` capability imports; reject undeclared host imports at link time.
  * `! {}` (pure) -> zero host imports.
  * `Alloc` -> `None` (bounded linear-memory arena; zero `WasmGC`).
  * `Io` -> `wasi:io/streams@0.3.0`
  * `Timer` -> `wasi:clocks/monotonic-clock@0.3.0`
  * `Task` -> `wasi:cli/environment@0.3.0`
  * `Entropy` -> `wasi:random/random@0.3.0`
  * `PqcKem` -> `srx:pqc-kem/ops@0.3.0`
  * `PqcSign` -> `srx:pqc-sign/ops@0.3.0`
  * `BlockFfi` -> `srx:block-ffi/host@0.3.0`
* **`sharbh:core@2.0.0` contract (`ADR-0013`):** `SHARBH_CORE_WIT_CONTRACT` freezes `"sharbh:core@2.0.0"` inside rendered WIT headers (`// sharbh-core: sharbh:core@2.0.0`) and `sn-bridge` `PROOF_WIT_CONTRACT_V2`. `effect_to_wit_bindings` returns the canonical binding table above.
* **Export `Secret<T>` deny (`SN-INV-01`):** `emit_wasm_with_export_prefix` emits `E_SN_SECRET_WIT_EXPORT` when a `pub fn` export returns `Secret<T>` (direct or nested) or accepts `Secret<T>` without routed `PqcKem`/`PqcSign` effects.
* **Timing boundary:** Guest `fuel` does **not** hide host wall-clock timing; `@crypto_leaf` functions fail with `WASM_NO_CRYPTO`, and `PqcKem`/`PqcSign` run in external constant-time archives.
* **Array repeats:** Lower `[v; N]` with `N >= 16` as a runtime loop, so code size does not grow with `N`. An array repeat larger than `2147483647` bytes fails with `WASM_ARRAY_TOO_LARGE`.
* **CLI:** Run `srx-sn emit-wasm --out-dir <dir> [--contracts erase|trap] [--preset sbc-tight|desktop-cli] <path...>` or `srx-sn pkg-emit-wasm --out-dir <dir> [--locked] [--preset sbc-tight|desktop-cli] <sn.toml>`.

## 2. Host-Tier DoS Presets and Guest Isolation (`Q3`)

Hosts isolate Shulni and untrusted `anomalyco/blood` `wasm32` guests behind named presets:

* **`sbc-tight`:** Targets `512 MiB` single-board computers (`SBCs`, `<= 32 MiB` idle `VmRSS`). `HostPreset::SbcTight` sets `128` max pages (`8 MiB`), `64 KiB` `cabi_realloc` cap, `64 KiB` stream chunks, `1,000,000` fuel, and `64` PQC calls/s.
* **`desktop-cli`:** Targets desktop and CLI guests (`bgrep`, `bjq`, `pn-web`). `HostPreset::DesktopCli` sets `256` max pages (`16 MiB`), `1 MiB` `cabi_realloc` cap, `256 KiB` stream chunks, `20,000,000` fuel, and `512` PQC calls/s.
* **Required `wasmtime` controls:** Configure `fuel`, cooperative `epoch_interruption` (`N × quantum`), `StoreLimits` (linear memory and tables), per-call and cumulative `cabi_realloc` limits with store reset policy, and chunked streaming (`64–256 KiB` frames) for oversized payloads.
* **Memory and secret isolation:** Enforce zero shared linear memory between guests. Marshal `srx_slice_t` and Blood inline strings through canonical `WIT` `(ptr, len)` copies. Keep zero plaintext `Secret<T>` bytes inside guest memory. Use per-instance opaque `u64` handle tables with Cedar authorization checks and PQC call rate limits.

Finalize exact numeric defaults during `v0.3.0` profiling on real `pn-web` and Blood guests.

## 3. Differential Equivalence Gate (`G10`)

* `crates/srx-sn/tests/wasm_g10.rs` runs `10,000` differential programs across `Backend Tier 1` (ISO C11) and `Backend Tier 2` (`wasm32` in V8).
* Return values are bit-identical (`0` disagreements) with deterministic traps aligned with `crates/sn-base/src/math.rs`: `TrapKind::AddOverflow`, `TrapKind::SubUnderflow`, `TrapKind::MulOverflow`, `TrapKind::DivByZero`, `TrapKind::DivOverflow`, `TrapKind::ShiftRange` (width-accurate per operand), and `TrapKind::Bounds`.
* Shared `u8` `SnFaultKind` codes (`1..=11`, `crates/srx-sn/src/fault.rs`) map `1..=7` onto those seven `TrapKind` variants.
* Codes `8..=11` represent `RequiresFailed`, `EnsuresFailed`, `InvalidState`, and `TryUnwrap`.
* `requires ... else <err>` guards run at entry in source order under both `--contracts=erase` and `--contracts=trap`.
* A failing `requires ... else <err>` guard returns `<err>` directly and skips `ensures` evaluation.
* `crates/srx-sn/tests/wasm_blood_wit.rs` validates `HostPreset` memory caps and host-mediated `WIT` isolation between Shulni and untrusted Blood-model guests.
* Test `anomalyco/blood` interoperability via host-mediated `WIT` fixtures only.
