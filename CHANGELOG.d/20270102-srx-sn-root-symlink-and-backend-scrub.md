### Fixed

- Verify macOS `/tmp`, `/var`, and `/etc` symlink targets via `read_link` in `srx-sn::backend_common::is_system_root_symlink` and `srx-sn::main`, and remove duplicate copies from `agent_kit.rs`, `depot.rs`, and `mcp.rs`.
- Scrub and bound error reflections in `unquote_yaml_scalar` and `validate_artifact_stem` through `scrub_and_strip_terminal_escapes` (`K-INV-12`), and reject dash-prefixed, dot/space-ending, and Windows reserved artifact stems.
