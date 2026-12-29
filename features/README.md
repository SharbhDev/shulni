# Shulni Feature Specifications (`features/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

This directory records frozen features, refused anti-features, sensible defaults, traceability matrices, and subsystem specs for **Shulni (`sn` / `.sn`)**.

| Document | Contents |
| :--- | :--- |
| [freeze.md](./freeze.md) | Frozen features (`SN-FF-001` to `SN-FF-032`) and refused anti-features (`SN-AF-001` to `SN-AF-012`). |
| [defaults.md](./defaults.md) | Fail-closed, zero-config sensible defaults across compiler, `edit-CAS`, backends, and PQC. |
| [matrix.md](./matrix.md) | Feature-to-crate-to-gate traceability matrix (`v0.0.1` to `v1.0.0`). |
| [wishlist.md](./wishlist.md) | Candidate enhancements (`v0.2.0`–`v1.0.0`) and permanently refused anti-features. |
| [plan.md](./plan.md) | Normative specification for `plan/` metadata, DAG rules, and `cargo xtask plan`. |
| [memory.md](./memory.md) | 3-Stratum zero-lifetime memory model and dual SBC/MCU profiles. |
| [effects.md](./effects.md) | Single-shot `! { ... }` effect bitset, Tarjan SCC inference, and static lowering. |
| [agentic.md](./agentic.md) | `G2` `LLGuidance`, `G15` stdlib index, `edit-CAS`, and `FixKind` JSONL diagnostics. |
| [pqc.md](./pqc.md) | `SN-INV-01` secret opacity, `-fno-lto` archive isolation, `K-INV-12` scrubbing, `PQC-1`–`7`. |
| [interop.md](./interop.md) | `Backend Tier 1/2/3`, `ModuleSeam` (`abi/*.h`), and `FoundationBridge`. |
| [tooling.md](./tooling.md) | Active and planned CLI, `sn-xtask`, `sn-site`, `fuzz/`, and CI workflows. |
