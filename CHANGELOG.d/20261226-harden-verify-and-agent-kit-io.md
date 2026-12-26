### Fixed

* Harden `sn-verify` cache reads/writes (`crates/sn-verify/src/cache.rs`), `.smt2` report writes (`crates/sn-verify/src/smt2.rs`), and CLI `.sn` reads (`crates/sn-verify/src/main.rs`) with `O_NOFOLLOW | O_NONBLOCK`, post-open regular-file and Unix `(dev, ino)` identity checks, `mode(0o600)`, `sync_all()`, and `AtomicU64` temp counters.
* Add canonical per-crate `unix_o_nofollow` and `unix_o_nonblock` helpers to `crates/sn-verify/src/lib.rs` and `crates/sn-verify/src/main.rs`.
* Harden `StepJournal` append and load paths in `crates/srx-sn/src/agent_kit.rs` with symlink directory/file rejection, `O_NOFOLLOW | O_NONBLOCK`, `mode(0o600)`, `sync_all()`, and a `16 MiB` byte cap.
