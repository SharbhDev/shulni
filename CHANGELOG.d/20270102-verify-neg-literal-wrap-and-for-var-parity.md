### Fixed

* Wrap syntax-only integer literal unary negation to signed 64 bits in `domain.rs::eval_interval_checked` so expressions like `-(~0)` match `Backend Tier 1` ISO C11 (`sn-verify-v1.57` / `sn-verify-v2.54`).
* Add `is_syntax_int_literal_expr` in `domain.rs` and apply it at all unary negation checks in `domain.rs`, `analyzer.rs`, `smt2.rs`, and `falsify.rs` so literal-bounded `for` loop variables emit signed minimum trap checks.
* Guard `domain.rs::refine_cmp` against both lower and upper 64-bit signed and unsigned bounds before refining comparisons.
