### Fixed

* Supersede `fd7ba30` (`20261226-linux-arm-o-nofollow.md`) by correcting Linux `aarch64`, `arm`, `powerpc`, and `powerpc64` `O_NOFOLLOW` to `0o100000` (`0x8000`) and deduplicating per-crate `unix_o_nofollow` / `unix_o_nonblock` helpers across `srx-sn` (including `src/main.rs`), `sn-xtask` (including `src/g2.rs`), `sn-site` (including `drills.rs`, `verify.rs`, `waves.rs`, and `webfont.rs`), `sn-reg`, `sn-lsp`, `sn-bridge`, `sn-arcade`, `sn-island`, and `sn-flagship`. Previously `0x1_0000` (`O_DIRECT`) or `0x20000` (`O_LARGEFILE`) disabled symlink rejection at `open(2)` on Linux `aarch64`/`arm`.
* Add `unix_o_nofollow_rejects_symlink_at_open_syscall` and `workspace_o_nofollow_definitions_are_linux_arm64_safe` regression tests in `crates/sn-xtask/src/lib.rs`.
