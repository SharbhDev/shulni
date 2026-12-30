### Fixed

* Match `-----BEGIN ` and `-----END ` PEM markers ASCII-case-insensitively in `sn-reg` `check_no_secret_patterns`.
* Re-verify parent directory non-symlink invariants immediately before atomic rename in `sn-verify`, `sn-arcade`, `sn-island`, and `sn-bridge`.
* Cap raw CLI argument bytes and reject Windows reserved names, ADS colons, and trailing dots or spaces in `sn-arcade`, `sn-island`, and `sn-bridge`.
