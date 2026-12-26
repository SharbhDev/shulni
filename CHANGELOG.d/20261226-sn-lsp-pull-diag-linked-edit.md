### Added

* Add LSP 3.17 pull diagnostics (`textDocument/diagnostic`) in `sn-lsp` with deterministic SHA-256 `resultId` and `unchanged` responses.
* Add `workspace/didChangeWatchedFiles` handling in `sn-lsp` to re-analyze affected open package documents on disk changes, bounded by `MAX_WATCHED_FILE_CHANGES = 256`.
* Add `textDocument/linkedEditingRange` support in `sn-lsp` for function-local bindings (excluding struct fields and qualified paths), capped at `MAX_LINKED_EDITING_RANGES = 256`.
* Add contract, position-encoding, and bounds tests covering pull diagnostics, watched files, and linked editing.
