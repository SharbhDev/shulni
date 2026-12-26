### Fixed

* Set Linux `aarch64` and `arm` `UNIX_O_NOFOLLOW` to `0x1_0000` (keeping `0x2_0000` on other Linux architectures) in `sn-arcade`, `sn-bridge`, `sn-island`, `sn-lsp`, and `sn-reg`.
* Reuse `crate::backend_common::unix_o_nofollow` and `unix_o_nonblock` in `crates/srx-sn/src/depot.rs` and `crates/srx-sn/src/dwarf.rs`.
