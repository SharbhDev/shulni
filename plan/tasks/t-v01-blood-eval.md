<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v01-blood-eval"
kind = "task"
title = "Run Phase 1 G0 hardware and supplemental G2 Blood evaluation"
status = "done"
priority = "p1"
epic = "e-v01-bootstrap"
depends_on = ["t-v01-compiler-hardening"]

[ext]
milestone = "v0.1.0"
satisfies_gates = ["G0", "G2", "G5"]
```

# Run Phase 1 G0 hardware and supplemental G2 Blood evaluation

This task records the Phase 1 `G0` hardware check and supplemental `G2` evaluation in [`bench/blood/`](../../bench/blood/README.md).

* **Historical receipts:** See the [ARM64 and RP2350 results](../../bench/blood/RESULTS.md) and [supplemental G2 Runs 1–4](../../bench/blood/G2_RESULTS.md).
* **Open runs:** [`t-v01-hw-probes`](./t-v01-hw-probes.md) owns the current `G0` and `G1` measurements and the remaining `G2` and `G14` runs.

## Historical G0 Evidence

* The repository records the [Blood probe on December 21](https://github.com/Tantrh/shulni/commit/24dddff543964e9199455fb3ca82de25486d820c) and the [final `switch` receipt on December 24](https://github.com/Tantrh/shulni/commit/491d95d59e327843b7ef107de0d32709256b8aaa).
  This three-day window fits the two-week limit.
* The [edit-CAS specification](../../specs/sn.md), section 5, defines the canonical AST hash, lease checks, and atomic merge rules.
* The [measurement receipt](../../bench/blood/RESULTS.md#2-measured-results) records ARM64 parity at `+0.00%` against the same-dispatch C11 `switch`.
  The separate indirect function-pointer baseline shows `+70.27%`; it is not the equivalent dispatch baseline.
  The same receipt records RP2350 SRAM use of `36,904 / 262,144 B`.

### Clean-Room IP Checklist

This checklist records the scope of the Blood spike under [SN-P01](../../principles/cleanroom.md).

* [x] Record the upstream revision and license in the [Blood harness](../../bench/blood/README.md).
* [x] Keep upstream Blood source out of the repository. Record this boundary in the [harness provenance](../../bench/blood/README.md).
* [x] Compare observable results. Record checksum parity against the pinned upstream binary in the [measurement receipt](../../bench/blood/RESULTS.md#2-measured-results).
