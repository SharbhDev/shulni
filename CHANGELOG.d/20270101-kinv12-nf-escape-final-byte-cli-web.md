### Fixed

* `sn-xtask`, `sn-site`, `sn-arcade`, `sn-flagship`, and `sn-island` preserve the final byte of `nF` escapes during soft `K-INV-12` scans so `\x1b(` cannot swallow a split secret prefix.
