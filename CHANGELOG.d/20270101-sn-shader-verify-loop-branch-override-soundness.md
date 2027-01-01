### Fixed

* `sn-shader` clears `const_locals` between `if`/`else` branches and `switch` cases so a constant counter write in one arm cannot validate an unbounded loop in a sibling arm.
* `sn-shader` charges pre-guard loop `Emit` statements at `trip + 1` iterations for both weighted ops and texture samples.
* `sn-shader` rejects pipeline-overridable `override` declarations and expressions with `E_FX_RESOURCE`.
