### Fixed

* `sn-lsp` and `srx-sn`: reject leading-zero `Content-Length` headers in `sn-lsp` and MCP transport, and reject control or invisible characters in non-`Content-Length` MCP headers.
* `sn-reg`: re-verify parent directory non-symlink invariants right before atomic rename in `write_atomic_nofollow`.
