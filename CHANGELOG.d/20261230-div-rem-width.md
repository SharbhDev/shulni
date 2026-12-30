### Fixed

- `/`, `%`, `/=`, and `%=` work at their operation width on both backends and trap on `MIN / -1` and `MIN % -1`; `check` rejects `/=` and `%=` operands that `/` and `%` reject.
