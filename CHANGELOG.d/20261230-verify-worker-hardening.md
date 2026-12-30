### Fixed

* `sn-verify` (`worker_bridge`, `worker_json`): bound JSON duplicate-key, integer-overflow, and wire enum errors, reject invisible header values and unknown schema keys, normalize single-segment relative worker binary paths, validate request paths before spawn, and avoid blocking stderr pipe joins when reaping hung worker subprocesses.
