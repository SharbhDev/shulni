//! Per-core tickless `G12` reactor, `Draining` escalation, and partitioned `BlockFfi` pools.
//!
//! Frozen under `ADR-0009`: non-crypto control-plane features stay in `stdlib/sn-sys`.

use core::fmt;

use crate::lease::{BufLease, LeaseError, LeaseState, SlabPool};

/// Dormant periodic idle timer ceiling (`G12`).
pub const PERIODIC_IDLE_TIMERS: u32 = 0;

/// Kernel `SQPOLL` polling threads are disabled (`G12`).
pub const SQPOLL_ENABLED: bool = false;

/// Low-power wait primitive used when a core has no ready work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleWaitMode {
    WfiWfeTickless,
    EpollKqueueIocpWait,
}

/// Partitioned blocking-FFI worker pool classes (`net`, `fs`, `db`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockPoolKind {
    Net,
    Fs,
    Db,
}

/// Errors returned by [`BlockFfiPools`] and [`CoreReactor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactorError {
    Lease(LeaseError),
    PoolExhausted(BlockPoolKind),
    PoolUnderflow(BlockPoolKind),
}

impl From<LeaseError> for ReactorError {
    fn from(err: LeaseError) -> Self {
        Self::Lease(err)
    }
}

impl fmt::Display for ReactorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lease(err) => err.fmt(f),
            Self::PoolExhausted(kind) => write!(f, "BlockFfi pool exhausted: {kind:?}"),
            Self::PoolUnderflow(kind) => write!(f, "BlockFfi pool underflow: {kind:?}"),
        }
    }
}

impl core::error::Error for ReactorError {}

/// Independent bounded pools isolating slow DNS (`Net`), `Fs`, and `Db` `BlockFfi` calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockFfiPools {
    net_active: u32,
    net_cap: u32,
    fs_active: u32,
    fs_cap: u32,
    db_active: u32,
    db_cap: u32,
}

impl BlockFfiPools {
    /// Creates partitioned `Net`, `Fs`, and `Db` pools with explicit worker caps.
    #[must_use]
    pub const fn new(net_cap: u32, fs_cap: u32, db_cap: u32) -> Self {
        Self {
            net_active: 0,
            net_cap,
            fs_active: 0,
            fs_cap,
            db_active: 0,
            db_cap,
        }
    }

    /// Acquires one slot in `kind`, failing closed if that partition is full.
    pub fn acquire(&mut self, kind: BlockPoolKind) -> Result<(), ReactorError> {
        let (active, cap) = self.slot_mut(kind);
        if *active >= *cap {
            return Err(ReactorError::PoolExhausted(kind));
        }
        *active = active.saturating_add(1);
        Ok(())
    }

    /// Releases one slot in `kind`, failing closed on underflow.
    pub fn release(&mut self, kind: BlockPoolKind) -> Result<(), ReactorError> {
        let (active, _) = self.slot_mut(kind);
        if *active == 0 {
            return Err(ReactorError::PoolUnderflow(kind));
        }
        *active -= 1;
        Ok(())
    }

    /// Returns active worker count in `kind`.
    #[must_use]
    pub const fn active(&self, kind: BlockPoolKind) -> u32 {
        match kind {
            BlockPoolKind::Net => self.net_active,
            BlockPoolKind::Fs => self.fs_active,
            BlockPoolKind::Db => self.db_active,
        }
    }

    /// Returns configured capacity for `kind`.
    #[must_use]
    pub const fn capacity(&self, kind: BlockPoolKind) -> u32 {
        match kind {
            BlockPoolKind::Net => self.net_cap,
            BlockPoolKind::Fs => self.fs_cap,
            BlockPoolKind::Db => self.db_cap,
        }
    }

    fn slot_mut(&mut self, kind: BlockPoolKind) -> (&mut u32, &mut u32) {
        match kind {
            BlockPoolKind::Net => (&mut self.net_active, &mut self.net_cap),
            BlockPoolKind::Fs => (&mut self.fs_active, &mut self.fs_cap),
            BlockPoolKind::Db => (&mut self.db_active, &mut self.db_cap),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotDrainState {
    Idle,
    Draining,
    EscalatedPending,
    EscalatedReported,
}

#[derive(Clone, Copy, Debug)]
struct ReactorSlotMeta {
    fd_id: u32,
    cancel_deadline_ns: Option<u64>,
    lease_raw: u64,
    state: SlotDrainState,
}

impl ReactorSlotMeta {
    const EMPTY: Self = Self {
        fd_id: 0,
        cancel_deadline_ns: None,
        lease_raw: 0,
        state: SlotDrainState::Idle,
    };
}

/// Per-core tickless reactor managing `BufLease` submissions, `Draining`, and FD escalation.
#[derive(Clone, Debug)]
pub struct CoreReactor<const SLOTS: usize> {
    pool: SlabPool<SLOTS>,
    meta: [ReactorSlotMeta; SLOTS],
    wait_mode: IdleWaitMode,
    escalated_count: usize,
    stuck_fd_escalations: u32,
    slab_exhausted_events: u32,
    post_free_writes: u32,
}

impl<const SLOTS: usize> CoreReactor<SLOTS> {
    /// Creates a new per-core reactor with explicit `draining_cap` and wait primitive.
    #[must_use]
    pub const fn new(draining_cap: usize, wait_mode: IdleWaitMode) -> Self {
        Self {
            pool: SlabPool::new(draining_cap),
            meta: [ReactorSlotMeta::EMPTY; SLOTS],
            wait_mode,
            escalated_count: 0,
            stuck_fd_escalations: 0,
            slab_exhausted_events: 0,
            post_free_writes: 0,
        }
    }

    /// Always returns `0` (`G12` prohibits periodic idle timers).
    #[must_use]
    pub const fn periodic_idle_timers(&self) -> u32 {
        PERIODIC_IDLE_TIMERS
    }

    /// Always returns `false` (`G12` prohibits `SQPOLL`).
    #[must_use]
    pub const fn sqpoll_enabled(&self) -> bool {
        SQPOLL_ENABLED
    }

    /// Returns the configured tickless idle wait mode.
    #[must_use]
    pub const fn idle_wait_mode(&self) -> IdleWaitMode {
        self.wait_mode
    }

    /// Returns the number of currently `Live` I/O leases.
    #[must_use]
    pub const fn live_count(&self) -> usize {
        self.pool.live_count()
    }

    /// Returns the number of currently `Draining` I/O leases.
    #[must_use]
    pub const fn draining_count(&self) -> usize {
        self.pool.draining_count()
    }

    /// Returns the number of escalated slots awaiting `complete_escalated_fd`.
    #[must_use]
    pub const fn escalated_count(&self) -> usize {
        self.escalated_count
    }

    /// Returns `true` if any escalated slot has not yet been emitted by `sweep_stuck_drains`.
    #[must_use]
    pub fn has_unreported_escalations(&self) -> bool {
        self.meta
            .iter()
            .any(|slot| slot.state == SlotDrainState::EscalatedPending)
    }

    /// Returns total stuck-drain FD escalations performed.
    #[must_use]
    pub const fn stuck_fd_escalations(&self) -> u32 {
        self.stuck_fd_escalations
    }

    /// Returns total `SlabExhausted` backpressure events recorded.
    #[must_use]
    pub const fn slab_exhausted_events(&self) -> u32 {
        self.slab_exhausted_events
    }

    /// Returns total post-free writes observed (always `0`).
    #[must_use]
    pub const fn post_free_writes(&self) -> u32 {
        self.post_free_writes
    }

    /// Acquires an ABA-safe [`BufLease`] for `fd_id`.
    pub fn submit_io(&mut self, fd_id: u32) -> Result<BufLease, ReactorError> {
        let lease = match self.pool.acquire() {
            Ok(lease) => lease,
            Err(err) => {
                if err == LeaseError::SlabExhausted {
                    self.slab_exhausted_events = self.slab_exhausted_events.saturating_add(1);
                }
                return Err(ReactorError::Lease(err));
            }
        };
        let idx = usize::try_from(lease.index()).map_err(|_| LeaseError::InvalidSlot)?;
        self.meta[idx] = ReactorSlotMeta {
            fd_id,
            cancel_deadline_ns: None,
            lease_raw: lease.raw(),
            state: SlotDrainState::Idle,
        };
        Ok(lease)
    }

    /// Moves a `Live` `lease` into bounded `Draining` quarantine with an escalation deadline.
    pub fn cancel_io(
        &mut self,
        lease: BufLease,
        now_ns: u64,
        drain_timeout_ns: u64,
    ) -> Result<(), ReactorError> {
        if self.pool.state_of(lease)? != LeaseState::Live {
            return Err(ReactorError::Lease(LeaseError::NotLive));
        }
        if let Err(err) = self.pool.begin_drain(lease) {
            if err == LeaseError::SlabExhausted {
                self.slab_exhausted_events = self.slab_exhausted_events.saturating_add(1);
            }
            return Err(ReactorError::Lease(err));
        }
        let idx = usize::try_from(lease.index()).map_err(|_| LeaseError::InvalidSlot)?;
        self.meta[idx].cancel_deadline_ns = Some(now_ns.saturating_add(drain_timeout_ns));
        self.meta[idx].state = SlotDrainState::Draining;
        Ok(())
    }

    /// Completes a `Live` or non-escalated `Draining` I/O lease and advances its generation.
    pub fn complete_io(&mut self, lease: BufLease) -> Result<(), ReactorError> {
        let pool_state = self.pool.state_of(lease)?;
        let idx = usize::try_from(lease.index()).map_err(|_| LeaseError::InvalidSlot)?;
        if matches!(
            self.meta[idx].state,
            SlotDrainState::EscalatedPending | SlotDrainState::EscalatedReported
        ) {
            return Err(ReactorError::Lease(LeaseError::NotLive));
        }
        match pool_state {
            LeaseState::Live => self.pool.release_live(lease)?,
            LeaseState::Draining => self.pool.complete_drain(lease)?,
            LeaseState::Free => return Err(ReactorError::Lease(LeaseError::NotLive)),
        }
        self.meta[idx] = ReactorSlotMeta::EMPTY;
        Ok(())
    }

    /// Escalates expired `Draining` slots into quarantine and emits deduplicated `fd_id`s.
    ///
    /// Slots remain quarantined in `Draining` until the host confirms FD closure via
    /// [`Self::complete_escalated_fd`].
    pub fn sweep_stuck_drains(&mut self, now_ns: u64, escalated_fds_out: &mut [u32]) -> usize {
        // Pass 1: mark every expired Draining slot EscalatedPending.
        for idx in 0..SLOTS {
            let slot_meta = self.meta[idx];
            if slot_meta.state != SlotDrainState::Draining {
                continue;
            }
            let Some(deadline_ns) = slot_meta.cancel_deadline_ns else {
                continue;
            };
            if now_ns < deadline_ns {
                continue;
            }
            if let Some(lease) = BufLease::from_raw(slot_meta.lease_raw)
                && matches!(self.pool.state_of(lease), Ok(LeaseState::Draining))
            {
                self.meta[idx].state = SlotDrainState::EscalatedPending;
                self.stuck_fd_escalations = self.stuck_fd_escalations.saturating_add(1);
                self.escalated_count = self.escalated_count.saturating_add(1);
            }
        }

        // Pass 2: emit deduplicated fd_ids up to escalated_fds_out.len().
        let mut written = 0usize;
        for slot in &mut self.meta {
            if slot.state != SlotDrainState::EscalatedPending {
                continue;
            }
            let fd_id = slot.fd_id;
            if escalated_fds_out[..written].contains(&fd_id) {
                slot.state = SlotDrainState::EscalatedReported;
                continue;
            }
            if written < escalated_fds_out.len() {
                escalated_fds_out[written] = fd_id;
                written += 1;
                slot.state = SlotDrainState::EscalatedReported;
            }
        }
        written
    }

    /// Releases all escalated slots owned by `fd_id` after the host confirms FD closure.
    pub fn complete_escalated_fd(&mut self, fd_id: u32) -> usize {
        let mut released = 0usize;
        for idx in 0..SLOTS {
            let slot_meta = self.meta[idx];
            if slot_meta.fd_id != fd_id {
                continue;
            }
            if !matches!(
                slot_meta.state,
                SlotDrainState::EscalatedPending | SlotDrainState::EscalatedReported
            ) {
                continue;
            }
            if let Some(lease) = BufLease::from_raw(slot_meta.lease_raw)
                && self.pool.complete_drain(lease).is_ok()
            {
                self.meta[idx] = ReactorSlotMeta::EMPTY;
                self.escalated_count = self.escalated_count.saturating_sub(1);
                released += 1;
            }
        }
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_stuck_drains_escalates_zero_timestamp_zero_timeout_cancel() -> Result<(), ReactorError>
    {
        let mut reactor: CoreReactor<4> = CoreReactor::new(2, IdleWaitMode::WfiWfeTickless);
        let lease = reactor.submit_io(77)?;
        reactor.cancel_io(lease, 0, 0)?;
        assert_eq!(reactor.draining_count(), 1);

        let mut escalated = [0u32; 4];
        let count = reactor.sweep_stuck_drains(0, &mut escalated);
        assert_eq!(count, 1);
        assert_eq!(escalated[0], 77);
        assert_eq!(reactor.draining_count(), 1);
        assert_eq!(reactor.stuck_fd_escalations(), 1);
        assert_eq!(reactor.complete_escalated_fd(77), 1);
        assert_eq!(reactor.draining_count(), 0);
        Ok(())
    }
}
