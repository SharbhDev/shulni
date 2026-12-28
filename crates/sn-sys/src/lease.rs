//! ABA-safe opaque `(index, generation)` buffer leases and bounded `Draining` quarantine pool.
//!
//! Frozen under `ADR-0009` and scheduled for Phase 3 removal alongside `reactor.rs`
//! once `stdlib/sn-sys` cuts over.

use core::fmt;

/// Opaque `u64` `(index, generation)` handle preventing ABA reuse across slab cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufLease(u64);

impl BufLease {
    /// Builds a lease from `index` and non-zero `generation`.
    #[must_use]
    pub const fn from_parts(index: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            return None;
        }
        let raw = ((generation as u64) << 32) | (index as u64);
        Some(Self(raw))
    }

    /// Reconstructs a lease from a raw `u64`, rejecting generation `0`.
    #[must_use]
    pub const fn from_raw(raw: u64) -> Option<Self> {
        if (raw >> 32) == 0 {
            return None;
        }
        Some(Self(raw))
    }

    /// Returns the packed `u64` representation.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the slot index in the low 32 bits.
    #[must_use]
    pub const fn index(self) -> u32 {
        (self.0 & 0xFFFF_FFFF) as u32
    }

    /// Returns the non-zero generation counter in the high 32 bits.
    #[must_use]
    pub const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Lifecycle state of one slot inside [`SlabPool`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseState {
    Free,
    Live,
    Draining,
}

/// Errors returned by [`SlabPool`] lease operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// No free slot exists or the `Draining` quarantine cap is full.
    SlabExhausted,
    /// Lease generation no longer matches the slot generation.
    StaleGeneration,
    /// Lease index is outside `0..SLOTS`.
    InvalidSlot,
    /// Operation requires a `Live` slot.
    NotLive,
    /// Operation requires a `Draining` slot.
    NotDraining,
}

impl fmt::Display for LeaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlabExhausted => f.write_str("slab pool or draining quarantine is exhausted"),
            Self::StaleGeneration => f.write_str("buffer lease generation is stale"),
            Self::InvalidSlot => f.write_str("buffer lease slot index is invalid"),
            Self::NotLive => f.write_str("buffer lease slot is not live"),
            Self::NotDraining => f.write_str("buffer lease slot is not draining"),
        }
    }
}

impl core::error::Error for LeaseError {}

#[derive(Clone, Copy, Debug)]
struct SlotEntry {
    generation: u32,
    state: LeaseState,
}

impl SlotEntry {
    const EMPTY: Self = Self {
        generation: 1,
        state: LeaseState::Free,
    };
}

/// Fixed-capacity slab tracker enforcing a bounded `Draining` quarantine and ABA generations.
#[derive(Clone, Debug)]
pub struct SlabPool<const SLOTS: usize> {
    slots: [SlotEntry; SLOTS],
    draining_cap: usize,
    live_count: usize,
    draining_count: usize,
}

impl<const SLOTS: usize> SlabPool<SLOTS> {
    /// Creates an empty pool allowing at most `draining_cap` slots in `Draining` quarantine.
    #[must_use]
    pub const fn new(draining_cap: usize) -> Self {
        Self {
            slots: [SlotEntry::EMPTY; SLOTS],
            draining_cap,
            live_count: 0,
            draining_count: 0,
        }
    }

    /// Returns the configured `Draining` quarantine slot ceiling.
    #[must_use]
    pub const fn draining_cap(&self) -> usize {
        self.draining_cap
    }

    /// Returns the number of currently `Live` slots.
    #[must_use]
    pub const fn live_count(&self) -> usize {
        self.live_count
    }

    /// Returns the number of currently `Draining` slots.
    #[must_use]
    pub const fn draining_count(&self) -> usize {
        self.draining_count
    }

    /// Acquires the first `Free` slot and returns a generation-stamped [`BufLease`].
    pub fn acquire(&mut self) -> Result<BufLease, LeaseError> {
        for (idx, entry) in self.slots.iter_mut().enumerate() {
            if entry.state == LeaseState::Free {
                let idx_u32 = u32::try_from(idx).map_err(|_| LeaseError::InvalidSlot)?;
                let lease = BufLease::from_parts(idx_u32, entry.generation)
                    .ok_or(LeaseError::InvalidSlot)?;
                entry.state = LeaseState::Live;
                self.live_count = self.live_count.saturating_add(1);
                return Ok(lease);
            }
        }
        Err(LeaseError::SlabExhausted)
    }

    /// Moves a `Live` slot into `Draining` quarantine, enforcing `draining_cap`.
    pub fn begin_drain(&mut self, lease: BufLease) -> Result<(), LeaseError> {
        let idx = self.check_slot_gen(lease)?;
        if self.slots[idx].state != LeaseState::Live {
            return Err(LeaseError::NotLive);
        }
        if self.draining_count >= self.draining_cap {
            return Err(LeaseError::SlabExhausted);
        }
        let entry = &mut self.slots[idx];
        entry.state = LeaseState::Draining;
        self.live_count = self.live_count.saturating_sub(1);
        self.draining_count = self.draining_count.saturating_add(1);
        Ok(())
    }

    /// Completes quarantine on a `Draining` slot and advances its generation counter.
    pub fn complete_drain(&mut self, lease: BufLease) -> Result<(), LeaseError> {
        let idx = self.check_slot_gen(lease)?;
        let entry = &mut self.slots[idx];
        if entry.state != LeaseState::Draining {
            return Err(LeaseError::NotDraining);
        }
        entry.generation = next_generation(entry.generation);
        entry.state = LeaseState::Free;
        self.draining_count = self.draining_count.saturating_sub(1);
        Ok(())
    }

    /// Releases a `Live` slot immediately and advances its generation counter.
    pub fn release_live(&mut self, lease: BufLease) -> Result<(), LeaseError> {
        let idx = self.check_slot_gen(lease)?;
        let entry = &mut self.slots[idx];
        if entry.state != LeaseState::Live {
            return Err(LeaseError::NotLive);
        }
        entry.generation = next_generation(entry.generation);
        entry.state = LeaseState::Free;
        self.live_count = self.live_count.saturating_sub(1);
        Ok(())
    }

    /// Reports the current state of `lease`, failing closed on stale or invalid handles.
    pub fn state_of(&self, lease: BufLease) -> Result<LeaseState, LeaseError> {
        let idx = self.check_slot_gen(lease)?;
        Ok(self.slots[idx].state)
    }

    fn check_slot_gen(&self, lease: BufLease) -> Result<usize, LeaseError> {
        let idx = usize::try_from(lease.index()).map_err(|_| LeaseError::InvalidSlot)?;
        let entry = self.slots.get(idx).ok_or(LeaseError::InvalidSlot)?;
        if entry.generation != lease.generation() {
            return Err(LeaseError::StaleGeneration);
        }
        Ok(idx)
    }
}

const fn next_generation(current: u32) -> u32 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_drain_reports_invalid_stale_and_non_live_even_when_quarantine_full()
    -> Result<(), LeaseError> {
        let mut pool: SlabPool<3> = SlabPool::new(1);
        let l0 = pool.acquire()?;
        let l1 = pool.acquire()?;
        let l2 = pool.acquire()?;
        pool.begin_drain(l0)?;
        pool.release_live(l1)?;

        // Already draining lease must report NotLive, not SlabExhausted.
        assert_eq!(pool.begin_drain(l0), Err(LeaseError::NotLive));
        // Released (stale generation) lease must report StaleGeneration, not SlabExhausted.
        assert_eq!(pool.begin_drain(l1), Err(LeaseError::StaleGeneration));
        // Out-of-range slot must report InvalidSlot, not SlabExhausted.
        if let Some(bad) = BufLease::from_parts(99, 1) {
            assert_eq!(pool.begin_drain(bad), Err(LeaseError::InvalidSlot));
        }
        // Valid Live lease still reports SlabExhausted when quarantine is full.
        assert_eq!(pool.begin_drain(l2), Err(LeaseError::SlabExhausted));
        Ok(())
    }
}
