### Fixed

* Rejected Windows reparse points (`FILE_ATTRIBUTE_REPARSE_POINT`) across all remaining `srx-sn` filesystem guards and post-open descriptor checks in `agent_kit`, `cas`, `depot`, `mcp`, `pkg`, `repomap`, `worker`, and `main`.
