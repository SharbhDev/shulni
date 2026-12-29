### Security

* Stop the build with `compile_error!` on unknown unix targets so `O_NOFOLLOW` and `O_NONBLOCK` guards never fall back to `0`.
* Add a unit test that asserts non-zero open flags on each supported target and an `xtask` lint that rejects a `0` fallback.
