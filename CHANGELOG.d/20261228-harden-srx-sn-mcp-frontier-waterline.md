### Fixed

* Harden `crates/srx-sn/src/mcp.rs` to require a matching `reviewed_digest` on `shulni_fix` commits even when the file does not change, validate paths, `cache_dir`, `seeds`, and `handle` values against empty strings and control/invisible characters, bound and sanitize `search` queries and `execute`/`handle` error tokens, and cap outer unknown-tool names while preserving JSON escaping.
* Harden `crates/srx-sn/src/main.rs` to set `0o600` mode on temporary files in `write_atomic_nofollow`, reject duplicate, empty, flag-like, control, and invisible path arguments in `frontier-encode` and `frontier-decode`, and reject forbidden characters and more than eight frame lines before decoding.
* Harden `crates/srx-sn/src/depot.rs` to reject `.`, `..`, leading `-`, and `..` substrings in `workspace_id`, reject forbidden control and invisible characters in waterline TOML input, and reject signed integer prefixes in `version` and `created_unix_secs`.
