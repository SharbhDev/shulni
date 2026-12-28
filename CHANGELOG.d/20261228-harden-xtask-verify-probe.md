### Fixed

* Harden `crates/sn-xtask/src/verify.rs` probe helpers with symlink-ancestor checks, strict relative subdirectory validation, atomic `0o600` temp-file writes, capped regular-file reads, pre-compile/pre-exec `probe_bin` checks, sanitized `stderr` snippets, and explicit non-UTF-8 `SRX_BACKEND_SN_VERIFY` rejection.
* Route `SRX_BACKEND_SN_VERIFY=sn` C11 probe compiler detection and flag construction through `crate::cc_driver` so `clang-cl.exe` is classified as `CcDriver::ClangCl` rather than MSVC `cl.exe`.
