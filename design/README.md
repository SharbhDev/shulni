# Shulni Design Documents

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

This directory stores standalone architecture, strategy, roadmap, landscape, workflow, and arcade documents for **Shulni (`sn` / `.sn`)**.

## Technical Design Documents

| Document | Status | Contents |
| :--- | :--- | :--- |
| [vision.md](./vision.md) | Active | Concept brief, `MultiPL-E` strategy, SWOT, Porter, TCO, JTBD, STRIDE, FMEA, TRIZ. |
| [shulni.md](./shulni.md) | Active | Standalone language & compiler architecture, 3-Stratum memory, `Prangri` & `Sharbh` hosting. |
| [roadmap.md](./roadmap.md) | Active | Dual-gate SemVer roadmap (`v0.0.1` to `v1.0.0`), honest `v0.0.1` audit, `G0`–`G17` crosswalk. |
| [gtm.md](./gtm.md) | Active | 4-phase Go-To-Market strategy, C11 leaf wedge, KPIs, and pivot triggers. |
| [business.md](./business.md) | Proposed | Act-2 business model, `Apache-2.0` (`LLVM-exception`) boundary, `M4`-gated pricing, and commercial risk frameworks. |
| [landscape.md](./landscape.md) | Active | 26-language competitive verdict matrix, category SWOT, and STRIDE comparison. |
| [workflows.md](./workflows.md) | Active | Agentic compiler workflows, worktrees, `.agents/` doors, and 3-OS C11 matrix. |
| [journeys.md](./journeys.md) | Active | Five end-to-end journeys (`Prangri`, `Sharbh`, `RP2350`, C11 leaf, local agent). |
| [portal.md](./portal.md) | Active | Dual-target `sn-site` portal architecture, zero-JS CSP, and `sn-arcade` airlock. |
| [settings.md](./settings.md) | Active | Tighten-only config precedence, `.srx/` policy files, env vars, and `sn.toml` schema. |
| [brand.md](./brand.md) | Active | Dual-Register palette math, WCAG 2.2 / CVD floors, and `RGB565` / `C8` quantization. |
| [principles.md](./principles.md) | Non-Normative | Brainstorm and trade-off ledger behind `SN-P01` to `SN-P12`. |
| [arcade.md](./arcade.md) | Proposed | Standalone procedural 3D WebGL2 arcade (`sn-arcade`) and `EFFECT: BREAKER` design. |
| [rfc-blood-matrix.md](./rfc-blood-matrix.md) | Draft | Pre-freeze Shulni vs. `anomalyco/blood` divergence matrix, Stage 0 repairs, `G0`/`G2` protocols, and `v0.3.0` `wasm32` boundaries. |
| [rfc-contracts-verify.md](./rfc-contracts-verify.md) | Implemented | Opt-in `requires`/`ensures` `Check Tier 0` hardening, `edit-CAS --lock-contracts`, and stateless `cargo xtask sn-diff`. |
| [rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) | Implemented | Isolated pure-Rust `Verify Lane V1` interval and difference-bound prover (`crates/sn-verify`). |
| [rfc-verify-lane-v2.md](./rfc-verify-lane-v2.md) | Proposed | Optional out-of-process `cvc5` `SMT-LIB 2.6` (`QF_BV`) `Verify Lane V2` proof-replay RFC. |
| [rfc-seam-contracts.md](./rfc-seam-contracts.md) | Implemented | Additive `v0.3.0` `requires ... else` C-ABI guards, `O(AST)` `@no_trap` lint, and multi-TU `sn_platform_trap` telemetry. |
| [rfc-zero-churn-hardening.md](./rfc-zero-churn-hardening.md) | Implemented | Pre-`v0.3.0` opt-in `allowed_effects`/`allow_extern` ceilings, `extern fn` takeover fix, `CoreReactor` `complete_escalated_fd`, and `sn-verify` shrinking/vacuity. |
| [rfc-rust-to-shulni-migration.md](./rfc-rust-to-shulni-migration.md) | Superseded | Initial brainstorm brief superseded by `rfc-oracle-retirement.md`. |
| [rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) | Active | Track 1 out-of-band C11/C23/C++23 dev-loop benchmark, 10k-LOC baseline receipt, dossier routing, `OQ-5` `Backend Tier 3` lessons, and plugin-free `sn-asset-gen`. |
| [rfc-vx-lessons.md](./rfc-vx-lessons.md) | Active | Vx capacity-admission lessons, `dossiers/vx/` peer routing, later fail-closed RP2350 estimate lock, and refused MLIR/GPU imports. |
| [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md) | Implemented | Standalone pure-Rust `crates/sn-asset-gen` `v1` (`ISO C11 ∩ C23`): `sn.assets.toml`, `raw_bytes`/`csv` emitters, `--check` drift gate, and Phase 1.5 gate before C23 `#embed`. |
| [rfc-sn-asset-gen-review.md](./rfc-sn-asset-gen-review.md) | Resolved | Consolidated 5-stage Goldfish review report for `design/rfc-sn-asset-gen.md` (`11` Blockers, `10` Majors, `6` Nits resolved). |
| [rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md) | Active | Track 4 Phase 1.5 `sn-asset-gen` 3-OS empirical receipts (`macos-aarch64`, `linux-x86_64` GCC 15.2/Clang 20.1, `windows-x86_64` MSVC 19.52/MinGW GCC 15.2/Clang 20.1; Gate A/B/C `go`). |
| [rfc-sn-asset-gen-phase2a.md](./rfc-sn-asset-gen-phase2a.md) | Proposed | Post-`G8` and post-`SN-DEF-007` Track 4 Phase 2A RFC: Slice 2A-1 (`static const` `.rodata` + `wasm32` POD interning) and Slice 2A-2 (`mode = "blob"`, `StaticBlobIr`, probed C23 `#embed`). |
| [rfc-sn-asset-gen-phase2a-review.md](./rfc-sn-asset-gen-phase2a-review.md) | Resolved | Consolidated 5-stage Goldfish review report for `design/rfc-sn-asset-gen-phase2a.md` (`9` Blockers, `11` Majors, `7` Nits resolved). |
| [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md) | Proposed | Post-`v0.4.0` `OQ-5` `Backend Tier 3` RFC: Phase 0-first `Linux aarch64` `ELF64` `pkg.o` pilot, host `cc` linker, zero `stage0_min.c` diff, and `sn_diff.rs` `10,000`-sample parity. |
| [rfc-oq5-backend-tier3-review.md](./rfc-oq5-backend-tier3-review.md) | Resolved | Consolidated 5-stage Goldfish review report for `design/rfc-oq5-backend-tier3.md` (`11` Blockers, `8` Majors, `6` Nits + re-audit delta resolved). |
| [rfc-oq5-backend-tier3-bench.md](./rfc-oq5-backend-tier3-bench.md) | Active | `OQ-5` Phase 0 `--iters 20` receipts: governing `linux-aarch64` `go` (`headroom_ratio = 0.9497`, `link_ratio = 0.0490`, [ADR-0012](../adr/0012-oq5-backend-tier3.md)) + informational `macos-aarch64`. |
| [c23-backend.md](./c23-backend.md) | Accepted | Polyglot `C11 ∩ C23 ∩ C++23` design for `ADR-0011` (supersedes `ADR-0010`): `SRX_ABI_VERSION 1u`, `19` `abi/*.h`, `CStd::Cpp23`, `extern "C"`, and CI. |
| [c23-backend-review.md](./c23-backend-review.md) | Resolved | Consolidated 5-stage Goldfish review report for `design/c23-backend.md` (`11` blockers, `9` majors, `5` nits resolved via `C11 ∩ C23` canon alignment). |
| [rfc-rust-to-shulni-migration-review.md](./rfc-rust-to-shulni-migration-review.md) | Resolved | Goldfish annotated review and resolution report (`egm-resolve`) for `rfc-rust-to-shulni-migration.md`. |
| [rfc-oracle-retirement.md](./rfc-oracle-retirement.md) | Proposed | Formal `egm-draft` design for `ADR-0009`: shrink-in-place leaves (`sn-sys`/`sn-bridge`/`sn-verify`), pruned `stage0_min.c` 3-CC DDC, and retirement contract aligned with `c23-backend.md`. |
| [rfc-oracle-retirement-review.md](./rfc-oracle-retirement-review.md) | Resolved | Consolidated 5-stage Goldfish review report (`egm-review`) for `rfc-oracle-retirement.md` (`8` Blockers, `7` Majors, `3` Nits). |
| [assurance.md](./assurance.md) | Implemented | Preventive compiler and verifier assurance (`SN-ASSURE-01..06`): ingress guard, taint lattice, strict caps, signed SARIF, Wasm allowlist, and liveness. |
| [rfc-shaders.md](./rfc-shaders.md) | Draft | Resolved EGM design for `Shulni-FX` (`crates/sn-shader`), direct `naga::Module` walk, hardened static cost verifier, and host-confined `--stdio` filter. |
| [rfc-shaders-review.md](./rfc-shaders-review.md) | Resolved | Consolidated 5-stage review report for [rfc-shaders.md](./rfc-shaders.md) (`8` Blockers, `6` Majors, `4` Nits resolved). |
| [graph.md](./graph.md) | Implemented | `RFC-H4` ([ADR-0013](../adr/0013-graph.md)): `BLAKE3` `content store` semantic graph with deterministic `.sn`/Git views, `ProofCertificateV1` artifacts, `Backend Tier 2` `WASI 0.3` Effect-to-WIT emission, and out-of-process `Sharbh` `Interop`. |

## Related Directories

* [principles/README.md](../principles/README.md) — 12-principle normative constitution (`SN-P01` to `SN-P12`).
* [plan/README.md](../plan/README.md) — Git-native backlog, epics, tasks, and Mermaid DAG.
* [features/README.md](../features/README.md) — Feature freeze, refused anti-features, and sensible defaults.
* [dossiers/README.md](../dossiers/README.md) — 25 live-verified agentic and systems language dossiers.
* [research/README.md](../research/README.md) — Verified `T1`–`T5` academic literature catalog.
* [brand/DESIGN.md](../brand/DESIGN.md) — Dual-Register Brand Grammar and typography rules.
* [specs/README.md](../specs/README.md) — Normative compiler, memory, ABI, and WASI specs.
* [adr/README.md](../adr/README.md) — Architecture Decision Records (`ADR-0001` to `ADR-0015`).
