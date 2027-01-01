### Fixed

* `sn-shader` validates `--out` paths against blank, untrimmed, flag-like, control/BiDi, mixed-separator, ADS, and Windows reserved segments.
* `sn-shader` rejects Windows reparse points and non-regular output targets, checks ancestor directories on all platforms, and creates atomic temp files with `O_NOFOLLOW` on Unix.
* `sn-shader` rejects empty `SRXSPK01` target payloads and unaligned or bad-magic SPIR-V payloads in `verify_shader_pack`.
