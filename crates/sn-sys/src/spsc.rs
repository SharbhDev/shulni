//! Bounded `#![no_std]` FIFO SPSC ring buffer for `RP2350` dual-core messaging (`G11`).
//!
//! Frozen under `ADR-0009`: non-crypto control-plane features stay in `stdlib/sn-sys`.

use core::fmt;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Error returned when pushing into a full [`SpscRing`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingFull;

impl fmt::Display for RingFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SPSC ring buffer is full")
    }
}

impl core::error::Error for RingFull {}

/// Fixed-capacity FIFO single-producer single-consumer ring buffer.
#[derive(Clone, Debug)]
pub struct SpscRing<T: Copy, const CAP: usize> {
    buf: [Option<T>; CAP],
    head: usize,
    tail: usize,
    len: usize,
}

impl<T: Copy, const CAP: usize> Default for SpscRing<T, CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy, const CAP: usize> SpscRing<T, CAP> {
    /// Creates an empty ring buffer with fixed capacity `CAP`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [None; CAP],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    /// Returns the fixed capacity `CAP`.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        CAP
    }

    /// Returns the number of queued elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Reports whether the ring contains zero elements.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Reports whether the ring is full.
    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.len == CAP
    }

    /// Appends `value` at the tail, failing closed with [`RingFull`] when full.
    pub fn push(&mut self, value: T) -> Result<(), RingFull> {
        if CAP == 0 || self.len == CAP {
            return Err(RingFull);
        }
        self.buf[self.tail] = Some(value);
        self.tail = (self.tail + 1) % CAP;
        self.len += 1;
        Ok(())
    }

    /// Removes and returns the oldest queued element at the head.
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let value = self.buf[self.head].take();
        self.head = (self.head + 1) % CAP;
        self.len -= 1;
        value
    }
}

/// Lock-free `#![no_std]` SPSC ring buffer backed by `AtomicU32` slots (`G11`, Cortex-M33 safe).
///
/// Capacity `CAP` must be a non-zero power of two.
#[derive(Debug)]
pub struct AtomicSpscRing<const CAP: usize> {
    slots: [AtomicU32; CAP],
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl<const CAP: usize> Default for AtomicSpscRing<CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const CAP: usize> AtomicSpscRing<CAP> {
    /// Creates an empty lock-free ring buffer with fixed power-of-two capacity `CAP`.
    #[must_use]
    pub const fn new() -> Self {
        const {
            assert!(
                CAP >= 1 && CAP.is_power_of_two(),
                "AtomicSpscRing CAP must be a non-zero power of two"
            );
        }
        Self {
            slots: [const { AtomicU32::new(0) }; CAP],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Returns the fixed capacity `CAP`.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        CAP
    }

    /// Returns the approximate number of queued elements.
    #[must_use]
    pub fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        tail.wrapping_sub(head).min(CAP)
    }

    /// Reports whether the ring currently appears empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reports whether the ring currently appears full.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.len() >= CAP
    }

    /// Attempts to push one `u32` from the single producer, returning [`RingFull`] when full.
    pub fn try_push(&self, value: u32) -> Result<(), RingFull> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= CAP {
            return Err(RingFull);
        }
        self.slots[tail & (CAP - 1)].store(value, Ordering::Relaxed);
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Attempts to pop one `u32` from the single consumer, returning `None` when empty.
    #[must_use]
    pub fn try_pop(&self) -> Option<u32> {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let value = self.slots[head & (CAP - 1)].load(Ordering::Relaxed);
        self.head.store(head.wrapping_add(1), Ordering::Release);
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_spsc_ring_fifo_full_empty_and_bounds() {
        let ring = AtomicSpscRing::<4>::new();
        assert!(ring.is_empty());
        assert!(!ring.is_full());
        assert_eq!(ring.len(), 0);
        assert_eq!(ring.try_pop(), None);

        for v in 1..=4u32 {
            assert_eq!(ring.try_push(v), Ok(()));
            assert_eq!(ring.len(), v as usize);
        }
        assert!(ring.is_full());
        assert_eq!(ring.try_push(5), Err(RingFull));
        assert_eq!(ring.len(), 4);

        for v in 1..=4u32 {
            assert_eq!(ring.try_pop(), Some(v));
            assert_eq!(ring.len(), 4 - v as usize);
        }
        assert!(ring.is_empty());
        assert!(!ring.is_full());
        assert_eq!(ring.try_pop(), None);
    }

    #[test]
    fn atomic_spsc_ring_len_handles_wrap_around_and_clamps_stale_snapshots() {
        let ring = AtomicSpscRing::<4>::new();
        // (usize::MAX - 1) -> usize::MAX -> 0 -> 1 is 3 elements mod 2^W.
        ring.head.store(usize::MAX - 1, Ordering::Relaxed);
        ring.tail.store(1, Ordering::Relaxed);
        assert_eq!(ring.len(), 3);
        assert!(!ring.is_empty());
        assert!(!ring.is_full());

        ring.head.store(0, Ordering::Relaxed);
        ring.tail.store(7, Ordering::Relaxed);
        assert_eq!(ring.len(), 4);
        assert!(ring.is_full());
    }
}
