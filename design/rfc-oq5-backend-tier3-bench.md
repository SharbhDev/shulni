# OQ-5 Backend Tier 3 Phase 0 Dev-Loop Baseline Receipt

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [OQ-5 RFC](./rfc-oq5-backend-tier3.md) | [ADR-0012](../adr/0012-oq5-backend-tier3.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Design Index](./README.md)

---

## Scope and Measurement Environment

This receipt records the decomposed `OQ-5` Phase 0 baseline on `macos-aarch64` after fixing the `O(N^2)` line scan in `crates/srx-sn/src/c11.rs` (`NewlineCursor`). It is `informational` only (`platform_governs_v1 = false`). `Linux aarch64` governs the `v1` verdict in `adr/0012-oq5-backend-tier3.md`.

* **Command:** `cargo run --manifest-path crates/sn-xtask/Cargo.toml -- bench c11-devloop --measure-link --iters 20 --warmup 2 --loc 10000 --seed 42 --srx-sn target/release/srx-sn`
* **Platform:** `macos-aarch64` (`aarch64`, `platform_governs_v1 = false`)
* **Compiler:** `Apple clang version 21.0.0 (clang-2100.5.3.3)` (`gcc` wrapper resolves to Apple clang on this host)
* **Oracle Sanitizer:** `-fsanitize=address,undefined -fno-sanitize-recover=all`
* **Parameters:** `loc = 10000`, `seed = 42`, `warmup = 2`, `iters = 20`, `driver_c_precompiled = true`
* **Governing Platform:** `linux-aarch64` (`ubuntu-24.04-arm`) completed in GitHub Actions run `52560227805` (`platform_governs_v1 = true`, recorded in [ADR-0012](../adr/0012-oq5-backend-tier3.md)).

## Raw Timings (`macos-aarch64`, `iters = 20`, Post-`NewlineCursor`)

All measured lanes passed stdout `SHA-256` parity against the sanitizer oracle (`checksum_ok = true`). In `os_link_c11_o0`, the compile columns store pre-compiled object link time (`T_link`).

| Unit | Lane | Compile/Link p50 (ms) | Compile/Link p95 (ms) | Compile/Link p99 (ms) | Run p50 (ms) | Run p95 (ms) | Run p99 (ms) | Total p50 (ms) | Total p95 (ms) | Total p99 (ms) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `sn_base_pkg` | `clang_c11_o0` | `127.352` | `167.494` | `167.494` | `260.233` | `367.459` | `367.459` | `384.911` | `527.334` | `527.334` |
| `sn_base_pkg` | `clang_c11_o1` | `170.903` | `194.550` | `194.550` | `12.593` | `16.603` | `16.603` | `182.338` | `206.579` | `206.579` |
| `sn_base_pkg` | `clang_c11_o2` | `209.842` | `325.811` | `325.811` | `13.616` | `31.998` | `31.998` | `221.549` | `345.129` | `345.129` |
| `sn_base_pkg` | `os_link_c11_o0` | `54.364` | `149.788` | `149.788` | `14.096` | `30.863` | `30.863` | `68.212` | `162.442` | `162.442` |
| `sn_base_slice` | `clang_c11_o0` | `111.515` | `227.982` | `227.982` | `261.596` | `285.776` | `285.776` | `375.182` | `482.613` | `482.613` |
| `sn_base_slice` | `clang_c11_o1` | `135.274` | `584.675` | `584.675` | `12.903` | `76.448` | `76.448` | `148.177` | `597.469` | `597.469` |
| `sn_base_slice` | `clang_c11_o2` | `120.691` | `289.715` | `289.715` | `12.734` | `23.725` | `23.725` | `137.471` | `302.392` | `302.392` |
| `sn_base_slice` | `os_link_c11_o0` | `50.177` | `125.678` | `125.678` | `12.595` | `34.560` | `34.560` | `62.819` | `160.238` | `160.238` |
| `sn_base_lease` | `clang_c11_o0` | `141.212` | `271.300` | `271.300` | `260.100` | `273.651` | `273.651` | `397.366` | `529.764` | `529.764` |
| `sn_base_lease` | `clang_c11_o1` | `124.450` | `163.931` | `163.931` | `13.772` | `30.164` | `30.164` | `138.451` | `176.277` | `176.277` |
| `sn_base_lease` | `clang_c11_o2` | `118.563` | `140.064` | `140.064` | `12.773` | `20.221` | `20.221` | `131.307` | `159.944` | `159.944` |
| `sn_base_lease` | `os_link_c11_o0` | `64.206` | `131.575` | `131.575` | `14.222` | `25.273` | `25.273` | `82.883` | `145.751` | `145.751` |
| `fixture_10k` | `clang_c11_o0` | `231.088` | `416.219` | `416.219` | `257.883` | `352.916` | `352.916` | `493.194` | `674.103` | `674.103` |
| `fixture_10k` | `clang_c11_o1` | `395.736` | `819.719` | `819.719` | `13.296` | `24.709` | `24.709` | `410.223` | `844.428` | `844.428` |
| `fixture_10k` | `clang_c11_o2` | `562.677` | `827.672` | `827.672` | `14.271` | `27.423` | `27.423` | `577.473` | `855.095` | `855.095` |
| `fixture_10k` | `os_link_c11_o0` | `61.515` | `190.726` | `190.726` | `15.300` | `39.499` | `39.499` | `76.215` | `230.225` | `230.225` |

### Oracle `SHA-256` Digests

* `sn_base_pkg`: `cd3227de0adfc4c18ddeb6e2c4b178f780fa5832fafcb7f562a938cbff892f8b`
* `sn_base_slice`: `2e4443e31fce9987b1b751b44b61a1646bb84daaa5fc281adc7a7bea46a27ea9`
* `sn_base_lease`: `3ef4c73dc09a4b453bbca80ce7a86123316fbaecaa1e18d124aea8a0f6a31dea`
* `fixture_10k`: `82eaf32c8b9382a1af530805d46aff2c6f33f384068e704263eeabd14f76be77`

## Decomposed `fixture_10k` Phase 0 Timings (`driver_c_precompiled = true`)

Each iteration removes prior `fixture_10k.c`, `fixture_10k.o`, and binary files before timing. It runs the linked binary twice to separate `T_exec_first` and `T_exec_warm`.

| Component | Pre-Fix p50 (ms) | Post-Fix p50 (ms) | Post-Fix p95 (ms) | Post-Fix p99 (ms) |
| :--- | ---: | ---: | ---: | ---: |
| `T_emit_c11` (`target/release/srx-sn`) | `525.220` | `76.541` | `349.723` | `349.723` |
| `T_cc_o0` (`clang -std=c11 -O0 -c`) | `154.157` | `226.991` | `394.981` | `394.981` |
| `T_emit_c11 + T_cc_o0` (paired) | `680.335` | `302.023` | `542.912` | `542.912` |
| `T_link_t1` (`clang unit.o driver.o`) | `37.167` | `65.217` | `135.435` | `135.435` |
| `T_exec_first` (fresh binary) | `16.127` | `17.185` | `26.722` | `26.722` |
| `T_exec_warm` (immediate second run) | `2.281` | `4.569` | `22.925` | `22.925` |
| `T_total_first` (paired sum) | `737.953` | `405.623` | `598.060` | `598.060` |
| `T_total_warm` (paired sum) | `724.894` | `394.138` | `587.533` | `587.533` |

## Phase 0 Headroom Evaluation (`macos-aarch64`, Informational)

Gate rules match [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md): `headroom_ratio = (T_emit_c11 + T_cc_o0) / T_total > 0.50` and `phase2_direct_exec_eligible` at `link_ratio >= 0.25`.

| Gate | `T_emit + T_cc` (ms) | `T_link_t1` (ms) | `T_total` (ms) | `headroom_ratio` | `link_ratio` | Direct Exec Eligible | Verdict | Reason |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- | :--- | :--- |
| `checkpoint0_first_exec_gate` | `302.023` | `65.217` | `405.623` | `0.7446` | `0.1608` | `false` | `go` | `meets_oq5_phase0_headroom` |
| `warm_exec_reference_gate` | `302.023` | `65.217` | `394.138` | `0.7663` | `0.1655` | `false` | `go` | `meets_oq5_phase0_headroom` |

### Key Observations (`macos-aarch64`)

1. **`NewlineCursor` cut `T_emit_c11` by `6.86x` wall `p50` (`24.5x` CPU):** Replacing three `.lines().count()` rescans per function cut CPU time from `0.49 s` to `0.02 s` with byte-identical `.c`, `.h`, and `.map.yaml` output.
2. **`T_cc_o0` now dominates total time:** `clang -std=c11 -O0 -c` takes `226.991 ms` (`56.0%` of `T_total_first`). Total headroom stays at `0.7446` (`> 0.50`).
3. **Host jitter raised `p95` tails:** Elevated host load during the post-fix run lifted `T_cc_o0`, `T_link_t1`, and `p95` values relative to the pre-fix run.
4. **Linker floor stays below `0.25`:** `link_ratio` is `0.1608` (`65.217 ms`). Direct executable emission stays deferred.
5. **Pre-linked binaries avoid the `-O0` run spike:** Fused `clang_c11_o0` runs near `258–262 ms`. Linking precompiled `driver.o` runs at `17.185 ms` first and `4.569 ms` warm.
6. **Reference `-O1`/`-O2` lanes:** On `fixture_10k` (without `T_emit_c11`), `clang_c11_o1` runs in `410.223 ms` total (`13.296 ms` run). `clang_c11_o2` runs in `577.473 ms` total (`14.271 ms` run).

## Governing `linux-aarch64` Receipt (`ubuntu-24.04-arm`, Run `52560227805`)

* **Workflow:** `.github/workflows/oq5-bench.yml` (`https://github.com/Tantrh/shulni/actions/runs/52560227805`)
* **Platform:** `linux-aarch64` (`aarch64`, `platform_governs_v1 = true`)
* **Compilers:** `Ubuntu clang version 18.1.3 (1ubuntu1)`, `gcc (Ubuntu 13.3.0-6ubuntu2~24.04.2) 13.3.0`
* **Parameters:** `loc = 10000`, `seed = 42`, `warmup = 2`, `iters = 20`, `driver_c_precompiled = true`, `target/release/srx-sn`

| Unit | Lane | Compile/Link p50 (ms) | Compile/Link p95 (ms) | Run p50 (ms) | Total p50 (ms) | Total p95 (ms) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `sn_base_pkg` | `clang_c11_o0` | `142.112` | `144.021` | `0.786` | `142.921` | `144.766` |
| `sn_base_pkg` | `clang_c11_o1` | `216.441` | `220.427` | `0.746` | `217.203` | `221.173` |
| `sn_base_pkg` | `clang_c11_o2` | `237.291` | `241.030` | `0.748` | `238.028` | `241.822` |
| `sn_base_pkg` | `os_link_c11_o0` | `26.979` | `27.808` | `0.786` | `27.779` | `28.549` |
| `sn_base_slice` | `clang_c11_o0` | `80.385` | `81.564` | `0.758` | `81.161` | `82.299` |
| `sn_base_slice` | `clang_c11_o1` | `95.749` | `114.776` | `0.724` | `96.485` | `115.677` |
| `sn_base_slice` | `clang_c11_o2` | `103.729` | `105.285` | `0.731` | `104.487` | `106.053` |
| `sn_base_slice` | `os_link_c11_o0` | `26.273` | `27.112` | `0.716` | `27.008` | `27.803` |
| `sn_base_lease` | `clang_c11_o0` | `83.310` | `102.563` | `0.750` | `84.092` | `103.477` |
| `sn_base_lease` | `clang_c11_o1` | `100.198` | `102.243` | `0.722` | `100.917` | `102.998` |
| `sn_base_lease` | `clang_c11_o2` | `104.744` | `106.379` | `0.757` | `105.447` | `107.138` |
| `sn_base_lease` | `os_link_c11_o0` | `25.944` | `26.684` | `0.727` | `26.669` | `27.458` |
| `fixture_10k` | `clang_c11_o0` | `587.397` | `614.286` | `0.762` | `588.149` | `615.071` |
| `fixture_10k` | `clang_c11_o1` | `1199.095` | `1228.242` | `0.751` | `1199.842` | `1229.020` |
| `fixture_10k` | `clang_c11_o2` | `1294.362` | `1360.016` | `0.760` | `1295.165` | `1360.806` |
| `fixture_10k` | `os_link_c11_o0` | `29.913` | `31.828` | `0.749` | `30.626` | `32.679` |

### Decomposed `fixture_10k` Phase 0 Timings (`linux-aarch64`)

| Component | p50 (ms) | p95 (ms) | p99 (ms) |
| :--- | ---: | ---: | ---: |
| `T_emit_c11` (`target/release/srx-sn`) | `69.358` | `70.769` | `70.769` |
| `T_cc_o0` (`clang -std=c11 -O0 -c`) | `518.900` | `539.284` | `539.284` |
| `T_emit_c11 + T_cc_o0` (paired) | `587.193` | `607.889` | `607.889` |
| `T_link_t1` (`clang unit.o driver.o`) | `30.286` | `31.089` | `31.089` |
| `T_exec_first` (fresh binary) | `0.773` | `0.888` | `0.888` |
| `T_exec_warm` (immediate second run) | `0.622` | `0.672` | `0.672` |
| `T_total_first` (paired sum) | `618.326` | `639.303` | `639.303` |
| `T_total_warm` (paired sum) | `618.192` | `639.136` | `639.136` |

### Governing Headroom Verdict (`linux-aarch64`)

| Gate | `T_emit + T_cc` (ms) | `T_link_t1` (ms) | `T_total` (ms) | `headroom_ratio` | `link_ratio` | Direct Exec Eligible | Verdict | Reason |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- | :--- | :--- |
| `checkpoint0_first_exec_gate` | `587.193` | `30.286` | `618.326` | `0.9497` | `0.0490` | `false` | **`go`** | `meets_oq5_phase0_headroom` |
| `warm_exec_reference_gate` | `587.193` | `30.286` | `618.192` | `0.9499` | `0.0490` | `false` | **`go`** | `meets_oq5_phase0_headroom` |

`T_cc_o0` takes `83.9%` of `T_total_first`, whereas runtime stays below `0.8 ms` at `-O0`, `-O1`, and `-O2`. `-O1` (`1199.842 ms`) and `-O2` (`1295.165 ms`) roughly double compile cost with zero runtime gain. `link_ratio` (`0.0490`) stays well below `0.25`, keeping direct executable emission deferred.

## Remaining Prerequisites

1. Close gate `G8` (`SN-DEF-008`, full `.sn` self-hosting parity) before starting any `Backend Tier 3` codegen work.
