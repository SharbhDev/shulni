### Fixed

* Reject Unicode control and disallowed invisible characters in LSP header values and remove raw value echoing from invalid `Content-Length` errors in `crates/sn-lsp/src/transport.rs`.
* Enforce `MAX_MANIFEST_BYTES` and `MAX_MANIFEST_DEPS` in `sn.toml` parsing, reject backslashes and uppercase SHA-256 digests in `sn.depot.yaml`, reject Windows reserved device names and trailing dots or spaces in depot directory names, and require `packages:`, `root_name`, `root_version`, and unsigned `schema_version` ordering.
* Check symlinked ancestor directories when validating worker binaries in `worker_client.rs` and reading workspace files in `workspace.rs`, reuse `validate_safe_depot_dir_name` for workspace depot directory checks, and reject whitespace-only or invisible-character dependency paths.
