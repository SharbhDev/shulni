#ifndef SRX_ABI_RUNTIME_H
#define SRX_ABI_RUNTIME_H

#include <stddef.h>
#include <stdint.h>

#define SRX_ABI_VERSION 1u

#ifndef SRX_STATIC_ASSERT
#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#define SRX_STATIC_ASSERT(cond, msg) static_assert(cond, msg)
#else
#define SRX_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)
#endif
#endif

#ifndef SRX_ZERO_INIT
#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#define SRX_ZERO_INIT {}
#else
#define SRX_ZERO_INIT {0}
#endif
#endif

#ifndef SRX_SLICE_LIT
#ifdef __cplusplus
#define SRX_SLICE_LIT(len_u) srx_slice_t{0u, 0u, (len_u), 0u}
#else
#define SRX_SLICE_LIT(len_u) (srx_slice_t){0u, 0u, (len_u), 0u}
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

#ifndef SRX_SLICE_T_DEFINED
#define SRX_SLICE_T_DEFINED
typedef struct srx_slice {
    uint32_t arena_id;
    uint32_t offset;
    uint32_t len;
    uint32_t reserved;
} srx_slice_t;
SRX_STATIC_ASSERT(sizeof(srx_slice_t) == 16u, "srx_slice_t size");
SRX_STATIC_ASSERT(offsetof(srx_slice_t, offset) == 4u, "srx_slice_t offset");
#endif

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
SRX_STATIC_ASSERT(sizeof(srx_BufLeasePod_t) == 8u, "srx_BufLeasePod_t size");
SRX_STATIC_ASSERT(offsetof(srx_BufLeasePod_t, index) == 0u, "srx_BufLeasePod_t.index");
SRX_STATIC_ASSERT(offsetof(srx_BufLeasePod_t, generation) == 4u, "srx_BufLeasePod_t.generation");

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
SRX_STATIC_ASSERT(sizeof(srx_SlabStatePod_t) == 32u, "srx_SlabStatePod_t size");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, capacity) == 0u, "srx_SlabStatePod_t.capacity");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, active_count) == 4u, "srx_SlabStatePod_t.active_count");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, draining_count) == 8u, "srx_SlabStatePod_t.draining_count");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, draining_cap) == 12u, "srx_SlabStatePod_t.draining_cap");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, next_generation) == 16u, "srx_SlabStatePod_t.next_generation");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, slab_exhausted_count) == 20u, "srx_SlabStatePod_t.slab_exhausted_count");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, stuck_fd_escalations) == 24u, "srx_SlabStatePod_t.stuck_fd_escalations");
SRX_STATIC_ASSERT(offsetof(srx_SlabStatePod_t, post_free_writes) == 28u, "srx_SlabStatePod_t.post_free_writes");

typedef struct srx_LeaseSlotPod {
    uint32_t state;
    uint32_t generation;
    uint64_t cancel_deadline_ns;
    uint32_t fd_id;
    uint32_t reserved;
} srx_LeaseSlotPod_t;
SRX_STATIC_ASSERT(sizeof(srx_LeaseSlotPod_t) == 24u, "srx_LeaseSlotPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_LeaseSlotPod_t, state) == 0u, "srx_LeaseSlotPod_t.state");
SRX_STATIC_ASSERT(offsetof(srx_LeaseSlotPod_t, generation) == 4u, "srx_LeaseSlotPod_t.generation");
SRX_STATIC_ASSERT(offsetof(srx_LeaseSlotPod_t, cancel_deadline_ns) == 8u, "srx_LeaseSlotPod_t.cancel_deadline_ns");
SRX_STATIC_ASSERT(offsetof(srx_LeaseSlotPod_t, fd_id) == 16u, "srx_LeaseSlotPod_t.fd_id");
SRX_STATIC_ASSERT(offsetof(srx_LeaseSlotPod_t, reserved) == 20u, "srx_LeaseSlotPod_t.reserved");

typedef struct srx_DualChannelPod {
    uint8_t has_hook;
    uint8_t pad0;
    uint16_t pad1;
    uint32_t hook_state;
    uint64_t hook_last_ns;
    uint32_t osc_state;
    uint32_t pad2;
} srx_DualChannelPod_t;
SRX_STATIC_ASSERT(sizeof(srx_DualChannelPod_t) == 24u, "srx_DualChannelPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, has_hook) == 0u, "srx_DualChannelPod_t.has_hook");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, pad0) == 1u, "srx_DualChannelPod_t.pad0");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, pad1) == 2u, "srx_DualChannelPod_t.pad1");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, hook_state) == 4u, "srx_DualChannelPod_t.hook_state");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, hook_last_ns) == 8u, "srx_DualChannelPod_t.hook_last_ns");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, osc_state) == 16u, "srx_DualChannelPod_t.osc_state");
SRX_STATIC_ASSERT(offsetof(srx_DualChannelPod_t, pad2) == 20u, "srx_DualChannelPod_t.pad2");

typedef struct srx_ComposerGuardPod {
    uint64_t last_human_keystroke_ns;
    uint8_t prompt_empty;
    uint8_t copy_mode_active;
    uint16_t pad0;
    uint32_t pad1;
} srx_ComposerGuardPod_t;
SRX_STATIC_ASSERT(sizeof(srx_ComposerGuardPod_t) == 16u, "srx_ComposerGuardPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_ComposerGuardPod_t, last_human_keystroke_ns) == 0u, "srx_ComposerGuardPod_t.last_human_keystroke_ns");
SRX_STATIC_ASSERT(offsetof(srx_ComposerGuardPod_t, prompt_empty) == 8u, "srx_ComposerGuardPod_t.prompt_empty");
SRX_STATIC_ASSERT(offsetof(srx_ComposerGuardPod_t, copy_mode_active) == 9u, "srx_ComposerGuardPod_t.copy_mode_active");
SRX_STATIC_ASSERT(offsetof(srx_ComposerGuardPod_t, pad0) == 10u, "srx_ComposerGuardPod_t.pad0");
SRX_STATIC_ASSERT(offsetof(srx_ComposerGuardPod_t, pad1) == 12u, "srx_ComposerGuardPod_t.pad1");

typedef struct srx_PoolPartitionPod {
    uint32_t net_active;
    uint32_t net_cap;
    uint32_t fs_active;
    uint32_t fs_cap;
    uint32_t db_active;
    uint32_t db_cap;
} srx_PoolPartitionPod_t;
SRX_STATIC_ASSERT(sizeof(srx_PoolPartitionPod_t) == 24u, "srx_PoolPartitionPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, net_active) == 0u, "srx_PoolPartitionPod_t.net_active");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, net_cap) == 4u, "srx_PoolPartitionPod_t.net_cap");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, fs_active) == 8u, "srx_PoolPartitionPod_t.fs_active");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, fs_cap) == 12u, "srx_PoolPartitionPod_t.fs_cap");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, db_active) == 16u, "srx_PoolPartitionPod_t.db_active");
SRX_STATIC_ASSERT(offsetof(srx_PoolPartitionPod_t, db_cap) == 20u, "srx_PoolPartitionPod_t.db_cap");

extern uint32_t leaf_block_ffi_db_step(uint32_t sn_v_stmt_id);
extern uint32_t leaf_block_ffi_fs_sync(uint32_t sn_v_fd_id);
extern uint32_t leaf_block_ffi_net_dns(uint32_t sn_v_req_id);
extern uint32_t leaf_cancel_io_cooperative(uint32_t sn_v_fd_id, uint32_t sn_v_generation);
extern uint32_t leaf_escalate_close_fd(uint32_t sn_v_fd_id);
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

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_RUNTIME_H */
