### Changed

* `sn-verify`: advance the Verify Lane V1 cache version to `sn-verify-v1.44` and Lane V2 to `sn-verify-v2.41`.

### Fixed

* `sn-verify`: model trap-on-overflow semantics for `+`, `-`, `*`, `+=`, `-=`, `*=`, and signed unary `-` in Lane V1 and Lane V2 while keeping `wrap_*` and `as_<t>_wrap` modular.
* `sn-verify`: block vacuous `proved` verdicts on reachable always-trapping paths and preserve exact linear relations on returning paths.
