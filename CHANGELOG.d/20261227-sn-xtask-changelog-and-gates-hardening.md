### Security

- Prevent silent fragment loss during `sn-xtask` changelog folding, validate fragment dates and control characters, and add Unix `(dev, ino)` checks to `changelog` and `gates` readers.
- Reject absolute, traversal, and symlinked evidence paths, invalid `os`/`arch` receipt tokens, symlinked `bootstrap-*` directories, and signed or control-character `gates` CLI arguments in `sn-xtask`.
