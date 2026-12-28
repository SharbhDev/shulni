/*
 * Wave 3 srx-pty / srxd G12 cancellation runtime harness (strict ISO C11).
 * Verifies 10,000 mid-flight cancels, Draining quarantine, SlabExhausted
 * backpressure, stuck-FD escalation, BlockFfi pool isolation, and PTY guards.
 */

#include "runtime.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

SRX_STATIC_ASSERT(SRX_ABI_VERSION == 1u, "SRX_ABI_VERSION mismatch");
SRX_STATIC_ASSERT(sizeof(srx_BufLeasePod_t) == 8u, "BufLeasePod size");
SRX_STATIC_ASSERT(sizeof(srx_SlabStatePod_t) == 32u, "SlabStatePod size");
SRX_STATIC_ASSERT(sizeof(srx_LeaseSlotPod_t) == 24u, "LeaseSlotPod size");
SRX_STATIC_ASSERT(sizeof(srx_DualChannelPod_t) == 24u, "DualChannelPod size");
SRX_STATIC_ASSERT(sizeof(srx_ComposerGuardPod_t) == 16u, "ComposerGuardPod size");
SRX_STATIC_ASSERT(sizeof(srx_PoolPartitionPod_t) == 24u, "PoolPartitionPod size");

static uint32_t g_coop_cancels = 0u;
static uint32_t g_escalated_closes = 0u;
static uint32_t g_dns_calls = 0u;
static uint32_t g_fs_calls = 0u;
static uint32_t g_db_calls = 0u;

uint32_t leaf_cancel_io_cooperative(uint32_t fd_id, uint32_t generation) {
    (void)fd_id;
    (void)generation;
    g_coop_cancels += 1u;
    return 1u;
}

uint32_t leaf_escalate_close_fd(uint32_t fd_id) {
    (void)fd_id;
    g_escalated_closes += 1u;
    return 1u;
}

uint32_t leaf_block_ffi_net_dns(uint32_t req_id) {
    g_dns_calls += 1u;
    return 0x1000u + req_id;
}

uint32_t leaf_block_ffi_fs_sync(uint32_t fd_id) {
    g_fs_calls += 1u;
    return 0x2000u + fd_id;
}

uint32_t leaf_block_ffi_db_step(uint32_t stmt_id) {
    g_db_calls += 1u;
    return 0x3000u + stmt_id;
}

static int check_g12_10000_midflight_cancels(void) {
    srx_SlabStatePod_t slab = sn_rt_slab_init(8u, 4u);
    uint32_t i = 0u;
    uint32_t k = 0u;

    g_coop_cancels = 0u;
    g_escalated_closes = 0u;

    for (i = 0u; i < 10000u; ++i) {
        uint8_t *buf = NULL;
        srx_LeaseSlotPod_t slot;
        srx_BufLeasePod_t lease;
        uint32_t res = 0u;
        uint32_t gen = slab.next_generation;

        if (!sn_rt_slab_can_acquire(slab)) {
            fprintf(stderr, "slab unexpectedly full at cancel iter %u\n", i);
            return 1;
        }
        slab = sn_rt_slab_acquire(slab);

        buf = (uint8_t *)malloc(64u);
        if (buf == NULL) {
            fprintf(stderr, "malloc failed at cancel iter %u\n", i);
            return 1;
        }
        buf[0] = (uint8_t)(i & 0xffu);
        buf[63] = 0x5au;

        slot.state = SRX_SLOTSTATE_SLOTINFLIGHT;
        slot.generation = gen;
        slot.cancel_deadline_ns = 5000u;
        slot.fd_id = (i % 16u) + 3u;
        slot.reserved = 0u;

        lease.index = i % 8u;
        lease.generation = gen;

        if (!sn_rt_lease_matches(slot, lease)) {
            fprintf(stderr, "live lease rejected at iter %u\n", i);
            free(buf);
            return 1;
        }

        if ((i % 100u) == 0u && gen > 1u) {
            srx_BufLeasePod_t stale = lease;
            uint32_t before_coop = g_coop_cancels;
            stale.generation = gen - 1u;
            if (sn_rt_lease_matches(slot, stale)
                || sn_rt_slot_cancel_step(slot, stale, 100u) != SRX_CANCELOUTCOME_CANCELSTALELEASE
                || g_coop_cancels != before_coop) {
                fprintf(stderr, "stale ABA lease was not rejected at iter %u\n", i);
                free(buf);
                return 1;
            }
        }

        res = sn_rt_slot_cancel_step(slot, lease, 100u);
        if (res != SRX_CANCELOUTCOME_CANCELOK) {
            fprintf(stderr, "mid-flight cancel failed at iter %u\n", i);
            free(buf);
            return 1;
        }
        slab = sn_rt_slab_begin_drain(slab);
        slot.state = SRX_SLOTSTATE_SLOTDRAINING;

        /* Buffer stays valid while quarantined in Draining; freed only after terminal completion. */
        if (buf[63] != 0x5au || slab.draining_count != 1u || slab.active_count != 0u) {
            fprintf(stderr, "draining quarantine invariant violated at iter %u\n", i);
            free(buf);
            return 1;
        }
        slab = sn_rt_slab_finish_drain(slab);
        free(buf);

        if (slab.draining_count != 0u || slab.slab_exhausted_count != 0u) {
            fprintf(stderr, "finish_drain left dirty state at iter %u\n", i);
            return 1;
        }
    }

    if (g_coop_cancels != 10000u) {
        fprintf(stderr, "expected 10000 cooperative cancels, got %u\n", g_coop_cancels);
        return 1;
    }

    /* Draining quarantine backpressure: cap is 4; 5th begin_drain records SlabExhausted. */
    slab = sn_rt_slab_init(8u, 4u);
    for (k = 0u; k < 5u; ++k) {
        slab = sn_rt_slab_acquire(slab);
    }
    for (k = 0u; k < 4u; ++k) {
        slab = sn_rt_slab_begin_drain(slab);
    }
    if (slab.draining_count != 4u || slab.slab_exhausted_count != 0u) {
        fprintf(stderr, "unexpected draining fill state\n");
        return 1;
    }
    slab = sn_rt_slab_begin_drain(slab);
    if (slab.draining_count != 4u || slab.slab_exhausted_count != 1u) {
        fprintf(stderr, "5th draining slot did not trigger SlabExhausted\n");
        return 1;
    }
    for (k = 0u; k < 4u; ++k) {
        slab = sn_rt_slab_finish_drain(slab);
    }
    if (slab.draining_count != 0u) {
        fprintf(stderr, "failed draining quarantine back to 0\n");
        return 1;
    }

    /* Stuck-FD escalation past cancel deadline. */
    {
        srx_LeaseSlotPod_t stuck = {SRX_SLOTSTATE_SLOTDRAINING, 42u, 5000u, 9u, 0u};
        srx_BufLeasePod_t lease = {0u, 42u};
        slab = sn_rt_slab_begin_drain(slab);
        if (sn_rt_slot_cancel_step(stuck, lease, 4999u) != SRX_CANCELOUTCOME_CANCELSTALELEASE
            || g_escalated_closes != 0u) {
            fprintf(stderr, "early escalation triggered before deadline\n");
            return 1;
        }
        if (sn_rt_slot_cancel_step(stuck, lease, 5000u) != SRX_CANCELOUTCOME_CANCELESCALATEDFD
            || g_escalated_closes != 1u) {
            fprintf(stderr, "stuck-FD escalation did not fire at deadline\n");
            return 1;
        }
        slab = sn_rt_slab_record_escalation(slab);
        if (slab.stuck_fd_escalations != 1u || slab.draining_count != 0u) {
            fprintf(stderr, "escalation accounting mismatch\n");
            return 1;
        }
    }

    /* U32 wraparound hardening: active + draining overflow, generation wrap skips 0, counters saturate. */
    {
        srx_SlabStatePod_t wrap_slab = {8u, UINT32_MAX, 1u, 4u, UINT32_MAX, UINT32_MAX, UINT32_MAX, 0u};
        if (sn_rt_slab_can_acquire(wrap_slab)) {
            fprintf(stderr, "rt_slab_can_acquire wrapped active_count + draining_count\n");
            return 1;
        }
        srx_SlabStatePod_t exh = sn_rt_slab_acquire(wrap_slab);
        if (exh.slab_exhausted_count != UINT32_MAX) {
            fprintf(stderr, "slab_exhausted_count wrapped on overflow\n");
            return 1;
        }
        srx_SlabStatePod_t gen_slab = {8u, 0u, 0u, 4u, UINT32_MAX, 0u, UINT32_MAX, 0u};
        gen_slab = sn_rt_slab_acquire(gen_slab);
        if (gen_slab.next_generation != 1u) {
            fprintf(stderr, "next_generation wrapped to 0 instead of 1: %u\n", gen_slab.next_generation);
            return 1;
        }
        gen_slab = sn_rt_slab_record_escalation(gen_slab);
        if (gen_slab.stuck_fd_escalations != UINT32_MAX) {
            fprintf(stderr, "stuck_fd_escalations wrapped\n");
            return 1;
        }
    }
    return 0;
}

static int check_g12_block_ffi_isolation(void) {
    srx_PoolPartitionPod_t pools = {4u, 4u, 1u, 4u, 0u, 2u};

    if (sn_rt_pool_can_submit(pools, SRX_BLOCKPOOLKIND_POOLNET)
        || !sn_rt_pool_can_submit(pools, SRX_BLOCKPOOLKIND_POOLFS)
        || !sn_rt_pool_can_submit(pools, SRX_BLOCKPOOLKIND_POOLDB)
        || sn_rt_pool_can_submit(pools, 99u)) {
        fprintf(stderr, "BlockFfi pool partition isolation mismatch\n");
        return 1;
    }

    if (sn_rt_dispatch_block_ffi(SRX_BLOCKPOOLKIND_POOLNET, 7u) != 0x1007u
        || sn_rt_dispatch_block_ffi(SRX_BLOCKPOOLKIND_POOLFS, 8u) != 0x2008u
        || sn_rt_dispatch_block_ffi(SRX_BLOCKPOOLKIND_POOLDB, 9u) != 0x3009u
        || sn_rt_dispatch_block_ffi(99u, 1u) != 0u
        || g_dns_calls != 1u
        || g_fs_calls != 1u
        || g_db_calls != 1u) {
        fprintf(stderr, "BlockFfi dispatch mismatch\n");
        return 1;
    }
    return 0;
}

static int check_pty_dual_channel_and_composer_parity(void) {
    const uint64_t fallback_ns = 120000000000ULL;
    const uint64_t quiescence_ns = 1500000000ULL;
    srx_DualChannelPod_t no_hook = {0u, 0u, 0u, SRX_AGENTSTATECODE_AGENTWORKING, 0ULL, SRX_AGENTSTATECODE_AGENTWAITINGINPUT, 0u};
    srx_DualChannelPod_t with_hook = {1u, 0u, 0u, SRX_AGENTSTATECODE_AGENTWORKING, 1000ULL, SRX_AGENTSTATECODE_AGENTIDLE, 0u};
    srx_ComposerGuardPod_t guard = {2000ULL, 1u, 0u, 0u, 0u};
    srx_ComposerGuardPod_t non_empty = {2000ULL, 0u, 0u, 0u, 0u};
    srx_ComposerGuardPod_t copy_mode = {2000ULL, 1u, 1u, 0u, 0u};

    if (sn_rt_pty_effective_state(no_hook, 5000ULL) != SRX_AGENTSTATECODE_AGENTWAITINGINPUT
        || sn_rt_pty_effective_state(with_hook, 1000ULL + fallback_ns - 1ULL) != SRX_AGENTSTATECODE_AGENTWORKING
        || sn_rt_pty_effective_state(with_hook, 1000ULL + fallback_ns) != SRX_AGENTSTATECODE_AGENTIDLE
        || sn_rt_pty_effective_state(with_hook, 500ULL) != SRX_AGENTSTATECODE_AGENTWORKING) {
        fprintf(stderr, "DualChannelStatus parity mismatch\n");
        return 1;
    }

    if (sn_rt_pty_composer_can_inject(non_empty, 2000ULL + quiescence_ns)
        || sn_rt_pty_composer_can_inject(copy_mode, 2000ULL + quiescence_ns)
        || sn_rt_pty_composer_can_inject(guard, 2000ULL + quiescence_ns - 1ULL)
        || !sn_rt_pty_composer_can_inject(guard, 2000ULL + quiescence_ns)
        || sn_rt_pty_composer_can_inject(guard, 1000ULL)) {
        fprintf(stderr, "ComposerGuard parity mismatch\n");
        return 1;
    }

    if (sn_rt_dormant_sqpoll_count() != 0u
        || sn_rt_dormant_idle_timer_count() != 0u
        || sn_rt_select_backend(0u) != SRX_RUNTIMEBACKEND_BACKENDRUST
        || sn_rt_select_backend(1u) != SRX_RUNTIMEBACKEND_BACKENDSN) {
        fprintf(stderr, "dormant/backend invariant mismatch\n");
        return 1;
    }
    return 0;
}

int main(void) {
    if (check_g12_10000_midflight_cancels() != 0
        || check_g12_block_ffi_isolation() != 0
        || check_pty_dual_channel_and_composer_parity() != 0) {
        return 1;
    }
    printf("wave3 runtime parity ok: cancels=10000 draining+slab_exhausted+escalate+block_ffi+pty_guards verified, sqpoll=0 idle_timers=0\n");
    return 0;
}
