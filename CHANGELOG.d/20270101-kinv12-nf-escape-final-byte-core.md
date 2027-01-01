### Fixed

* `sn-lsp`, `sn-verify`, `sn-reg`, `srx-sn`, and `sn-asset-gen` preserve the final byte of `nF` escapes during soft `K-INV-12` scans so `\x1b(` cannot swallow a split secret prefix.
* `sn-asset-gen` stops consuming space intermediates during soft CSI and `nF` scans so `\u{009B}31 ` and `\x1b ` cannot swallow split secrets, `@crypto_leaf`, or `Secret<T>` tokens.
