### Fixed

* Register `SN_DCE_UNKNOWN_ROOT`, `SN_DCE_EXPORT_COLLISION`, `SN_ASSURE_TAINT`, `SN_ASSURE_UNICODE`, `SN_ASSURE_WASM`, `CAS_OVERLAP`, `CAS_SPLIT_REQUIRED`, and `CAS_STALE_HANDLE` in the `srx-sn` diagnostic catalog. `.srx/reference-facts.yaml` now lists `123` diagnostics.
* Add the `diag_catalog_coverage` test. It fails when `srx-sn` source emits a diagnostic code that `DIAG_CODES` does not list.
