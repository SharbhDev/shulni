<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v04-oracle-decouple"
kind = "task"
title = "Decouple Rust consumers, shrink sn-verify, and emit studio WASM"
status = "in_progress"
priority = "p2"
epic = "e-v04-selfhost-lsp"
depends_on = ["t-v04-oracle-leaves", "t-v04-oracle-assets", "t-v03-wasm-backend"]

[ext]
milestone = "v0.4.0"
satisfies_gates = ["G1", "G10", "G15", "G16"]
```

# Decouple Rust consumers, shrink sn-verify, and emit studio WASM

Implement the 3-op `srx-sn worker --stdio` reusing `mcp.rs`/`transport.rs` bounds (`50 MiB` LRU, `5 s` timeout, max-`3` restarts), plus `inspect-wave --json` and `guide --json`. Decouple `sn-lsp`, `sn-reg` (local parser), and `sn-site` from Rust `srx-sn`. Shrink `crates/sn-verify` in place around pure `.sn` `tools/sn-verify` (zero `srx-sn` dep). Compile `compiler/srx-sn/src/studio_wasm.sn` via `Backend Tier 2` (`sn-emit-wasm` with DCE) to freestanding `target/island/sn_island.wasm` (`<= 204,800 B` gzip, 8 flat exports) and keep `sn-island-boot` without `srx-sn`.

* **Slice 1 (done):** Added `srx-sn guide --json` and `srx-sn inspect-wave --json`, updated `.srx/reference-facts.yaml`, and removed the `srx-sn` Cargo dependency from `crates/sn-site`.
* **Slice 2 (done):** Decoupled `crates/sn-reg` from `crates/srx-sn` using local manifest/lockfile/profile/K-INV-12/SHA-256 modules and `srx-sn pkg-check`/`pkg-lock` CLI calls (zero Cargo dependencies).
* **Slice 3 (done):** Added 3-op framed `srx-sn worker --stdio` (`overlay_update`, `check`, `lsp_query`, `50 MiB` LRU cache, `5 s` timeout, version cancellation, `K-INV-12` scrubbing) and `sn-lsp` `WorkerSupervisor` (max-`3` restarts, overlay replay, read-only degraded mode).
* **Slice 4 (done):** Added pure `.sn` package `stdlib/sn-bridge` (`5/5` stdlib packages proved under `sn-verify` strict `@no_trap`, Tier 1 C11+UBSan, and Tier 2 WASM) and Phase 1 `sn-xtask` guards (`SRX_BACKEND_SN_VERIFY`, `stdlib/sn-base/sn.toml` license fallback, `gates check-seed-guard`, and `compiler build`).
* **Slice 5 (done):** Added pure `.sn` package `tools/sn-verify` (`6` modules, `sn.lock`, tracked `abi/sn_verify.h`, `REUSE.toml` `"tools/**"` coverage) proved under Tier 1 C11+UBSan, Tier 2 WASM, strict `@no_trap`, and Rust parity.
* **Slice 6 (done):** Decoupled `sn-lsp` non-AST modules (`profile`, `sha256`, `scrub`, `guide_local`, `manifest_local`, `text_pos`), leaving `srx_sn` solely in `analysis.rs`, and wired `WorkerSupervisor` into `LspServer` (`--worker` / `SRX_LSP_WORKER=1`) with overlay sync, `hover`/`selectionRange` delegation, and `LSP_WORKER_DEGRADED` fallback tests.
* **Slice 7 (done):** Delegated `textDocument/typeDefinition`, `textDocument/implementation`, `callHierarchy` (`prepare`, `incomingCalls`, `outgoingCalls`), `textDocument/diagnostic`, and `workspace/diagnostic` to `WorkerSupervisor` in `LspServer` with degraded-mode tests.
* **Slice 8 (done):** Decoupled `crates/sn-verify` `cache.rs` and `main.rs` (and replaced `srx_sn::inspect::scrub_secret_text` across `cvc5.rs`, `falsify.rs`, `lib.rs`, and `smt2.rs`) via pure-`std` `crates/sn-verify/src/{sha256,scrub}.rs` modules.
* **Slice 9 (done):** Added canonical pure `.sn` package `compiler/srx-sn` (`guide.sn`, `stage0_entry.sn`, `studio_wasm.sn`, `main.sn`, `sn.lock`, tracked `abi/srx_sn_compiler.h`, `REUSE.toml` `"compiler/**"` coverage) proved under Tier 1 C11+UBSan, Tier 2 WASM (`<= 204,800 B`), strict `@no_trap` (`39/39`), and CLI/Rust parity tests.
* **Slice 10 (done):** Decoupled `sn-island-boot` from `srx-sn` via optional `studio-rust` feature (`--no-default-features` CI gate) and added shared IR DCE (`crates/srx-sn/src/dce.rs`, `--export-roots` on `pkg-emit-c11` and `pkg-emit-wasm`) verified by CLI C11/WASM pruning tests.
* **Slice 11 (done):** Wired `SRX_BACKEND_SN_VERIFY=sn` shadow-parity probe runner in `crates/sn-xtask/src/verify.rs` (building and executing `tools/sn-verify` strict ISO C11 self-check cached by `sn.lock`) and added global `SRX_SN_BACKEND=rust|sn` validation and `stderr` deprecation warnings in `srx-sn` and `sn-site`.
* **Slice 12 (done):** Extended `srx-sn worker --stdio` `lsp_query` with `definition`, `declaration`, `document_symbols`, and `formatting` (`10/10` worker query kinds), delegated all four in `LspServer` with degraded-mode tests, and wired `tools/sn-verify`, `compiler/srx-sn`, and `SRX_BACKEND_SN_VERIFY=sn` gates into `.github/workflows/ci.yml`.
* **Slice 13 (done):** Added `crates/srx-sn/src/worker_queries.rs` (`references`, `signature_help`, `completion`, `code_actions`, bringing `srx-sn worker --stdio` to `14/14` query kinds) and delegated all four in `LspServer` with live and degraded-mode tests.
* **Slice 14 (done):** Extracted pure-`std` helpers into `crates/sn-lsp/src/doc_text.rs` and added zero-`srx-sn` `crates/sn-lsp/src/analysis_worker.rs`. Gated `srx-sn` behind optional `in-process-oracle` (default on) so `--no-default-features` defaults to worker mode, and added CI checks. (Slice 13 worker response caps landed in `df55d7fd`.)
* **Slice 15 (done):** Extracted pure-`std` report types into `crates/sn-verify/src/types.rs` and gated `srx-sn` behind optional `in-process-oracle` (default on) in `sn-verify` (`--no-default-features` builds zero-`srx-sn` host runner failing closed with exit code `2`), and added CI checks.
* **Slice 16 (done):** Extended `srx-sn worker --stdio` with `document_highlight`, `folding_range`, `linked_editing`, `prepare_rename`, and `rename` (`19/19` query kinds) and delegated all five plus `willSaveWaitUntil` in `LspServer` with live and degraded-mode tests.
* **Slice 17 (done):** Added `crates/srx-sn/src/worker_queries_ext.rs` (`semantic_tokens`, `inlay_hints`, `code_lens`, `moniker`, `type_hierarchy`, bringing `srx-sn worker --stdio` to `24/24` query kinds) and delegated all eight LSP methods in `LspServer` with live, degraded, and `--no-default-features` tests.
* **Slice 18 (done):** Extended `srx-sn worker --stdio` with `organize_imports` and `document_links` (`26/26` query kinds) and delegated the remaining `sn-lsp` handlers (`workspace/symbol`, `workspaceSymbol/resolve`, `textDocument/onTypeFormatting`, `workspace/executeCommand`, `codeAction/resolve`, `completionItem/resolve`, `inlayHint/resolve`, `textDocument/documentLink`, `documentLink/resolve`, `codeLens/resolve`, and `workspace/willRenameFiles`) using pure-`std` helpers with live, degraded, and `--no-default-features` tests.
* **Slice 19 (done):** Added pure-`std` `crates/sn-xtask/src/studio_wasm.rs` (`cargo xtask compiler studio-wasm`) checking DCE-pruned `compiler/srx-sn` WASM exports (`memory` + 7 `studio_wasm__*` roots) and byte budget (`<= 204,800 B`), and wired it into `.github/workflows/ci.yml`.
* **Slice 20 (done):** Added `--strip-export-prefix` (and `emit-wasm --export-roots`) to `srx-sn` Tier 2 WASM emission, added the 8 flat `@no_trap` Studio ABI entrypoints to `compiler/srx-sn/src/studio_wasm.sn`, synced `sn.lock` and `abi/srx_sn_compiler.h`, and upgraded `cargo xtask compiler studio-wasm` to emit `sn_island.wasm` verifying exact 8 flat exports + `memory` within budget.
* **Slice 21 (done):** Gated in-process-oracle integration tests behind `required-features = ["in-process-oracle"]` in `crates/sn-lsp/Cargo.toml` and `crates/sn-verify/Cargo.toml`, and enforced `ADR-0009` `SRX_ERR_ORACLE_RETIRED` (exit code `4`) in zero-oracle `sn-lsp` and `sn-verify` builds.
* **Slice 22 (done):** Added unconditional `detect_live_solver` and `solve-smt2` to zero-oracle `sn-verify` (`--no-default-features`). Wired pure-Shulni `studio_wasm`, `sn-island-boot --no-default-features`, and `sn-site check --island-dir` into `.github/workflows/ci.yml`.
* **Slice 23 (done):** Decoupled permanent Rust leaf fuzz targets (`lsp_json`, `reg_bundle`) from `srx-sn` using `sn_lsp::LspProfile` and `sn_reg::sha256`, and aligned `.github/workflows/website.yml` with `--no-default-features`.
* **Slice 24 (done):** Added standalone pure-`.sn` `compiler/studio-wasm` (`--studio-v1`, 9 flat exports, ~55 KiB gzip) and `wasm_studio_v1` preset and hostile-input tests.
* **Slice 25 (done):** Added canonical pure-`.sn` `tools/sn-verify-worker` (`target/bootstrap/sn-verify-worker`) and routed `SRX_BACKEND_SN_VERIFY=sn` through zero-oracle `sn-verify --no-default-features --worker-bin`.
* **Slice 26 (done):** Switched `ci.yml` (`site-check`) and `website.yml` (`shulni.dev`) `sn-island` builds to pure-`.sn` `studio_wasm` and added pre-commit `sn.lock` drift checks in `crates/sn-xtask/src/hook.rs`.
