### Fixed

* `sn-verify` detects definite traps for `Div`, `Rem`, `Shl`, and `Shr` in Lane V1 (`eval_interval_checked`) and splits `&&` conjuncts (never `||`) in plain `requires` checks.
* Lane V2 emits exact `QF_BV` no-trap guards for `Div`, `Rem`, `Shl`, and `Shr` in `encode_expr` and `walk_expr`, and guards narrowing `/=` quotient stores via `bv_fits_sort_guard`.
* Cache versions bump to `sn-verify-v1.47` and `sn-verify-v2.44` to isolate verdicts after these soundness updates.
