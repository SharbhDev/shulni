### Fixed

* Add step-by-step `ensure_safe_dir_nofollow` and ancestor symlink checks on capped reads in `sn-xtask`.
* Harden `sn-xtask` `agents`, `bench`, and `g2` file I/O to use canonical symlink-safe directory, read, and atomic write helpers.
