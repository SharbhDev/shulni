# ADR-0008: Trika TDD Adoption and Differential Verification

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-26`
* **Scope:** Differential `sn_diff.rs` verification (SSA IR versus strict ISO C11), target-triple and compiler tags, OS-gated `ASAN`, `10 s` timeouts, `[T1:SHULNI]` diagnostics, and `sn-xtask` isolation.
* **References:** [Sharbh ADR-0028](https://github.com/SharbhDev/sharbh/blob/main/adr/0028-testing.md) | [Sharbh ADR-0026](https://github.com/SharbhDev/sharbh/blob/main/adr/0026-tdd.md) | [ADR-0007](./0007-seam-contracts.md)

## Context

`SharbhDev/sharbh` [ADR-0028](https://github.com/SharbhDev/sharbh/blob/main/adr/0028-testing.md) amends [ADR-0026](https://github.com/SharbhDev/sharbh/blob/main/adr/0026-tdd.md) across all three Trika repositories.
[ADR-0026](https://github.com/SharbhDev/sharbh/blob/main/adr/0026-tdd.md) cited occupied `shulni/adr/0007-testing.md`, which belongs to accepted [ADR-0007](./0007-seam-contracts.md).
This record adopts the Trika testing contract in `shulni` without modifying [ADR-0007](./0007-seam-contracts.md).

## Decision

1. **Adopt `sharbh/adr/0028-testing.md` under `shulni/adr/0008-testing.md`:**
   * Preserve [ADR-0007](./0007-seam-contracts.md) (`seam-contracts.md`) intact.
   * Keep `crates/sn-xtask` strictly `std`-only with zero shared cross-repository Rust dependencies.
   * Preserve sole `Apache-2.0` licensing (`sn-base` keeps `LLVM-exception`).

2. **Differential verification in `sn_diff.rs`:**
   * Compare Shulni SSA IR evaluation against strict ISO C11 (`-std=c11 -pedantic-errors -Werror`) output for cases lacking parity checks.
   * Tag every differential report with target triple and compiler identifier.
   * Gate `ASAN` by OS: pass `ASAN_OPTIONS=detect_leaks=0` where leak detection is unsupported, and omit `ASAN` on `MSVC`.
   * Enforce a `10 s` timeout per differential case.
   * Emit `[T1:SHULNI]` reproducers under `20` lines on mismatch.

3. **Protected ledgers and hooks unchanged:**
   * Keep `shulni` `hook pre-tool` unchanged.
   * Keep `.srx/gates.yaml` (`18` core and `7` adoption gates) unchanged.
   * Keep `.srx/tasks.yaml` (`30` tasks) unchanged.
   * Keep `.srx/c11-toolchains.yaml` untouched.

## Consequences

* **Positive:** Closes the `ADR-0007` numbering conflict and binds `sn_diff.rs` mismatches to compact `[T1:SHULNI]` reproducers.
  Reuses `sn-xtask` without cross-repo crate coupling or new external dependencies.
* **Trade-off:** `MSVC` runs skip `ASAN` while Linux and macOS CI enforce OS-gated sanitizers.
* **Deferred:** Replacing `sharbh` CI `track-b-sn` (`continue-on-error: true`) with `sharbh-sn-differential` waits for Phase 3 (`14` consecutive passing runs).

## Cross-References

* [ADR Index](./README.md)
* [ADR-0007: Seam Contracts](./0007-seam-contracts.md)
* [Shulni Language Spec](../specs/sn.md)
* [Sharbh ADR-0028](https://github.com/SharbhDev/sharbh/blob/main/adr/0028-testing.md)
