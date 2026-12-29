### Fixed

* Block CSI, ESC, and nF secret-prefix clipping in `sn-asset-gen` terminal escape stripping and `stderr` redaction.
* Reject symlinked root and parent directories in `sn-asset-gen`, and enforce `0o600` mode and pre-rename checks on atomic writes.
* Bound `sn-asset-gen` `src/gen` orphan traversal depth and entry count, reject symlinked `src` ancestors, and cap CLI arguments.
