### Fixed

* `RelEnv::expr_may_trap_inner` fails closed on unknown `Expr::Call`, `Expr::MethodCall`, `IntBuiltin::Try`/`AsFloat`, and control-flow expressions so trapping arguments cannot satisfy callee `requires` predicates (`domain.rs`).
* `RelEnv::eval_interval_checked` and `Analyzer::expr_has_definite_oob_index` propagate definite traps and out-of-bounds indices through `ArrayLit`, `ArrayRepeat`, `StructLit`, and all `Expr::Call` arguments (`domain.rs`, `analyzer.rs`).
* `apply_assign_bin` unwraps `&mut` scalar target types before checking integer bounds on compound `+=`, `-=`, and `*=` assignments (`falsify.rs`).
* Cache versions bump to `sn-verify-v1.51` and `sn-verify-v2.48` to isolate verdicts after these soundness updates.
