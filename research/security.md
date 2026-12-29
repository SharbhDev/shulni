# Security, Capabilities, and Confinement Research Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Research Index](./README.md) | [Catalog YAML](./catalog.yaml) | [PQC Feature Spec](../features/pqc.md)

This brief grounds Shulni's capability boundaries, `ModuleSeam` isolation, and `SN-INV-01` secret opacity rules.

## 1. Key Evidence

* **Modular information hiding:** Parnas ([DOI `10.1145/361598.361623`](https://doi.org/10.1145/361598.361623)) grounds narrow `ModuleSeam` (`abi/*.h`) and `FoundationBridge` seams that isolate change and audit surfaces.
* **Least privilege and capabilities:** Saltzer and Schroeder ([DOI `10.1109/PROC.1975.9939`](https://doi.org/10.1109/PROC.1975.9939)), Dennis and Van Horn ([DOI `10.1145/365230.365252`](https://doi.org/10.1145/365230.365252)), and Hardy's Confused Deputy ([DOI `10.1145/54289.871709`](https://doi.org/10.1145/54289.871709)) justify fail-closed defaults, explicit effect rows, and blocking untrusted repo configs from weakening invariants.
* **Confinement honesty:** Lampson ([DOI `10.1145/362375.362389`](https://doi.org/10.1145/362375.362389)) warns that covert timing and leakage channels cannot be dismissed by type signatures alone.

## 2. Design Implications

* Compile `@crypto_leaf` routines strictly inside external `-fno-lto` static `.a` archives (`SN-INV-01`), never through Stage 1 ISO C11.
* Scrub source maps and diagnostics against known secret prefixes (`K-INV-12`).
* Pair compiler opacity with hardware SP 800-90B entropy health checks (`RCT` and `APT`) in `sn-sys`.
