### Fixed

* The self-hosted `check` rejects a literal value that does not fit a `return`, an annotated `let`, or a call argument (#399). Constants, operands, fields, and array elements stay unchecked.
