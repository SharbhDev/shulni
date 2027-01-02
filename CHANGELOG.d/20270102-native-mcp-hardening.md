### Fixed

- Verify macOS `/tmp`, `/var`, and `/etc` symlink targets via `readlink` in the embedded C11 `s0_is_system_root_symlink` helper.
- Enforce `s0_mcp_check_cache_dir_nofollow` and `s0_check_path_nofollow` across native `mcp` server and tool file operations, and reject dash-prefixed, untrimmed, or mixed-separator paths.
- Bound and validate JSON-RPC `id` values, enforce strict RFC 8259 array comma parsing and seed caps in `seeds` and `frames`, and scrub reflected method and tool names through `s0_fx_sanitize_err_token` (`K-INV-12`).
