### Fixed

* Escape `DEL`, `C1`, BiDi, and Unicode Tag characters in `manifest::json_escape` and require unsigned ASCII digits for `SOURCE_DATE_EPOCH` in `crates/sn-site/src/manifest.rs`.
* Route drill YAML reads through `crate::read_regular_capped` for symlink-ancestor protection and enforce strict booleans, duplicate-key rejection, and round/choice caps in `crates/sn-site/src/drills.rs`.
* Enforce strict host, IPv6 bracket, and port validation for HTTP(S) showcase URLs in `crates/sn-site/src/showcase.rs`.
