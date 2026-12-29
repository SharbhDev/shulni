# SN-P01: Pure-Rust Clean-Room and Permissive Boundary

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 1 — Hard Boundary
* **Sharbh Mapping:** `P-01`
* **References:** [Principles Index](./README.md) | [deny.toml](../deny.toml) | [AGENTS.md](../AGENTS.md)

## 1. Normative Rule

Shulni builds its bootstrap compiler, stdlib primitives, static site generator, and repository automation in pure stable Rust under `Apache-2.0` (`crates/sn-base`: `Apache-2.0 WITH LLVM-exception`). No copyleft, source-available, or proprietary compiler code enters the workspace.

## 2. Mechanism and Current Bindings

* Workspace lints enforce `unsafe_code = "forbid"`, `unwrap_used = "deny"`, and `expect_used = "deny"` across root workspace members (`sn-base`, `sn-sys`, `srx-sn`, `sn-lsp`, `sn-bridge`, `sn-reg`). Standalone excluded workspaces (`sn-xtask`, `sn-verify`) enforce matching lints independently.
* `deny.toml` allows only `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unlicense`, `CC0-1.0`, and `Apache-2.0 WITH LLVM-exception`.
* `crates/sn-base`, `crates/srx-sn`, and `crates/sn-xtask` declare zero Cargo dependencies (`std` only). `crates/sn-sys`, `crates/sn-bridge`, `crates/sn-lsp`, `crates/sn-reg`, and `crates/sn-verify` declare zero external runtime crates.
* `crates/sn-reg` uses a `SHA-256` store, separate from Sharbh's `BLAKE3` content store.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| SPDX license allowlist | Live | `cargo deny --config deny.toml check` in `.github/workflows/ci.yml` |
| Zero `unsafe` in compiler crates | Live | `[workspace.lints.rust] unsafe_code = "forbid"` |
| Zero banned crates (`cbindgen`, `uniffi`, `openssl-sys`) | Live | `deny.toml` `[bans]` |

## 4. Refused Anti-Patterns

* Linking `Relaxed SSPL` compilers (such as MoonBit's compiler binary) or unaudited license-exception trees (such as Rattle).
* Copying source code, prompts, or verbatim grammar schemas from excluded repositories.

## 5. Trade-Offs and Precedence

* Writing pure-Rust zero-dependency infrastructure increases upfront engineering effort but removes supply-chain churn and license contagion.
* `SN-P01` sits at Rank 1 and vetoes convenience shortcuts from lower ranks.

## 6. Evidence Base

* **Supporting:** [`10.1145/361598.361623`](https://doi.org/10.1145/361598.361623) (Parnas module hiding protects boundary swaps); [`10.1145/3798277`](https://doi.org/10.1145/3798277) (encapsulation governs unsafe Rust risk).
* **Counter-Evidence:** [`2612.15912v1`](https://arxiv.org/abs/2612.15912v1) (FerroLens shows prose safety comments miss bugs; Shulni pairs `forbid(unsafe_code)` with executable tests and sanitizers).

## 7. Cross-References

* [SN-P02 Secrecy](./secrecy.md) | [SN-P10 Seams](./seams.md) | [ADR-0001](../adr/0001-stage1-c11.md)
