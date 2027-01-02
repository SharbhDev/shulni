### Fixed

* `bit_not_ty` preserves signedness for literal-only signed operands such as `~(-0)` so V1, V2, and `falsify` match `srx-sn` (`emitted.rs`, `analyzer.rs`, `domain.rs`, `falsify.rs`, `smt2.rs`).
* `Stmt::ForRange` compares bounds in 64 bits and guards narrow loop-variable range facts on non-wrapping bounds across V1, V2, and `falsify` (`analyzer.rs`, `smt2.rs`, `falsify.rs`).
* `record_div` catches `U64 /= I64` negative quotients when the wrapped signed dividend is negative and the divisor is positive (`analyzer.rs`).
* `Stmt::Assign` wraps `%=` modularly instead of intersecting with the target range without a trap (`analyzer.rs`).
* Cache versions bump to `sn-verify-v1.54` and `sn-verify-v2.51` to isolate verdicts after these soundness updates.
