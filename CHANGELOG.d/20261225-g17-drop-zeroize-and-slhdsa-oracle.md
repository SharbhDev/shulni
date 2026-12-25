### Added

* Add `McuStaticVault::zeroize_all`, `Drop` zeroization on `McuStaticVault` and `ConditionedEntropy`, and unit tests confirming zero residual bytes.
* Add live OpenSSL `SLH-DSA-SHAKE-192s` (`FIPS 205`) cross-oracle verification in `crates/sn-sys/tests/pqc_g17_1_roundtrips.rs`.
* Add `crates/sn-sys/tests/pqc_g17_3_4_archive.rs` checking the `24 KiB` `McuStaticVault` SRAM budget, TRNG fault fail-closed recovery, drop/unwind zeroization, and non-LTO pre-strip object symbols.

### Fixed

* Harden `zeroize_bytes` in `crates/sn-sys/src/vault.rs` and `crates/sn-sys/src/entropy.rs` with `#[inline(never)]` and `compiler_fence(Ordering::SeqCst)`.
