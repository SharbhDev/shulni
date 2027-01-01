### Fixed

- Stop self-hosted `check` from hanging on `Option` `None` returns by guarding `EX_WRAP` child walks with `ex_argc >= 1` (`#416`).
- Support two-type-parameter generic functions and turbofish (`<T, U>`), const-generic function array parameters (`<T, const N: U32>`), and `Bool` `match` patterns in `wave4/selfhost` (`#416`).
- Keep generic struct type suffixes in `wave4/selfhost/src/emit.sn` aligned with single-parameter struct typedefs.
