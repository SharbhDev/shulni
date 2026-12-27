### Fixed

* Replace `StepJournal` substring parsing and local `json_escape` in `crates/srx-sn/src/agent_kit.rs` with `inspect::json_escape` and a strict single-line JSON object parser supporting `\uXXXX` and UTF-16 surrogate pairs.
* Fix `SapParser::parse_quoted` in `crates/srx-sn/src/agent_kit.rs` to preserve multi-byte UTF-8 text and decode `\b`, `\f`, `\/`, and `\uXXXX` escapes without Latin-1 corruption.
* Enforce `MAX_SAP_INPUT_BYTES` (1 MiB) and `MAX_SAP_NODES` (`65_536`) limits in `sap_parse_object` and `SapParser`.
* Harden `StepJournal` append and load paths to reject symlink or non-directory ancestors while allowing macOS `/var`, `/tmp`, and `/etc` root symlinks.
