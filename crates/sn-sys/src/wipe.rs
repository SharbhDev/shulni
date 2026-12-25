//! Canonical `#![no_std]` `#![forbid(unsafe_code)]` secret zeroization helpers (`G17.3`).
//!
//! Each helper is marked `#[inline(never)]` and pairs a `black_box` observation with a
//! `SeqCst` compiler fence so optimizing compilers cannot elide secret-wiping stores.

use core::hint::black_box;
use core::sync::atomic::{Ordering, compiler_fence};

/// Overwrites all bytes in `buf` with `0` and prevents dead-store elimination.
#[inline(never)]
pub(crate) fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let _ = black_box(buf);
    compiler_fence(Ordering::SeqCst);
}

/// Overwrites all `u16` lanes in `buf` with `0` and prevents dead-store elimination.
#[inline(never)]
pub(crate) fn zeroize_u16s(buf: &mut [u16]) {
    for w in buf.iter_mut() {
        *w = 0;
    }
    let _ = black_box(buf);
    compiler_fence(Ordering::SeqCst);
}

/// Overwrites all `u32` lanes in `buf` with `0` and prevents dead-store elimination.
#[inline(never)]
pub(crate) fn zeroize_u32s(buf: &mut [u32]) {
    for w in buf.iter_mut() {
        *w = 0;
    }
    let _ = black_box(buf);
    compiler_fence(Ordering::SeqCst);
}

/// Overwrites all `i32` lanes in `buf` with `0` and prevents dead-store elimination.
#[inline(never)]
pub(crate) fn zeroize_i32s(buf: &mut [i32]) {
    for w in buf.iter_mut() {
        *w = 0;
    }
    let _ = black_box(buf);
    compiler_fence(Ordering::SeqCst);
}

/// Overwrites all `u64` lanes in `buf` with `0` and prevents dead-store elimination.
#[inline(never)]
pub(crate) fn zeroize_u64s(buf: &mut [u64]) {
    for w in buf.iter_mut() {
        *w = 0;
    }
    let _ = black_box(buf);
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wipe_helpers_clear_all_widths() {
        let mut b = [0xA5u8; 32];
        zeroize_bytes(&mut b);
        assert!(b.iter().all(|&v| v == 0));

        let mut u16_buf = [0x5A5Au16; 16];
        zeroize_u16s(&mut u16_buf);
        assert!(u16_buf.iter().all(|&v| v == 0));

        let mut u32_buf = [0xDEAD_BEEFu32; 16];
        zeroize_u32s(&mut u32_buf);
        assert!(u32_buf.iter().all(|&v| v == 0));

        let mut i32_buf = [-12_345i32; 16];
        zeroize_i32s(&mut i32_buf);
        assert!(i32_buf.iter().all(|&v| v == 0));

        let mut u64_buf = [0x0123_4567_89AB_CDEFu64; 16];
        zeroize_u64s(&mut u64_buf);
        assert!(u64_buf.iter().all(|&v| v == 0));
    }
}
