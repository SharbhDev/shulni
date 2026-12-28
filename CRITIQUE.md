# Shulni Veteran Critique

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Draft Review
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [README](./README.md) | [Roadmap](./design/roadmap.md) | [Gates](./.srx/gates.yaml) | [G2 Receipts](./crates/srx-sn/bench/blood/G2_RESULTS.md) | [Deferred Register](./DEFERRED.md) | [C23 Backend Draft](./design/c23-backend.md)

This note records a skeptical industry review of Shulni (`sn` / `.sn`) at commit `72f4202`. The review judges claims against executable evidence.

## 1. Verdict

Shulni is a real compiler sketch. It also carries a studio, a game arcade, a first-party PQC lab, and a large canon. After seven days the repository still has `VERSION 0.0.1` and `52` `.sn` files. The project is not ready for funding, adoption, or a security boundary.

## 2. What holds

The bootstrap compiler exists. `srx-sn` lowers `.sn` modules to ISO C11. ARM64 `G0` reports `+0.00%` versus a C11 `switch`. `G1` `p99` is `55.478 ms`. A cross-compiled `RP2350` probe reports `36,904 / 262,144 B` SRAM. `G2_RESULTS.md` records failed runs and regressions. Those receipts are the credible core.

Apache-2.0, a zero-dependency compiler, and tracked `abi/*.h` headers are sound instincts for a C leaf language.

## 3. G2 stop-loss

[design/vision.md](./design/vision.md) states a stop-loss. If Shulni trails harness-matched constrained Rust, syntax expansion pauses.

`G2` requires a match or win against constrained Rust on `pass@1` and tokens, with a 95% confidence interval.

| Comparison | Constrained Rust | Shulni Run 17 |
| :--- | ---: | ---: |
| `14B` `pass@1` | `44.44%` | `35.56%` |
| `14B` `pass@repair` | `51.11%` | `53.33%` |
| `7B` `pass@repair` | `50.00%` | `43.33%` |

First-try compile still loses. The `14B` repair delta is `+2.22 pp` with overlapping intervals. Shulni prompts reach about `2,400` to `2,700` tokens. Rust prompts stay under `900` tokens.

Runs 11-17 tune prompts and GBNF on the same `30` tasks, one Qwen family, and one Mac. Run 11 and Run 12 regress after prompt edits. That pattern is harness overfit. The Run 17 Rust baseline is still the Run 10 number.

## 4. Gate ledger

All `25` gates in `.srx/gates.yaml` now read `harness_ready`.

* `G3` asks for `60` days of byte-identical shadow output. The repository age is `7` days.
* `G9` asks for pinned toolchain digests. All six targets still use `unpinned-host-dev`.
* `G4`, `G6`, `G13`, and `G14` still point at Prangri URLs. Physical Pi Zero 2 W work remains open.
* `G8` asks for 3-OS self-host parity and an independent audit. `SN-DEF-008` remains open.

`harness_ready` once meant that a harness exists. The ledger now reads as if the gates are done.

## 5. Cryptography

`crates/sn-sys` contains first-party ML-KEM-768, ML-DSA-65, SLH-DSA, X25519, Ed25519, SHA-3, and ChaCha20-Poly1305. The crate uses `#![forbid(unsafe_code)]`. The code landed in the same week as arcade work.

The project rule that constant-time crypto stays outside Stage 1 C11 is correct. A seven-day reimplementation of FIPS 203, FIPS 204, and FIPS 205 is still not an audit.

`G17.1` claims full NIST ACVP coverage. The tests cite `tc_id` 26 and 27. `G17.2` asks for `10^6` dudect traces. The default harness uses `4,000` samples per class.

If Shulni ever holds secrets, crypto belongs in an audited archive behind the existing non-LTO seam.

## 6. No host program

The repository has `52` `.sn` files: probes, katas, wave modules, a self-host compiler, and two core packages.

`stdlib/prangri-core` and `stdlib/sharbh-core` are bounded facades. Types such as `PtyTerm16`, `DaemonState16`, and `SlabPool16` are not Prangri and not Sharbh. Hosting all `10` `pn-*` crates remains `in_progress`. Track A stays in Rust. That policy is correct. It also leaves Shulni without a flagship program.

A language with no external users and no corpus is a compiler demo. MultiPL-E already shows that low-resource languages lose model accuracy.

## 7. Scope

Current Rust mass on this tree:

| Surface | Lines |
| :--- | ---: |
| `srx-sn` | `66,539` |
| `sn-site` | `33,257` |
| `.sn` sources | `21,740` |
| `sn-xtask` | `21,155` |
| `sn-verify` | `20,432` |
| `sn-lsp` | `19,152` |
| `sn-flagship` | `18,327` |

The site generator is larger than the Shulni corpus. The README narrative lists arcade titles, katas, and visual waves. That is a studio. It is not a language launch.

The tree also keeps two compilers: `41,436` lines of Rust `srx-sn` sources, and `15,382` lines of `.sn` self-host sources. `specs/sn.md` still says `license = "MIT"`. `Cargo.toml` says Apache-2.0.

## 8. Backend dialect gap

The live backend is ISO C11. CLI commands, `.srx/c11-toolchains.yaml`, `G9`, `ADR-0001`, and the README all still say C11.

Later docs planned a dialect update. `ADR-0009` and `design/rfc-oracle-retirement.md` cite `design/c23-backend.md` and planned `ADR-0010`. Those files did not exist before this review. A dual-lane C23/C++23 plan appeared and then lost in review. The surviving intent is strict ISO C23. C++23 is not the live plan.

Until toolchain flags say `-std=c23`, Backend Tier 1 remains C11. A C23 bump would not close `G2`, `G14`, or the PQC audit gap.

## 9. Process

`655` of `821` commits come from one maintainer. `821` commits landed between `2026-12-21` and `2026-12-28`. Human review cannot keep pace with that rate.

`SN-P06` asks for honest gaps. `DEFERRED.md` still lists hardware and self-host gaps. The `SN-DEF-008` row also argues that self-host already works. The register needs one status, not two.

## 10. Required next actions

1. Freeze grammar expansion until `G2` `pass@1` beats constrained Rust on a frozen harness.
2. Move arcade and flagship work out of the language repository.
3. Replace first-party PQC with an audited library behind the non-LTO seam.
4. Rerun `G2` with fresh Rust baselines and `pass@1` as the primary metric.
5. Run the physical Pi Zero 2 W `G14` probe.
6. Require one external `.sn` program before more canon work.
7. Land or withdraw the C23 dialect contract. Do not leave dangling `ADR-0010` citations.

Until those actions close, Shulni remains an internal research spike with production branding.
