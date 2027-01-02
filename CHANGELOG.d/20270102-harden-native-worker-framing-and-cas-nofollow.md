### Fixed
- Enforce strict JSON string, escape, surrogate, number, and comma validation in the native worker parser (`crates/sn-xtask/src/compiler_native_worker.rs`).
- Skip oversized unknown JSON object keys instead of aborting lookups in `s0_w_jobj_find`.
- Read NDJSON frames dynamically up to `S0_W_MAX_FRAME_BYTES` and reject duplicate or malformed `Content-Length` headers and embedded NUL bytes.
- Validate native worker `--depot` CLI values against whitespace padding, leading dashes, regular files, symlinks, and symlink ancestors.
- Enforce `s0_check_path_nofollow` for CAS lease reads and native `cas-index`/`cas-patch` inputs and write targets (`crates/sn-xtask/src/compiler_native_cas_scan.rs`, `crates/sn-xtask/src/compiler_native_cas.rs`).
- Scrub `handle` and `msg` for `K-INV-12` secrets and terminal/BiDi escapes in `s0_cas_emit_err`.
- Align `smoke_test_native_mcp` malformed-JSON assertions (`01`, trailing commas, consecutive commas) to `-32700` parse errors matching `crates/srx-sn/src/mcp.rs`.
