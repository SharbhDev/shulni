### Fixed

* The self-hosted `check` rejects a `Bool` value that flows into an integer type, and a `Bool` operand of arithmetic, a shift, or a `for` range.
* The self-hosted `check` rejects a turbofish call that narrows an argument or the result.
