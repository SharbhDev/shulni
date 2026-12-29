### Fixed

* Add Variation Selectors (`U+FE00..=U+FE0F`, `U+E0100..=U+E01EF`) to `is_bidi_or_invisible` in `crates/sn-site/src/lib.rs` to match toolchain checks.
* Redact multi-space and tab `Bearer` headers in `sn-site` terminal scrubbing, require valid UTF-8 in `validate_cli_path`, remove raw origin and base path echoing from CLI errors, and reject duplicate `--dry-run` flags.
* Share deploy metadata validation across `deploy_pages` and `deploy_pages_with_transport` with whitespace and length checks, sanitize remote `deployment_id` and `deployment_url`, and remove raw bundle path echoing from `walk_bundle_files`.
* Delegate `read_regular_utf8_capped` in `crates/sn-site/src/ingest.rs` to `crate::read_regular_capped` to reject symlinked ancestors and enforce Unix `(dev, ino)` identity checks.
