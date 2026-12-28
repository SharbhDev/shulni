### Fixed

* Fail closed on non-UTF-8 `SRX_SN_BACKEND`, reject symlink ancestors in `SRX_SN_BIN`, and reject leading `-` values on CLI flag arguments in `crates/sn-site/src/compiler.rs`.
* Validate SFNT table offsets against the table directory, tighten CSS `unicode-range` validation, harden `web-manifest.toml` parsing against control, invisible, duplicate, and unquoted fields, enforce pre-write WOFF 1.0 budget checks, and reject symlinked font directories in `crates/sn-site/src/webfont.rs`.
* Route wave source and ABI header reads through `crate::read_regular_capped` for ancestor symlink checks and sanitize scrub error messages in `crates/sn-site/src/waves.rs`.
