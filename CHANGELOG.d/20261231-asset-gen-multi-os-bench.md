### Added

* Add manual `workflow_dispatch` workflow `.github/workflows/asset-gen-bench.yml` and extend `crates/sn-xtask/src/bench_asset_gen.rs` with GCC 15 and native Windows MSVC `cl.exe` Phase 1.5 lanes (`4058f772`).
* Record Linux `x86_64` (`GCC 15.2.0`, `Clang 20.1.2`) and Windows `x86_64` (`MSVC 19.52`, `MinGW GCC 15.2.0`, `Clang 20.1.8`) Phase 1.5 receipts from run `52838615116` in `design/rfc-sn-asset-gen-bench.md` (3-OS Gate A/B/C `go`) and sync `design/rfc-ftlc-lessons.md`.
