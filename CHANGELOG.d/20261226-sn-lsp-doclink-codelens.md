### Added

* Add `textDocument/documentLink` support in `sn-lsp` resolving `use` import paths to workspace, depot, and overlay files with a `256`-link cap.
* Add `textDocument/codeLens` support in `sn-lsp` displaying caller counts (`sn-lsp.showReferences`) and implementation counts (`sn-lsp.showImplementations`) with a single workspace parse pass and a `256`-lens cap.
* Add contract, position-encoding, and bounds tests covering `documentLink` and `codeLens`.
