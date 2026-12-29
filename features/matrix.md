# Shulni Feature-to-Crate-to-Gate Matrix

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Feature Freeze](./freeze.md) | [Defaults](./defaults.md) | [Gates](../.srx/gates.yaml) | [Plan Dashboard](../plan/README.md)

This matrix maps core Shulni features to their owning crates, milestone targets, and verification gates.

| Feature Area | Spec | Owning Crates | Target Milestone | Primary Gates | Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Lexical arenas and `SlabPool` | [memory.md](./memory.md) | `sn-base`, `srx-sn` | `v0.0.1`–`v0.2.0` | `G1`, `G4` | Wave 0 active |
| Non-storable borrows and `Handle<T>` | [memory.md](./memory.md) | `srx-sn`, `sn-base` | `v0.2.0` | `G4`, `G10` | Planned |
| Single-shot `! { ... }` effect rows | [effects.md](./effects.md) | `srx-sn` | `v0.0.1`–`v0.2.0` | `G3`, `G5`, `G11` | Wave 0 active |
| `BlockFfiPools` and `CoreReactor` | [effects.md](./effects.md) | `sn-sys` | `v0.0.1`–`v0.2.0` | `G5`, `G11` | Contract tested |
| `G2` `LLGuidance` EBNF grammar | [agentic.md](./agentic.md) | `srx-sn`, `sn-site` | `v0.0.1`–`v0.3.0` | `G2`, `G15` | Active (`30` tasks) |
| `edit-CAS` `@fn:k` sidecar patching | [agentic.md](./agentic.md) | `srx-sn` | `v0.0.1` | `G15` | Implemented |
| `Secret<T>` opacity (`SN-INV-01`) | [pqc.md](./pqc.md) | `sn-base`, `srx-sn` | `v0.0.1`–`v0.3.0` | `G6`, `PQC-1`–`PQC-7` | Enforced in IR |
| SP 800-90B entropy (`RCT`/`APT`) | [pqc.md](./pqc.md) | `sn-sys` | `v0.0.1` | `PQC-3` | Contract tested |
| Strict ISO C11 emitter (`Backend Tier 1`) | [interop.md](./interop.md) | `srx-sn` | `v0.0.1`–`v0.1.0` | `G7`, `G9`, `G16` | Wave 0–4 active |
| `ModuleSeam` and `FoundationBridge` | [interop.md](./interop.md) | `srx-sn` | `v0.1.0`–`v0.3.0` | `G16` | Active (`abi/*.h`) |
| `wasm32`/`WASI 0.3` (`Backend Tier 2`) | [interop.md](./interop.md) | `srx-sn` | `v0.3.0` | `G10` | Planned |
| Source-map trap lookup (`G7`) | [tooling.md](./tooling.md) | `srx-sn` | `v0.0.1` | `G7` | Implemented |
| `sn-lsp`, `sn-fmt`, `sn-test` | [tooling.md](./tooling.md) | `sn-lsp` (planned) | `v0.2.0`–`v0.4.0` | `G8`, `G14` | Planned |
| Dual-target zero-JS static portal | [tooling.md](./tooling.md) | `sn-site`, `sn-arcade` | `v0.0.1` | `G13` | Active |
| Pure-Rust repo automation and fuzzing | [tooling.md](./tooling.md) | `sn-xtask`, `fuzz/` | `v0.0.1` | `G14` | Active |
