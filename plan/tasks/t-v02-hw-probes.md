<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v02-hw-probes"
kind = "task"
title = "Collect G11 and G14 device receipts"
status = "blocked"
priority = "p1"
epic = "e-v02-prangri-host"
depends_on = ["t-v01-yield-hoisting"]

[ext]
milestone = "v0.2.0"
satisfies_gates = ["G11", "G14"]
```

# Collect G11 and G14 device receipts

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Blocked on device access
* **Standard:** ASD-STE100 Issue 9

`v0.1.0` ships without these receipts. Host tests do not show device results.

* **`G11`:** Run the [RP2350 harness](../../probes/rp2350/README.md) on both cores. Record zero lost operations after `10^7` operations and at most `256 KiB` SRAM.
* **`G14`:** Run the [probe](../../probes/pizero/README.md) on a physical Pi Zero 2 W with `512 MiB` RAM. Record probe size, RSS, CPU use, echo p99, and idle timers.

Commit the receipts before any promotion in the [gate ledger](../../.srx/gates.yaml).
