### Added

* Export deterministic `SRX_SN_STAGE2_RECEIPT_PATH` bootstrap SHA-256 receipts from `selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1`.
* Add pure-Rust `cargo xtask gates check-bootstrap-receipts <dir> [--min-os <n>]` in `crates/sn-xtask` to verify within-OS fixed points and cross-OS `Linux`/`macOS`/`Windows` SHA-256 parity.
* Add the `bootstrap-3os-parity` job and artifact uploads in `.github/workflows/ci.yml` to enforce 3-OS `Stage 2a == Stage 2b == Stage 2c` parity on CI.
