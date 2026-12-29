# Shulni Developer Handbook

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [CONTRIBUTING](../CONTRIBUTING.md) | [Shulni Spec](../specs/sn.md) | [Memory Spec](../specs/memory.md)

This handbook covers the daily engineering loop inside `sn-base`, `sn-sys`, `srx-sn`, `sn-xtask`, and `sn-site`.

## 1. Compiler Pipeline (`crates/srx-sn/src/`)

```mermaid
flowchart LR
    Src[".sn Source"] --> FE["frontend.rs (lex, parse, fmt)"]
    FE --> IR["ir.rs (SSA, SN-IR-01..05, SCC)"]
    IR --> C11["c11.rs (strict ISO C11 + abi/*.h)"]
    IR --> CAS["cas.rs (edit-CAS YAML + JSONL)"]
    C11 --> CC["Host C11 (-pedantic-errors -Werror)"]
```

* Keep `srx-sn` and `sn-xtask` at zero external dependencies (`std` only).
* Preserve `#![forbid(unsafe_code)]`, `unwrap_used = "deny"`, and `expect_used = "deny"`.
* Do not move or rename existing `.sn` files under `{probes,wave1,wave3,wave4}/`.

## 2. Daily Verification Commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
SRX_SN_CC=gcc cargo test --release -p srx-sn --test conformance
cargo xtask agents check
cargo xtask hook pre-commit
cargo xtask site check
```

Commit with a DCO 1.1 trailer (`git commit -s`). See [CONTRIBUTING.md](../CONTRIBUTING.md) for fork and maintainer signing rules.

## 3. Working With `sn-site` and `fuzz/`

* Never track `.js` files in Git (`sn-site` enforces `0 B JS` on core routes and `gh-pages`).
* Never alter `.srx/gates.yaml` (`18+7`), `.srx/c11-toolchains.yaml` (`6`), or `tasks.yaml` (`30`) counts.
* Keep `brand/themes/shulni.toml` strictly flat TOML 1.0.
* Keep `fuzz/` excluded from the root workspace so offline `cargo test --workspace` never fetches `libfuzzer-sys`.

## 4. Writing Rules

Follow ASD-STE100 Issue 9 in Markdown docs, ADRs, CLI help text, and compiler error messages. Remove banned filler verbs and contractions, wrap arXiv IDs as clickable Markdown links, and run `cargo xtask docs check` before committing.
