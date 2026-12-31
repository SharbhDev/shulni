### Fixed

* `check` rejects a value of another array, struct, enum, `Option`, or `Result` type with `IR_TYPE_MISMATCH`, in `srx-sn` and in the self-hosted compiler. The backends dropped such a value or emitted C that did not compile.
* `srx-sn` no longer emits a dispatch function for an interface method without a `Self` receiver.
