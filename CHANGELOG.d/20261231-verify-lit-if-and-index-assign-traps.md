### Fixed

* `is_int_literal_expr`, `RelEnv::expr_int_ty`, and `RelEnv::expr_signedness` recognize literal-only `Expr::If` and `Expr::Match` expressions to match `srx-sn` integer width rules (`domain.rs`).
* `Stmt::IndexAssign` and `Expr::Index` set `env.definite_trap` on definite out-of-bounds indices and definite compound-op traps (`analyzer.rs`).
* `SmtEmitter::walk_stmts_inner` emits bounds and compound-op trap guards for `Stmt::IndexAssign` so Lane V2 detects always-trapping indexed assignments (`smt2.rs`).
* Cache versions bump to `sn-verify-v1.52` and `sn-verify-v2.49` to isolate verdicts after these soundness updates.
