### Changed

* `sn-verify`: advance the Verify Lane V1 cache version to `sn-verify-v1.45` and Lane V2 to `sn-verify-v2.42`.

### Fixed

* `sn-verify`: limit unary negation trap checks in Lane V1 and Lane V2 to signed operands, matching `Backend Tier 1`.
* `sn-verify`: propagate definite traps and `QF_BV` trap guards through `if` statements, `if` expressions, exhaustive `match` expressions, and plain `requires`.
* `sn-verify`: check both `op_ty` and `target_ty` bounds for compound `+=`, `-=`, and `*=` in `falsify.rs`, and add matching differential soundness cases.
