# Shulni Feature and Compiler Backlog (`plan/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Backlog
* **Standard:** ASD-STE100 Issue 9
* **References:** [Roadmap](../design/roadmap.md) | [Feature Freeze](../features/freeze.md) | [DEFERRED.md](../DEFERRED.md) | [Gates Ledger](../.srx/gates.yaml)

This dashboard tracks Shulni SemVer milestones (`v0.0.1` to `v1.0.0`) with `satisfies_gates` crosswalks to Sharbh `ADR-0009` adoption gates (`G0` to `G17`). Run `cargo xtask plan sync` after editing `plan/epics/` or `plan/tasks/`.

## Summary

<!-- srx:plan:start:summary -->
* **Epics:** 6 | **Tasks:** 29 (`21` done, `5` in progress, `0` in review, `1` blocked, `2` todo, `0` backlog, `0` cancelled)
* **Next Ready Task:** none
<!-- srx:plan:end:summary -->

## Epics

<!-- srx:plan:start:epics -->
| Epic | Status | Priority | Milestone | Progress | Title |
| :--- | :--- | :--- | :--- | :--- | :--- |
| [`e-canon-foundation`](./epics/e-canon-foundation.md) | `done` | `p0` | `v0.0.1` | `6/6` | Standalone Canon, Dossiers, GTM, and Pure-Rust Tooling |
| [`e-v01-bootstrap`](./epics/e-v01-bootstrap.md) | `in_progress` | `p0` | `v0.1.0` | `6/7` | Bootstrap Parity, Real Types, and Yield Lowering |
| [`e-v02-prangri-host`](./epics/e-v02-prangri-host.md) | `in_progress` | `p1` | `v0.2.0` | `5/7` | Modules, Generics, 3-Stratum Memory, and Prangri Hosting |
| [`e-v03-sharbh-wasi`](./epics/e-v03-sharbh-wasi.md) | `in_progress` | `p1` | `v0.3.0` | `2/3` | Backend Tier 2 WASI 0.3, FoundationBridge, and Sharbh Core |
| [`e-v04-selfhost-lsp`](./epics/e-v04-selfhost-lsp.md) | `in_progress` | `p2` | `v0.4.0` | `2/5` | Full Self-Hosted Stage 2a==2b, LSP, and OQ-5 Eval |
| [`e-v10-ga-public`](./epics/e-v10-ga-public.md) | `todo` | `p2` | `v1.0.0` | `0/1` | Public v1.0.0 Freeze, Registry, Fuzz, Soak, and GTM Launch |
<!-- srx:plan:end:epics -->

## Dependency Graph

<!-- srx:plan:start:dag -->
```mermaid
flowchart TD
    n_t_canon_brand_specs["[DONE] Add brand specs, plan DAG, freeze, DEFERRED, ADRs, spe"]
    n_t_canon_constitution["[DONE] Author research, SN-P01 to SN-P12, vision, roadmap, GT"]
    n_t_canon_dossiers["[DONE] Verify and write 15 agentic/systems dossiers and lands"]
    n_t_canon_site_wire["[DONE] Wire canon into sn-site and update README/CHANGELOG"]
    n_t_canon_xtask_agents["[DONE] Build zero-dep sn-xtask, .agents doors, and CI checks"]
    n_t_p2_sharbh_parity["[DONE] Complete 10-gap Sharbh-parity sweep across tooling, ag"]
    n_t_v01_compiler_hardening["[DONE] Harden edit-CAS, IR hashing, contracts, and target pro"]
    n_t_v01_ebnf_sync["[DONE] Sync guide.rs LLGUIDANCE_EBNF with frontend.rs grammar"]
    n_t_v01_real_types["[DONE] Lower Result, Option, tagged enums, and fixed arrays"]
    n_t_v01_yield_hoisting["[DONE] Implement multi-block Yield state-machine hoisting"]
    n_t_v01_agent_loop["[DONE] Ship the v0.1.0 agent edit loop"]
    n_t_v01_blood_eval["[DONE] Run Phase 1 G0 hardware and supplemental G2 Blood eval"]
    n_t_v01_hw_probes["[WIP] Collect G0, G1, G2, and G5 benchmark evidence"]
    n_t_v02_borrows_handles["[DONE] Enforce non-storable borrows and Handle<T> SlabPool"]
    n_t_v02_generics["[DONE] Add monomorphized generics and closed static interface"]
    n_t_v02_hw_probes["[BLK] Collect G11 and G14 device receipts"]
    n_t_v02_modules["[DONE] Implement sn.toml package manifest and module loader"]
    n_t_v02_prangri_10["[WIP] Host all 10 Prangri pn-* runtime crates in Shulni"]
    n_t_v02_sn_cli["[DONE] Ship one .sn CLI program"]
    n_t_v02_sn_stdlib["[DONE] Port sn-base and sn-sys core into native .sn modules"]
    n_t_v03_seam_contracts["[DONE] Implement seam contracts, @no_trap lint, and fault tel"]
    n_t_v03_sharbh_core["[WIP] Add FoundationBridge seams and host Sharbh ADE core"]
    n_t_v03_wasm_backend["[DONE] Build Backend Tier 2 sn-emit-wasm (WASI 0.3) and G10"]
    n_t_v04_oracle_assets["[DONE] Relocate canonical assets out of crates/srx-sn and upd"]
    n_t_v04_oracle_decouple["[WIP] Decouple Rust consumers, shrink sn-verify, and emit st"]
    n_t_v04_oracle_leaves["[DONE] Shrink sn-sys and sn-bridge leaves and freeze non-cryp"]
    n_t_v04_oracle_retire["[TODO] Commit stage0_min.c, pass multi-CC DDC soak, and retir"]
    n_t_v04_selfhost["[WIP] Complete full Stage 2a==2b self-host, sn-lsp, and OQ-5"]
    n_t_v10_ga_freeze["[TODO] Freeze v1.0.0 grammar, ABI, registry, fuzz, and GTM"]
    n_t_canon_constitution --> n_t_canon_brand_specs
    n_t_canon_xtask_agents --> n_t_canon_constitution
    n_t_canon_brand_specs --> n_t_canon_dossiers
    n_t_canon_dossiers --> n_t_canon_site_wire
    n_t_canon_site_wire --> n_t_p2_sharbh_parity
    n_t_v01_yield_hoisting --> n_t_v01_compiler_hardening
    n_t_canon_site_wire --> n_t_v01_ebnf_sync
    n_t_v01_ebnf_sync --> n_t_v01_real_types
    n_t_v01_real_types --> n_t_v01_yield_hoisting
    n_t_v01_compiler_hardening --> n_t_v01_agent_loop
    n_t_v01_compiler_hardening --> n_t_v01_blood_eval
    n_t_v01_yield_hoisting --> n_t_v01_hw_probes
    n_t_v02_generics --> n_t_v02_borrows_handles
    n_t_v02_modules --> n_t_v02_generics
    n_t_v01_yield_hoisting --> n_t_v02_hw_probes
    n_t_v01_yield_hoisting --> n_t_v02_modules
    n_t_v02_sn_stdlib --> n_t_v02_prangri_10
    n_t_v01_hw_probes --> n_t_v02_prangri_10
    n_t_v02_sn_stdlib --> n_t_v02_sn_cli
    n_t_v02_borrows_handles --> n_t_v02_sn_stdlib
    n_t_v01_compiler_hardening --> n_t_v03_seam_contracts
    n_t_v02_sn_stdlib --> n_t_v03_seam_contracts
    n_t_v03_wasm_backend --> n_t_v03_seam_contracts
    n_t_v03_wasm_backend --> n_t_v03_sharbh_core
    n_t_v02_prangri_10 --> n_t_v03_sharbh_core
    n_t_v02_sn_stdlib --> n_t_v03_wasm_backend
    n_t_v03_seam_contracts --> n_t_v04_oracle_assets
    n_t_v04_oracle_leaves --> n_t_v04_oracle_decouple
    n_t_v04_oracle_assets --> n_t_v04_oracle_decouple
    n_t_v03_wasm_backend --> n_t_v04_oracle_decouple
    n_t_v02_sn_stdlib --> n_t_v04_oracle_leaves
    n_t_v03_seam_contracts --> n_t_v04_oracle_leaves
    n_t_v04_selfhost --> n_t_v04_oracle_retire
    n_t_v04_oracle_decouple --> n_t_v04_oracle_retire
    n_t_v03_sharbh_core --> n_t_v04_selfhost
    n_t_v04_selfhost --> n_t_v10_ga_freeze
```
<!-- srx:plan:end:dag -->

## Feature Board

<!-- srx:plan:start:kanban -->
| Key | Status | Priority | Epic | Milestone | Gates | Depends On | Title |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| [`t-canon-brand-specs`](./tasks/t-canon-brand-specs.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G13, G16 | t-canon-constitution | Add brand specs, plan DAG, freeze, DEFERRED, ADRs, specs |
| [`t-canon-constitution`](./tasks/t-canon-constitution.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G0, G2 | t-canon-xtask-agents | Author research, SN-P01 to SN-P12, vision, roadmap, GTM |
| [`t-canon-dossiers`](./tasks/t-canon-dossiers.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G0 | t-canon-brand-specs | Verify and write 15 agentic/systems dossiers and landscape |
| [`t-canon-site-wire`](./tasks/t-canon-site-wire.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G15 | t-canon-dossiers | Wire canon into sn-site and update README/CHANGELOG |
| [`t-canon-xtask-agents`](./tasks/t-canon-xtask-agents.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G16 | - | Build zero-dep sn-xtask, .agents doors, and CI checks |
| [`t-p2-sharbh-parity`](./tasks/t-p2-sharbh-parity.md) | `done` | `p0` | `e-canon-foundation` | `v0.0.1` | G14, G15 | t-canon-site-wire | Complete 10-gap Sharbh-parity sweep across tooling, agents, docs, and dossiers |
| [`t-v01-compiler-hardening`](./tasks/t-v01-compiler-hardening.md) | `done` | `p0` | `e-v01-bootstrap` | `v0.1.0` | G1, G9, G15, G17.6 | t-v01-yield-hoisting | Harden edit-CAS, IR hashing, contracts, and target profiles |
| [`t-v01-ebnf-sync`](./tasks/t-v01-ebnf-sync.md) | `done` | `p0` | `e-v01-bootstrap` | `v0.1.0` | G2, G15 | t-canon-site-wire | Sync guide.rs LLGUIDANCE_EBNF with frontend.rs grammar |
| [`t-v01-real-types`](./tasks/t-v01-real-types.md) | `done` | `p0` | `e-v01-bootstrap` | `v0.1.0` | G9, G16 | t-v01-ebnf-sync | Lower Result, Option, tagged enums, and fixed arrays |
| [`t-v01-yield-hoisting`](./tasks/t-v01-yield-hoisting.md) | `done` | `p0` | `e-v01-bootstrap` | `v0.1.0` | G11, G12 | t-v01-real-types | Implement multi-block Yield state-machine hoisting |
| [`t-v01-agent-loop`](./tasks/t-v01-agent-loop.md) | `done` | `p1` | `e-v01-bootstrap` | `v0.1.0` | G2, G15 | t-v01-compiler-hardening | Ship the v0.1.0 agent edit loop |
| [`t-v01-blood-eval`](./tasks/t-v01-blood-eval.md) | `done` | `p1` | `e-v01-bootstrap` | `v0.1.0` | G0, G2, G5 | t-v01-compiler-hardening | Run Phase 1 G0 hardware and supplemental G2 Blood evaluation |
| [`t-v01-hw-probes`](./tasks/t-v01-hw-probes.md) | `in_progress` | `p1` | `e-v01-bootstrap` | `v0.1.0` | G0, G1, G2, G5 | t-v01-yield-hoisting | Collect G0, G1, G2, and G5 benchmark evidence |
| [`t-v02-borrows-handles`](./tasks/t-v02-borrows-handles.md) | `done` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G6, G12 | t-v02-generics | Enforce non-storable borrows and Handle<T> SlabPool |
| [`t-v02-generics`](./tasks/t-v02-generics.md) | `done` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G11, G16 | t-v02-modules | Add monomorphized generics and closed static interfaces |
| [`t-v02-hw-probes`](./tasks/t-v02-hw-probes.md) | `blocked` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G11, G14 | t-v01-yield-hoisting | Collect G11 and G14 device receipts |
| [`t-v02-modules`](./tasks/t-v02-modules.md) | `done` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G1, G15 | t-v01-yield-hoisting | Implement sn.toml package manifest and module loader |
| [`t-v02-prangri-10`](./tasks/t-v02-prangri-10.md) | `in_progress` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G4, G6, G13, G14, G16 | t-v02-sn-stdlib, t-v01-hw-probes | Host all 10 Prangri pn-* runtime crates in Shulni |
| [`t-v02-sn-cli`](./tasks/t-v02-sn-cli.md) | `done` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G0, G15 | t-v02-sn-stdlib | Ship one .sn CLI program |
| [`t-v02-sn-stdlib`](./tasks/t-v02-sn-stdlib.md) | `done` | `p1` | `e-v02-prangri-host` | `v0.2.0` | G5, G11, G15 | t-v02-borrows-handles | Port sn-base and sn-sys core into native .sn modules |
| [`t-v03-seam-contracts`](./tasks/t-v03-seam-contracts.md) | `done` | `p1` | `e-v03-sharbh-wasi` | `v0.3.0` | G1, G2, G5, G7, G8, G9, G10, G15, G16, G17.6 | t-v01-compiler-hardening, t-v02-sn-stdlib, t-v03-wasm-backend | Implement seam contracts, @no_trap lint, and fault telemetry |
| [`t-v03-sharbh-core`](./tasks/t-v03-sharbh-core.md) | `in_progress` | `p1` | `e-v03-sharbh-wasi` | `v0.3.0` | G3, G7, G12, G16, G17 | t-v03-wasm-backend, t-v02-prangri-10 | Add FoundationBridge seams and host Sharbh ADE core |
| [`t-v03-wasm-backend`](./tasks/t-v03-wasm-backend.md) | `done` | `p1` | `e-v03-sharbh-wasi` | `v0.3.0` | G10 | t-v02-sn-stdlib | Build Backend Tier 2 sn-emit-wasm (WASI 0.3) and G10 |
| [`t-v04-oracle-assets`](./tasks/t-v04-oracle-assets.md) | `done` | `p2` | `e-v04-selfhost-lsp` | `v0.4.0` | G1, G2, G8, G15 | t-v03-seam-contracts | Relocate canonical assets out of crates/srx-sn and update gates |
| [`t-v04-oracle-decouple`](./tasks/t-v04-oracle-decouple.md) | `in_progress` | `p2` | `e-v04-selfhost-lsp` | `v0.4.0` | G1, G10, G15, G16 | t-v04-oracle-leaves, t-v04-oracle-assets, t-v03-wasm-backend | Decouple Rust consumers, shrink sn-verify, and emit studio WASM |
| [`t-v04-oracle-leaves`](./tasks/t-v04-oracle-leaves.md) | `done` | `p2` | `e-v04-selfhost-lsp` | `v0.4.0` | G16, G17 | t-v02-sn-stdlib, t-v03-seam-contracts | Shrink sn-sys and sn-bridge leaves and freeze non-crypto drift |
| [`t-v04-oracle-retire`](./tasks/t-v04-oracle-retire.md) | `todo` | `p2` | `e-v04-selfhost-lsp` | `v0.4.0` | G8, G9, G16, G17 | t-v04-selfhost, t-v04-oracle-decouple | Commit stage0_min.c, pass multi-CC DDC soak, and retire Rust oracles |
| [`t-v04-selfhost`](./tasks/t-v04-selfhost.md) | `in_progress` | `p2` | `e-v04-selfhost-lsp` | `v0.4.0` | G8, G11 | t-v03-sharbh-core | Complete full Stage 2a==2b self-host, sn-lsp, and OQ-5 |
| [`t-v10-ga-freeze`](./tasks/t-v10-ga-freeze.md) | `todo` | `p2` | `e-v10-ga-public` | `v1.0.0` | G8, G9, G10, G16, G17 | t-v04-selfhost | Freeze v1.0.0 grammar, ABI, registry, fuzz, and GTM |
<!-- srx:plan:end:kanban -->
