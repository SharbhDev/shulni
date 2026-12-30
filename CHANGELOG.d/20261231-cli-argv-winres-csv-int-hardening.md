### Fixed

* `sn-asset-gen`: enforce `MAX_CLI_ARG_BYTES` on raw `OsString` CLI arguments before UTF-8 conversion and reject Windows reserved device names and trailing dots or spaces on CLI path components.
* `sn-asset-gen`: reject extra arguments alongside `--help`/`-h` and reject leading zeros and `-0` in CSV integer cells and `[U8; K]` column lengths.
