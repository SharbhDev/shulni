### Fixed

* `check`: report `IR_INT_NARROW` when an operand of unknown range, such as `~3` or an `if`, sits beside a declared operand that the target type cannot hold.
