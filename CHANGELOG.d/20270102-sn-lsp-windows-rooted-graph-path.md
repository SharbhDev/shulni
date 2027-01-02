### Fixed

* `crates/sn-lsp` rejects leading-separator and rooted paths from the relative-path branch of `graph_summary_rel_path` so Windows treats `/tmp/...` and `\tmp\...` as rooted instead of emitting `tmp/...`.
