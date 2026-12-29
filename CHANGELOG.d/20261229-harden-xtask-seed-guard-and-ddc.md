### Fixed

* Extract `read_regular_bytes_capped` with `O_NOFOLLOW` and `dev`/`ino` checks in `crates/sn-xtask/src/lib.rs`.
* Harden `gates check-seed-guard` path normalization, case-insensitive matching, git ref validation, unquoted `git diff` invocation, and error sanitization in `crates/sn-xtask/src/gates.rs`.
* Harden `compiler ddc` input and output symlink checks, capped artifact reads, non-zero version handling, and sanitized argument errors in `crates/sn-xtask/src/compiler.rs`.
