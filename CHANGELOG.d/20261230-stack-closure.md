### Fixed

* `srx-sn budget` computes the worst-case stack depth over the call graph. It reports `max_stack_path_bytes`, `max_stack_path`, `recursive_sccs`, and `stack_bounded` per file and per corpus.
* An unbounded (recursive) stack sets `within_rp2350_sram: false` and fails any explicit `--max-frame-bytes` or `--max-sram-bytes` limit.
* `MCU_REC` now uses `split_required` and gives a bounded-loop repair hint. `specs/memory.md` §5 documents the stack closure rule.
