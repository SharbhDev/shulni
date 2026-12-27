# ADR-0006: Air-Gap Offline Artifacts and Proximity Mesh Boundaries

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-23`
* **Scope:** Shulni (`.sn`) offline `.srx-depot/` artifact mapping, `Backend Tier 1` crypto exclusion, `RP2350` embedded boundary, `512 MiB` ARM SBC `BlueZ` hosting, and future `sn-sys` BLE GATT contract.

## Context

Sharbh accepted [ADR-0017 (Zero-RF Air-Gap Operation and Offline Transfer Bundles)](https://github.com/Tantrh/sharbh/blob/main/adr/0017-airgap.md) and [ADR-0018 (Orthogonal BLE 5 Proximity Mesh)](https://github.com/Tantrh/sharbh/blob/main/adr/0018-proximity.md).

Under [ADR-0005](./0005-trinity-authority.md), `Tantrh/shulni` owns language rules, compiler crates (`srx-sn`), and stdlib (`sn-base`, `sn-sys`). Track A Sharbh keeps zero build or runtime dependency on `Shulni`.

Shulni also ships `no_std` FIPS 203 `ML-KEM-768`, `SHAKE128`, and `X-Wing` vault KEM primitives outside `Backend Tier 1` ISO C11 (`@crypto_leaf`). Track A `srx-pqc-sys` exports `G17.5` `id-MLDSA65-Ed25519-SHA512` signing (`3,405` bytes), not `X-Wing` encap, decap, or AEAD symbols yet.

## Decision

1. **Air-gap `.srx-depot/` artifact mapping (`Sharbh ADR-0017`):**
   * Offline `.srx-depot/` bundles carry pinned `OQ-1` ISO C11 toolchain digests, `G8` `Stage 2a == Stage 2b` reproducible bootstrap binaries, `sn-base` and `sn-sys` snapshots, and external `-fno-lto` `.a` PQC archives (`G17`).
   * Exact local pre-import `OQ-1` and `G8` SHA-256 matches qualify for Lane A auto-promotion.
   * `.sn` source diffs and `edit-CAS` updates route to Lane B human review with ANSI, BiDi, and control bytes stripped.
   * Unpinned `Backend Tier 1` C11 emit outputs stay in Lane C quarantine.
2. **`Backend Tier 1` crypto exclusion wall:**
   * `sn-emit-core` (`-std=c11 -pedantic-errors -Werror`) never compiles bundle signing, `content store` hashing, `@crypto_leaf`, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` code.
   * Track B `no_std` `ML-KEM-768` and `X-Wing` vault KEM code stays isolated in audited crypto modules, distinct from Track A `srx-pqc-sys`.
3. **`RP2350` offline delivery and SBC air-gap checks:**
   * `RP2350` microcontrollers (`G5`/`G17`: `<= 256 KiB` static SRAM, `<= 24 KiB` PQC SRAM, `<= 64 KiB` Flash) receive verified firmware images strictly over offline USB or SWD.
   * `512 MiB` Linux ARM SBC hosts run Track A `srx doctor --airgap` with identical exit codes (`13` active route, `11` active local radio, `10` sandbox warning, `12` ambient egress, `0` clean).
4. **Proximity Mesh SBC and embedded boundary (`Sharbh ADR-0018`):**
   * On `512 MiB` Linux ARM SBCs, Track A `srx-proximity` runs out-of-process behind `srxd` via pure-safe `zbus` (`MIT`) to host `BlueZ` (`0 MiB` idle RSS when disabled).
   * `RP2350` (`520 KiB` SRAM, no MMU) and `sn-sys` do not run Track A `srx-proximity` in Sharbh `v0.3.0+`.
   * Any future `sn-sys` microcontroller BLE GATT adapter lives in `Tantrh/shulni`, stays within `G5`/`G17` memory budgets, keeps all crypto (`x25519`, `Ed25519`, `G17.5`) out of `Backend Tier 1` ISO C11, uses `WanFrame` plus `bao-tree` (`1–4 KiB` leaves), and grants zero trust elevation from physical proximity (`inv-8`).
5. **Protected governance counts unchanged:**
   * This ADR modifies zero entries in `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), `tasks.yaml` (`30`), or `brand/themes/shulni.toml`.

## Consequences

* Track A air-gap and proximity releases stay decoupled from Shulni compiler milestones (`v0.1.0`–`v1.0.0`).
* Shulni gains a deterministic offline delivery path for `OQ-1`, `G8`, and `G17` artifacts across regulated hosts.
* Future `sn-sys` BLE GATT work inherits clear `WanFrame`, memory, and crypto-exclusion invariants.

## Cross-References

* [ADR Index](./README.md) | [ADR-0001](./0001-stage1-c11.md) | [ADR-0005](./0005-trinity-authority.md)
* [Sharbh ADR-0017: Air-Gap and Offline Bundles](https://github.com/Tantrh/sharbh/blob/main/adr/0017-airgap.md)
* [Sharbh ADR-0018: BLE 5 Proximity Mesh](https://github.com/Tantrh/sharbh/blob/main/adr/0018-proximity.md)
* [Prangri Companion ADR-0007](https://github.com/Tantrh/prangri/blob/main/adr/0007-airgap-proximity.md)
