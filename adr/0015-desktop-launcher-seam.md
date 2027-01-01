# ADR-0015: Single-OS Desktop Launcher Pure-Logic Seam Addendum (Gated)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2027-01-01`
* **Scope:** Future single-OS (`macOS`) desktop launcher pure-logic seam behind `requires ... else` and `@no_trap` contracts. Zero compiler, `.sn`, or `.srx/gates.yaml` edits while `Status` stays `Proposed`.
* **References:** [ADR-0001](./0001-stage1-c11.md) | [ADR-0004](./0004-wasm-backend.md) | [ADR-0005](./0005-trinity-authority.md) | [ADR-0007](./0007-seam-contracts.md) | [ADR-0009](./0009-oracle-retirement.md) | [ADR-0011](./0011-c23-cpp23-polyglot-backend.md) | [Tantrh/sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md) | [Tantrh/prangri ADR-0019](https://github.com/Tantrh/prangri/blob/main/adr/0019-desktop-launcher.md)

## Context

The post-Switchblade review in `Tantrh/sharbh` `design/switchblade.md` split Track A desktop work from any Track B desktop launcher experiment. Track A ships daemon-verified deep-link review (`srx open-link -- <uri>`) and local IPC palette summon (`srx palette`).

This addendum defines the proposed pure-logic language boundary for **Shulni (`sn` / `.sn`)**. Gates `G0`, `G2`, and `G14` stay `harness_ready` in `.srx/gates.yaml`, so no implementation work starts under this ADR today.

## Decision

1. **Hard gate prerequisite (`G0`, `G2`, `G14`):** Keep `Status: Proposed` with zero compiler, `.sn`, or `.srx/gates.yaml` changes until `G0`, `G2`, and `G14` pass. Do not alter protected `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), or `tasks.yaml` (`30`) counts.
2. **Pure-logic `.sn` seam only:** After `G0`, `G2`, and `G14` pass, Shulni hosts only deterministic launcher state transitions: fuzzy query scoring, `Palette32` row ranking, and `UiIntent` validation. Compile these modules through `Backend Tier 1` (`C11 ∩ C23 ∩ C++23`, `SRX_ABI_VERSION`, [ADR-0011](./0011-c23-cpp23-polyglot-backend.md)) behind `requires ... else` and `@no_trap` seam contracts ([ADR-0007](./0007-seam-contracts.md)).
3. **Zero OS hotkey, window, or crypto code in `.sn`:** Track A Rust (`srxd`, `srx`, `srx-policy`) owns protocol registration, OS hotkey triggers, `O(1) Cedar` policy evaluation, `quarantine tuples`, `IdLog`, and cryptographic checks (`SN-INV-01` crypto exclusion). [Tantrh/prangri ADR-0019](https://github.com/Tantrh/prangri/blob/main/adr/0019-desktop-launcher.md) owns `macOS` window presentation.
4. **No `bwasm` interpreter port:** Do not port Anomaly's `bwasm` interpreter into Shulni. `Backend Tier 2` (`wasm32`/`WASI 0.3`, [ADR-0004](./0004-wasm-backend.md)) handles future Wasm workloads after `G10`.

```mermaid
flowchart LR
    Host["Prangri ADR-0019 macOS Host"] --> Seam["SRX_ABI_VERSION C11 Seam"]
    Seam --> Pure["Shulni Pure Ranker and State"]
    Pure --> Check["requires else and no_trap"]
    Check --> Rust["Track A srxd Policy and IdLog"]
```

## Consequences

### Positive

* Compiler and `.sn` work stays blocked behind concrete `G0`, `G2`, and `G14` evidence gates.
* Security-sensitive logic, `quarantine tuples`, `IdLog`, and crypto remain permanently outside `Backend Tier 1` ISO C11.
* Pure deterministic ranking modules stay easy to verify through `sn_diff.rs` differential checks.

### Trade-offs and Mitigations

* **Split cross-repo ownership:** Window presentation lives in [Tantrh/prangri ADR-0019](https://github.com/Tantrh/prangri/blob/main/adr/0019-desktop-launcher.md), while Track A owns triggers and policy. The shared `SRX_ABI_VERSION` C11 header prevents ABI drift.
* **No Wasm plugin interpreter inside the launcher:** Keep Wasm execution deferred to `Backend Tier 2` after `G10` closes.

## Exit Trigger

Archive this addendum without implementation if `G0`, `G2`, or `G14` trips a stop-loss threshold defined in [Tantrh/sharbh ADR-0009](https://github.com/Tantrh/sharbh/blob/main/adr/0009-shulini.md), or if Track B pauses for two consecutive review cycles.
