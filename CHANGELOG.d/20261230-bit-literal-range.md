### Changed

* **Breaking:** a literal operand of `&`, `|`, `^`, `&=`, `|=`, or `^=` must fit the type of the other operand, or `check` fails with `IR_INT_RANGE`. `x | 256` on a `U8` was cut to 8 bits, and `x & 255` on an `I8` computed in 64 bits. `~5` is still `250` as a `U8`.
