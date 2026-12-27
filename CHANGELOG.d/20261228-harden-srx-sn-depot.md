### Fixed

* Add macOS-safe symlink-ancestor and directory validation to `load_depot_index`, `compute_materialized_bundle_sha256`, and `read_regular_file_capped` in `crates/srx-sn/src/depot.rs`.
* Extend `sanitize_lane_b_diff` and path validators in `crates/srx-sn/src/depot.rs` to reject or strip control, C1, BiDi, line-separator, Unicode Tag, and DCS/PM/APC/SOS escape sequences.
* Fail closed on malformed `sha256_hex` manifest lines, duplicate `sn.depot.yaml` keys, and duplicate or incomplete `sn.lock` `[[module]]` records.
