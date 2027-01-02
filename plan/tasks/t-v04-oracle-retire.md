<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v04-oracle-retire"
kind = "task"
title = "Commit stage0_min.c, pass multi-CC DDC soak, and retire Rust oracles"
status = "todo"
priority = "p2"
epic = "e-v04-selfhost-lsp"
depends_on = ["t-v04-selfhost", "t-v04-oracle-decouple"]

[ext]
milestone = "v0.4.0"
satisfies_gates = ["G8", "G9", "G16", "G17"]
```

# Commit stage0_min.c, pass multi-CC DDC soak, and retire Rust oracles

Commit pruned `bootstrap/stage0/stage0_min.c` (`~8–12k` LOC ISO C from `compiler/srx-sn/src/stage0_entry.sn`) in a separate seed-only PR with CI dual-edit prohibition. Verify multi-CC DDC (per `.srx/c11-toolchains.yaml` and planned `ADR-0010`) over deterministic emitted source (`Stage 2b_src == Stage 2c_src`), standalone zero-`cargo` `cc` offline bootstrap, `G1 <= 100 ms`, `fuzz/c23/` harnesses, and 30-day / 50-commit shadow parity soak with `stderr` deprecation warnings. Tag signed `v0.4.0-rust-oracle-eol`, retire `crates/srx-sn`, `crates/sn-base`, `crates/sn-island-sys`, and `crates/sn-island/src/lib.rs`, update `REUSE.toml` and `docs.rs`, and enforce `exit 4` (`SRX_ERR_ORACLE_RETIRED`).

* **Prep slice (done):** Added 6 strict ISO C11/C23 libFuzzer and UBSan smoke harnesses under `fuzz/c11/` (`lexer`, `parser`, `ir_check`, `cas_patch`, `c11_emit`, `wasm_emit`) verified by `gates_conformance::fuzz_c11_six_compiler_harnesses_compile_and_smoke_under_ubsan`.
* **Prep slice 2 (done):** Added `cargo xtask compiler ddc` verifying dual-CC DCE-pruned `stage0_entry` compilation and `Stage 2a -> 2b == 2c` SHA-256 DDC over `wave4/stage2/lexer.sn`. Wired Linux `GCC` vs `Clang` `--require-distinct` DDC and PR `gates check-seed-guard` into `.github/workflows/ci.yml`.
* **Prep slice 3 (done):** Added `crates/sn-xtask/src/compiler_ddc.rs` extending `cargo xtask compiler ddc` with full 5-module `wave4/selfhost` (`stage2_core`) dual-CC compilation, 108-sample parity suite execution, and SHA-256 DDC over `stdlib/sn-base/src/math.sn`.
* **Prep slice 4 (done):** Upgraded `selfhost_stage2.rs` bootstrap receipts to `schema_version=2` (`compiler=<tok>`), wired Linux GCC receipt upload (`GCC` + `Clang` + `MSVC`) and ISO C23 `gcc-14` vs `clang` DDC into `.github/workflows/ci.yml`, and hardened `compiler_ddc.rs` and `studio_wasm.rs` with capped non-symlink I/O.
* **Prep slice 5 (done):** Routed `compiler build` through `CcToolchain` with `--c-std <c11|c23>` and an offline mock-seed test. Made `docs.rs` sovereignty guards retirement-ready for `stdlib/sn-base`, `tools/`, and `compiler/`. Added `cargo xtask gates check-oracle-soak` to `.github/workflows/ci.yml`.
* **Prep slice 6 (done):** Added `SRX_SN_C_STD=c11|c23` support to `tests/compiler`, wired strict ISO C23+UBSan fuzz smoke checks into `c23-check`, added unconditional `crates/sn-verify/tests/zero_oracle_cli.rs` (`exit 4` `SRX_ERR_ORACLE_RETIRED`), and widened CI zero-oracle gates for `sn-lsp` and `sn-verify` to `--no-default-features --all-targets`.
* **Prep slice 7 (done):** Gated the 6 Rust compiler `fuzz/` targets behind optional `rust-compiler-oracle` in `fuzz/Cargo.toml` and added `fuzz` to `gates check-oracle-soak`.
* **Prep slice 8 (done):** Unified `sn-xtask` `srx-sn` lookup (`SRX_SN_BIN`, `target/bootstrap/srx-sn`, fail-closed when `crates/srx-sn` is absent) across `verify`, `sn_diff`, `agent_edit`, and `bench`. Added `compiler/srx-sn/sn.toml` fallback in `docs.rs`.
* **Prep slice 9 (done):** Updated `sn-lsp`, `sn-reg`, and `sn-site` to prefer `target/bootstrap/srx-sn` and recognize `compiler/srx-sn/sn.toml` roots. Updated `release dist` to build zero-oracle `sn-lsp`, accept `--srx-sn-bin`, and run `gates check-oracle-soak` in `release.yml`.
* **Prep slice 10 (done):** Updated `tests/compiler/src/lib.rs` to prefer symlink-safe `target/bootstrap/srx-sn`, validate `SRX_SN_BIN`, and fail closed with `ADR-0009` guidance when `crates/srx-sn/Cargo.toml` is absent.
* **Prep slice 11 (done):** Added `ADR-0009` zero-oracle, DDC, and `studio_wasm` checks to `.github/workflows/soak.yml`. Expanded `.github/workflows/oci.yml` smoke tests to four binaries and made CycloneDX 1.6 SBOM generation in `release.rs` repo-aware.
* **Prep slice 12 (done):** Added `cargo xtask compiler emit-seed` to assemble a single-file ISO `C11`/`C23` Stage 0 seed from DCE-pruned `wave4/selfhost`. Added `--seed` and `--entry` flags to `compiler build` and verified single-file seed dual-CC SHA-256 parity in `compiler ddc`.
* **Prep slice 13 (done):** Added `--scale <core|host>` to `cargo xtask compiler emit-seed` to emit host-scale single-file Stage 0 seeds (`589,824 B` input, `1 MiB` output) from live `wave4/selfhost`. Upgraded `compiler ddc` to verify dual-CC SHA-256 parity of single-file host-scale self-compilation across all four compiler modules.
* **Prep slice 14 (done):** Extracted host-scale seed helpers into `compiler_seed_scale.rs` and added `compiler/srx-sn` multi-module bundling to `compiler build`. Upgraded `compiler ddc` to compile and execute the self-compiled `compiler/srx-sn` package with dual-CC SHA-256 parity.
* **Prep slice 15 (done):** Added the `zero-cargo-bootstrap` job to `.github/workflows/ci.yml` to compile `stage0_min.c` with `gcc` and `clang` using zero Rust or Cargo. Verified dual-CC SHA-256 parity and `sn_srx_sn_compiler_self_check` execution with a CI-wiring unit test in `compiler.rs`.
* **Prep slice 16 (done):** Added standalone pure-`.sn` `tools/sn-verify-worker` and `crates/sn-xtask/src/verify_worker.rs` stdio JSON bridge. Routed `SRX_BACKEND_SN_VERIFY=sn` through zero-oracle `crates/sn-verify` with full `compiler/srx-sn` verification (`37/37` proved).
* **Prep slice 17 (done):** Fixed MSVC `C4245` signed shift-count emission in `wave4/selfhost/src/emit.sn` and refreshed downstream `sn.lock` files. Verified `11/11` locked packages and `6/6` `selfhost_stage2` tests.
* **Prep slice 18 (done):** Cut over `ci.yml` (`site-check`) and `website.yml` to pure-`.sn` `studio_wasm` (`sn-island-boot --no-default-features`). Added the `std`-only `sn.lock` drift guard to `crates/sn-xtask/src/hook.rs`.
* **Prep slice 19 (done):** Split native self-hosted CLI support into `crates/sn-xtask/src/compiler_native.rs` with `check`, `pkg-check`, `pkg-emit-c11`, and `SRX_SN_BACKEND=rust` exit `4`. Added `cargo xtask compiler build-native` and wired native CLI checks into `zero-cargo-bootstrap`.
* **Prep slice 20 (done):** Split native C driver into `compiler_native_sha256.rs` and `compiler_native_pkg.rs`, replacing `strncpy` with `s0_copy_str`. Added native `pkg-lock`, cryptographic `--locked` SHA-256 verification (exit `7` on drift), `--legacy-permissive-caps`, and CI tamper checks.
* **Prep slice 21 (done):** Split native C driver into `compiler_native_fs.rs` and `compiler_native_depot.rs` under 650 lines per file. Added offline `--depot` `SN-BUNDLE-V1` verification (`DEPOT_TAMPER`), `--strict-caps` and `SN-MEM-03` guards, and shared reachable-module bundling.
* **Prep slice 22 (done):** Scaled host native compiler buffers to `1 MiB` input, `3 MiB` output, and `1024`-element array literals with `int_eval` wide stack fixes. Added `G17.4` `PQC_PROFILE` enforcement with 9/9 `pkg-lock` parity, 7/9 `pkg-check`, and 76/78 `sn-reg` passes (remaining two hit `check.sn` `255`/`512` caps).
* **Prep slice 23 (done):** Widened `wave4/selfhost` function and constant sentinels to `FN_NONE` and `CONST_NONE` (`65535`), and widened `int_eval` work stack to `2048`. Removed the `check_wide_stack_guard` scale patch and verified 9/9 `pkg-check --locked` and 78/78 `sn-reg` parity.
* **Prep slice 24 (done):** Extracted 12 canonical guide and grammar assets into `compiler/srx-sn/assets/` with oracle parity tests. Added native `stdlib-index`, `grammar-ebnf`, and `guide` CLI parity in `compiler_native_guide.rs`.
* **Prep slice 25 (done):** Added native `inspect-wave --json` ABI header and diagnostic parity in `compiler_native_inspect.rs`, plus `SN-INV-01` secret method-call rejection in `check.sn`. Verified 10/10 wave modules, 8/8 ABI headers, and 5/5 negative proofs.
* **Prep slice 26 (done):** Added native `map-trap` C11, WASM, and v2 `--map-dir` parity in `compiler_native_map_trap.rs` with `K-INV-12` scrubbing and YAML scalar unquoting in `compiler_native_scrub.rs`. Verified strict `C11`/`C23` builds and smoke parity against `srx-sn`.
* **Prep slice 27 (done):** Added native `cas-index` and `cas-patch` CLI parity with `schema_version: 3` leases and `--lock-contracts` checks in `compiler_native_cas.rs`. Verified `cargo xtask demo agent-edit` end-to-end against native `srx-sn`.
* **Prep slice 28 (done):** Added native `budget` CLI parity in `compiler_native_budget.rs` with static struct and frame layout sizing, token estimation, and iterative Tarjan stack closure (`G5`, `G11`). Verified strict `C11`/`C23` builds, recursion checks, and oracle field parity.
* **Prep slice 29 (done):** Added native `worker --stdio` framed JSON worker and core `lsp_query` parity in `compiler_native_worker.rs` and `compiler_native_worker_queries.rs`. Verified zero-oracle `sn-lsp` supervisor replay, hover, diagnostics, definition, symbols, and formatting against native `srx-sn`.
* **Prep slice 30 (done):** Added extended native `worker --stdio` `lsp_query` parity across `compiler_native_worker_queries_ext1.rs` and `compiler_native_worker_queries_ext2.rs`. Verified 11/11 zero-oracle `sn-lsp` `worker_supervisor` tests against native `srx-sn`.
* **Prep slice 31 (done):** Added native `graph` CLI parity in `compiler_native_graph.rs` with canonical effect order, `K-INV-12` scrubbing, source-order edges, and yielding subframe layout (`ADR-0009`). Verified strict `C11`/`C23` builds, error exits, and oracle stdout parity.
* **Prep slice 32 (done):** Added native `frontier-encode` and `frontier-decode` CLI parity in `compiler_native_frontier.rs` with strict Base45 validation, TOML waterline checks, and nofollow `--out` guards (`ADR-0017`, `ADR-0009`). Verified strict `C11`/`C23` builds and oracle stdout parity.
* **Prep slice 33 (done):** Added native `fmt`, `fix`, `fix-plan`, and `repo-map` CLI parity in `compiler_native_fix.rs` and `compiler_native_repomap.rs` with mechanical repair planning and zero-float integer PageRank. Verified strict `C11`/`C23` builds and smoke parity.
* **Prep slice 34 (done):** Added native `mcp` stdio JSON-RPC 2.0 server parity in `compiler_native_mcp.rs` and `compiler_native_mcp_tools.rs` covering all 10 tools, preview/commit `reviewed_digest` gates, and `search`/`execute` facade. Verified strict `C11`/`C23` builds and end-to-end smoke parity.
* **Prep slice 35 (done):** Added native `emit-wasm` and `pkg-emit-wasm` CLI parity in `compiler_native_wasm_emit.rs` and `compiler_native_wasm.rs` emitting valid WASM binaries, WASI 0.3 WIT, and `wasm.map.yaml` maps. Verified strict `C11`/`C23` builds, `map-trap` round-trip, and 24/24 CLI parity.
