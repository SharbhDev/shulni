### Added

- Add native self-hosted `srx-sn map-trap` CLI parity in `crates/sn-xtask/src/compiler_native_map_trap.rs` supporting C11 `--map`, WASM `--map`, and v2 `--map-dir` trap-site resolution (`G7`, `ADR-0009`).
- Add `K-INV-12` secret prefix scrubbing, terminal-escape stripping, nofollow path validation, and strict YAML scalar unquoting in `crates/sn-xtask/src/compiler_native_scrub.rs`.
