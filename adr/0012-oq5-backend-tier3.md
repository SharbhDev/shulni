# ADR-0012: OQ-5 Backend Tier 3 Phase 0 Go Decision (`Linux aarch64` `ELF64`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-29`
* **Scope:** Post-`v0.4.0` `OQ-5` `Backend Tier 3` Phase 0 gate (`Linux aarch64` `ELF64`), `bench_devloop.rs`, `.github/workflows/oq5-bench.yml`, and `c11.rs` `NewlineCursor`.
* **References:** [OQ-5 RFC](../design/rfc-oq5-backend-tier3.md) | [Phase 0 Receipt](../design/rfc-oq5-backend-tier3-bench.md) | [Review Report](../design/rfc-oq5-backend-tier3-review.md) | [ADR-0004](./0004-wasm-backend.md) | [ADR-0009](./0009-oracle-retirement.md) | [ADR-0011](./0011-c23-cpp23-polyglot-backend.md) | [FTLC Brief](../design/rfc-ftlc-lessons.md)

## Context

[ADR-0004](./0004-wasm-backend.md) deferred `OQ-5` (`Backend Tier 3` native emitter evaluation) until gate `G8` (`SN-DEF-008`) closes.
The `Proposed` RFC [design/rfc-oq5-backend-tier3.md](../design/rfc-oq5-backend-tier3.md) defines a Phase 0-first decision gate.
`Linux aarch64` governs the `v1` verdict while `macOS aarch64` measurements stay informational.

Before running `Linux aarch64`, profiling revealed an `O(N^2)` `.lines().count()` rescan in `crates/srx-sn/src/c11.rs`.
Replacing those rescans with `NewlineCursor` cut `fixture_10k` CPU emit time from `0.49 s` to `0.02 s` (`24.5x`) with byte-identical output.

On `2026-12-29`, GitHub Actions workflow `.github/workflows/oq5-bench.yml` run `52560227805` executed the decomposed Phase 0 benchmark on `ubuntu-24.04-arm`.
Parameters matched `loc = 10000`, `seed = 42`, `warmup = 2`, `iters = 20`, `driver_c_precompiled = true`, and `target/release/srx-sn`.

## Governing Measurements (`linux-aarch64`, `fixture_10k`, `p50`)

| Metric | `linux-aarch64` (Governing) | `macos-aarch64` (Informational) |
| :--- | ---: | ---: |
| `T_emit_c11` | `69.358 ms` | `76.541 ms` |
| `T_cc_o0` (`clang -std=c11 -O0 -c`) | `518.900 ms` | `226.991 ms` |
| `T_emit_c11 + T_cc_o0` (paired) | `587.193 ms` | `302.023 ms` |
| `T_link_t1` | `30.286 ms` | `65.217 ms` |
| `T_exec_first` / `T_exec_warm` | `0.773 ms` / `0.622 ms` | `17.185 ms` / `4.569 ms` |
| `T_total_first` / `T_total_warm` | `618.326 ms` / `618.192 ms` | `405.623 ms` / `394.138 ms` |
| `headroom_ratio` (`> 0.50` required) | `0.9497` | `0.7446` |
| `link_ratio` (`>= 0.25` for direct exec) | `0.0490` | `0.1608` |
| `clang_c11_o1` / `o2` total (no emit) | `1199.842 ms` / `1295.165 ms` | `410.223 ms` / `577.473 ms` |
| `checkpoint0_first_exec_gate` | **`go`** | `go` (informational) |

## Decision

1. **Record Checkpoint 0 verdict as `go` for `Linux aarch64` `ELF64` (`pkg.o` + host `cc`):**
   * `headroom_ratio` equals `0.9497` (`587.193 / 618.326 ms`), well above the `0.50` floor.
   * `T_cc_o0` takes `83.9%` of `T_total_first`, whereas runtime stays below `0.8 ms` across `-O0`, `-O1`, and `-O2`.
   * Increasing optimization to `-O1` (`1199.842 ms`) or `-O2` (`1295.165 ms`) doubles compile latency without runtime gain.

2. **Keep direct static `ELF64` executable emission deferred:**
   * `link_ratio` equals `0.0490` (`30.286 ms`), well below the `0.25` eligibility threshold.
   * Phase 1 uses one unified `pkg.o` and one host `cc` call (`pkg.o` before `.a` archives).

3. **Keep Phase 1 gated strictly on `G8` (`SN-DEF-008`) closure:**
   * Zero `Backend Tier 3` codegen starts before `compiler/srx-sn/` provides Typed SSA IR, CLI, I/O, and `bootstrap/stage0/stage0_min.c`.
   * Retiring `crates/srx-sn/` receives zero `Tier 3` code per [ADR-0009](./0009-oracle-retirement.md).

4. **Preserve Checkpoint 2 acceptance bars:**
   * Pilot `T_emit_t3 + T_link_t3 + T_exec_first_t3` must stay `<= 309.163 ms` (`50%` of `618.326 ms`).
   * Pilot `T_exec_warm_t3` must stay `<= 0.622 ms` (`C4` runtime bound).
   * `sn_diff.rs` must pass `10,000` seeded samples with zero mismatches against `Backend Tier 1`.

## Consequences

* **Positive:** `OQ-5` advances past Checkpoint 0 with clean, low-variance `ubuntu-24.04-arm` evidence (run `52560227805`).
  The `c11.rs` `NewlineCursor` fix already removes `~450 ms` of quadratic emission overhead for every user today.
* **Trade-off:** `Linux aarch64` `ELF64` codegen waits until `G8` completes.
  `macOS` `Mach-O`, `x86-64` `ELF64`, `Win64` `PE/COFF`, and `exec_elf64.sn` remain deferred.
* **Unchanged:** `Backend Tier 1` stays default and permanent for releases, `G9`, MCUs, and `G8` `DDC`.
  `SRX_ABI_VERSION` stays `1u`, and all frozen manifest counts stay unchanged.

## Cross-References

* [design/rfc-oq5-backend-tier3.md](../design/rfc-oq5-backend-tier3.md)
* [design/rfc-oq5-backend-tier3-bench.md](../design/rfc-oq5-backend-tier3-bench.md)
* [design/rfc-oq5-backend-tier3-review.md](../design/rfc-oq5-backend-tier3-review.md)
* [ADR-0004](./0004-wasm-backend.md)
* [ADR-0009](./0009-oracle-retirement.md)
* [ADR-0011](./0011-c23-cpp23-polyglot-backend.md)
