### Added

* Add canonical `#![no_std]` `crates/sn-sys/src/wipe.rs` with `#[inline(never)]` `compiler_fence(Ordering::SeqCst)` helpers (`zeroize_bytes`, `zeroize_u16s`, `zeroize_u32s`, `zeroize_i32s`, `zeroize_u64s`).
* Add `Drop` zeroization on `Sha256`, `Sha512`, and `KeccakSponge` (covering `Sha3_256`, `Sha3_512`, `Shake128`, `Shake128Reader`, `Shake256`, and `Shake256Reader`) plus unit tests.

### Fixed

* Route `aead.rs`, `dtn.rs`, `entropy.rs`, `digest.rs`, `sha3.rs`, `mldsa65.rs`, `mlkem768.rs`, `vault.rs`, and `x25519.rs` zeroization through `crate::wipe::*` and wipe HMAC/HKDF/X-Wing scratch buffers.

### Changed

* Extend `g17_3_4_prestrip_archive_has_zero_slhdsa_sign_and_keeps_zeroize` to require all five `wipe::zeroize_*` symbols under `-C opt-level=2 -C lto=off`.
