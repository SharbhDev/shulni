<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v01-hw-probes"
kind = "task"
title = "Collect G0, G1, G2, and G5 benchmark evidence"
status = "in_progress"
priority = "p1"
epic = "e-v01-bootstrap"
depends_on = ["t-v01-yield-hoisting"]

[ext]
milestone = "v0.1.0"
satisfies_gates = ["G0", "G1", "G2", "G5"]
```

# Collect G0, G1, G2, and G5 benchmark evidence

This task owns the open `G0`, `G1`, and `G2` benchmark work.
Gate `G5` passed on the RP2350 SRAM receipt.
The [`v0.2.0` hardware task](./t-v02-hw-probes.md) owns the deferred `G11` and `G14` device receipts.

* **`G0`:** Repeat the effect-dispatch and SRAM measurements on current code. The [historical receipt](../../bench/blood/RESULTS.md#2-measured-results) predates the integer-semantics changes.
  Two `26552129` runs on Apple M2 Max matched checksum `0x22940573bdb2c518`.
  Run 1 `p50` overhead vs `switch` was `-35.19%`. Run 2 was `-35.47%`.
  Host load stayed near `160`, so these timings stay off the first screen.
* **`G1`:** Record the 10k LOC Tier 0 p99 on the settled revision and a quiet host. Keep the historical receipt for comparison only.
  Run 1 `p99 = 1019.270 ms`. Run 2 `p99 = 1087.535 ms`. Both miss `100 ms`.
  The host was not quiet, so the historical `55.478 ms` receipt stays the comparison baseline.
* **`G2`:** Rerun the local `7B` model after the task changes. Rerun the constrained Rust baseline on the same harness.
  [Run 33](../../bench/blood/G2_RESULTS.md) records the `14B` tuning follow-up (`53.33%` `pass@repair`, `43.33%` `pass@1`). It does not replace the `7B` rerun or the fresh Rust baseline.
  Frozen harness digest on `26552129` is `fd9afcce01f56a0c555f684ed4fb24d9da8a47f419925367695902d37c55edc2`.
  Local Ollama has `qwen2.5-coder:14b` and no `7B` model. The frozen cohort stays unmeasured.
* **`G5`:** Gate `G5` passed on the [post-link stack and arena receipt](../../bench/rp2350/SRAM_RECEIPT.md). It records `36,972 / 262,144 B` and zero heap symbols.
  Remeasure stays blocked on this host because `arm-none-eabi-gcc` is absent.
