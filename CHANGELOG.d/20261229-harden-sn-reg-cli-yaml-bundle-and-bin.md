### Fixed

* Export `sn_reg::has_control_or_invisible` and reuse it in `sn-reg` CLI validation to reject Variation Selectors (`U+FE00..=U+FE0F`, `U+E0100..=U+E01EF`).
* Reject symlinked parent directories in `SRX_SN_BIN` validation and remove raw path echoing from `safe_cli_path_arg` errors.
* Reject backslash characters in `index.yaml`, `sn.depot.yaml`, and `SN-BUNDLE-V1` header scalars.
* Enforce `MAX_INDEX_ENTRIES` in `RegistryStore::save_index` and require `entries:` and `packages:` headers when parsing.
* Bound `SN-BUNDLE-V1` header line scans and value lengths, reject case-insensitive `sn.toml` and `sn.lock` collisions in `pack_package`, reject whitespace-only dependency paths in `sn.toml`, and remove raw control echoing from bundle path and TOML string errors.
