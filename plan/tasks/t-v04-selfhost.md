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

* **Completed:** `wave4/selfhost` stays inside the `256 KiB` SRAM and WASM budgets (`stage2_core.wasm = 246,278 B`, `15,866 B` headroom, `522,835 B` combined source). Internal limits support 24-arg calls, 64-element array literals, 64-deep blocks/scopes, 64-slot local tables, 224-field struct checks, `256`-function reachability (`143/256` functions), and `768`-slot `put_expr` stacks. It supports generic monomorphization, unqualified enum `match`, `ensures` contracts, and `Secret<T>` (`SN-INV-01`). It supports `ct_eq(a, b)` (`srx_sn_ct_eq`), complete `SN-INV-01` secret checks, and float safety rejections (`ERR_FLOAT_OP = 48`, `ERR_FLOAT_COND = 49`). It enforces contract validation (`ERR_CONTRACT_INVALID = 50`), trap-mode `requires` lowering (`abort()`), and secret mutation checks. It supports tagged `enum` payloads, variant constructors, destructure `match` arms, and `Secret<T>` payload rejection (`ERR_SECRET_LEAK`). It supports closed static `interface`, `impl Interface for Type`, concrete and closed-interface method calls, zero-vtable C11 dispatchers, and `ERR_IFACE_MISMATCH`. It supports bounded generic functions (`<T: Interface>`), monomorphized generic method dispatch, nested generic calls, concrete-struct inference, and `SN-MEM-02` borrow-across-Yield rejection (`ERR_YIELD_BORROW = 44`). It enforces `SN-MEM-01` non-storable borrows (`ERR_BORROW_STORED = 45`), `SN-IR-03` lock-across-Yield checks (`ERR_LOCK_ACROSS_YIELD = 46`, `unlock`/`drop_guard`), and `SN-MEM-04` secret containers (`ERR_SECRET_CONTAINER = 47`). `emit.sn` compacts literal runs with `put_bytes_u64` and lowers `Yield` functions to `Frame_<mod><fn>_t` multi-block `switch (sn_frame.state)` state machines (`while (sn_done == 0u)`). It supports `Str`/`Bytes` slices (`srx_slice_t`, string literals, `.len`) and `F32`/`F64` scalar types (`float`/`double`). It supports `I8`–`I64`, unary `-`, `Handle<T>`, `const Bool`, nested `match`, struct-payload inference, multi-segment qualified calls, block `let-if`, field borrows, and proof-guided `@no_trap`. `wasm.rs` pools scratch locals, emits native `i32` bounds checks and compound assigns, elides fresh composite `let` copies, and interns `8 B` rodata. It compiles `108` samples with Tier 1 C11+UBSan and Tier 2 WASM digest parity. It supports concrete generic struct parameters, wrapped `Ok`/`Some` match struct payloads, signed `const` declarations, and signed `I64` `let`/comparison emission. It deterministically self-compiles all `60/60` repository `.sn` files: `5/5` stdlib crates (`prangri-core` 11/11, `sharbh-core` 8/8, `sn-sys` 5/5, `sn-base` 7/7, `sn-bridge` 4/4), `tools/sn-verify` 6/6, `compiler/srx-sn` 4/4, `tools/sn-cli` 1/1, `5/5` `wave4/stage2/*.sn`, and `5/5` wave1/wave3/probe files. It proves the single-host `Stage 1 -> Stage 2a -> Stage 2b == Stage 2c` SHA-256 bootstrap fixed point across all `4/4` compiler modules under strict C11+UBSan. `.github/workflows/ci.yml` enforces 3-OS (`Linux`, `macOS`, `Windows`) bootstrap receipt parity via `bootstrap-3os-parity` and `cargo xtask gates check-bootstrap-receipts`. `sn-lsp` supports incremental sync (`change: 2`), content-hash caching, package overlays, pull diagnostics, `didChangeWatchedFiles`, `typeDefinition`, `implementation`, `selectionRange`, `linkedEditingRange`, `documentLink`, `codeLens`, and `callHierarchy`. `OQ-5` Phase 0 governing `linux-aarch64` receipt (`ubuntu-24.04-arm`, run `52560227805`) passed Checkpoint 0 (`go`, `headroom_ratio = 0.9497`, `link_ratio = 0.0490`, `T_emit_c11 = 69.358 ms`, `T_cc_o0 = 518.900 ms`, `T_link_t1 = 30.286 ms`, `T_exec_first = 0.773 ms`) and is recorded in `adr/0012-oq5-backend-tier3.md` and `design/rfc-oq5-backend-tier3-bench.md`.
* **Remaining:** Complete full-language `srx-sn` rewrite in `.sn` (`G8`) before starting post-`v0.4.0` `OQ-5` Phase 1 `Linux aarch64` `ELF64` codegen.
