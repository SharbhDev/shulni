### Added

* Add standalone pure-Rust `std`-only `crates/sn-asset-gen` (`v1`, `unsafe_code = "forbid"`, zero external dependencies). It lowers `raw_bytes` and `csv` entries from `sn.assets.toml` into plain `.sn` modules with `--check` drift detection, safe regular-file checks, and `K-INV-12` secret scanning.
* Add the `sn_asset_gen_tables_match_c11_and_bridge_canon` drift test in `crates/sn-xtask`. It checks `109` `ISO_C_KEYWORDS` and `21` `SECRET_DIAGNOSTIC_PREFIXES` against `crates/srx-sn/src/c11.rs` and `crates/sn-bridge/src/schema.rs`.
* Wire `crates/sn-asset-gen` formatting, clippy, and tests on Linux and Windows in `.github/workflows/ci.yml`, plus `cargo-deny` validation.
* Document standalone `sn-asset-gen` CLI exit codes in `specs/sn.md` and cross-reference `design/rfc-sn-asset-gen.md` from `design/c23-backend.md`.
