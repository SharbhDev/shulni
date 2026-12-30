### Fixed

* `>>` on an `I64` value is arithmetic, as on `I8` to `I32`. Both backends filled the upper bits of a negative `I64` with zeros. `sn-verify` models the same shift.
