//! `sn-bridge` — coarse-grained `FoundationBridge` codegen, `ModuleSeam` ABI verification,
//! and handle-batched host dispatch seams (`specs/abi.md`, `features/interop.md`).

pub mod codegen;
pub mod lease;
pub mod pqc_mtu;
pub mod runtime;
pub mod schema;

pub use runtime::{
    BackendRoute, BridgeStatus, FoundationHost, dispatch_checked, resolve_ade_backend_route,
    resolve_ade_backend_route_with,
};
pub use schema::{
    AdeCrate, AdeTrack, BridgeCrate, BridgeSeamSpec, PROOF_WIT_CONTRACT_V2, ProofBundleRef,
    SRX_ABI_VERSION, canonical_seams, validate_proof_bundle_ref,
};
