### Fixed

* Report `IR_INT_NARROW` when an operator or an unannotated `let` reads an `if` or `match` value of a wider type, such as `(if c { w } else { w }) | 1`.
