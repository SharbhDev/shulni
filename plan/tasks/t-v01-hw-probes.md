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
satisfies_gates = ["G0", "G1", "G2", "G5", "G14"]
```

# Execute physical G0, G2, G5, and G14 benchmark runs

This task owns the open `G0`, `G1`, `G2`, `G5`, and `G14` benchmark work.

* **`G0`:** Repeat the effect-dispatch and SRAM measurements on current code. The [historical receipt](../../bench/blood/RESULTS.md#2-measured-results) predates the integer-semantics changes.
* **`G1`:** Record the 10k LOC Tier 0 p99 on the settled revision and a quiet host. Keep the historical receipt for comparison only.
* **`G2`:** Rerun the local `7B` model after the task changes. Rerun the constrained Rust baseline on the same harness.
  [Run 31](../../bench/blood/G2_RESULTS.md) records the `14B` tuning follow-up (`61.11%` `pass@repair`, `45.56%` `pass@1`). It does not replace the `7B` rerun or the fresh Rust baseline.
* **`G5`:** Review the [post-link stack and arena receipt](../../bench/rp2350/SRAM_RECEIPT.md) before gate promotion. It records `36,972 / 262,144 B` and zero heap symbols.
* **`G14`:** Run the probe on a physical Raspberry Pi Zero 2 W (`512 MiB` RAM). The host is absent, so the result remains unmeasured.
