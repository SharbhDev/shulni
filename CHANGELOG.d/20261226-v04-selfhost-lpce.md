### Fixed

* Eliminate full struct-value array copies on stable array lvalues in `crates/srx-sn/src/c11.rs` and elide zero-value `ArrayRepeat` temporaries inside `StructLit` (removes multi-megabyte stack frames in emitted C11).

### Added

* Upgrade the Stage 2 self-host test to `selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1`, proving deterministic SHA-256 self-compilation of the entire 4-module `lex.sn + parse.sn + check.sn + emit.sn` compiler (7,814 lines, 273 KB, 124 functions) and bit-exact Stage 1 vs Stage 2 `emit_c11_buf` digest parity under strict ISO C11+UBSan.
