### Changed

* `sn-verify`: advance the Verify Lane V1 cache version to `sn-verify-v1.43` and Lane V2 to `sn-verify-v2.40`.

### Fixed

* `sn-verify`: give `if` and `match` values, bit operations, `/`, `%`, `/=`, and `%=` the types and traps of `Backend Tier 1`. This removes false proofs in Lane V1 and Lane V2.
