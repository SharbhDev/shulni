### Fixed

* `Backend Tier 1` prefixes C11 temporaries with `srx_sn_t` and avoids colliding parameter, local, and state-machine variable names so user functions named `t0`, `v_x`, `v_x_0`, `frame`, `ret`, or `done` compile cleanly.
