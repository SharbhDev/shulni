### Fixed

* Harden `sn-xtask` `bench_llg` with nofollow directory creation, capped reads, pre-commit SHA-256 checks, corpus depth limits, and stderr scrubbing.
* Use `0o600` `O_NOFOLLOW` temp stderr files, nofollow directory creation, and capped reads in `bench_asset_gen`, `bench_devloop`, and `bench`.
