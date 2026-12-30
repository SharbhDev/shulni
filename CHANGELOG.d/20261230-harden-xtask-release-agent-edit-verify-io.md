### Fixed

* Route `sn-xtask` `release` directory creation, staging cleanup, and atomic writes through shared nofollow helpers with ancestor checks.
* Enforce parent-ancestor symlink checks in `sn-xtask` `release` `create_private_temp_dir`, `copy_exec`, and `ensure_regular_safe`.
* Deduplicate `sn-xtask` `agent_edit` and `verify` symlink-ancestor, directory-creation, and atomic-write helpers onto `crates/sn-xtask/src/lib.rs`.
