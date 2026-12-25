### Fixed

* Reject header control characters, duplicate paths, invalid `mcu_ready` values, and missing or duplicate header keys in `crates/sn-reg/src/bundle.rs`.
* Verify all indexed metadata fields against bundle headers in `RegistryStore::fetch`, `RegistryStore::audit_all`, and `ResolveCtx::visit`.
* Reject missing, duplicate, or invalid scalar fields and duplicate release entries in `parse_index_yaml` and `parse_depot_yaml`.
* Fail closed on dependency version or directory conflicts during `resolve_closure` and on tampered `mcu_ready` or invalid digests in `verify_depot_with_strict_caps`.
* Reject trailing arguments on `--version` and `--help`, duplicate flags, empty or missing flag values, and extra positionals in `sn-reg`.

### Added

* Add unit tests covering bundle header validation, index-to-bundle substitution rejection, strict depot YAML parsing, and `sn-reg` CLI parsing.
