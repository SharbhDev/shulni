//! Deterministic shadow-buffer simulation harness for [`CoreReactor`].

use sn_base::{BufLease, LeaseError};
use sn_sys::{CoreReactor, IdleWaitMode, ReactorError};

const SLOTS: usize = 16;
const DRAINING_CAP: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotOwner {
    Free,
    OwnedByKernel(u32),
    ClosingFd(u32),
}

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next() as usize) % upper
        }
    }
}

fn trace_count() -> usize {
    std::env::var("SN_SIM_TRACES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(1_000)
}

#[test]
fn reactor_shadow_simulation_zero_post_free_writes() {
    let traces = trace_count();
    let mut shadow_post_free_writes = 0u64;

    for trace_idx in 0..traces {
        let mut rng = XorShift64::new(
            0x5EED_CAFE_0000_0001u64 ^ (trace_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9),
        );
        let mut reactor = CoreReactor::<SLOTS>::new(DRAINING_CAP, IdleWaitMode::WfiWfeTickless);
        let mut owners = [SlotOwner::Free; SLOTS];
        let mut leases: [Option<BufLease>; SLOTS] = [None; SLOTS];
        let mut cancel_deadlines: [Option<u64>; SLOTS] = [None; SLOTS];
        let mut next_fd = 1u32;
        let mut now_ns = 0u64;

        for _step in 0..64 {
            now_ns = now_ns.saturating_add(rng.next() % 50);
            let op = rng.range(100);
            match op {
                0..=34 => {
                    let fd = if rng.range(4) == 0 && next_fd > 1 {
                        1 + (rng.next() as u32 % (next_fd - 1))
                    } else {
                        let f = next_fd;
                        next_fd = next_fd.wrapping_add(1).max(1);
                        f
                    };
                    if let Ok(lease) = reactor.submit_io(fd) {
                        let idx = lease.index() as usize;
                        assert_eq!(owners[idx], SlotOwner::Free);
                        owners[idx] = SlotOwner::OwnedByKernel(fd);
                        leases[idx] = Some(lease);
                        cancel_deadlines[idx] = None;
                    }
                }
                35..=59 => {
                    let idx = rng.range(SLOTS);
                    if let Some(lease) = leases[idx] {
                        let timeout = rng.next() % 40;
                        match reactor.cancel_io(lease, now_ns, timeout) {
                            Ok(()) => {
                                assert!(matches!(owners[idx], SlotOwner::OwnedByKernel(_)));
                                assert!(cancel_deadlines[idx].is_none());
                                cancel_deadlines[idx] = Some(now_ns.saturating_add(timeout));
                            }
                            Err(ReactorError::Lease(
                                LeaseError::SlabExhausted | LeaseError::NotLive,
                            )) => {}
                            Err(err) => panic!("unexpected cancel_io error: {err:?}"),
                        }
                    }
                }
                60..=79 => {
                    let idx = rng.range(SLOTS);
                    if let Some(lease) = leases[idx] {
                        match reactor.complete_io(lease) {
                            Ok(()) => {
                                if !matches!(owners[idx], SlotOwner::OwnedByKernel(_)) {
                                    shadow_post_free_writes += 1;
                                }
                                owners[idx] = SlotOwner::Free;
                                leases[idx] = None;
                                cancel_deadlines[idx] = None;
                            }
                            Err(ReactorError::Lease(LeaseError::NotLive)) => {
                                // Only allowed once a cancelled slot's deadline has expired
                                // (either EscalatedPending after truncation or EscalatedReported).
                                assert!(
                                    matches!(owners[idx], SlotOwner::ClosingFd(_))
                                        || cancel_deadlines[idx].is_some_and(|d| now_ns >= d),
                                    "NotLive returned for non-escalated slot idx={idx}"
                                );
                            }
                            Err(err) => panic!("unexpected complete_io error: {err:?}"),
                        }
                    }
                }
                80..=92 => {
                    let buf_len = 1 + rng.range(SLOTS);
                    let mut out = [0u32; SLOTS];
                    let written = reactor.sweep_stuck_drains(now_ns, &mut out[..buf_len]);
                    for i in 0..written {
                        let fd = out[i];
                        assert!(
                            !out[..i].contains(&fd),
                            "duplicate fd_id {fd} emitted in single sweep"
                        );
                        for (idx, owner) in owners.iter_mut().enumerate() {
                            if *owner == SlotOwner::OwnedByKernel(fd)
                                && cancel_deadlines[idx].is_some_and(|d| now_ns >= d)
                                && let Some(lease) = leases[idx]
                            {
                                assert_eq!(
                                    reactor.complete_io(lease),
                                    Err(ReactorError::Lease(LeaseError::NotLive))
                                );
                                *owner = SlotOwner::ClosingFd(fd);
                            }
                        }
                        let _ = reactor.complete_escalated_fd(fd);
                        for (idx, owner) in owners.iter_mut().enumerate() {
                            if *owner == SlotOwner::ClosingFd(fd) {
                                *owner = SlotOwner::Free;
                                leases[idx] = None;
                                cancel_deadlines[idx] = None;
                            }
                        }
                    }
                }
                _ => {
                    // Simulated stale completion attempt must never succeed.
                    if let Some(stale) =
                        BufLease::from_raw((rng.range(SLOTS) as u64) | (1u64 << 32))
                        && leases[stale.index() as usize] != Some(stale)
                    {
                        assert!(reactor.complete_io(stale).is_err());
                    }
                }
            }

            assert!(
                reactor.live_count() + reactor.draining_count() <= SLOTS,
                "live + draining exceeded SLOTS"
            );
            assert!(
                reactor.draining_count() <= DRAINING_CAP,
                "draining exceeded DRAINING_CAP"
            );
        }
    }

    assert_eq!(shadow_post_free_writes, 0);
}
