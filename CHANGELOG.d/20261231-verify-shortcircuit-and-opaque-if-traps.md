### Fixed

* `sn-verify` propagates definite traps and out-of-bounds indices from `&&` and `||` right operands in Lane V1 when the left operand forces evaluation (`eval_interval_checked`, `expr_has_definite_oob_index`, `eval_expr`).
* Lane V2 merges short-circuit `&&` and `||` right-operand trap guards back into `ctx` in `walk_expr`, conditioned on the left operand.
* Lane V2 generalizes `merge_branch_trap_guards` to accept an optional condition, disjoins both branch trap guards when an `if` condition is opaque, and calls it before `havoc_prefix` to prevent duplicate SSA declarations.
* Cache versions bump to `sn-verify-v1.49` and `sn-verify-v2.46` to isolate verdicts after these soundness updates.
