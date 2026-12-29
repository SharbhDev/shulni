### Fixed

* Harden `sn-arcade-boot`, `sn-flagship-boot`, and `sn-island-boot` to redact multi-space, tab, and case-insensitive `Bearer` credentials in stderr output.
* Walk all existing parent directories in `ensure_safe_dir_nofollow` across all three web-runtime boot CLIs to reject symlinked ancestors before writes.
