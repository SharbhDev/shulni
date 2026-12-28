### Fixed

* Harden `crates/sn-reg/src/lib.rs` with macOS-safe ancestor symlink walking in `reject_symlink_dir`, `ensure_safe_dir_nofollow`, `read_regular_file_capped`, and new `reject_symlink_rel_parents`.
* Unify `crates/sn-reg/src/scrub.rs` onto `crate::is_disallowed_invisible` and add `sanitize_error_output` to strip ANSI escapes, disallowed controls, invisible characters, and `K-INV-12` secrets with UTF-8-safe truncation.
* Tighten `crates/sn-reg/src/pkg_local.rs` TOML parsing with strict string unquoting, Unicode/escape validation, brace-depth tracking, duplicate section and key rejection, SHA-256 hex and version checks, safe entry and dependency path validation, and size/count caps.
* Harden `crates/sn-reg/src/srx_cli.rs` to validate `SRX_SN_BIN` without caching env overrides, pass `OsString` arguments with `./` prefixing for leading-dash relative paths, and sanitize subprocess errors.
* Verify `sn.lock` identity and `manifest_sha256` locally in `crates/sn-reg/src/bundle.rs`, fail closed on canonicalization errors and symlinked parent directories, and reject module paths that duplicate entries or escape the package root.
