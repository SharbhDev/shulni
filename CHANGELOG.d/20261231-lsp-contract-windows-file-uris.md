### Fixed

* Replaced raw `format!("file://{}", ...)` test URIs in `crates/sn-lsp/tests/lsp_contract.rs` with `sn_lsp::workspace::path_to_file_uri` and canonicalized test package roots for Windows CI compatibility.
