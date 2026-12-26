### Fixed

* Harden `srx-sn fix` in `crates/srx-sn/src/main.rs` to use `read_regular_utf8_capped`, `write_atomic_nofollow`, and scrubbed `inspect::json_escape` output, removing `write_atomic_sibling` and raw `fs::read_to_string`.
* Add Unix `(dev, ino)` identity checks to `read_regular_utf8_capped` and non-symlink parent-directory plus post-open regular-file checks to `write_atomic_nofollow`.
* Expose `inspect::json_escape` in `crates/srx-sn/src/inspect.rs` for `K-INV-12`-safe JSON escaping across the CLI.
