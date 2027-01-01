//! `srx-sn` — excluded Track B Wave 0 bootstrap compiler for `Shulni` (`.sn`).
//!
//! Zero external crates, `#![forbid(unsafe_code)]`, strict ISO C11 backend (`sn-emit-core`),
//! and harness-side `edit-CAS` protocol per `specs/sn.md` and `adr/0009-shulini.md`.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub mod agent_kit;
pub(crate) mod backend_common;
pub mod blake3;
pub use backend_common::bit_op_ty_lit;
pub use ir::{LITERAL_MARK, mark_literal_for_vars};
pub mod c11;
pub mod cas;
pub mod catalog;
pub mod cc_driver;
pub mod dce;
pub mod depot;
pub mod dwarf;
pub mod fault;
pub mod frontend;
pub mod graph;
pub mod guide;
pub mod inspect;
pub mod ir;
pub mod mcp;
pub mod mono;
pub mod pkg;
pub mod repomap;
pub mod sha256;
pub mod wasm;
pub(crate) mod wasm_studio;
pub mod worker;
pub(crate) mod worker_queries;
pub(crate) mod worker_queries_ext;

#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        )
    ))]
    {
        // Linux arch/{arm,arm64,powerpc}/include/uapi/asm/fcntl.h: O_NOFOLLOW = 0100000 (0x8000).
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NOFOLLOW = 0400000 (0x20000).
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

#[cfg(unix)]
#[cfg_attr(miri, allow(dead_code))]
pub(crate) const fn unix_o_nonblock() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios"
    ))]
    {
        0x0004
    }
    #[cfg(all(
        target_os = "linux",
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        ))
    ))]
    {
        // Linux include/uapi/asm-generic/fcntl.h: O_NONBLOCK = 04000 (0x0800).
        0o4000
    }
    #[cfg(all(target_os = "linux", any(target_arch = "mips", target_arch = "mips64")))]
    {
        0x0080
    }
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "sparc", target_arch = "sparc64")
    ))]
    {
        0x4000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "ios",
        target_os = "linux"
    )))]
    {
        compile_error!("unsupported unix target: add the fcntl.h O_NOFOLLOW and O_NONBLOCK values")
    }
}

/// Custom Unix `open(2)` flags for safe regular-file opens.
///
/// Miri supports `O_NOFOLLOW` but rejects `O_NONBLOCK` (`0x800` on Linux x86_64),
/// so `O_NONBLOCK` is omitted only under `cfg(miri)`.
#[cfg(unix)]
pub(crate) const fn unix_open_custom_flags() -> i32 {
    #[cfg(miri)]
    {
        unix_o_nofollow()
    }
    #[cfg(not(miri))]
    {
        unix_o_nofollow() | unix_o_nonblock()
    }
}

/// Shared compilation configuration for single-file and package pipelines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileConfig {
    pub target_profile: ir::TargetProfile,
    pub cache_dir: Option<PathBuf>,
    pub depot_dir: Option<PathBuf>,
    pub enable_ir_cache: bool,
    pub strict_caps: bool,
    pub workspace_root: Option<PathBuf>,
}

impl Default for CompileConfig {
    fn default() -> Self {
        Self {
            target_profile: ir::TargetProfile::default(),
            cache_dir: None,
            depot_dir: None,
            enable_ir_cache: false,
            strict_caps: true,
            workspace_root: None,
        }
    }
}

impl CompileConfig {
    /// Enables strict assurance defaults (`strict_caps = true`) for `SN-ASSURE-03`.
    pub fn with_strict_assurance(mut self) -> Self {
        self.strict_caps = true;
        self
    }

    /// Explicitly opts into legacy permissive dependency caps (`strict_caps = false`).
    pub fn with_legacy_permissive_caps(mut self) -> Self {
        self.strict_caps = false;
        self
    }
}

/// Compiles one `.sn` source buffer through `frontend` and `ir` validation.
pub fn check_source(file: &str, src: &str) -> Result<ir::ModuleIr, Vec<frontend::Diagnostic>> {
    check_source_with_config(file, src, &CompileConfig::default())
}

/// Compiles one `.sn` source buffer under an explicit [`ir::TargetProfile`].
pub fn check_source_with_profile(
    file: &str,
    src: &str,
    profile: ir::TargetProfile,
) -> Result<ir::ModuleIr, Vec<frontend::Diagnostic>> {
    let config = CompileConfig {
        target_profile: profile,
        ..CompileConfig::default()
    };
    check_source_with_config(file, src, &config)
}

/// Compiles one `.sn` source buffer under an explicit [`CompileConfig`].
pub fn check_source_with_config(
    file: &str,
    src: &str,
    config: &CompileConfig,
) -> Result<ir::ModuleIr, Vec<frontend::Diagnostic>> {
    let ast = frontend::parse_module(file, src)?;
    ir::lower_and_check_cow(std::borrow::Cow::Owned(ast), src, config)
}

#[cfg(all(test, unix))]
mod open_flag_tests {
    #[test]
    fn unix_open_flags_are_nonzero_on_every_supported_target() {
        let nofollow = super::unix_o_nofollow();
        let nonblock = super::unix_o_nonblock();
        assert_ne!(nofollow, 0, "O_NOFOLLOW must never be 0");
        assert_ne!(nonblock, 0, "O_NONBLOCK must never be 0");
        assert_eq!(nofollow & nonblock, 0, "flags must not overlap");
        #[cfg(target_os = "macos")]
        assert_eq!((nofollow, nonblock), (0x0100, 0x0004));
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert_eq!((nofollow, nonblock), (0o400000, 0o4000));
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        assert_eq!((nofollow, nonblock), (0o100000, 0o4000));
        #[cfg(miri)]
        assert_eq!(super::unix_open_custom_flags(), nofollow);
        #[cfg(not(miri))]
        assert_eq!(super::unix_open_custom_flags(), nofollow | nonblock);
    }
    #[test]
    fn compile_config_defaults_to_strict_caps_with_explicit_legacy_opt_out() {
        assert!(super::CompileConfig::default().strict_caps);
        assert!(
            !super::CompileConfig::default()
                .with_legacy_permissive_caps()
                .strict_caps
        );
    }
}
///
/// Uses the same source-order numbering as `cas-index` and `cas-patch`
/// ([`cas::source_fn_handle`]); monomorphized instances share their generic source handle.
/// Returns an empty map when `src` does not parse.
pub fn fn_handles_from_source(file: &str, src: &str) -> BTreeMap<String, String> {
    frontend::parse_module(file, src)
        .map(|ast| cas::source_fn_handles(&ast))
        .unwrap_or_default()
}
