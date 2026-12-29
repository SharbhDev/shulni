### Added

* Add `cargo xtask bench llg` and the excluded `bench/llguidance` crate to measure per-token `llguidance` mask latency for the `srx-sn grammar-ebnf` grammar.
* Record host load in the `G15` receipt and refuse to publish latency numbers from a loaded host.
* Add thread and process race tests that prove concurrent `cas-patch` calls on one `@fn:k` fail closed in every round.
