### Added

* Add pure-Rust `cargo xtask bench asset-gen` in `crates/sn-xtask/src/bench_asset_gen.rs` to benchmark `raw_bytes` (`32`/`64`/`256 KiB`), `U64`-chunked `.sn` controls, `4,096 × 32` `csv` tables, isolated `static const` C11 vs. probed C23 `#embed`, and `wasm32` headroom with `node` `G10` parity.
* Record the `macos-aarch64` Track 4 Phase 1.5 receipt in `design/rfc-sn-asset-gen-bench.md` (`go` verdict for post-`G8` Phase 2A `StaticBlobIr` and probed C23 `#embed`).
