### Fixed

* Block symlink inputs, skip nested symlinks and loops, and enforce walk depth, file count, and byte caps in `crates/srx-sn/src/repomap.rs`.
* Read source modules with non-symlink capped descriptors using `backend_common::unix_o_nofollow` and `unix_o_nonblock`.
* Scrub filenames, handles, names, dependency hashes, signatures, and `degraded_files` with `inspect::scrub_secret_text` in text and JSON repo-map output.
* Escape DEL, C1 control, BiDi override, and Unicode Tag characters in `repomap::json_escape`.

### Added

* Add unit tests covering symlink and loop immunity, `K-INV-12` filename and `degraded_files` scrubbing, and control/BiDi/Tag JSON escaping.
