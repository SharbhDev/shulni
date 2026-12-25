### Added

* Prove the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 bootstrap fixed point for the full 4-module `lex.sn + parse.sn + check.sn + emit.sn` compiler inside `selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1`, including unscaled `Stage 2a == Stage 2b` parity and strict C11+UBSan execution of Stage 2b-emitted code.
