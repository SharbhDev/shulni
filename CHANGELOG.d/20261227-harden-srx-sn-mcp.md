### Fixed

* Add macOS-safe symlink-ancestor validation (`check_safe_ancestors_nofollow`) to `crates/srx-sn/src/mcp.rs` before file reads and atomic writes.
* Delegate `write_json_str` in `crates/srx-sn/src/mcp.rs` to `inspect::json_escape` to escape DEL, C1, BiDi, line-separator, and Unicode Tag characters.
* Reject duplicate JSON object keys, decode UTF-16 surrogate pairs with `char::decode_utf16`, and reject malformed or signed `Content-Length` headers in `crates/srx-sn/src/mcp.rs`.
* Enforce strict JSON-RPC 2.0 envelopes and fail closed on mistyped or negative optional tool arguments in `srx-sn mcp`.
