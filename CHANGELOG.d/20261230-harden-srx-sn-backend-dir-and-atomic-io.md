### Fixed

* Add step-by-step `ensure_safe_dir_nofollow` and Unix `0o600` atomic write permissions to `srx-sn` `backend_common`.
* Replace `fs::create_dir_all` with `ensure_safe_dir_nofollow` in `srx-sn` `dwarf` and `wasm` artifact writers.
* Delegate `srx-sn` `mcp` atomic file writes to shared `backend_common::write_regular_atomic`.
