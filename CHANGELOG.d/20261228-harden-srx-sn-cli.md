### Fixed

* Reject non-UTF-8 CLI arguments cleanly via `env::args_os` in `crates/srx-sn/src/main.rs`, and strip ANSI, BiDi, Tag, and zero-width characters before `K-INV-12` redaction in stderr and `map-trap --map-dir` output.
* Add macOS-safe symlink-ancestor validation (`check_safe_ancestors_nofollow`) to `read_regular_utf8_capped`, `write_atomic_nofollow` (with 64-attempt `AlreadyExists` temp-file retries), and `cmd_map_trap`.
* Replace substring `parse_batch_manifest` helpers in `crates/srx-sn/src/main.rs` with strict `BatchJsonParser` decoding RFC 8259 / UTF-16 escapes via `char::decode_utf16` and rejecting duplicate/unknown keys, conflicting `patch_file` and `new_content`, leading zeros, and trailing data.
