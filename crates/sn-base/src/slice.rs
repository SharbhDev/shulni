//! C-ABI compatible arena slices and zero-alloc fixed-capacity bump arena.

use core::fmt;
use core::mem::{offset_of, size_of};

/// Fixed-width `(arena_id, offset, len, reserved)` descriptor matching `srx_slice_t` (`16 B`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaSlice {
    pub arena_id: u32,
    pub offset: u32,
    pub len: u32,
    pub reserved: u32,
}

const _: () = {
    assert!(size_of::<ArenaSlice>() == 16);
    assert!(offset_of!(ArenaSlice, offset) == 4);
};

/// Errors returned by [`FrameArena`] allocation and slice resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliceError {
    /// Arena does not have enough free bytes for the request.
    OutOfMemory,
    /// Slice belongs to a different `arena_id`.
    WrongArena,
    /// Slice range exceeds currently allocated arena bytes.
    OutOfBounds,
    /// Requested offset or length overflows `u32` or `usize`.
    SizeOverflow,
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfMemory => f.write_str("frame arena out of memory"),
            Self::WrongArena => f.write_str("arena slice belongs to a different arena"),
            Self::OutOfBounds => f.write_str("arena slice is out of bounds"),
            Self::SizeOverflow => f.write_str("arena slice size overflows address width"),
        }
    }
}

impl core::error::Error for SliceError {}

/// Zero-alloc fixed-capacity bump arena resettable to cursor `0` between frames.
#[derive(Debug)]
pub struct FrameArena<const N: usize> {
    arena_id: u32,
    cursor: usize,
    buf: [u8; N],
}

impl<const N: usize> FrameArena<N> {
    /// Creates an empty zero-initialized arena tagged with `arena_id`.
    #[must_use]
    pub const fn new(arena_id: u32) -> Self {
        Self {
            arena_id,
            cursor: 0,
            buf: [0u8; N],
        }
    }

    /// Returns the arena identity tag.
    #[must_use]
    pub const fn arena_id(&self) -> u32 {
        self.arena_id
    }

    /// Returns the fixed byte capacity `N`.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns the number of allocated bytes since creation or last reset.
    #[must_use]
    pub const fn used(&self) -> usize {
        self.cursor
    }

    /// Returns the remaining unallocated byte capacity.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        N.saturating_sub(self.cursor)
    }

    /// Resets the allocation cursor to `0` in constant time.
    pub const fn reset(&mut self) {
        self.cursor = 0;
    }

    /// Allocates `len` zeroed bytes and returns an opaque [`ArenaSlice`] descriptor.
    pub fn alloc_zeroed(&mut self, len: usize) -> Result<ArenaSlice, SliceError> {
        let end = self
            .cursor
            .checked_add(len)
            .ok_or(SliceError::SizeOverflow)?;
        if end > N {
            return Err(SliceError::OutOfMemory);
        }
        let offset_u32 = u32::try_from(self.cursor).map_err(|_| SliceError::SizeOverflow)?;
        let len_u32 = u32::try_from(len).map_err(|_| SliceError::SizeOverflow)?;
        self.buf[self.cursor..end].fill(0);
        self.cursor = end;
        Ok(ArenaSlice {
            arena_id: self.arena_id,
            offset: offset_u32,
            len: len_u32,
            reserved: 0,
        })
    }

    /// Copies `data` into the arena and returns its [`ArenaSlice`] descriptor.
    pub fn alloc_bytes(&mut self, data: &[u8]) -> Result<ArenaSlice, SliceError> {
        let slice = self.alloc_zeroed(data.len())?;
        let dst = self.resolve_mut(slice)?;
        dst.copy_from_slice(data);
        Ok(slice)
    }

    /// Resolves an immutable byte view for `slice`, failing closed on wrong arena or bounds.
    pub fn resolve(&self, slice: ArenaSlice) -> Result<&[u8], SliceError> {
        let (start, end) = self.checked_range(slice)?;
        self.buf.get(start..end).ok_or(SliceError::OutOfBounds)
    }

    /// Resolves a mutable byte view for `slice`, failing closed on wrong arena or bounds.
    pub fn resolve_mut(&mut self, slice: ArenaSlice) -> Result<&mut [u8], SliceError> {
        let (start, end) = self.checked_range(slice)?;
        self.buf.get_mut(start..end).ok_or(SliceError::OutOfBounds)
    }

    fn checked_range(&self, slice: ArenaSlice) -> Result<(usize, usize), SliceError> {
        if slice.arena_id != self.arena_id {
            return Err(SliceError::WrongArena);
        }
        if slice.reserved != 0 {
            return Err(SliceError::OutOfBounds);
        }
        let start = usize::try_from(slice.offset).map_err(|_| SliceError::SizeOverflow)?;
        let len = usize::try_from(slice.len).map_err(|_| SliceError::SizeOverflow)?;
        let end = start.checked_add(len).ok_or(SliceError::SizeOverflow)?;
        if end > self.cursor {
            return Err(SliceError::OutOfBounds);
        }
        Ok((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_rejects_nonzero_reserved_bits() -> Result<(), SliceError> {
        let mut arena: FrameArena<64> = FrameArena::new(7);
        let mut slice = arena.alloc_bytes(b"hello")?;
        assert_eq!(arena.resolve(slice)?, b"hello");
        slice.reserved = 1;
        assert_eq!(arena.resolve(slice), Err(SliceError::OutOfBounds));
        assert_eq!(arena.resolve_mut(slice), Err(SliceError::OutOfBounds));
        Ok(())
    }
}
