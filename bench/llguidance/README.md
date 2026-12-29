# llguidance Mask Latency Benchmark (`G15`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

This crate measures the per-token `llguidance` mask latency for the live `srx-sn grammar-ebnf` Lark grammar. It supplies the `llguidance p95 <= 50 ms` clause of gate `G15`.

## Boundary

* The root workspace excludes this crate. The compiler crates and `crates/sn-xtask` keep zero external dependencies.
* The crate pins `llguidance` and `toktrie_hf_tokenizers` at `=1.11.0` (`MIT`, spec `OQ-4`). The `tokenizers` crate builds with `fancy-regex`, so the build needs no C library.
* The runner downloads the `Qwen/Qwen2.5-Coder-7B-Instruct` `tokenizer.json` (`Apache-2.0`) at a pinned revision. It verifies the SHA-256 and stores the file in the ignored `.srx/llg-cache/` directory. The repository never commits the file.

## Run

```sh
cargo xtask bench llg
```

* Add `--synthetic` to use the single-byte tokenizer from `llguidance` when the host has no network access.
* Add `--corpus <dir>` one or more times to replace the default corpus (`stdlib`, `learn`, `wave1`, `wave3`, `wave4`, `probes`).
* The runner samples the 1-minute load average before and after the run. A host is quiet when the load is at most half the logical core count.
* On a quiet host, the runner writes `bench/llguidance/RESULTS.md`. On a loaded host, it writes `target/llg/RESULTS.loaded.md`, marks the run `INVALID`, and exits with an error. Add `--allow-loaded` to write the invalid receipt to `RESULTS.md` anyway.

## Method

1. Export the grammar with `srx-sn grammar-ebnf` and load it with `TopLevelGrammar::from_lark`.
2. Tokenize each corpus `.sn` file with the pinned tokenizer.
3. Replay the tokens through one `Matcher` for each file and time every `compute_mask()` call.
4. Stop a file at the first token that the Wave 0 grammar subset rejects. Do not count samples from that file.
5. Report nearest-rank `p50`, `p95`, and `p99` over all accepted samples after warmup.
