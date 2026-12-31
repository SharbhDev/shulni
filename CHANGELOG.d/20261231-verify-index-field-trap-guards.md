### Fixed

* `sn-verify` propagates trap flags from array index, non-path field, and method-call subexpressions in Lane V1 (`eval_interval_checked`, `expr_may_trap_inner`) and marks plain `requires` with definite out-of-bounds array indexing as vacuous.
* Lane V2 emits exact `QF_BV` bounds guards (`bv_bounds_no_trap_guard`) and container subexpression trap guards (`collect_non_scalar_trap_guards`) for array indexing and non-path field/method accesses in `encode_expr_expected` and `walk_expr`.
* Cache versions bump to `sn-verify-v1.48` and `sn-verify-v2.45` to isolate verdicts after these soundness updates.
