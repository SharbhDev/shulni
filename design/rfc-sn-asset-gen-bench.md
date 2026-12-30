# Track 4 Phase 1.5 `sn-asset-gen` Empirical Benchmark Receipt

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-30`
* **Standard:** ASD-STE100 Issue 9
* **References:** [sn-asset-gen RFC](./rfc-sn-asset-gen.md) | [Phase 2A RFC](./rfc-sn-asset-gen-phase2a.md) | [C23 Backend Design](./c23-backend.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [Design Index](./README.md)

---

## Scope and Environment

This document records the Track 4 Phase 1.5 empirical benchmark receipt for `sn-asset-gen` on `macos-aarch64`. It measures offline generator overhead, `Tier 0` checking (`G1`), `Backend Tier 1` C compilation, and `Backend Tier 2` WASM output.

* **Command:** `cargo xtask bench asset-gen --iters 10 --warmup 2 --json-out asset-gen-phase15-macos.json`
* **Platform:** `macos-aarch64` (`Apple M5 Max`, `shulni_sha = a32289de`)
* **Profile:** `host-os-slab` (`max_total_rodata_bytes = 262144`)
* **Parameters:** `warmup = 2`, `iters = 10`, `cmd_timeout_s = 20`
* **Compilers:** `Apple clang version 21.0.0 (clang-2100.5.3.3)` (`clang` and `clang++`)
* **Unmeasured Toolchains:** `gcc_15 = unmeasured` (host `gcc` wraps Apple clang), `msvc = unmeasured`
* **Runtime:** `node v26.15.1`, `rustc 1.101.0 (4fe83d837 2026-12-22) (Homebrew)`
* **Gain Formula:** `((baseline - candidate) / baseline) * 100` (positive values indicate smaller or faster candidates)

## Generator Overhead and Source Sizes

Each fixture runs inside an isolated temporary directory with deterministic `K-INV-12`-free payload bytes. `raw_*_u64` entries are synthetic `[U64; N/8]` controls that bypass `sn-asset-gen`.

| Fixture | Kind | Logical (B) | Source (B) | `.sn` (B) | `.sn` Lines | Gen p50 (ms) | Check p50 (ms) | Check p99 (ms) |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_32k` | `raw_bytes` | `32768` | `32768` | `205166` | `2059` | `28.648` | `30.750` | `59.065` |
| `raw_64k` | `raw_bytes` | `65536` | `65536` | `409966` | `4107` | `32.256` | `32.158` | `95.060` |
| `raw_256k` | `raw_bytes` | `262144` | `262144` | `1638769` | `16395` | `96.525` | `59.218` | `124.919` |
| `raw_32k_u64` | `raw_bytes_u64` | `32768` | `null` | `86521` | `1038` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_64k_u64` | `raw_bytes_u64` | `65536` | `null` | `172537` | `2062` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_256k_u64` | `raw_bytes_u64` | `262144` | `null` | `688637` | `8206` | `unmeasured` | `unmeasured` | `unmeasured` |
| `csv_4096x32_bool` | `csv` | `131072` | `720959` | `1544881` | `4142` | `137.372` | `180.572` | `318.559` |
| `csv_4096x32_mixed` | `csv` | `262144` | `728936` | `1552869` | `4142` | `190.396` | `66.234` | `119.122` |

Source `SHA-256` digests:

* `raw_32k` / `raw_32k_u64`: `83b195056e6c98574bc66de8a5896d6d7344abf40fd6dc47a9d9b17387f6fefa`
* `raw_64k` / `raw_64k_u64`: `8d20bb83f015c52911ab444ae0e0973437799971ed169fbaf18e90e4b0059859`
* `raw_256k` / `raw_256k_u64`: `13e1764862c2541779640bc83a0a6eb1f8b6ba78965ebc772bc1254fb7c522da`
* `csv_4096x32_bool`: `e695d97fca1f9fce3496b85f0ca63373994bd4b78c90f9976cedfbf873af9dad`
* `csv_4096x32_mixed`: `436b88477f06f03baa1a435e5ab471c0516407f8d8175c077197429df2ddba53`

## (a) `Tier 0` `srx-sn check` Latency (`G1`, `p99 <= 100.0 ms`)

| Fixture | p50 (ms) | p95 (ms) | p99 (ms) | Within `100.0 ms` |
| :--- | ---: | ---: | ---: | :--- |
| `raw_32k` | `30.665` | `38.046` | `38.046` | `true` |
| `raw_64k` | `33.552` | `71.005` | `71.005` | `true` |
| `raw_256k` | `228.419` | `334.157` | `334.157` | `false` |
| `raw_32k_u64` | `35.998` | `156.111` | `156.111` | `false` |
| `raw_64k_u64` | `76.843` | `881.064` | `881.064` | `false` |
| `raw_256k_u64` | `60.970` | `130.703` | `130.703` | `false` |
| `csv_4096x32_bool` | `280.052` | `454.558` | `454.558` | `false` |
| `csv_4096x32_mixed` | `489.838` | `792.204` | `792.204` | `false` |

`raw_32k` and `raw_64k` stay inside `G1`. `raw_256k`, all three `raw_*_u64` fixtures, and both max-size CSV fixtures exceed `100.0 ms` `p99`. Host load inflated `p95`/`p99` tails on `raw_32k_u64` and `raw_64k_u64` relative to their `p50` values.

## (b) `Backend Tier 1` Emission and Compilation

Current `crates/srx-sn/src/c11.rs` expands `const` arrays onto the caller stack with one assignment per element. That emits `1,745,199 B` of C for `raw_32k` and `14,195,496 B` for `raw_256k`. All `sn_c11_o2`, `sn_c23_o2`, and `sn_cpp23_o2` compiles exceeded the `20 s` timeout except `raw_32k_u64`. An uncapped probe of `raw_32k` ran inside `clang -cc1` for more than `7m54s` before cancellation.

| Fixture | Emit p50 (ms) | `.c` (B) | `.h` (B) | `sn_c11_o2` | `sn_c23_o2` | `sn_cpp23_o2` | `static_c11_o2` p50 (ms) / `.o` (B) | `c23_embed_o2` p50 (ms) / `.o` (B) |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- | :--- | :--- |
| `raw_32k` | `120.637` | `1745199` | `1231` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `144.211` / `33488` | `94.233` / `33488` |
| `raw_64k` | `261.243` | `3500605` | `1231` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `213.526` / `66256` | `105.858` / `66256` |
| `raw_256k` | `1527.402` | `14195496` | `1231` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `564.752` / `262864` | `200.164` / `262864` |
| `raw_32k_u64` | `104.439` | `239809` | `1231` | `9123.041` / `172296` | `9362.977` / `172296` | `6561.198` / `172152` | `unmeasured` | `unmeasured` |
| `raw_64k_u64` | `382.905` | `479027` | `1231` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` |
| `raw_256k_u64` | `161.808` | `1937095` | `1231` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` |
| `csv_4096x32_bool` | `597.893` | `7141768` | `4533` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` |
| `csv_4096x32_mixed` | `1811.576` | `11043258` | `4745` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` |

On all three `raw_bytes` fixtures, `c23_embed_o2` verified `embed_active = true` via `-dM -E` with `--embed-dir`. Both `gcc_c11_o2` and `gcc_c23_o2` report `unmeasured` because no distinct GNU `gcc` binary exists on this host.

### Relative Gains (`raw_bytes`)

| Fixture | `u64` vs `u8` `.sn` Bytes (%) | `u64` vs `u8` Tier 0 p50 (%) | `u64` vs `u8` Tier 0 p99 (%) | `#embed` vs `static_c11` Compile p50 (%) | `#embed` vs `static_c11` `.o` Bytes (%) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `raw_32k` | `57.83` | `-17.39` | `-310.33` | `34.66` | `0.00` |
| `raw_64k` | `57.91` | `-129.02` | `-1140.84` | `50.42` | `0.00` |
| `raw_256k` | `57.98` | `73.31` | `60.89` | `64.56` | `0.00` |

`embed_vs_sn_c11` ratios are `null` because `sn_c11_o2` timed out at `20 s` on all three `raw_bytes` fixtures.

## (c) `Backend Tier 2` (`wasm32`) Headroom and `G10` Parity

Initial linear memory uses `16` pages (`1,048,576 B`) with maximum `256` pages (`16,777,216 B`) and `DATA_SEGMENT_BASE = 524,288 B`.

| Fixture | Emit p50 (ms) | `.wasm` (B) | Gzip (B) | Data Segs | Payload (B) | Headroom to Base (B) | `node` `G10` Parity |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| `raw_32k` | `38.378` | `32960` | `33006` | `1` | `32768` | `491520` | `ok` |
| `raw_64k` | `85.518` | `65728` | `65784` | `1` | `65536` | `458752` | `ok` |
| `raw_256k` | `364.251` | `262336` | `262450` | `1` | `262144` | `262144` | `ok` |
| `raw_32k_u64` | `380.583` | `33066` | `33105` | `1` | `32768` | `491520` | `ok` |
| `raw_64k_u64` | `66.248` | `65835` | `65887` | `1` | `65536` | `458752` | `ok` |
| `raw_256k_u64` | `109.841` | `262443` | `262559` | `1` | `262144` | `262144` | `ok` |
| `csv_4096x32_bool` | `544.808` | `2882858` | `785545` | `0` | `0` | `524288` | `ok` |
| `csv_4096x32_mixed` | `501.597` | `3433814` | `1155071` | `0` | `0` | `524288` | `ok` |

Scalar `raw_bytes` and `raw_*_u64` arrays intern into one active data segment with exact byte parity under `node v26.15.1` (including out-of-bounds `0`). Both CSV fixtures record `segment_count = 0` because `wasm.rs` does not yet intern struct arrays into linear memory. Their `.wasm` binaries inflate to `2.88 MB` and `3.43 MB` (`13.1x`–`22.0x` logical bytes) and pass instantiation plus export checks.

## Gate A/B/C Go/No-Go Verdict

| Gate | Criterion | Result | Value |
| :--- | :--- | :--- | :--- |
| **Gate A** (`G1`) | Any fixture `Tier 0` `p99 > 100.0 ms` | **Breached (`true`)** | Worst `raw_64k_u64` `881.064 ms` (`raw_256k` `334.157 ms`, `csv_4096x32_mixed` `792.204 ms`) |
| **Gate B** (`#embed`) | Probed C23 `#embed` gain `>= 2.0%` | **Pass (`true`)** | Max `+64.56%` compile `p50` vs `static_c11_o2` (`raw_256k`) |
| **Gate C** (`wasm32`) | Positive headroom and `node` `G10` parity | **Pass (`true`)** | All `8/8` fixtures pass headroom and `node` checks |
| **Phase 2A** | Requires Gate A and Gate B | **`go`** | `g1_breached_and_embed_gain_ge_2pct` |

## Key Engineering Conclusions

1. **Primary `Tier 1` bottleneck is stack-expanded emission, not `#embed` syntax:** Replacing per-element stack stores with `static const` `.rodata` arrays drops `raw_256k` compilation from `>20 s` to `564.752 ms`.
2. **Probed C23 `#embed` yields a large secondary compile-time win:** On top of `static const`, `#embed` cuts `clang -std=c23 -O2` `p50` time by `34.66%` (`raw_32k`), `50.42%` (`raw_64k`), and `64.56%` (`raw_256k`) with identical `.o` byte sizes.
3. **Struct-array `.rodata` interning is needed for `Backend Tier 2` CSV:** Both `4,096 × 32` CSV fixtures produce `0` data segments and multi-megabyte `.wasm` bytecode.
4. **Compact `[U64; N/8]` literals cut `.sn` size by `57.9%`:** `raw_256k_u64` reduces `.sn` bytes from `1,638,769 B` to `688,637 B` and cuts `Tier 0` `p50` by `73.31%`.
5. **Follow-on prerequisite:** Per [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md), Phase 2A (`StaticBlobIr` and probed C23 `#embed`) targets `compiler/srx-sn/` after gate `G8` closes.

---

## Linux `x86_64` Receipt (`ubuntu-24.04`, GCC 15.2 & Clang 20.1)

This section records the Track 4 Phase 1.5 receipt from GitHub Actions run [`52838615116`](https://github.com/Tantrh/shulni/actions/runs/52838615116) on `ubuntu-24.04`.

* **Platform:** `linux-x86_64` (`AMD EPYC 9V45 96-Core Processor`, `shulni_sha = 4058f77`)
* **Compilers:** `Ubuntu clang version 20.1.2 (0ubuntu1~24.04.3)`, `gcc-15 (Ubuntu 15.2.0-14ubuntu1~24~ppa1) 15.2.0`
* **Unmeasured Toolchains:** `msvc = unmeasured` (Linux host)
* **Runtime:** `node v22.23.5`, `rustc 1.101.0 (4fe83d837 2026-12-22)`
* **Parameters:** `warmup = 2`, `iters = 10`, `cmd_timeout_s = 20`, `poll_interval_ms = 25`

### Linux `x86_64` Generator and `Tier 0` (`G1`, `p99 <= 100.0 ms`)

| Fixture | `.sn` (B) | Gen p50 (ms) | Check p50 (ms) | `Tier 0` p50 (ms) | `Tier 0` p99 (ms) | Within `100.0 ms` |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `raw_32k` | `205166` | `25.534` | `25.517` | `25.598` | `25.610` | `true` |
| `raw_64k` | `409966` | `25.555` | `25.530` | `25.576` | `25.615` | `true` |
| `raw_256k` | `1638769` | `50.610` | `50.589` | `100.866` | `100.943` | `false` |
| `raw_32k_u64` | `86521` | `unmeasured` | `unmeasured` | `25.596` | `26.445` | `true` |
| `raw_64k_u64` | `172537` | `unmeasured` | `unmeasured` | `25.576` | `25.700` | `true` |
| `raw_256k_u64` | `688637` | `unmeasured` | `unmeasured` | `25.571` | `25.608` | `true` |
| `csv_4096x32_bool` | `1544881` | `50.586` | `50.616` | `126.029` | `126.052` | `false` |
| `csv_4096x32_mixed` | `1552869` | `50.597` | `50.576` | `151.031` | `176.063` | `false` |

### Linux `x86_64` `Backend Tier 1` (Clang 20.1 & GCC 15.2)

| Fixture | Emit p50 (ms) | `sn_c11_o2` | `gcc_c11_o2` | `gcc_c23_o2` | `gcc_static_c11_o2` / `.o` | `gcc_c23_embed_o2` / `.o` | `static_c11_o2` / `.o` | `c23_embed_o2` / `.o` |
| :--- | ---: | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `raw_32k` | `25.890` | `timeout_after_20s` | `11546.690` / `109320` | `13229.105` / `76264` | `25.664` / `34248` | `25.648` / `34248` | `75.896` / `34000` | `50.770` / `33992` |
| `raw_64k` | `76.217` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `25.530` / `67016` | `25.583` / `67016` | `75.781` / `66768` | `50.709` / `66760` |
| `raw_256k` | `227.365` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `50.796` / `263624` | `50.839` / `263624` | `226.537` / `263376` | `50.748` / `263368` |
| `raw_32k_u64` | `25.940` | `1984.156` / `74872` | `1481.566` / `180736` | `1506.346` / `180736` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_64k_u64` | `25.938` | `5775.472` / `148600` | `3491.131` / `148984` | `3388.326` / `148984` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_256k_u64` | `51.133` | `timeout_after_20s` | `15538.188` / `591352` | `16468.457` / `591352` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `csv_4096x32_bool` | `227.303` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `csv_4096x32_mixed` | `277.662` | `timeout_after_20s` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |

Both `c23_embed_o2` (Clang 20.1.2) and `gcc_c23_embed_o2` (GCC 15.2.0) verified `embed_active = true` on all three `raw_bytes` fixtures.

* **Clang `#embed` vs `static_c11` (`p50`):** `raw_32k` `+33.11%` (`.o` `+0.02%`), `raw_64k` `+33.08%` (`.o` `+0.01%`), `raw_256k` `+77.60%` (`.o` `0.00%`).
* **GCC 15.2 `#embed` vs `static_c11` (`p50`):** `raw_32k` `+0.06%`, `raw_64k` `-0.21%`, `raw_256k` `-0.08%` (all `.o` `0.00%`).
* **Stack-expanded `sn_c23_o2` / `sn_cpp23_o2`:** `raw_32k_u64` compiled in `1958.585 ms` / `1908.222 ms`; `raw_64k_u64` compiled in `5724.282 ms` / `5850.994 ms`. All other fixtures timed out at `20 s`.

### Linux `x86_64` `Backend Tier 2` (`wasm32`) and Gate Verdict

| Fixture | Emit p50 (ms) | `.wasm` (B) | Gzip (B) | Data Segs | Payload (B) | Headroom to Base (B) | `node` `G10` Parity |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| `raw_32k` | `25.781` | `32960` | `33001` | `1` | `32768` | `491520` | `ok` |
| `raw_64k` | `50.863` | `65728` | `65774` | `1` | `65536` | `458752` | `ok` |
| `raw_256k` | `101.051` | `262336` | `262410` | `1` | `262144` | `262144` | `ok` |
| `raw_32k_u64` | `25.771` | `33066` | `33107` | `1` | `32768` | `491520` | `ok` |
| `raw_64k_u64` | `25.742` | `65835` | `65881` | `1` | `65536` | `458752` | `ok` |
| `raw_256k_u64` | `25.807` | `262443` | `262519` | `1` | `262144` | `262144` | `ok` |
| `csv_4096x32_bool` | `176.464` | `1839589` | `458534` | `0` | `0` | `524288` | `ok` |
| `csv_4096x32_mixed` | `201.600` | `2717066` | `918580` | `0` | `0` | `524288` | `ok` |

**Linux Gate Verdict:** Gate A `true` (`csv_4096x32_mixed` `p99 = 176.063 ms`), Gate B `true` (`+77.60%` max Clang `#embed` gain), Gate C `true` (`8/8` headroom and `node` parity). Phase 2A = **`go`**.

---

## Windows `x86_64` Receipt (`windows-latest`, MSVC 19.52, MinGW GCC 15.2 & Clang 20.1)

This section records the Track 4 Phase 1.5 receipt from GitHub Actions run [`52838615116`](https://github.com/Tantrh/shulni/actions/runs/52838615116) on `windows-latest`.

* **Platform:** `windows-x86_64` (`Intel64 Family 6 Model 207 Stepping 2, GenuineIntel`, `shulni_sha = 4058f77`)
* **Compilers:** `Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37032 for x64`, `clang version 20.1.8`, `gcc.exe (MinGW-Builds) 15.2.0`
* **Runtime:** `node v22.24.0`, `rustc 1.101.0 (4fe83d837 2026-12-22)`
* **Parameters:** `warmup = 2`, `iters = 10`, `cmd_timeout_s = 20`, `poll_interval_ms = 25`

### Windows `x86_64` Generator and `Tier 0` (`G1`, `p99 <= 100.0 ms`)

| Fixture | `.sn` (B) | Gen p50 (ms) | Check p50 (ms) | `Tier 0` p50 (ms) | `Tier 0` p99 (ms) | Within `100.0 ms` |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `raw_32k` | `205166` | `28.222` | `28.430` | `28.628` | `53.635` | `true` |
| `raw_64k` | `409966` | `53.893` | `28.384` | `53.704` | `53.989` | `true` |
| `raw_256k` | `1638769` | `103.882` | `79.016` | `154.962` | `155.651` | `false` |
| `raw_32k_u64` | `86521` | `unmeasured` | `unmeasured` | `28.486` | `28.892` | `true` |
| `raw_64k_u64` | `172537` | `unmeasured` | `unmeasured` | `28.467` | `29.299` | `true` |
| `raw_256k_u64` | `688637` | `unmeasured` | `unmeasured` | `53.862` | `54.083` | `true` |
| `csv_4096x32_bool` | `1544881` | `129.800` | `104.488` | `155.084` | `180.708` | `false` |
| `csv_4096x32_mixed` | `1552869` | `104.132` | `104.445` | `180.088` | `180.758` | `false` |

### Windows `x86_64` `Backend Tier 1` (MSVC 19.52, MinGW GCC 15.2 & Clang 20.1)

| Fixture | `msvc_c11_o2` / `.obj` | `msvc_cpp23_o2` / `.obj` | `msvc_static_c11_o2` / `.obj` | `msvc_embed_fallback_o2` / `.obj` | `gcc_static_c11_o2` / `gcc_c23_embed_o2` | `static_c11_o2` / `c23_embed_o2` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `raw_32k` | `2135.695` / `853392` | `2365.747` / `853420` | `104.891` / `33591` | `105.176` / `33591` | `80.060` / `79.926` | `80.850` / `55.505` |
| `raw_64k` | `4823.200` / `1705364` | `5285.928` / `1705388` | `130.172` / `66363` | `130.248` / `66359` | `105.219` / `79.715` | `106.493` / `55.432` |
| `raw_256k` | `timeout_after_20s` | `timeout_after_20s` | `282.830` / `262971` | `282.194` / `262971` | `156.290` / `130.809` | `283.884` / `55.368` |
| `raw_32k_u64` | `10409.745` / `71589` | `10394.479` / `71652` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_64k_u64` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `raw_256k_u64` | `2035.660` / `1181710` | `2262.532` / `1181773` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `csv_4096x32_bool` | `5680.341` / `2646975` | `7105.662` / `2646999` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |
| `csv_4096x32_mixed` | `timeout_after_20s` | `timeout_after_20s` | `unmeasured` | `unmeasured` | `unmeasured` | `unmeasured` |

Both Windows `c23_embed_o2` (Clang 20.1.8) and `gcc_c23_embed_o2` (MinGW GCC 15.2.0) verified `embed_active = true` on all three `raw_bytes` fixtures. `msvc_embed_fallback_o2` verified `embed_active = false` cleanly under `/std:c11 /W4 /WX` with zero warnings and identical `raw_256k` object size (`262971 B`).

* **Clang 20.1.8 `#embed` vs `static_c11` (`p50`):** `raw_32k` `+31.35%`, `raw_64k` `+47.95%`, `raw_256k` `+80.50%` (all `.obj` `0.00%`).
* **MinGW GCC 15.2 `#embed` vs `static_c11` (`p50`):** `raw_32k` `+0.17%`, `raw_64k` `+24.24%`, `raw_256k` `+16.30%` (all `.obj` `0.00%`).

**Windows `Tier 2` (`wasm32`) and Gate Verdict:** All `8/8` `.wasm` outputs are byte-identical to Linux (`32960`–`262443 B` scalar, `1839589 B` `csv_bool`, `2717066 B` `csv_mixed`, `0` CSV data segments) and pass `node v22.24.0` `G10` parity. Gate A `true` (`csv_4096x32_mixed` `p99 = 180.758 ms`), Gate B `true` (`+80.50%` max Clang `#embed` gain), Gate C `true`. Phase 2A = **`go`**.

---

## Cross-OS Summary (`macos-aarch64` / `linux-x86_64` / `windows-x86_64`)

| Host (`shulni_sha`) | Worst `Tier 0` p99 (ms) | Clang `static` -> `#embed` (`raw_256k`) | GCC 15 `static` -> `#embed` (`raw_256k`) | MSVC `static` / `#else` (`raw_256k`) | CSV `.wasm` Segs | Verdict |
| :--- | ---: | :--- | :--- | :--- | ---: | :--- |
| `macos-aarch64` (`a32289de`) | `881.064` | `564.752` -> `200.164 ms` (`+64.56%`) | `unmeasured` | `unmeasured` | `0` (`3433814 B` mixed) | **`go`** |
| `linux-x86_64` (`4058f77`) | `176.063` | `226.537` -> `50.748 ms` (`+77.60%`) | `50.796` -> `50.839 ms` (`-0.08%`) | `unmeasured` | `0` (`2717066 B` mixed) | **`go`** |
| `windows-x86_64` (`4058f77`) | `180.758` | `283.884` -> `55.368 ms` (`+80.50%`) | `156.290` -> `130.809 ms` (`+16.30%`) | `282.830` / `282.194 ms` | `0` (`2717066 B` mixed) | **`go`** |

Additional 3-OS findings:

1. **Clang benefits far more from `#embed` than GCC 15:** On `raw_256k`, `#embed` cuts Clang `p50` by `64.56%`–`80.50%` across all three OSes. GCC 15.2 is already fast on `static const` C11 (`50.796 ms` Linux, `156.290 ms` Windows MinGW) and gains `0%`–`24.24%`.
2. **Polling quantum limits sub-`50 ms` resolution:** `run_cmd_bounded` polls `try_wait` every `25 ms`, which quantizes fast Linux GCC 15 runs to `25.5`–`25.7 ms` and `50.8 ms`.
3. **MSVC `#else` fallback compiles cleanly under `/std:c11 /W4 /WX`:** `msvc_embed_fallback_o2` matches `msvc_static_c11_o2` in both speed (`282.194 ms` vs `282.830 ms`) and `.obj` size (`262971 B`) on `raw_256k`.
4. **`wasm.rs` improvements reduced CSV bloat between `a32289de` and `4058f77`:** `csv_4096x32_bool` dropped from `2882858 B` to `1839589 B` and `csv_4096x32_mixed` from `3433814 B` to `2717066 B`, but both still emit `0` data segments pending Slice 2A-1B.
