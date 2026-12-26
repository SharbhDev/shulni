---
name: map
description: "Map Shulni crates, .sn wave modules, .srx/gates.yaml, and plan/ DAG dependencies."
---

Inspect `Cargo.toml`, `crates/`, `plan/README.md`, and `.srx/gates.yaml`.
Trace module boundaries across `sn-base`, `sn-sys`, `srx-sn`, `sn-xtask`, `sn-site`, and `sn-arcade`.
Report how each `.sn` wave module maps to `ModuleSeam` (`abi/*.h`) headers and verification gates.
Flag any excluded crate version drift or missing dependency edges before editing code.

<!-- srx:door:generated -->
