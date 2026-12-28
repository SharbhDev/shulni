### Fixed

* Unify IR DCE fixed-point expansion across functions, externs, constants, structs, and enums, enforce root count and length bounds with `is_bidi_or_invisible` and whitespace rejection, fail closed on empty root entries, and sanitize diagnostic names in `crates/srx-sn/src/dce.rs`.
* Fail closed on non-UTF-8 `SRX_SN_BACKEND` values, replace repeated `trim_start_matches` CLI flag stripping with `strip_prefix`, bound `--export-roots` accumulation, and scrub package-check error messages in `crates/srx-sn/src/main.rs`.
* Reject control, BiDi, and invisible characters upfront in `shulni_frontier_decode` and use checked `i64::try_from` conversion in `shulni_frontier_encode` in `crates/srx-sn/src/mcp.rs`.
