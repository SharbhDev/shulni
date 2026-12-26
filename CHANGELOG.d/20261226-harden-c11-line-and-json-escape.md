### Fixed

* Sanitize emitted C11 `#line` directive paths in `crates/srx-sn/src/c11.rs` to replace control, BiDi, line-separator, and Unicode Tag characters and escape backslashes and quotes.
* Upgrade `cas::format_diagnostic_jsonl` in `crates/srx-sn/src/cas.rs` to reuse `inspect::json_escape` and scrub `diag.file`.
* Unify `sn-xtask` JSON escaping (`sn_diff.rs`, `g2.rs`, `bench.rs`) onto one canonical `crate::json_escape` helper in `crates/sn-xtask/src/lib.rs` and replace raw `fs::write` in `bench.rs` with `write_atomic_nofollow`.
