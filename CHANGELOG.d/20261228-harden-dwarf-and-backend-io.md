### Fixed

* Harden `reject_symlink_dir` in `crates/srx-sn/src/backend_common.rs` to check all existing ancestors (allowing macOS `/var`, `/tmp`, and `/etc` root symlinks), expand `validate_artifact_stem` to reject `:` and invisible/BiDi/Tag characters, and add `AlreadyExists` temp-file retries in `write_regular_atomic`.
* Deduplicate `dwarf.rs` atomic file writes onto `backend_common` and check `reject_symlink_dir` before `fs::create_dir_all` so `write_dwarf_v5_files` cannot traverse symlinked ancestors.
* Enforce checked offsets, bounded `skip_uleb128`, `debug_line` header parity, and compile-unit terminator validation in `parse_dwarf_v5_summary`.
* Sanitize control, BiDi, and Unicode Tag characters in `format_wasm_trap_report` before `K-INV-12` prefix scrubbing so zero-width characters cannot bypass secret detection.
