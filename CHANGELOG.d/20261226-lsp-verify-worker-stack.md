### Fixed

* Run the `sn-lsp` and `sn-verify` binary entry points on a `64 MiB` worker thread (`MAIN_STACK_BYTES`), matching `crates/srx-sn/src/main.rs` and preventing debug-mode stack overflows on valid `.sn` ASTs up to `MAX_TREE_DEPTH` (`512`).
* Add binary regression tests in `crates/sn-lsp/tests/lsp_bounds.rs` and `crates/sn-verify/tests/verify_hardening.rs` covering `MAX_TREE_DEPTH - 2` acceptance and `MAX_TREE_DEPTH + 2` depth-limit rejection.
