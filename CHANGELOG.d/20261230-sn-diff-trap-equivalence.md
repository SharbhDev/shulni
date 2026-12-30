### Changed

* `cargo xtask sn-diff` treats two traps on the same input as equal behaviour, whatever their fault kinds are. A trap on one side only is still `refuted`, and the counterexample names that side (`trap=old` or `trap=new`). Before, any baseline trap gave `refuted`, so `x + x` and `x * 2` on a `U8` differed.
