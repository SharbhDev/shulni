//! Contract tests for pure `#![no_std]`, zero-alloc `sn-base`.

use core::mem::{offset_of, size_of};

use sn_base::{
    ArenaSlice, BufLease, FrameArena, LeaseError, LeaseState, SRX_ABI_VERSION, SlabPool,
    SliceError, TrapKind, trap_add_i64, trap_add_u64, trap_div_i64, trap_div_u64, trap_mul_i64,
    trap_mul_u64, trap_rem_i64, trap_rem_u64, trap_shl_u64, trap_shr_u64, trap_sub_i64,
    trap_sub_u64, wrap_add_u64, wrap_mul_u64, wrap_sub_u64,
};

#[test]
fn arena_slice_layout_matches_c11_and_frame_arena_resets() -> Result<(), SliceError> {
    assert_eq!(size_of::<ArenaSlice>(), 16);
    assert_eq!(offset_of!(ArenaSlice, offset), 4);
    assert_eq!(SRX_ABI_VERSION, 1);

    let mut arena = FrameArena::<64>::new(7);
    assert_eq!(arena.arena_id(), 7);
    assert_eq!(arena.capacity(), 64);
    assert_eq!(arena.used(), 0);
    assert_eq!(arena.remaining(), 64);

    let s1 = arena.alloc_bytes(b"shulni")?;
    assert_eq!(arena.resolve(s1)?, b"shulni");
    assert_eq!(arena.used(), 6);
    assert_eq!(arena.remaining(), 58);

    // Wrong arena_id fails closed.
    let foreign = ArenaSlice {
        arena_id: 99,
        offset: s1.offset,
        len: s1.len,
        reserved: 0,
    };
    assert_eq!(arena.resolve(foreign), Err(SliceError::WrongArena));

    // Zeroed allocation clears bytes and rejects past capacity.
    let s2 = arena.alloc_zeroed(10)?;
    assert_eq!(arena.resolve(s2)?, &[0u8; 10]);
    assert_eq!(arena.alloc_zeroed(50), Err(SliceError::OutOfMemory));

    // Reset invalidates previous slice bounds (cursor back to 0).
    arena.reset();
    assert_eq!(arena.used(), 0);
    assert_eq!(arena.resolve(s1), Err(SliceError::OutOfBounds));
    Ok(())
}

#[test]
fn slab_pool_enforces_draining_cap_aba_generation_and_10000_cycles() -> Result<(), LeaseError> {
    assert_eq!(BufLease::from_parts(0, 0), None);
    assert_eq!(BufLease::from_raw(0), None);

    let mut pool = SlabPool::<4>::new(2);
    assert_eq!(pool.draining_cap(), 2);

    let l0 = pool.acquire()?;
    let l1 = pool.acquire()?;
    let l2 = pool.acquire()?;
    let l3 = pool.acquire()?;
    assert_eq!(pool.acquire(), Err(LeaseError::SlabExhausted));
    assert_eq!(pool.live_count(), 4);

    pool.begin_drain(l0)?;
    pool.begin_drain(l1)?;
    assert_eq!(pool.draining_count(), 2);
    assert_eq!(pool.state_of(l0)?, LeaseState::Draining);
    assert_eq!(pool.begin_drain(l2), Err(LeaseError::SlabExhausted));

    // Completing drain advances generation so old handle is stale (ABA-safe).
    pool.complete_drain(l0)?;
    assert_eq!(pool.state_of(l0), Err(LeaseError::StaleGeneration));
    assert_eq!(pool.release_live(l0), Err(LeaseError::StaleGeneration));

    let l0_next = pool.acquire()?;
    assert_eq!(l0_next.index(), l0.index());
    assert_ne!(l0_next.generation(), l0.generation());

    // Drain remaining and run 10,000 live/drain/complete cycles.
    pool.complete_drain(l1)?;
    pool.release_live(l2)?;
    pool.release_live(l3)?;
    pool.release_live(l0_next)?;

    for _ in 0..10_000u32 {
        let lease = pool.acquire()?;
        pool.begin_drain(lease)?;
        pool.complete_drain(lease)?;
        assert_eq!(pool.state_of(lease), Err(LeaseError::StaleGeneration));
    }
    assert_eq!(pool.live_count(), 0);
    assert_eq!(pool.draining_count(), 0);
    Ok(())
}

#[test]
fn checked_math_traps_on_overflow_underflow_and_div_errors() {
    assert_eq!(trap_add_u64(10, 20), Ok(30));
    assert_eq!(trap_add_u64(u64::MAX, 1), Err(TrapKind::AddOverflow));
    assert_eq!(trap_sub_u64(20, 10), Ok(10));
    assert_eq!(trap_sub_u64(0, 1), Err(TrapKind::SubUnderflow));
    assert_eq!(trap_mul_u64(6, 7), Ok(42));
    assert_eq!(trap_mul_u64(u64::MAX, 2), Err(TrapKind::MulOverflow));
    assert_eq!(trap_div_u64(10, 0), Err(TrapKind::DivByZero));
    assert_eq!(trap_rem_u64(10, 0), Err(TrapKind::DivByZero));

    assert_eq!(trap_add_i64(i64::MAX, 1), Err(TrapKind::AddOverflow));
    assert_eq!(trap_sub_i64(i64::MIN, 1), Err(TrapKind::SubUnderflow));
    assert_eq!(trap_mul_i64(i64::MIN, -1), Err(TrapKind::MulOverflow));
    assert_eq!(trap_div_i64(10, 0), Err(TrapKind::DivByZero));
    assert_eq!(trap_div_i64(i64::MIN, -1), Err(TrapKind::DivOverflow));
    assert_eq!(trap_rem_i64(10, 0), Err(TrapKind::DivByZero));
    assert_eq!(trap_rem_i64(i64::MIN, -1), Err(TrapKind::DivOverflow));

    assert_eq!(wrap_add_u64(u64::MAX, 1), 0);
    assert_eq!(wrap_sub_u64(0, 1), u64::MAX);
    assert_eq!(wrap_mul_u64(u64::MAX, 2), u64::MAX - 1);

    assert_eq!(trap_shl_u64(1, 3), Ok(8));
    assert_eq!(trap_shl_u64(1, 64), Err(TrapKind::ShiftRange));
    assert_eq!(trap_shr_u64(16, 2), Ok(4));
    assert_eq!(trap_shr_u64(16, 64), Err(TrapKind::ShiftRange));
    assert_eq!(TrapKind::ShiftRange.to_string(), "shift width out of range");
    assert_eq!(TrapKind::Bounds.to_string(), "index out of bounds");
}
