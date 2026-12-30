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
5. **Follow-on prerequisite:** Per [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md), Phase 2A (`StaticBlobIr` and probed C23 `#embed`) targets `compiler/srx-sn/` after gate `G8` closes. Cross-host verification on Linux (`gcc_15`) and Windows (`msvc`) remains `unmeasured`.
