### Fixed

* `eval_module_consts_info` classifies module `const` initializers into safe values, definite traps, and potentially trapping constants (`analyzer.rs`).
* `Analyzer::eval_expr`, `RelEnv::eval_interval_checked`, `RelEnv::expr_may_trap_inner`, and `SmtEmitter::walk_expr` track local shadowing and enforce trapping module `const` checks across V1, V2, and `requires` vacuity (`analyzer.rs`, `domain.rs`, `smt2.rs`).
* `falsify::Interp::eval_expr_expected` inlines unevaluated module `const` initializers in module scope with bounded depth so concrete replay reproduces trapping constants (`falsify.rs`).
* Cache versions bump to `sn-verify-v1.55` and `sn-verify-v2.52` to isolate verdicts after these soundness updates.
