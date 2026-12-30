### Fixed

* `&`, `|`, `^`, `<<`, `>>`, and `~` results have the checked integer width in both backends, so later arithmetic traps and `~` is width-correct.
