### Fixed

* A `for` variable has the type of its bounds, and no longer wraps silently in a narrow operation (#403). With literal bounds it takes the type of the other operand, so `i + a` on a `U8` traps.
* The self-hosted compiler emits a signed `for` variable for signed bounds. A loop such as `for i in -3..2` no longer runs zero times.
* `sn-verify` models a `for` variable at the same type, so it no longer proves such a loop that traps.

### Changed

* `check` rejects a `for` range that does not fit its use, for example `for i in 0..1000 { r = i + a }` with a `U8` `a`.
