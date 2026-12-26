### Fixed

* Track `fn_ret_is_secret` and `extern_ret_is_secret` in `IrTypeCtx` (`crates/srx-sn/src/ir.rs`) so `SN-INV-01` distinguishes checked non-secret returns of local functions taking `Secret<T>` arguments from secret return values, while rejecting wrapped `Secret<T>` returns (`Option<Secret<T>>`, `Result<Secret<T>, E>`) and keeping contract secret checks fail-closed.
