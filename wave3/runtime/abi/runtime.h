#ifndef SRX_ABI_RUNTIME_H
#define SRX_ABI_RUNTIME_H

#include <stddef.h>
#include <stdint.h>

#define SRX_ABI_VERSION 1u

typedef struct srx_slice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_slice_t;
_Static_assert(sizeof(srx_slice_t) == 16u, "srx_slice_t size");
_Static_assert(offsetof(srx_slice_t, offset) == 4u, "srx_slice_t offset");

enum srx_SlotState {
    SRX_SLOTSTATE_SLOTFREE = 0u,
    SRX_SLOTSTATE_SLOTINFLIGHT = 1u,
    SRX_SLOTSTATE_SLOTDRAINING = 2u,
    SRX_SLOTSTATE_SLOTESCALATED = 3u
};

enum srx_CancelOutcome {
    SRX_CANCELOUTCOME_CANCELOK = 0u,
    SRX_CANCELOUTCOME_CANCELSLABEXHAUSTED = 1u,
    SRX_CANCELOUTCOME_CANCELSTALELEASE = 2u,
    SRX_CANCELOUTCOME_CANCELESCALATEDFD = 3u
};

enum srx_BlockPoolKind {
    SRX_BLOCKPOOLKIND_POOLNET = 0u,
    SRX_BLOCKPOOLKIND_POOLFS = 1u,
    SRX_BLOCKPOOLKIND_POOLDB = 2u
};

enum srx_AgentStateCode {
    SRX_AGENTSTATECODE_AGENTIDLE = 0u,
    SRX_AGENTSTATECODE_AGENTWORKING = 1u,
    SRX_AGENTSTATECODE_AGENTWAITINGINPUT = 2u,
    SRX_AGENTSTATECODE_AGENTERROR = 3u
};

enum srx_RuntimeBackend {
    SRX_RUNTIMEBACKEND_BACKENDRUST = 0u,
    SRX_RUNTIMEBACKEND_BACKENDSN = 1u
};

typedef struct srx_BufLeasePod {
    uint32_t index;
    uint32_t generation;
} srx_BufLeasePod_t;
_Static_assert(sizeof(srx_BufLeasePod_t) == 8u, "srx_BufLeasePod_t size");
_Static_assert(offsetof(srx_BufLeasePod_t, index) == 0u, "srx_BufLeasePod_t.index");
_Static_assert(offsetof(srx_BufLeasePod_t, generation) == 4u, "srx_BufLeasePod_t.generation");

typedef struct srx_SlabStatePod {
    uint32_t capacity;
    uint32_t active_count;
    uint32_t draining_count;
    uint32_t draining_cap;
    uint32_t next_generation;
    uint32_t slab_exhausted_count;
    uint32_t stuck_fd_escalations;
    uint32_t post_free_writes;
} srx_SlabStatePod_t;
_Static_assert(sizeof(srx_SlabStatePod_t) == 32u, "srx_SlabStatePod_t size");
_Static_assert(offsetof(srx_SlabStatePod_t, capacity) == 0u, "srx_SlabStatePod_t.capacity");
_Static_assert(offsetof(srx_SlabStatePod_t, active_count) == 4u, "srx_SlabStatePod_t.active_count");
_Static_assert(offsetof(srx_SlabStatePod_t, draining_count) == 8u, "srx_SlabStatePod_t.draining_count");
_Static_assert(offsetof(srx_SlabStatePod_t, draining_cap) == 12u, "srx_SlabStatePod_t.draining_cap");
_Static_assert(offsetof(srx_SlabStatePod_t, next_generation) == 16u, "srx_SlabStatePod_t.next_generation");
_Static_assert(offsetof(srx_SlabStatePod_t, slab_exhausted_count) == 20u, "srx_SlabStatePod_t.slab_exhausted_count");
_Static_assert(offsetof(srx_SlabStatePod_t, stuck_fd_escalations) == 24u, "srx_SlabStatePod_t.stuck_fd_escalations");
_Static_assert(offsetof(srx_SlabStatePod_t, post_free_writes) == 28u, "srx_SlabStatePod_t.post_free_writes");

typedef struct srx_LeaseSlotPod {
    uint32_t state;
    uint32_t generation;
    uint64_t cancel_deadline_ns;
    uint32_t fd_id;
    uint32_t reserved;
} srx_LeaseSlotPod_t;
_Static_assert(sizeof(srx_LeaseSlotPod_t) == 24u, "srx_LeaseSlotPod_t size");
_Static_assert(offsetof(srx_LeaseSlotPod_t, state) == 0u, "srx_LeaseSlotPod_t.state");
_Static_assert(offsetof(srx_LeaseSlotPod_t, generation) == 4u, "srx_LeaseSlotPod_t.generation");
_Static_assert(offsetof(srx_LeaseSlotPod_t, cancel_deadline_ns) == 8u, "srx_LeaseSlotPod_t.cancel_deadline_ns");
_Static_assert(offsetof(srx_LeaseSlotPod_t, fd_id) == 16u, "srx_LeaseSlotPod_t.fd_id");
_Static_assert(offsetof(srx_LeaseSlotPod_t, reserved) == 20u, "srx_LeaseSlotPod_t.reserved");

typedef struct srx_DualChannelPod {
    uint8_t has_hook;
    uint8_t pad0;
    uint16_t pad1;
    uint32_t hook_state;
    uint64_t hook_last_ns;
    uint32_t osc_state;
    uint32_t pad2;
} srx_DualChannelPod_t;
_Static_assert(sizeof(srx_DualChannelPod_t) == 24u, "srx_DualChannelPod_t size");
_Static_assert(offsetof(srx_DualChannelPod_t, has_hook) == 0u, "srx_DualChannelPod_t.has_hook");
_Static_assert(offsetof(srx_DualChannelPod_t, pad0) == 1u, "srx_DualChannelPod_t.pad0");
_Static_assert(offsetof(srx_DualChannelPod_t, pad1) == 2u, "srx_DualChannelPod_t.pad1");
_Static_assert(offsetof(srx_DualChannelPod_t, hook_state) == 4u, "srx_DualChannelPod_t.hook_state");
_Static_assert(offsetof(srx_DualChannelPod_t, hook_last_ns) == 8u, "srx_DualChannelPod_t.hook_last_ns");
_Static_assert(offsetof(srx_DualChannelPod_t, osc_state) == 16u, "srx_DualChannelPod_t.osc_state");
_Static_assert(offsetof(srx_DualChannelPod_t, pad2) == 20u, "srx_DualChannelPod_t.pad2");

typedef struct srx_ComposerGuardPod {
    uint64_t last_human_keystroke_ns;
    uint8_t prompt_empty;
    uint8_t copy_mode_active;
    uint16_t pad0;
    uint32_t pad1;
} srx_ComposerGuardPod_t;
_Static_assert(sizeof(srx_ComposerGuardPod_t) == 16u, "srx_ComposerGuardPod_t size");
_Static_assert(offsetof(srx_ComposerGuardPod_t, last_human_keystroke_ns) == 0u, "srx_ComposerGuardPod_t.last_human_keystroke_ns");
_Static_assert(offsetof(srx_ComposerGuardPod_t, prompt_empty) == 8u, "srx_ComposerGuardPod_t.prompt_empty");
_Static_assert(offsetof(srx_ComposerGuardPod_t, copy_mode_active) == 9u, "srx_ComposerGuardPod_t.copy_mode_active");
_Static_assert(offsetof(srx_ComposerGuardPod_t, pad0) == 10u, "srx_ComposerGuardPod_t.pad0");
_Static_assert(offsetof(srx_ComposerGuardPod_t, pad1) == 12u, "srx_ComposerGuardPod_t.pad1");

typedef struct srx_PoolPartitionPod {
    uint32_t net_active;
    uint32_t net_cap;
    uint32_t fs_active;
    uint32_t fs_cap;
    uint32_t db_active;
    uint32_t db_cap;
} srx_PoolPartitionPod_t;
_Static_assert(sizeof(srx_PoolPartitionPod_t) == 24u, "srx_PoolPartitionPod_t size");
_Static_assert(offsetof(srx_PoolPartitionPod_t, net_active) == 0u, "srx_PoolPartitionPod_t.net_active");
_Static_assert(offsetof(srx_PoolPartitionPod_t, net_cap) == 4u, "srx_PoolPartitionPod_t.net_cap");
_Static_assert(offsetof(srx_PoolPartitionPod_t, fs_active) == 8u, "srx_PoolPartitionPod_t.fs_active");
_Static_assert(offsetof(srx_PoolPartitionPod_t, fs_cap) == 12u, "srx_PoolPartitionPod_t.fs_cap");
_Static_assert(offsetof(srx_PoolPartitionPod_t, db_active) == 16u, "srx_PoolPartitionPod_t.db_active");
_Static_assert(offsetof(srx_PoolPartitionPod_t, db_cap) == 20u, "srx_PoolPartitionPod_t.db_cap");

uint8_t sn_rt_lease_matches(srx_LeaseSlotPod_t sn_v_slot, srx_BufLeasePod_t sn_v_lease);
srx_SlabStatePod_t sn_rt_slab_init(uint32_t sn_v_capacity, uint32_t sn_v_draining_cap);
uint8_t sn_rt_slab_can_acquire(srx_SlabStatePod_t sn_v_slab);
srx_SlabStatePod_t sn_rt_slab_acquire(srx_SlabStatePod_t sn_v_slab);
srx_SlabStatePod_t sn_rt_slab_begin_drain(srx_SlabStatePod_t sn_v_slab);
srx_SlabStatePod_t sn_rt_slab_finish_drain(srx_SlabStatePod_t sn_v_slab);
srx_SlabStatePod_t sn_rt_slab_record_escalation(srx_SlabStatePod_t sn_v_slab);
uint32_t sn_rt_slot_cancel_step(srx_LeaseSlotPod_t sn_v_slot, srx_BufLeasePod_t sn_v_lease, uint64_t sn_v_now_ns);
uint8_t sn_rt_pool_can_submit(srx_PoolPartitionPod_t sn_v_pools, uint32_t sn_v_kind);
uint32_t sn_rt_dispatch_block_ffi(uint32_t sn_v_kind, uint32_t sn_v_id);
uint32_t sn_rt_pty_effective_state(srx_DualChannelPod_t sn_v_status, uint64_t sn_v_now_ns);
uint8_t sn_rt_pty_composer_can_inject(srx_ComposerGuardPod_t sn_v_guard, uint64_t sn_v_now_ns);
uint32_t sn_rt_dormant_sqpoll_count(void);
uint32_t sn_rt_dormant_idle_timer_count(void);
uint32_t sn_rt_select_backend(uint8_t sn_v_prefer_sn);

#endif /* SRX_ABI_RUNTIME_H */
