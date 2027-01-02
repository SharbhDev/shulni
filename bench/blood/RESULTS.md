# Phase 1 `G0` and `G1` Measurement Receipt (`cargo xtask bench g0`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9
* **References:** [Harness README](./README.md) | [Eval Manifest](./eval.yaml) | [RFC Blood Matrix](../../design/rfc-blood-matrix.md)

This receipt records the live ARM64 `G0` and `G1` run from `cargo xtask bench g0` after direct constant-safe `div`/`rem`/`shl`/`shr` lowering in `c11.rs`.

## 1. Environment Metadata

| Field | Value |
| :--- | :--- |
| CPU | `Apple M5 Max` (`arm64`) |
| OS | `macOS-27.3-arm64-64bit-Mach-O` |
| C11 compiler | `Apple clang version 21.0.0 (clang-2100.5.3.3)` |
| Rust compiler | `rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)` |
| Shulni commit | `314bb16` |
| Pinned `anomalyco/blood` commit | `5b22354522fbf5e11ea254f064f26bdf06eeab5a` (`MIT`) |

## 2. Measured Results

| Check | Workload / Flags | Result | Gate Status |
| :--- | :--- | :--- | :---: |
| `G0` parity checksum | `100,000` rounds, `10,000` warm iters, `-std=c11 -O2` | `0x22940573bdb2c518` (all 3 bit-identical) | **PASS** |
| `G0` C11 `fnptr` table | `srx_blood_baseline_run` (`-O2`) | `p50 = 111,000 ns`, `p95 = 409,000 ns`, `p99 = 1,583,000 ns` | Baseline (`fnptr`) |
| `G0` C11 `switch` | `srx_blood_switch_run` (`-O2`) | `p50 = 189,000 ns`, `p95 = 1,269,000 ns`, `p99 = 6,916,000 ns` | Baseline (`switch`) |
| `G0` Shulni lowered | `sn_dispatch_batch` (`-O2`) | `p50 = 189,000 ns`, `p95 = 570,000 ns`, `p99 = 1,730,000 ns` | **`+0.00%` vs `switch` (`PASS <= 10%`)**, `+70.27%` vs `fnptr` |
| `G1` `10k LOC` cold CLI | `10` warmup, `100` measured `srx-sn check` processes | `p50 = 33.264 ms`, `p95 = 46.314 ms`, `p99 = 55.478 ms` | **PASS** (`<= 100 ms`) |
| `G2` verifier coverage | `cargo xtask bench verify --self-test --check-tasks bench/llm/tasks.yaml` | `20 / 20` labels covered | **PASS** |
| `G2` `7B` live eval and BPE | `cargo xtask g2 --model qwen2.5-coder:7b` | `stdlib-index = 829 / 2000`; `360` trials in [G2_RESULTS.md](./G2_RESULTS.md) | **PASS** (BPE) / **MEASURED** |
| `anomalyco/blood` `-O3` | `blood 0.0.19` (`pin 5b223545`), `blood bench --samples 100` | `checksum = 0x22940573bdb2c518`; `median = 152,607 ns`, `p95 = 180,214 ns`, `0` allocs | `Reference (-O3)` |
| `RP2350` SRAM (`G5`) | `arm-none-eabi-gcc 16.2.0`, `cargo xtask bench sram --receipt` | `36,972 / 262,144 B` (`14.1%`); `core0=28`, `core1=48`, `.text=548`, `.bss=8,224`, `isr=4,096`, `crypto=24,576`; zero heap symbols | **PASS** |
| `G2` `14B` tier | `cargo xtask g2 --model qwen2.5-coder:14b` | `stdlib-index = 971 / 2000`; `270` trials in [G2_RESULTS.md](./G2_RESULTS.md) | **PASS** (BPE) / **MEASURED** |

## 3. Root-Cause Diagnosis

* **Native `uint32_t` + `static inline` lowering:** Keeping native `uint32_t` loop/switch widths and `static inline` private pure helpers reduced Shulni vs C11 `switch` `p50` overhead from `+12.07%` to **`+0.00%`** (`189,000 ns` vs `189,000 ns`; `+0.53%` on prior run `189,000 ns` vs `188,000 ns`). Zero function pointers were added (`SN-IR-02` preserved).
* **Why `switch` and `match` trail `fnptr`:** ARM64 assembly inspection shows Apple Clang 21 `EarlyIfConversion` converts both hand-written C11 `switch` and Shulni `match` into branchless `csel` chains that execute all 3 handlers every iteration. The indirect `blr x8` table executes one predicted handler per iteration.
* **`G1` `10k LOC` cold CLI:** Unloaded baseline passed `<= 100 ms` with `p99 = 55.478 ms` (`p50 = 33.264 ms`). Loaded spikes reflect host scheduling contention.

## 4. Follow-Up Actions

* All Phase 1 hardware, `RP2350` SRAM, and pinned `anomalyco/blood` `-O3` measurements are complete.
* Evaluate non-if-converted dispatch (or unrolled 3-way loop lowering) if `G0` requires beating indirect `blr x8` on Apple Clang 21.
