### Fixed

* Forget the facts about a `&mut T` parameter in `sn-verify` after a call that gets the parameter as an argument. The old analyzer kept the facts from before the call, so `sn-verify` reported `proved` for an index that the callee made out of range.
