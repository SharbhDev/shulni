### Added

* Add `Handle<T>` types, `Handle::new`, `.index()`, `.generation()`, `.is_valid()`, and zero-init repeats to `wave4/selfhost`.
* Add `const Bool` declarations (`true` and `false`) and 2-deep nested `match` support to `wave4/selfhost` (`127/128` functions).
* Add samples `61` and `62` with Tier 1 C11+UBSan and Tier 2 WASM digest parity (`62` total samples).
* Add verbatim self-compilation and C11+UBSan execution harnesses for `lease.sn`, `reactor.sn`, `vault.sn`, and `srxd.sn` (`31` total files, `4/4` `sn-sys`, `7/7` `sharbh-core`).

### Changed

* Elide proven in-bounds constant, masked, and unsigned modulo array bounds checks in `crates/srx-sn/src/wasm.rs`.
* Reduce `stage2_core.wasm` to `247,873 B` (`14,271 B` headroom under `262,144 B`).
