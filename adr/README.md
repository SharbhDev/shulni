# Shulni Architecture Decision Records

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

This directory stores sequential Architecture Decision Records named `NNNN-<slug>.md`.

| ADR | Title | Status | Scope |
| :--- | :--- | :--- | :--- |
| [ADR-0001](./0001-stage1-c11.md) | Stage 1 Strict ISO C11 Backend | **Accepted** | `crates/srx-sn`, `sn-emit-core`, `SN-INV-01`, Waves 0–4 |
| [ADR-0002](./0002-memory-model.md) | Three-Stratum Zero-Lifetime Memory Model | **Accepted** | Arenas, non-storable borrows, `Handle<T>` (`SlabPool`) |
| [ADR-0003](./0003-effects-dispatch.md) | Single-Shot Algebraic Effects and Static/Capability Dispatch | **Accepted** | `! { ... }` rows, `BlockFfiPools`, `G11`/`G12` dispatch |
| [ADR-0004](./0004-wasm-backend.md) | Backend Tier 2 (`wasm32`/`WASI 0.3`) and `OQ-5` Native Evaluation | **Accepted** | `Backend Tier 1/2/3`, `pn-web`, `srx-wasm`, `G10` |
| [ADR-0005](./0005-trinity-authority.md) | Trinity Repository Authority and Dual-Gate Governance | **Accepted** | `shulni`/`sharbh`/`prangri` split, `plan/`, `sn-xtask` |
| [ADR-0006](./0006-airgap-proximity.md) | Air-Gap Offline Artifacts and Proximity Mesh Boundaries | **Accepted** | `.srx-depot/` mapping, `OQ-1`/`G8`/`G17`, `RP2350`, `sn-sys` BLE |
| [ADR-0007](./0007-seam-contracts.md) | Seam Contracts (`requires ... else`), `@no_trap`, and Fault Telemetry | **Accepted** | `requires ... else`, `@no_trap`, `Sidecar` v3, `SnFaultKind`, `RP2350` `.noinit` |
| [ADR-0008](./0008-testing.md) | Trika TDD Adoption and Differential Verification | **Proposed** | `sn_diff.rs` SSA IR vs. C11, OS-gated `ASAN`, `10 s` timeout, `[T1:SHULNI]` |
| [ADR-0009](./0009-oracle-retirement.md) | Rust-Oracle-to-Canonical-`.sn` Migration and Retirement Contract | **Proposed** | Shrink-in-place leaves (`sn-sys`/`sn-bridge`/`sn-verify`), `stage0_min.c` 3-CC DDC, 3-op worker, `exit 4` |
| [ADR-0010](./0010-c23-backend.md) | Backend Tier 1 Minimal `C11 ∩ C23` Segmented Core | **Superseded by ADR-0011** | `c11.rs`, `emit.sn`, `cc_driver`, `SRX_ABI_VERSION 1u`, `3-CC` DDC |
| [ADR-0011](./0011-c23-cpp23-polyglot-backend.md) | Backend Tier 1 Full ISO `C11 ∩ C23 ∩ C++23` Polyglot Emission | **Accepted** | `c11.rs`, `sn-bridge`, `cc_driver`, `19` `abi/*.h`, `c11-devloop`, CI |
| [ADR-0012](./0012-oq5-backend-tier3.md) | OQ-5 Backend Tier 3 Phase 0 Go Decision (`Linux aarch64` `ELF64`) | **Accepted** | `OQ-5` Checkpoint 0 `go` (`0.9497`), `pkg.o` + `cc`, post-`G8` gated |
| [ADR-0013](./0013-graph.md) | Content-Addressed Semantic Graph, Proof-Carrying Artifacts, and WASI 0.3 Emission | **Accepted** | `RFC-H4`, `graph-v1.shard`, `ProofCertificateV1`, `sharbh:core@2.0.0`, `SN-INV-01` |
| [ADR-0014](./0014-shaders.md) | Isolated `sn-shader` Verifier and `SRXSPK01` Shader Pack | **Accepted** | `crates/sn-shader`, `SRXSPK01`, `--pack` / `--verify-pack`, `SN-FF-033` |
| [ADR-0015](./0015-desktop-launcher-seam.md) | Single-OS Desktop Launcher Pure-Logic Seam Addendum (Gated) | **Proposed** | `macOS` pure-logic seam, `G0`/`G2`/`G14` gate, `Backend Tier 1`, `no_trap`, `Tantrh/prangri ADR-0019` |
