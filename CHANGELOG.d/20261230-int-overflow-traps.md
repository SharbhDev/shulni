### Added

* Add `wrap_add`, `wrap_sub`, and `wrap_mul` builtins for explicit modular arithmetic at every integer width.

### Changed

* Integer `+`, `-`, `*`, and signed unary `-` now trap on overflow at the declared width on `Backend Tier 1` and `Backend Tier 2`.
* `@no_trap` functions now reject an integer `+`, `-`, `*`, or unary `-` that the range prover cannot show in range.
* Both backends emit plain arithmetic at sites that the range prover shows in range.
