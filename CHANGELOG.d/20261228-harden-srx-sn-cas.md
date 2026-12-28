### Fixed

* Deduplicate `cas.rs` symlink checks onto `backend_common` and validate parent/ancestor directories on `read_regular_capped`, `enforce_cache_cap`, and `apply_batch_patch_with_config` staging, commit, and rollback paths.
* Enforce pre-open byte caps and Unix `dev`/`ino` identity checks in `read_regular_capped`, and verify lockfile type before locking in `apply_batch_patch_with_config`.
* Escape double-quoted strings with `inspect::json_escape` in `render_sidecar_yaml` and decode RFC 8259 / UTF-16 escapes strictly in `unquote_yaml` using `char::decode_utf16`.
* Reject malformed `span` entries, duplicate headers/handles/fields, and incomplete function leases in `parse_span_inline` and `parse_sidecar_yaml`.
