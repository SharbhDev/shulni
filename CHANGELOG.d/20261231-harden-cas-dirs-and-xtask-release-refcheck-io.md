### Fixed

* Use step-by-step nofollow directory creation in `srx-sn` `cas` `write_sidecar` and `apply_batch_patch`.
* Replace remaining production `fs::copy` calls in `sn-xtask` `release` with capped regular-file reads and atomic nofollow writes.
* Use capped nofollow `Cargo.toml` reads and non-symlink manifest checks in `sn-xtask` `refcheck`.
