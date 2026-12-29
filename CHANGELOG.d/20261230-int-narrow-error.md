### Added

* Add `as_<t>_wrap`, `try_<t>`, `as_f32`, and `as_f64` builtins for explicit integer conversion.
* Add the `IR_INT_TO_FLOAT` error for an inexact implicit integer-to-float conversion.

### Changed

* A lossy implicit integer conversion (narrowing or sign change) now fails with the `IR_INT_NARROW` error.
