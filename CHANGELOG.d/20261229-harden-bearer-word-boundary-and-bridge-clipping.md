### Fixed

* Require a word boundary before `Bearer` in `sn-bridge`, `srx-sn`, `sn-lsp`, and `sn-reg` so identifier suffixes cannot consume real `Bearer` headers.
* Use two-pass secret scrubbing and canary checks in `sn-bridge` to stop CSI and ESC prefixes from clipping `K-INV-12` secrets.
