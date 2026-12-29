### Fixed

* Harden `sn-xtask` `compiler_seed` staging with an exclusive `0o700` temporary directory guard instead of predictable `/tmp` paths.
* Route `sn-xtask` `compiler`, `compiler_ddc`, `compiler_seed`, `studio_wasm`, and `sn_diff` directory creation and file writes through shared nofollow helpers.
* Reject symlinked parent ancestors when `sn-diff` reads baseline, candidate, and subprocess output files.
