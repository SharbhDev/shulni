# OQ-5 Backend Tier 3 Phase 0 Dev-Loop Baseline Receipt

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [OQ-5 RFC](./rfc-oq5-backend-tier3.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Design Index](./README.md)

---

## Scope and Measurement Environment

This receipt records the decomposed `OQ-5` Phase 0 baseline on `macos-aarch64` (`informational` only; `platform_governs_v1 = false`). It aligns with the `Proposed` Phase 0 equations in [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md). `Linux aarch64` governs the `v1` verdict in `adr/0012-oq5-backend-tier3.md`.

* **Command:** `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- bench c11-devloop --measure-link --iters 20 --warmup 2 --loc 10000 --seed 42 --srx-sn target/release/srx-sn`
* **Platform:** `macos-aarch64` (`aarch64`, `platform_governs_v1 = false`)
* **Compiler:** `Apple clang version 21.0.0 (clang-2100.5.3.3)` (`gcc` wrapper resolves to Apple clang on this host)
* **Oracle Sanitizer:** `-fsanitize=address,undefined -fno-sanitize-recover=all`
* **Parameters:** `loc = 10000`, `seed = 42`, `warmup = 2`, `iters = 20`, `driver_c_precompiled = true`
* **Unmeasured Platform:** `linux-aarch64` is `unmeasured` and requires a separate Linux `aarch64` run for Checkpoint 0.

## Raw Timings (`macos-aarch64`, `iters = 20`)

All measured lanes passed stdout `SHA-256` parity against the sanitizer oracle (`checksum_ok = true`). In `os_link_c11_o0`, the compile columns store pre-compiled object link time (`T_link`).

| Unit | Lane | Compile/Link p50 (ms) | Compile/Link p95 (ms) | Compile/Link p99 (ms) | Run p50 (ms) | Run p95 (ms) | Run p99 (ms) | Total p50 (ms) | Total p95 (ms) | Total p99 (ms) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `sn_base_pkg` | `clang_c11_o0` | `87.800` | `102.641` | `102.641` | `259.469` | `271.779` | `271.779` | `348.063` | `362.292` | `362.292` |
| `sn_base_pkg` | `clang_c11_o1` | `213.057` | `347.023` | `347.023` | `14.506` | `41.336` | `41.336` | `227.563` | `361.019` | `361.019` |
| `sn_base_pkg` | `clang_c11_o2` | `224.690` | `430.894` | `430.894` | `13.502` | `29.040` | `29.040` | `243.371` | `459.125` | `459.125` |
| `sn_base_pkg` | `os_link_c11_o0` | `51.684` | `75.083` | `75.083` | `14.441` | `20.309` | `20.309` | `66.016` | `93.500` | `93.500` |
| `sn_base_slice` | `clang_c11_o0` | `82.787` | `139.440` | `139.440` | `254.535` | `353.284` | `353.284` | `342.009` | `436.071` | `436.071` |
| `sn_base_slice` | `clang_c11_o1` | `88.860` | `97.118` | `97.118` | `12.908` | `16.435` | `16.435` | `102.010` | `111.446` | `111.446` |
| `sn_base_slice` | `clang_c11_o2` | `94.773` | `111.304` | `111.304` | `11.769` | `27.467` | `27.467` | `107.926` | `129.236` | `129.236` |
| `sn_base_slice` | `os_link_c11_o0` | `35.194` | `37.855` | `37.855` | `13.423` | `15.029` | `15.029` | `49.081` | `50.892` | `50.892` |
| `sn_base_lease` | `clang_c11_o0` | `74.061` | `87.854` | `87.854` | `256.219` | `262.652` | `262.652` | `334.808` | `349.556` | `349.556` |
| `sn_base_lease` | `clang_c11_o1` | `82.296` | `95.489` | `95.489` | `10.633` | `16.641` | `16.641` | `93.933` | `105.448` | `105.448` |
| `sn_base_lease` | `clang_c11_o2` | `79.770` | `86.704` | `86.704` | `13.621` | `17.918` | `17.918` | `94.463` | `102.972` | `102.972` |
| `sn_base_lease` | `os_link_c11_o0` | `34.445` | `38.756` | `38.756` | `15.044` | `18.574` | `18.574` | `49.503` | `54.933` | `54.933` |
| `fixture_10k` | `clang_c11_o0` | `182.004` | `196.411` | `196.411` | `263.817` | `320.420` | `320.420` | `446.767` | `501.261` | `501.261` |
| `fixture_10k` | `clang_c11_o1` | `313.174` | `341.445` | `341.445` | `15.774` | `32.871` | `32.871` | `329.117` | `354.881` | `354.881` |
| `fixture_10k` | `clang_c11_o2` | `345.341` | `381.553` | `381.553` | `15.915` | `18.463` | `18.463` | `359.703` | `398.017` | `398.017` |
| `fixture_10k` | `os_link_c11_o0` | `37.324` | `41.572` | `41.572` | `15.497` | `21.208` | `21.208` | `53.143` | `61.792` | `61.792` |

### Oracle `SHA-256` Digests

* `sn_base_pkg`: `cd3227de0adfc4c18ddeb6e2c4b178f780fa5832fafcb7f562a938cbff892f8b`
* `sn_base_slice`: `2e4443e31fce9987b1b751b44b61a1646bb84daaa5fc281adc7a7bea46a27ea9`
* `sn_base_lease`: `3ef4c73dc09a4b453bbca80ce7a86123316fbaecaa1e18d124aea8a0f6a31dea`
* `fixture_10k`: `82eaf32c8b9382a1af530805d46aff2c6f33f384068e704263eeabd14f76be77`

## Decomposed `fixture_10k` Phase 0 Timings (`driver_c_precompiled = true`)

Each iteration removes prior `fixture_10k.c`, `fixture_10k.o`, and binary files before timing. It runs the linked binary twice to separate `T_exec_first` and `T_exec_warm`.

| Component | p50 (ms) | p95 (ms) | p99 (ms) |
| :--- | ---: | ---: | ---: |
| `T_emit_c11` (`target/release/srx-sn`) | `525.220` | `546.387` | `546.387` |
| `T_cc_o0` (`clang -std=c11 -O0 -c`) | `154.157` | `169.639` | `169.639` |
| `T_emit_c11 + T_cc_o0` (paired) | `680.335` | `694.736` | `694.736` |
| `T_link_t1` (`clang unit.o driver.o`) | `37.167` | `52.197` | `52.197` |
| `T_exec_first` (fresh binary) | `16.127` | `19.495` | `19.495` |
| `T_exec_warm` (immediate second run) | `2.281` | `4.733` | `4.733` |
| `T_total_first` (paired sum) | `737.953` | `752.051` | `752.051` |
| `T_total_warm` (paired sum) | `724.894` | `737.239` | `737.239` |

## Phase 0 Headroom Evaluation (`macos-aarch64`, Informational)

Gate rules match [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md): `headroom_ratio = (T_emit_c11 + T_cc_o0) / T_total > 0.50` and `phase2_direct_exec_eligible` at `link_ratio >= 0.25`.

| Gate | `T_emit + T_cc` (ms) | `T_link_t1` (ms) | `T_total` (ms) | `headroom_ratio` | `link_ratio` | Direct Exec Eligible | Verdict | Reason |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- | :--- | :--- |
| `checkpoint0_first_exec_gate` | `680.335` | `37.167` | `737.953` | `0.9219` | `0.0504` | `false` | `go` | `meets_oq5_phase0_headroom` |
| `warm_exec_reference_gate` | `680.335` | `37.167` | `724.894` | `0.9385` | `0.0513` | `false` | `go` | `meets_oq5_phase0_headroom` |

### Key Observations (`macos-aarch64`)

1. **`T_emit_c11` dominates total time:** Release `srx-sn` emission takes `525.220 ms` (`71.2%` of `T_total_first`), versus `154.157 ms` for `clang -O0 -c`.
2. **Pre-linked binaries avoid the `-O0` run spike:** Fused `clang_c11_o0` runs near `254–264 ms`. Linking precompiled `driver.o` drops `T_exec_first` to `16.127 ms` and `T_exec_warm` to `2.281 ms`.
3. **Linker floor stays small:** `link_ratio` is `0.0504` (`37.167 ms`), well below `0.25`. Direct executable emission stays deferred.
4. **Reference `-O1`/`-O2` lanes:** On `fixture_10k` (without `T_emit_c11`), `clang_c11_o1` runs in `329.117 ms` total (`15.774 ms` run). `clang_c11_o2` runs in `359.703 ms` total (`15.915 ms` run).

## Remaining Prerequisites

1. Run `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- bench c11-devloop --measure-link --iters 20 --warmup 2 --loc 10000 --seed 42 --srx-sn target/release/srx-sn` on `Linux aarch64` and record the governing Checkpoint 0 receipt in `adr/0012-oq5-backend-tier3.md`.
2. Close gate `G8` (`SN-DEF-008`, full `.sn` self-hosting parity) before starting any `Backend Tier 3` codegen work.
