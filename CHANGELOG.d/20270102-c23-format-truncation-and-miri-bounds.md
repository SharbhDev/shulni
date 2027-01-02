### Fixed

* `crates/sn-xtask` widens `S0WItem::detail` from 256 to 768 bytes in `compiler_native_worker_queries.rs` so GCC `-Werror=format-truncation` accepts formatted function signatures in `s0_w_parse_fn_sig` under strict ISO C11 and C23.
* `crates/srx-sn` bounds the `SAP` excess-node test in `agent_kit.rs` to 16 nodes under `cfg(miri)` via `sap_parse_object_with_max_nodes` while keeping the full `MAX_SAP_NODES` test on normal builds.
