<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v04-oracle-assets"
kind = "task"
title = "Relocate canonical assets out of crates/srx-sn and update gates"
status = "done"
priority = "p2"
epic = "e-v04-selfhost-lsp"
depends_on = ["t-v03-seam-contracts"]

[ext]
milestone = "v0.4.0"
satisfies_gates = ["G1", "G2", "G8", "G15"]
```

# Relocate canonical assets out of crates/srx-sn and update gates

Move `probes/`, `wave1/`, `wave3/`, `wave4/`, `bench/llm/{tasks,edit_tasks}.yaml`, and fixtures out of `crates/srx-sn/`. Migrate `G1`, `G3`, `G7`, `G10`, `G17.3`, and `G17.6` Rust integration tests to CLI-driven conformance harnesses. Update `.srx/gates.yaml` evidence paths (`18 + 7` unchanged, `G17` -> `crates/sn-sys/src/crypto.rs`), `crates/sn-xtask/src/{gates,g2,bench}.rs`, `crates/sn-site/src/`, and add `BootstrapReceipt` `schema_version=2` in `gates.rs`.
