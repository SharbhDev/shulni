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

* **Completed:** `wave4/selfhost` scales static buffers (`SRC_CAP=4096`, `TOK_CAP=1024`, `OUT_CAP=16384`, `FN_CAP=32`, `STMT_CAP=256`, `EXPR_CAP=512`) inside the `256 KiB` SRAM and WASM budgets (`stage2_core.wasm = 260,709 B`). Internal limits support 16-arg calls, 64-element array literals, 64-deep blocks/scopes, 64-slot local tables, 160-field struct checking, 128-function `reach_lo`/`reach_hi`, and 256/512-slot expression stacks. It supports `I8`, `I16`, `I32`, `I64`, unary negation (`-x`), `Handle<T>` (`Handle::new`, `.index()`, `.generation()`, `.is_valid()`, and zero-init repeats), `const Bool`, 2-deep nested `match`, struct-payload `match` inference, multi-segment `use` and qualified calls (`a::b::fn(...)`), block-bodied `let-if`, field borrows, proof-guided `@no_trap` divisors and shifts with `const` operands, compound field-index assignments, and C11 keyword escaping. `wasm.rs` elides bounds checks for proven in-bounds constant, masked, and unsigned modulo array indices. It compiles 64 samples with Tier 1 C11+UBSan and Tier 2 WASM digest parity (`127/128` functions). It deterministically self-compiles 34 verbatim production files (`lex.sn`, 5/5 `wave4/stage2/*.sn`, 4/6 `sn-base/{math,slice,crypto,lease}.sn`, full 5/5 `sn-sys/*.sn`, full 8/8 `sharbh-core/*.sn`, and full 11/11 `prangri-core/*.sn`) and runs all 3 full-crate parity suites (`sn_prangri_core_parity_suite`, `sn_sharbh_core_parity_suite`, `sn_sn_sys_parity_suite`) under strict C11+UBSan. It proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 bootstrap fixed point (`stage2b.c == stage2c.c`) across all 4 compiler modules (`lex.sn + parse.sn + check.sn + emit.sn`), with bit-exact Stage 1 vs Stage 2 `emit_c11_buf` digest parity and Stage 2b-emitted C11 execution under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS (`Linux`, `macOS`, `Windows`) `Stage 2a == Stage 2b == Stage 2c` SHA-256 receipt parity via `bootstrap-3os-parity` and `cargo xtask gates check-bootstrap-receipts`. `sn-lsp` supports incremental sync (`change: 2`), content-hash caching, in-memory package overlays, cross-file diagnostic invalidation, `textDocument/diagnostic` (pull diagnostics with `previousResultId`), `workspace/didChangeWatchedFiles`, `textDocument/typeDefinition`, `textDocument/implementation`, `textDocument/selectionRange`, `textDocument/linkedEditingRange`, `textDocument/documentLink`, `textDocument/codeLens`, and `callHierarchy` (`prepare`, `incomingCalls`, `outgoingCalls`).
* **Remaining:** Complete full-language `srx-sn` rewrite in `.sn` (`G8`) and finish `OQ-5` evaluation.
