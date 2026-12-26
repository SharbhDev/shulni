### Added

* Add `textDocument/implementation` support in `sn-lsp` across workspace, depot, and overlay files for interfaces, interface methods, `impl` methods, structs, and enums with a `256`-result cap.
* Add `textDocument/selectionRange` support in `sn-lsp` building strictly nested chains across identifiers, delimiters, strings, lines, AST items, and full documents with negotiated `utf-8`/`utf-16` column units and a `256`-position cap.
* Add contract, position-encoding, and bounds tests for `implementation` and `selectionRange`.
