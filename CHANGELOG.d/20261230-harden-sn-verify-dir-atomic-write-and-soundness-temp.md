### Fixed

* Upgrade `sn-verify` `ensure_safe_dir_nofollow` to step-by-step non-symlink directory creation with per-segment ancestor checks.
* Unify `sn-verify` cache, `SMT-LIB 2.6`, and soundness harness writes onto a shared `0o600` `O_NOFOLLOW` atomic writer.
* Harden `sn-verify` soundness temporary directories with exclusive `0o700` creation and propagate trap-shim write errors.
