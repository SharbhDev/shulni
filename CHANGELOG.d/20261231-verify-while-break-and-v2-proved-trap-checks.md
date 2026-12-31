### Fixed

* Lane V2 re-havocs mutated variables after `Stmt::While` loops containing `break` so loop-condition trap guards cannot leak into post-loop obligations (`smt2.rs`).
* Lane V2 merges exhaustive `Expr::Match` arm trap guards and SSA declarations before `havoc_prefix` to prevent duplicate `(declare-const ...)` emissions (`smt2.rs`).
* Lane V1 propagates definite traps from compound shift assignments (`<<=` and `>>=`) in `Stmt::Assign` (`analyzer.rs`).
* Lane V2 checks body `trap_checks` on V1-proved obligations and downgrades reachable always-trapping paths to `unknown` (`cvc5.rs`).
* Cache versions bump to `sn-verify-v1.50` and `sn-verify-v2.47` to isolate verdicts after these soundness updates.
