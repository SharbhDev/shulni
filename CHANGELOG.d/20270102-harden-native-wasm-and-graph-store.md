### Fixed
- Harden native `emit-wasm` and `pkg-emit-wasm` path, identifier, `--export-roots`, `--strip-export-prefix`, and symlink-ancestor checks (`crates/sn-xtask/src/compiler_native_wasm.rs`).
- Redact `K-INV-12` secrets from the `file:` field in generated `.wasm.map.yaml` maps and from `graph index` stdout `shard=` paths.
- Reject untrimmed, mixed-separator, and `..` paths in `s0_gs_cli_path_valid`, empty CSV entries in `s0_gs_split_csv`, invalid node names, and non-hex `contracts`/`parents` digests (`crates/sn-xtask/src/compiler_native_graph_store_codec.rs`).
- Enforce `fstat` regular-file and pre-rename nofollow checks in `s0_gs_write_atomic_0600` and route `graph export` file writes through atomic `0600` output (`crates/sn-xtask/src/compiler_native_graph_store.rs`).
- Add native smoke tests for the hardened `emit-wasm` and `graph` CLI checks (`crates/sn-xtask/src/compiler_native.rs`).
