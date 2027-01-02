### Fixed

- Validate `sn-lsp.graphSummary` worker payloads against an explicit allowlist of keys, digest format, count bounds, and `wit_contract` syntax before forwarding to LSP clients.
- Scrub and bound `sn-lsp.graphSummary` error strings from both worker and in-process paths through `scrub_and_strip_terminal_escapes` so ANSI/C1 escapes and `K-INV-12` secrets do not leak.
- Derive a workspace-relative source path for `file://` documents before calling `index_source_to_graph` inside `sn-lsp.graphSummary`.
