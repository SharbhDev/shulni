### Changed

* Extract shared crypto-exclusion scanning, `IrTy` predicates, `unify_expr_tys`, `shift_bit_width`, and hardened atomic artifact I/O helpers from `c11.rs` and `wasm.rs` into `crates/srx-sn/src/backend_common.rs`.
* Scan `Expr::StructLit` field keys on `Backend Tier 1` and `ContractIr.fallback` expressions on `Backend Tier 2` through the shared `scan_fn_for_crypto_token` helper.
