<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v03-sharbh-core"
kind = "task"
title = "Add FoundationBridge seams and host Sharbh ADE core"
status = "in_progress"
priority = "p1"
epic = "e-v03-sharbh-wasi"
depends_on = ["t-v03-wasm-backend", "t-v02-prangri-10"]

[ext]
milestone = "v0.3.0"
satisfies_gates = ["G3", "G7", "G12", "G16", "G17"]
```

# Add FoundationBridge seams and host Sharbh ADE core

Host `srxd`, `srx-pty`, `srx-editor`, `srx-kit`, `srx-agent`, `srx-vcs`, and `srx-lint` behind coarse handle-batched FFI seams.

* **Completed:** `sn-bridge` emits canonical `@no_trap` and `@trusted_extern` `.sn` modules plus typed Rust `Host` traits and `dispatch_*` wrappers. `AdeCrate` defines Track A and Track B `SRX_BACKEND_<CRATE>` rollback switches across all 7 ADE crates. Tracked `G16` headers live under `crates/sn-bridge/abi/` and all 4 stdlib packages (`sn-base`, `sn-sys`, `prangri-core`, `sharbh-core`). Contract tests verify zero drift, mapped platform trap-sink metadata (`G7`), 288-case `srx-lint` shadow parity (`G3`), and 10,000 drain cancels (`G12`). Tests also verify `1,280 B` and `1,500 B` MTU `X25519MLKEM768` `ClientHello` framing and zero canary leaks (`G17.7`). `Tantrh/sharbh` runs `cargo xtask sn parity-bridge` in CI with `SRX_BACKEND_SHARBH_CORE=rust` rollback.
* **Remaining:** Complete the 60-day `srx-lint` shadow canary (`G3`), wire direct Rust host crate calls, and close `G17.1`–`G17.6` hardware runs.
