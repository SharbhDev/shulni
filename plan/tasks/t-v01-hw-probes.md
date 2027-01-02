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
* **`G1`:** Record the 10k LOC Tier 0 p99 on the settled revision and a quiet host. Keep the historical receipt for comparison only.
* **`G2`:** Rerun the local `7B` model after the task changes. Rerun the constrained Rust baseline on the same harness.
  [Run 33](../../bench/blood/G2_RESULTS.md) records the `14B` tuning follow-up (`53.33%` `pass@repair`, `43.33%` `pass@1`). It does not replace the `7B` rerun or the fresh Rust baseline.
* **`G5`:** Gate `G5` passed on the [post-link stack and arena receipt](../../bench/rp2350/SRAM_RECEIPT.md). It records `36,972 / 262,144 B` and zero heap symbols.
