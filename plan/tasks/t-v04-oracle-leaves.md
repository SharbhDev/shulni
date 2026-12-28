<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v04-oracle-leaves"
kind = "task"
title = "Shrink sn-sys and sn-bridge leaves and freeze non-crypto drift"
status = "todo"
priority = "p2"
epic = "e-v04-selfhost-lsp"
depends_on = ["t-v02-sn-stdlib", "t-v03-seam-contracts"]

[ext]
milestone = "v0.4.0"
satisfies_gates = ["G16", "G17"]
```

# Shrink sn-sys and sn-bridge leaves and freeze non-crypto drift

Move full `crates/sn-base/src/crypto.rs` (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`, constants, validators) into `-fno-lto` `crates/sn-sys`, retain `entropy.rs` and `wipe.rs` inside `crates/sn-sys`, sever `sn-base` from `crates/sn-sys/Cargo.toml` and `crates/sn-bridge/Cargo.toml` (plus `srx-sn` dev-dep in `sn-bridge`), freeze non-crypto Rust features in `sn-base`/`sn-sys`, and add optional `license` parsing to `sn.toml` (`crates/srx-sn/src/pkg.rs`) for `stdlib/sn-base`.
