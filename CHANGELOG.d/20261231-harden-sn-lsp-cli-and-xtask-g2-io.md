### Fixed

* Enforce raw CLI argument byte limits before UTF-8 conversion and reject unsafe `--depot` paths in `sn-lsp`.
* Use shared nofollow directory creation, atomic writes, and non-symlink manifest checks in `sn-xtask` `g2` compiler harnesses.
