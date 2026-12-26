### Added

* Add multi-segment qualified calls (`a::b::fn(...)`) to `wave4/selfhost` (`parse.sn`, `check.sn`, `emit.sn`) with `127/128` functions.
* Add struct-payload `match` inference and wrapped-struct local and parameter tracking in `check.sn` and `emit.sn`.
* Add samples `63` and `64` with Tier 1 C11+UBSan and Tier 2 WASM digest parity (`64` total samples, `stage2_core.wasm = 260,709 B`).
* Add full-crate Stage 2 self-compilation and C11+UBSan parity suite execution for `prangri-core` (`11/11`), `sharbh-core` (`8/8`), and `sn-sys` (`5/5`) (`34` total verbatim files).

### Fixed

* Remove the stray `a.ex_rhs[cid] = 0` overwrite in `parse.sn` so qualified call module lengths stay intact.
* Add missing `phase: AgentPhase::Idle` and `journal_seq: 0` fields to the `AgentSession` literal in `stdlib/sharbh-core/src/lib.sn`.
