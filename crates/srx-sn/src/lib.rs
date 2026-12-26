//! `srx-sn` — excluded Track B Wave 0 bootstrap compiler for `Shulni` (`.sn`).
//!
//! Zero external crates, `#![forbid(unsafe_code)]`, strict ISO C11 backend (`sn-emit-core`),
//! and harness-side `edit-CAS` protocol per `specs/sn.md` and `adr/0009-shulini.md`.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub mod agent_kit;
pub(crate) mod backend_common;
pub mod c11;
pub mod cas;
pub mod depot;
pub mod dwarf;
pub mod fault;
pub mod frontend;
pub mod guide;
pub mod inspect;
pub mod ir;
pub mod mcp;
pub mod mono;
pub mod pkg;
pub mod repomap;
pub mod sha256;
pub mod wasm;

/// Shared compilation configuration for single-file and package pipelines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompileConfig {
    pub target_profile: ir::TargetProfile,
    pub cache_dir: Option<PathBuf>,
    pub depot_dir: Option<PathBuf>,
    pub enable_ir_cache: bool,
    pub strict_caps: bool,
    pub workspace_root: Option<PathBuf>,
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
    ir::lower_and_check_with_config(&ast, src, config)
}

/// Best-effort map from top-level function name to `@fn:k` handle for error reporting.
pub fn fn_handles_from_source(file: &str, src: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(ast) = frontend::parse_module(file, src) {
        for (idx, f) in ast.functions.iter().enumerate() {
            map.insert(f.name.clone(), format!("@fn:{idx}"));
        }
    }
    map
}
