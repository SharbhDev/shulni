### Fixed

* Cap MCP framing lines and header counts and reject duplicate `Content-Length` headers in `crates/srx-sn/src/mcp.rs`.
* Cap JSON input bytes and node counts, reject leading-zero numbers, and use checked indexing for surrogate pairs in `crates/srx-sn/src/mcp.rs`.
* Read files via capped non-symlink descriptors in `shulni_cas_index`, `shulni_check`, and `shulni_fix`, and write fixes with `write_atomic_nofollow`.
* Serialize `shulni_cas_patch`, `shulni_check`, and `shulni_fix` JSON payloads with `to_json_string` and validate `profile`, request shape, `method`, and `arguments`.

### Added

* Add unit tests covering header bounds, JSON parser limits, request validation, JSON path escaping, and symlink rejection in `crates/srx-sn/src/mcp.rs`.
