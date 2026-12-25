### Added

* Sync `stdlib/sn-sys/src/reactor.sn` with the two-phase `CoreReactor` escalation API: add `slot_states`, `escalated_count`, `reactor_sweep_stuck_drains_capped`, `reactor_complete_escalated_fd`, `reactor_escalated_count`, and `reactor_has_unreported_escalations`.
* Expand `sn_sys_parity_suite`, `sn-verify` `@no_trap` coverage, and the `reactor` guide card to cover duplicate `cancel_io`, `(0, 0)` deadlines, truncated replay, and deduplicated shared `fd_id` release.

### Changed

* Refresh `stdlib/sn-sys/sn.lock`, `stdlib/sharbh-core/sn.lock`, and tracked C11 ABI headers (`sn_sys.h`, `sharbh_core.h`).
