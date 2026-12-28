### Fixed

* Verify PNG `IHDR` headers, handle JPEG fill bytes and SOS/EOI boundaries, require attribute boundaries and finite bounds in SVG dimension parsing, and reject symlink ancestors before brand-asset pruning in `crates/sn-site/src/theme.rs`.
* Filter Mermaid lines with `crate::is_bidi_or_invisible` and cap subgraph count and nesting depth in `crates/sn-site/src/diagrams.rs`.
* Require whitespace attribute boundaries for `title=` in fenced code info strings in `crates/sn-site/src/highlight.rs`.
