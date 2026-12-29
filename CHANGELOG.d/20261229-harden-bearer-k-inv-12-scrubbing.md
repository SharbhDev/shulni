### Fixed

* Detect and redact ASCII case-insensitive `Bearer` headers with one or more spaces or tabs in `O(N)` time across `srx-sn/src/c11.rs`, `sn-reg/src/scrub.rs`, `sn-lsp/src/scrub.rs`, and `sn-verify/src/scrub.rs`.
* Reject multi-space, tab, and case-insensitive `Bearer` tokens in `scrub_source_map_for_diagnostics`, `sn_reg::scrub::check_no_secret_patterns`, and `srx-sn/src/agent_kit.rs`.
* Match multi-space, tab, and case-insensitive `Bearer` prefixes in `sn-xtask/src/lib.rs::scrub_terminal_text`.
