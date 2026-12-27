### Security

- Reject non-object JSON-RPC frames with `-32600`, block percent-encoded NUL and BiDi URIs, and fail closed on malformed or inverted `didChange` ranges in `sn-lsp`.
- Escape C1 control, BiDi, and Unicode Tag characters in `sn-lsp` JSON serialization and enforce `MAX_WORKSPACE_MANIFESTS` in workspace discovery.
