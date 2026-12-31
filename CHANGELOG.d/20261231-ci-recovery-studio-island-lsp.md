### Fixed

* Gate host-only C11 emission (`HOST_TRAP_SHIM_C`, `.map.yaml` `schema_version: 2`, `TrapSink::Platform` helper strings, tag-collision checks, `#line` directives, and `contract_c_spans`) behind a new default `c11-host` feature in `crates/srx-sn/` (implied by `dwarf`), keeping `sn_island_sys.wasm` (`default-features = false`) below the `256,000 B` gzip budget.
* Replace dynamic `format!("file://{}", ...)` calls in `crates/sn-lsp/src/analysis.rs` and `crates/sn-lsp/tests/lsp_contract.rs` with `path_to_file_uri` to emit RFC 8089 local `file:///` URIs on Windows.
