### Fixed

* The self-hosted `check` now rejects an integer value that does not fit its type, with `ERR_INT_RANGE`.
* The self-hosted `check` now rejects implicit integer narrowing and sign changes, with `ERR_INT_NARROW` (53).
