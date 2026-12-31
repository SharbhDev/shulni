### Fixed

* `check` reports `IR_INT_NARROW` for reads from unannotated array, `if`, `match`, `Some`, `Ok`, `Err`, and enum variant values.
* The self-hosted `check` reports the same narrowing for `match` bindings of `Err` values and of `if` values with `None` arms.
* The self-hosted `check` accepts an `if` value whose `Some` arms mix a `U8` value and fitting literals.
