### Fixed

* Enforce macOS-safe symlink-ancestor validation via `backend_common::reject_symlink_dir` across `discover_sn_files`, `read_regular_utf8_capped`, and seed canonicalization in `crates/srx-sn/src/repomap.rs`, and reject non-regular input paths.
* Delete the duplicate `json_escape` helper in `crates/srx-sn/src/repomap.rs` and reuse `inspect::json_escape` for DEL, C1, zero-width, BiDi, line-separator, and Unicode Tag escaping.
* Strip control, BiDi, and invisible/Tag characters before `inspect::scrub_secret_text` in `render_text_prefix` and `render_json_prefix` so zero-width characters cannot bypass `K-INV-12` redaction.
