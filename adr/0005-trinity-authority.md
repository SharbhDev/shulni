# ADR-0005: Trinity Repository Authority and Dual-Gate Governance

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Accepted
* **Standard:** ASD-STE100 Issue 9
* **Date:** 2026-12-22
* **Scope:** `SharbhDev/shulni`, `SharbhDev/sharbh`, `SharbhDev/prangri`, `.srx/gates.yaml`, `plan/`
* **Related:** [Sharbh ADR-0033](https://github.com/Tantrh/sharbh/blob/main/adr/0033-mandrh.md) (four-pillar `Sharbh Vyuha` taxonomy and `24`-theme / `48`-state brand parity)

## Context

Duplicating rules, themes, and adoption gates across three Trinity repositories (`sharbh`, `prangri`, `shulni`) causes silent drift. At the same time, `crates/sn-site/src/ingest.rs` enforces exact manifest counts (`18 + 7` gates, `6` toolchains, `30` G2 tasks).

## Decision

1. **Repository authority split:**
   * `SharbhDev/shulni` owns `.sn` grammar, IR, `srx-sn`, `sn-base`, `sn-sys`, `SN-P01`–`SN-P12`, language SemVer roadmap/`plan/`, dossiers/GTM, and Shulni brand specs.
   * `SharbhDev/sharbh` owns Track A/B policy (`ADR-0009`, `ADR-0010`), ADE seams, and cross-repo parity runners (`cargo xtask sn parity-*`).
   * `SharbhDev/prangri` owns `StranglerSeam` GUI contracts and consumes Shulni via tracked `abi/*.h` headers (`SRX_ABI_VERSION`).
2. **Dual-gate model:** Keep `.srx/gates.yaml` frozen at `18` primary + `7` PQC sub-gates (Sharbh adoption gates). Manage Shulni SemVer milestones (`v0.1.0` to `v1.0.0`) inside `plan/` with `ext.satisfies_gates` crosswalks.
3. **Standalone tooling:** Run zero-dep `std`-only `crates/sn-xtask` inside `shulni` with zero runtime dependency on `sharbh`'s `srx-flow` or `srx-docgen`.
4. **Protected parity files:** Keep `brand/themes/shulni.toml` byte-identical to Sharbh's flat TOML 1.0 theme file and preserve all `.sn` paths referenced by `sharbh/crates/srx-xtask/src/sn.rs`.

## Consequences

* `SharbhDev/shulni` clones, builds, checks, and deploys independently.
* Cross-repo drift fails fast via `cargo xtask` and `sharbh` parity runners.

## Cross-References

* [ADR Index](./README.md) | [Roadmap](../design/roadmap.md) | [Workflows](../design/workflows.md)
