### Fixed

* Cast integer operands to 64 bits before arithmetic, division, and remainder checks across `sn-verify` Lane V1, Lane V2 (`QF_BV`), constant evaluation, and the concrete falsifier, matching `Backend Tier 1` ISO C11 (`sn-verify-v1.56` / `sn-verify-v2.53`).
* Trap narrow signed division (`I8`, `I16`, `I32`) only when the quotient exceeds the signed maximum, wrap narrow non-trapping division and remainder results to target width, and clear relational forms when 64-bit casts wrap.
* Emit `false` trap guards for unshadowed definite-trap module constants inside `smt2.rs::encode_expr_expected_inner` and `collect_non_scalar_trap_guards` so composite constant array accesses and short-circuit `requires` clauses stay sound.
