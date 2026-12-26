### Added

* Add `textDocument/typeDefinition` support in `sn-lsp` for structs, enums, interfaces, typed/inferred bindings, field accesses, and callable return types across workspace files.
* Add LSP 3.17 `callHierarchy` (`textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`) in `sn-lsp` with cross-file alias resolution, attribute/effect details, strict safe-workspace URI lookup, bounded traversal depth, and result caps.
* Add contract, position-encoding (`utf-8`/`utf-16` with `utf-32` fallback), and bounds tests covering `typeDefinition` and `callHierarchy`.
