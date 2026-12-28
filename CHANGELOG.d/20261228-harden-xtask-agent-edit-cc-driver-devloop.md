### Fixed

* Harden `crates/sn-xtask/src/agent_edit.rs` with symlink-ancestor checks, step-by-step directory creation, regular-file binary checks, bounded lease scanning with strict `@fn:<digits>` handle validation, atomic writes, capped reads, and sanitized error/stderr output.
* Harden `crates/sn-xtask/src/cc_driver.rs` to validate `SRX_SN_C_STD`, `SRX_SN_CC`, compiler binary paths, optimization flags, extra flags, and preprocessor defines against control/invisible characters and oversized values, and reject sanitizers on MSVC `cl.exe`.
* Harden `crates/sn-xtask/src/bench_devloop.rs` to copy generated C units into C++23 `.cc` inputs using `read_regular_utf8_capped` with a 64 MiB limit instead of an unbounded `fs::read`.
