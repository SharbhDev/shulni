### Added

* Add signed scalar types `I8`, `I16`, `I32`, and `I64` to `wave4/selfhost` (`lex.sn`, `emit.sn`).
* Add unary negation (`-x`) emitting `(-(int64_t)(...))` in `wave4/selfhost` (`parse.sn`, `emit.sn`).
* Add sample `57` (`signed_eval`) with Tier 1 C11+UBSan and Tier 2 WASM digest parity.

### Fixed

* Raise the `EX_WRAP` stack guard in `emit.sn` from `384` to `512`.
