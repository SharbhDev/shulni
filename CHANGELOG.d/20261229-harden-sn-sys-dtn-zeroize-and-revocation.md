### Fixed

* Harden `crates/sn-sys/src/dtn.rs` to wipe output buffers on all `dtn_xwing_seal_into` and `dtn_xwing_open_into` error paths, zeroize partial `sn_base45_decode_into` and `sn_optical_qr_decode_frame_into` output on mid-stream errors, and wipe the full `SnOpticalQrAssembler::storage` buffer on `reset()`.
* Harden `SnDtnBeaconFrame` and `SnDtnDiscoveryEpoch` with constant-time `is_all_zero` checks for beacon tags and `sn_dtn_unpad` tail padding, reject zeroed `k_disc` in `rotate_on_revocation`, and defer `revoked_peers` updates until after key derivation succeeds.
