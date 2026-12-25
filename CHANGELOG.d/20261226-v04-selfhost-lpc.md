### Added

* Scale `wave4/selfhost` internal limits: 64-element array literals (`parse.sn`), 64-slot local tables, 160-field struct duplicate checking, 128-function `reach_lo`/`reach_hi`, and 256/512-slot expression stacks (`check.sn`, `emit.sn`).
* Add `is_bracket_assign` lookahead in `parse.sn` so non-assignment `ident[idx]` and `ident.field[idx]` expressions parse outside assignments.
* Traverse all three `EX_IF` child expressions in `emit_stmt_hoists` (`emit.sn`).
* Add `selfhost_stage2_host_compiles_lex_parse_check_and_matches_stage1` proving deterministic SHA-256 self-compilation of the live 3-module `lex.sn + parse.sn + check.sn` pipeline and bit-exact Stage 1 vs Stage 2 parity under strict ISO C11+UBSan.
