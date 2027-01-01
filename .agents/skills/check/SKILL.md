---
name: check
description: "Run Shulni compiler, docs, plan, agents, gates, and static site checks."
disable-model-invocation: true
---

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
Run `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask agents check`, `cargo xtask gates check`, `cargo xtask changelog check`, and `cargo xtask site check`.

<!-- srx:door:generated -->
