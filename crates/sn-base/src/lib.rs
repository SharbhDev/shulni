//! Pure `#![no_std]`, zero-alloc core stdlib for **Shulni (`.sn`)**.
//!
//! Frozen under `ADR-0009` for non-crypto primitives (`lease`, `math`, `slice`) until
//! Phase 3 retirement; the canonical `.sn` stdlib lives in `stdlib/sn-base`, and the
//! `SN-INV-01` PQC trait surface lives in `-fno-lto` `sn-sys::crypto`.

#![no_std]
#![forbid(unsafe_code)]

pub mod lease;
pub mod math;
pub mod slice;

pub use lease::{BufLease, LeaseError, LeaseState, SlabPool};
pub use math::{
    SRX_ABI_VERSION, TrapKind, trap_add_i64, trap_add_u64, trap_div_i64, trap_div_u64,
    trap_mul_i64, trap_mul_u64, trap_rem_i64, trap_rem_u64, trap_shl_u64, trap_shr_u64,
    trap_sub_i64, trap_sub_u64, wrap_add_u64, wrap_mul_u64, wrap_sub_u64,
};
pub use slice::{ArenaSlice, FrameArena, SliceError};
