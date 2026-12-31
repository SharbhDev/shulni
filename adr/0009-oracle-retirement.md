# ADR-0009: Rust-Oracle-to-Canonical-.sn Migration and Retirement Contract

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Proposed
* **Standard:** ASD-STE100 Issue 9
* **Date:** `2026-12-28`
* **Scope:** Shrink-in-place permanent leaves (`sn-sys`, `sn-bridge`, `sn-verify`), `sn-base`/`srx-sn`/`sn-island*` retirement, pruned `stage0_min.c` 3-CC DDC, 3-op LSP worker, and `exit 4` (`SRX_ERR_ORACLE_RETIRED`).
* **References:** [Oracle Retirement Design](../design/rfc-oracle-retirement.md) | [Roadmap](../design/roadmap.md) | [ADR-0001](./0001-stage1-c11.md) | [ADR-0011](./0011-c23-cpp23-polyglot-backend.md) | [Toolchains](../.srx/c11-toolchains.yaml)

## Context

Shulni (`sn` / `.sn`) maintains pure-Rust bootstrap crates alongside native `.sn` stdlib packages and `crates/srx-sn/wave4/selfhost/`. Unlike `SharbhDev/prangri` (`ADR-0003`/`ADR-0004`), Shulni compiles itself and houses `-fno-lto` crypto (`SN-INV-01`), `entropy.rs` (`G17.4`), and `catch_unwind` (`G16`) leaves. Oracle retirement must not delay `SN-DEF-007` hardware probes or change the Backend Tier 1 dialect.

## Decision

1. **Separate oracle retirement from the Backend Tier 1 dialect:**
   * Follow accepted [ADR-0011](./0011-c23-cpp23-polyglot-backend.md) for the dialect. Use the [toolchain manifest](../.srx/c11-toolchains.yaml) for compiler choices.
   * Keep FTLC out-of-band per [design/rfc-ftlc-lessons.md](../design/rfc-ftlc-lessons.md) (`FTLC Track 1`).

2. **Shrink-in-place permanent Rust leaves:**
   * Move full `crates/sn-base/src/crypto.rs` (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`, constants, validators) into `-fno-lto` `crates/sn-sys`. Keep `entropy.rs` and `wipe.rs` inside `crates/sn-sys`.
   * Shrink `crates/sn-bridge` to `dispatch_checked` (`catch_unwind`), Rust `size_of`/`offset_of!` guards, inline lease/status/`SRX_ABI_VERSION`, and host `SRX_BACKEND_<CRATE>` routing.
   * Shrink `crates/sn-verify` to the thin standalone CLI host runner (`cvc5`, `cache`, `soundness`) calling pure `.sn` `tools/sn-verify`.
   * Remove `sn-base` and `srx-sn` from every surviving `Cargo.toml` manifest.

3. **Three-step cutover and retirement:**
   * Run shadow parity (`1` minor release, or `>= 30` days and `50` green 3-OS commits) with non-crypto Rust feature freeze and `stderr` deprecation warnings on `=rust` overrides.
   * Flip defaults to `.sn`. Complete `sn-verify` decoupling and soak before deleting `crates/srx-sn`.
   * Retire `crates/srx-sn`, `crates/sn-base`, `crates/sn-island-sys`, and `crates/sn-island/src/lib.rs` (keeping `sn-island-boot` without `srx-sn`). Compile `studio_wasm.sn` directly via `Backend Tier 2` (`sn-emit-wasm`) within `<= 204,800 B` gzip.

4. **Pruned Stage 0 seed and 3-CC DDC:**
   * Commit pruned `bootstrap/stage0/stage0_min.c` (`~8–12k` LOC ISO C emitted from `compiler/srx-sn/src/stage0_entry.sn`) in separate seed-only PRs.
   * Block PRs editing both `stage0_min.c` and `compiler/srx-sn/`.
   * Verify 3-CC DDC with `.srx/c11-toolchains.yaml` and [ADR-0011](./0011-c23-cpp23-polyglot-backend.md). Compare deterministic source (`Stage 2b_src == Stage 2c_src`).
   * Verify offline bootstrap with `cc` and no Cargo. Verify `G1 <= 100 ms`, the `fuzz/` C harnesses, and the signed `v0.4.0-rust-oracle-eol` tag.

5. **Bounded IPC and executable-only rollback (`exit 4`):**
   * Reuse `mcp.rs`/`transport.rs` framing (`8 MiB`, `64` headers, depth `64`, `K-INV-12`) for a 3-op `srx-sn worker --stdio` (`50 MiB` LRU, `5 s` timeout, max-`3` restarts).
   * Keep `sn-site` on one-shot CLI JSON flags and `sn-reg` on a local manifest parser.
   * Limit runtime rollback env vars (`SRX_SN_BACKEND`, `SRX_BACKEND_SN_VERIFY`, `BridgeCrate` seams) to executables and seams.
   * Fail closed with `exit 4` (`SRX_ERR_ORACLE_RETIRED`) after retirement, preserving `exit 3` for I/O errors.

6. **Protected ledgers preserved:**
   * Keep `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), `tasks.yaml` (`30`), and `brand/themes/shulni.toml` unchanged in count and schema. `dossiers/` count is a coordination surface. Dated snapshot (`2026-12-31`): live catalog holds `25` dossiers.
   * Keep `SN-DEF-007` physical hardware runs unblocked.

## Consequences

* **Positive:** Preserves gate evidence paths (`G17.1`, `G17.2`, `G17.4`), keeps crypto isolated in `-fno-lto` `crates/sn-sys`, avoids `ADR-0010` collision, and delivers auditable zero-`cargo` offline bootstrap.
* **Trade-off:** Retains three narrow permanent Rust leaves (`sn-sys`, `sn-bridge`, `sn-verify`) plus `sn-island-boot`, `sn-xtask`, and `sn-site` rather than deleting all Rust crates.

## Cross-References

* [ADR Index](./README.md)
* [Oracle Retirement Design](../design/rfc-oracle-retirement.md)
* [Roadmap](../design/roadmap.md)
* [Shulni Compiler Spec](../specs/sn.md)
