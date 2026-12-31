### Changed

* `check` now rejects a narrowed value from an unannotated `let` of literals. Annotate the `let` or convert the value (#396).

### Fixed

* `srx-sn` now computes a literal-only `if` or `match` operand in the type of the other operand (#397).
* `check` now rejects a `Handle<T>` accessor result that flows into a narrower type (#398).
