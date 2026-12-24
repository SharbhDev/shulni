### Fixed

* Check each `ensures` clause at the `Err` exit of the `?` operator in `sn-verify` V1 and in the V2 SMT export. The C11 backend checks `ensures` at this exit, but `sn-verify` did not, so it reported `proved` for a postcondition that fails on the error path.
