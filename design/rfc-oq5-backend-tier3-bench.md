# OQ-5 Backend Tier 3 Phase 0 Dev-Loop Baseline Receipt

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [OQ-5 RFC](./rfc-oq5-backend-tier3.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Design Index](./README.md)

---

## Scope and Measurement Environment

This receipt records the `OQ-5` Phase 0 baseline measurement for `Backend Tier 3` (`design/rfc-oq5-backend-tier3.md`). It compares warm `Backend Tier 1` (`clang -std=c11 -O0`) compile-run latency against the pre-compiled OS linker floor (`os_link_c11_o0`).

* **Command:** `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- bench c11-devloop --iters 5 --warmup 1 --loc 10000 --seed 42 --srx-sn target/debug/srx-sn`
* **Platform:** `macos-aarch64` (`arm64`)
* **Compiler:** `Apple clang version 21.0.0 (clang-2100.5.3.3)` (`gcc` wrapper resolves to Apple clang on this host)
* **Oracle Sanitizer:** `-fsanitize=address,undefined -fno-sanitize-recover=all`
* **Parameters:** `loc = 10000`, `seed = 42`, `warmup = 1`, `iters = 5`
* **Unmeasured Platform:** `linux-aarch64` is `unmeasured` on this host and requires a separate Linux `aarch64` run.

## Raw Timings (`macos-aarch64`)

All measured lanes passed stdout `SHA-256` parity against the sanitizer oracle (`checksum_ok = true`). In `os_link_c11_o0`, the compile columns store pre-compiled object link time (`T_link`).

| Unit | Lane | Compile/Link p50 (ms) | Compile/Link p95 (ms) | Compile/Link p99 (ms) | Run p50 (ms) | Run p95 (ms) | Run p99 (ms) | Total p50 (ms) | Total p95 (ms) | Total p99 (ms) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `sn_base_pkg` | `clang_c11_o0` | `264.096` | `373.000` | `373.000` | `264.731` | `362.137` | `362.137` | `528.827` | `647.583` | `647.583` |
| `sn_base_pkg` | `os_link_c11_o0` | `61.096` | `108.143` | `108.143` | `17.080` | `23.500` | `23.500` | `82.154` | `122.472` | `122.472` |
| `sn_base_slice` | `clang_c11_o0` | `153.628` | `184.627` | `184.627` | `267.556` | `301.612` | `301.612` | `428.728` | `455.239` | `455.239` |
| `sn_base_slice` | `os_link_c11_o0` | `68.700` | `88.238` | `88.238` | `15.535` | `20.014` | `20.014` | `87.914` | `103.773` | `103.773` |
| `sn_base_lease` | `clang_c11_o0` | `129.836` | `177.844` | `177.844` | `266.181` | `281.597` | `281.597` | `401.584` | `450.960` | `450.960` |
| `sn_base_lease` | `os_link_c11_o0` | `66.288` | `68.528` | `68.528` | `16.539` | `21.216` | `21.216` | `79.707` | `86.266` | `86.266` |
| `fixture_10k` | `clang_c11_o0` | `1070.386` | `1283.997` | `1283.997` | `259.798` | `284.822` | `284.822` | `1330.184` | `1568.819` | `1568.819` |
| `fixture_10k` | `os_link_c11_o0` | `52.761` | `83.225` | `83.225` | `15.695` | `18.715` | `18.715` | `71.476` | `99.375` | `99.375` |

### Oracle `SHA-256` Digests

* `sn_base_pkg`: `cd3227de0adfc4c18ddeb6e2c4b178f780fa5832fafcb7f562a938cbff892f8b`
* `sn_base_slice`: `2e4443e31fce9987b1b751b44b61a1646bb84daaa5fc281adc7a7bea46a27ea9`
* `sn_base_lease`: `3ef4c73dc09a4b453bbca80ce7a86123316fbaecaa1e18d124aea8a0f6a31dea`
* `fixture_10k`: `82eaf32c8b9382a1af530805d46aff2c6f33f384068e704263eeabd14f76be77`

## Phase 0 Go / No-Go Evaluation (`fixture_10k`)

Gate thresholds match [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md): `T_c11_o0 > 120.0 ms`, `T_link / T_c11_o0 < 0.50`, and Phase 2 direct-executable eligibility at `T_link / T_c11_o0 >= 0.25`.

| Gate | `T_c11_o0` (ms) | `T_link` (ms) | `T_link / T_c11_o0` | Phase 2 Direct Exec Eligible | Verdict | Reason |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| `compile_run_gate` | `1330.184` | `52.761` | `0.0397` | `false` | `go` | `meets_oq5_phase0_thresholds` |
| `compile_only_gate` | `1070.386` | `52.761` | `0.0493` | `false` | `go` | `meets_oq5_phase0_thresholds` |
| `link_plus_run_gate` | `1330.184` | `71.476` | `0.0537` | `false` | `go` | `meets_oq5_phase0_thresholds` |

### Execution-Time Note (`macos-aarch64`)

On `macos-aarch64`, `-O0` compiler lanes (`clang_c11_o0`, `clang_c23_o0`, `clangxx_cpp23_o0`) recorded `run_p50_ms` near `260–268 ms` across all four units. By comparison, `-O2` lanes and `os_link_c11_o0` recorded `run_p50_ms` near `13–25 ms`. This difference indicates per-binary macOS launch or validation overhead when executing freshly compiled `-O0` artifacts. The `compile_only_gate` excludes `run_p50_ms` and still passes with `T_link / T_c11_o0 = 0.0493` (`52.761 ms` vs `1070.386 ms`).

On this `macos-aarch64` host, the OS linker floor stays well below `0.25` across all three gate views. Phase 1 `pkg.o` plus OS linker (`ld`) remains the indicated `v1` architecture, and Phase 2 direct executable emission is not eligible on `macos-aarch64`.

## Remaining Prerequisites

1. Run `cargo xtask bench c11-devloop --iters 5 --warmup 1 --loc 10000 --seed 42` on `linux-aarch64` and record the Linux receipt.
2. Close gate `G8` (`SN-DEF-008`, full `.sn` self-hosting parity) before starting any `Backend Tier 3` codegen work.
