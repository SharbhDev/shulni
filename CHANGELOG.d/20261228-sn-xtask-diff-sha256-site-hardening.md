### Security

* Harden `sn-xtask` `sn-diff` with `0o700` temp directories, unique `0o600` `O_NOFOLLOW` output files, checked timeouts, ANSI/BiDi/secret scrubbing, and strict CLI bounds.
* Harden `sn-xtask` `sha256` with Unix `(dev, ino)` open verification and reject duplicate `--check` flags in `site sync`.
