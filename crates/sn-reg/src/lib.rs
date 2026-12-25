//! `sn-reg` — zero-dependency pure-Rust `SHA-256` content-addressed package registry
//! for Shulni (`.sn`) packages (`SN-FF-032`).

pub mod bundle;
pub mod resolver;
pub mod store;

pub use bundle::{
    BundleFile, BundleSummary, PackedBundle, pack_package, validate_safe_rel_path,
    verify_and_unpack_bundle,
};
pub use resolver::{
    DepotEntry, DepotManifest, resolve_closure, verify_depot, verify_depot_with_strict_caps,
};
pub use store::{AuditReport, RegistryEntry, RegistryStore};
