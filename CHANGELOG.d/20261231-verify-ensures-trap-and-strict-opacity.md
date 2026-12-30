### Fixed

* `sn-verify` rejects trapping `ensures` and callee `requires` predicates in Lane V1 (`expr_may_trap`) and Lane V2 (conjoined trap guards inside `(not (and ...))`). Multi-clause `ensures` checks now isolate each clause environment and SMT2 trap-guard stack.
* `--strict-no-trap` now skips `@crypto_leaf` and `Secret<T>` functions in `overflow::require_no_overflow` (`SN-INV-01`) and taints callers of non-opaque callees with unproved bounds, division, shift, or vacuous-`requires` obligations.
* Cache versions bump to `sn-verify-v1.46` and `sn-verify-v2.43` to isolate verdicts after these soundness updates.
