<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v01-hw-probes"
kind = "task"
title = "Execute physical G0, G2, G5, and G14 benchmark runs"
status = "in_progress"
priority = "p1"
epic = "e-v01-bootstrap"
depends_on = ["t-v01-yield-hoisting"]

[ext]
milestone = "v0.1.0"
satisfies_gates = ["G0", "G2", "G5", "G14"]
```

# Execute physical G0, G2, G5, and G14 benchmark runs

Run pinned 3-arm `7B`–`14B` `G2` evaluation, Pi Zero 2 W `G14` probe, and `RP2350` `G5` static `.su`/`.stack_sizes` closure.

* **Completed (`G0`, `G2`, `G5`):** ARM64 `G0`/`G1` (`+0.00%` vs C11 `switch`, `p99 = 55.478 ms`), `RP2350` `G5` SRAM (`36,904 / 262,144 B`, `arm-none-eabi-gcc 16.2.0`, zero heap symbols), all `5` `eval.yaml` arms (`raw_rust`, `constrained_rust`, `shulni_minimal`, `shulni_with_guide_pull`, `blood_with_guide`), GBNF v5 (`7B` `53.33%` `pass@repair`), and symmetric stateful-repair Run 10 (`14B` `52.22%` vs `constrained_rust` `51.11%`, `0.00 pp` verifier drop) in `crates/srx-sn/bench/blood/RESULTS.md` and `G2_RESULTS.md`.
* **Remaining (`G14`):** Physical Raspberry Pi Zero 2 W (`512 MiB` RAM) `G14` probe run. The host is absent, so `G14` stays unmeasured. Run 25 remeasured local `14B` `G2` after the `T-23`, `T-24`, and `E-10` follow-ups (`66.67%` default `pass@repair`). Local `7B` remains unmeasured because `qwen2.5-coder:7b` is absent.
