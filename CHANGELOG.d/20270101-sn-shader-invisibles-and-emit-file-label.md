### Fixed

* `sn-shader` aligns `verify.rs` and `scrub.rs` on the full canonical Shulni invisible-character set so Hangul fillers and format controls fail with `E_FX_BIDI`.
* `sn-shader` propagates the caller file label through `emit_naga.rs` backend emission diagnostics instead of hardcoding `<module>`.
