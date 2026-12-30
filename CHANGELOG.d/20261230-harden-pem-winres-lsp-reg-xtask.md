### Fixed

* Match `-----BEGIN ` and `-----END ` PEM markers ASCII-case-insensitively in `sn-lsp` and `sn-reg` `K-INV-12` scrubbers.
* Reject `CONIN$`, `CONOUT$`, `COM0`, `LPT0`, and trailing-space stems before dots in `sn-lsp`, `sn-reg`, and `sn-xtask` path validators.
* Re-verify parent directory non-symlink ancestors immediately before atomic rename in `sn-xtask` `write_atomic_nofollow`.
