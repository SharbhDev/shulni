### Fixed

* Omitted `O_NONBLOCK` and `flock` under `cfg(miri)` in `srx-sn` library file opens and CAS lock acquisition while preserving `O_NOFOLLOW | O_NONBLOCK` and exclusive locking on real Unix builds.
