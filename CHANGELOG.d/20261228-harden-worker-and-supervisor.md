### Fixed

* Harden `crates/srx-sn/src/worker.rs` with `MAX_WORKER_PATH_BYTES` and `MAX_WORKER_OVERLAYS` caps, `i64` clamping, lazy re-analysis cache accounting and LRU eviction, unified `backend_common::is_bidi_or_invisible` path checks, strict typed JSON parameter validation (`remove`, `profile`, `version`), and nofollow symlink rejection in `handle_check`.
* Enforce `MAX_WORKER_CACHE_BYTES` (`1 GiB`), `MAX_WORKER_TIMEOUT_MS` (`600_000 ms`), and `check_safe_ancestors_nofollow` on `--depot` inside `cmd_worker` in `crates/srx-sn/src/main.rs`.
* Harden `crates/sn-lsp/src/worker_client.rs` to validate `config.bin`, `SRX_SN_BIN`, `profile`, and `depot_dir` (prefixing leading-dash relative paths with `./`), clean up child processes when reader-thread creation fails, verify response envelope `id` and `ok` fields, keep newer overlays on stale `remove_overlay` calls, cap supervisor overlay entries and source size, and report `max_restarts` in degraded envelopes.
