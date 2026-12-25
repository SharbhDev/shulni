<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v04-selfhost"
kind = "task"
title = "Complete full Stage 2a==2b self-host, sn-lsp, and OQ-5"
status = "in_progress"
priority = "p2"
epic = "e-v04-selfhost-lsp"
depends_on = ["t-v03-sharbh-core"]

[ext]
milestone = "v0.4.0"
satisfies_gates = ["G8", "G11"]
```

# Complete full Stage 2a==2b self-host, sn-lsp, and OQ-5

Closes `SN-DEF-008` with 3-OS SHA-256 bootstrap parity, incremental `sn-lsp`, DWARF v5 maps, and `OQ-5` native emitter evaluation.

* **Completed:** `wave4/selfhost` scales static buffers (`SRC_CAP=4096`, `TOK_CAP=1024`, `OUT_CAP=16384`, `FN_CAP=32`, `STMT_CAP=256`, `EXPR_CAP=512`) inside the `256 KiB` SRAM and WASM budgets. Internal limits support 16-arg calls, 64-element array literals, 64-deep blocks/scopes, 64-slot local tables, 160-field struct checking, 128-function `reach_lo`/`reach_hi`, and 256/512-slot expression stacks. It compiles 52 samples with Tier 1 C11+UBSan and Tier 2 WASM digest parity. It deterministically self-compiles verbatim `lex.sn` (731 lines, bit-exact Stage 1 vs Stage 2 `lex_all` token parity), `math.sn`, `wave4/stage2/{cas,parser,emitter,checker}.sn`, and the full 4-module `lex.sn + parse.sn + check.sn + emit.sn` compiler with bit-exact Stage 1 vs Stage 2 `emit_c11_buf` digest parity under strict C11+UBSan. `sn-lsp` supports incremental sync (`change: 2`), content-hash caching, in-memory package overlays, and cross-file diagnostic invalidation.
* **Remaining:** Prove 3-OS `Stage 2a == Stage 2b` SHA-256 bootstrap parity (`G8`), verify self-compiled `wave4/selfhost` compiling itself (`Stage 2a -> Stage 2b` fixpoint), and finish `OQ-5` evaluation.
