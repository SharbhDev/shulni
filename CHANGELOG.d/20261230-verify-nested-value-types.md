### Changed

* `sn-verify`: advance the Verify Lane V1 cache version to `sn-verify-v1.42` and Lane V2 to `sn-verify-v2.39`.

### Fixed

* `sn-verify`: give a nested `match` value, an array literal item, and a bit operation in an `if` or `match` arm value the type that `Backend Tier 1` declares. This removes false proofs in Lane V1 and Lane V2.
