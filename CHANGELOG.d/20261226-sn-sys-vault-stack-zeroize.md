### Fixed

* Wipe original stack `shared_bytes` and `key_bytes` buffers directly in `derive_aead_key_from_shared`, `seal`, `seal_envelope`, and `seal_envelope_v2` in `crates/sn-sys/src/vault.rs`.
* Borrow vault slots directly without stack copies in `sign_ed25519`, `export_compsig_vk`, and `export_xwing_pk`.
* Zeroize scratch buffers on entropy, prehash, and unwrap error paths via `fill_conditioned_or_zeroize` and `unwrap_seed` error handling.

### Added

* Add unit test `vault_seal_envelope_derive_and_error_paths_preserve_slot_hygiene` in `crates/sn-sys/src/vault.rs`.
