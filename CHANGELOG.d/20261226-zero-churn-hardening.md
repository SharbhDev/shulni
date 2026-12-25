### Added

* Add opt-in `allowed_effects` and `allow_extern` manifest ceilings, canonical dependency containment, `--strict-caps` CLI enforcement in `srx-sn pkg-check` and `sn-reg verify-depot`, and strict `index.yaml` `schema_version` and boolean parsing (`573090b`, `daa97c3`).
* Add deterministic shadow-buffer simulation (`crates/sn-sys/tests/reactor_sim.rs`) covering `CoreReactor` cancel-drain quarantine (`3debac1`).
* Add transitive `SN-INV-01` secret opacity, vacuous `requires` detection (`SN_VERIFY_VACUOUS_REQUIRES`), bounded deterministic counterexample shrinking (`SHRINK_ATTEMPT_BUDGET = 128`), trust-boundary summary counters, and cache versions `sn-verify-v1.15` and `sn-verify-v2.12` in `sn-verify` (`a8b257e`).

### Fixed

* Reject `extern fn` effect, parameter, and return-type takeovers (`EXTERN_CONFLICT`), preserve `SYN_ATTR` on attribute conflicts, and block undeclared cross-package `extern fn` calls (`daa97c3`).
* Quarantine expired `CoreReactor` draining slots across `SlotDrainState` until `complete_escalated_fd(fd_id)` confirms FD closure, deduplicate emitted `fd_id` values, and reject duplicate `cancel_io` or post-escalation `complete_io` calls (`3debac1`).
