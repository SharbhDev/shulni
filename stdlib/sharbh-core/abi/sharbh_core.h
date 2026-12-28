#ifndef SRX_ABI_SHARBH_CORE_H
#define SRX_ABI_SHARBH_CORE_H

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

enum srx_agent__AgentPhase {
    SRX_AGENT__AGENTPHASE_AGENT__IDLE = 0u,
    SRX_AGENT__AGENTPHASE_AGENT__PLANNING = 1u,
    SRX_AGENT__AGENTPHASE_AGENT__EXECUTING = 2u,
    SRX_AGENT__AGENTPHASE_AGENT__AWAITINGAPPROVAL = 3u,
    SRX_AGENT__AGENTPHASE_AGENT__COMPLETED = 4u,
    SRX_AGENT__AGENTPHASE_AGENT__HALTED = 5u
};

enum srx_agent__AgentError {
    SRX_AGENT__AGENTERROR_AGENT__BATCHTOOLARGE = 0u,
    SRX_AGENT__AGENTERROR_AGENT__POLICYDENIED = 1u,
    SRX_AGENT__AGENTERROR_AGENT__FUELEXHAUSTED = 2u,
    SRX_AGENT__AGENTERROR_AGENT__INVALIDTRANSITION = 3u,
    SRX_AGENT__AGENTERROR_AGENT__JOURNALFULL = 4u,
    SRX_AGENT__AGENTERROR_AGENT__JOURNALSEQUENCEMISMATCH = 5u
};

enum srx_editor__EditorError {
    SRX_EDITOR__EDITORERROR_EDITOR__INVALIDRANGE = 0u,
    SRX_EDITOR__EDITORERROR_EDITOR__BATCHTOOLARGE = 1u
};

enum srx_kit__SurfaceKind {
    SRX_KIT__SURFACEKIND_KIT__CLI = 0u,
    SRX_KIT__SURFACEKIND_KIT__TUI = 1u,
    SRX_KIT__SURFACEKIND_KIT__DESKTOP = 2u,
    SRX_KIT__SURFACEKIND_KIT__IDE = 3u,
    SRX_KIT__SURFACEKIND_KIT__WEB = 4u,
    SRX_KIT__SURFACEKIND_KIT__MOBILE = 5u
};

enum srx_kit__KitError {
    SRX_KIT__KITERROR_KIT__RSSBUDGETEXCEEDED = 0u,
    SRX_KIT__KITERROR_KIT__FRAMEBUDGETEXCEEDED = 1u,
    SRX_KIT__KITERROR_KIT__INVALIDTOKEN = 2u
};

enum srx_lint__LintKind {
    SRX_LINT__LINTKIND_LINT__PROCEDURAL = 0u,
    SRX_LINT__LINTKIND_LINT__DESCRIPTIVE = 1u
};

enum srx_lint__LintViolation {
    SRX_LINT__LINTVIOLATION_LINT__OK = 0u,
    SRX_LINT__LINTVIOLATION_LINT__SENTENCETOOLONG = 1u,
    SRX_LINT__LINTVIOLATION_LINT__NOUNCLUSTERTOOLONG = 2u,
    SRX_LINT__LINTVIOLATION_LINT__BANNEDFILLERVERB = 3u,
    SRX_LINT__LINTVIOLATION_LINT__CONTRACTIONFOUND = 4u,
    SRX_LINT__LINTVIOLATION_LINT__SECRETPREFIXLEAK = 5u
};

enum srx_sn_sys__spsc__RingError {
    SRX_SN_SYS__SPSC__RINGERROR_SN_SYS__SPSC__RINGFULL = 0u
};

enum srx_pty__PtyError {
    SRX_PTY__PTYERROR_PTY__INVALIDGRID = 0u,
    SRX_PTY__PTYERROR_PTY__QUEUEFULL = 1u
};

enum srx_sn_base__lease__LeaseState {
    SRX_SN_BASE__LEASE__LEASESTATE_SN_BASE__LEASE__FREE = 0u,
    SRX_SN_BASE__LEASE__LEASESTATE_SN_BASE__LEASE__LIVE = 1u,
    SRX_SN_BASE__LEASE__LEASESTATE_SN_BASE__LEASE__DRAINING = 2u
};

enum srx_sn_base__lease__LeaseError {
    SRX_SN_BASE__LEASE__LEASEERROR_SN_BASE__LEASE__SLABEXHAUSTED = 0u,
    SRX_SN_BASE__LEASE__LEASEERROR_SN_BASE__LEASE__STALEGENERATION = 1u,
    SRX_SN_BASE__LEASE__LEASEERROR_SN_BASE__LEASE__INVALIDSLOT = 2u,
    SRX_SN_BASE__LEASE__LEASEERROR_SN_BASE__LEASE__NOTLIVE = 3u,
    SRX_SN_BASE__LEASE__LEASEERROR_SN_BASE__LEASE__NOTDRAINING = 4u
};

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_sn_sys__reactor__IdleWaitMode {
    SRX_SN_SYS__REACTOR__IDLEWAITMODE_SN_SYS__REACTOR__WFIWFETICKLESS = 0u,
    SRX_SN_SYS__REACTOR__IDLEWAITMODE_SN_SYS__REACTOR__EPOLLKQUEUEIOCPWAIT = 1u
};

enum srx_sn_sys__reactor__BlockPoolKind {
    SRX_SN_SYS__REACTOR__BLOCKPOOLKIND_SN_SYS__REACTOR__NET = 0u,
    SRX_SN_SYS__REACTOR__BLOCKPOOLKIND_SN_SYS__REACTOR__FS = 1u,
    SRX_SN_SYS__REACTOR__BLOCKPOOLKIND_SN_SYS__REACTOR__DB = 2u
};

enum srx_sn_sys__reactor__ReactorError {
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__SLABEXHAUSTED = 0u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__STALEGENERATION = 1u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__INVALIDSLOT = 2u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__NOTLIVE = 3u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__NOTDRAINING = 4u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__POOLEXHAUSTED = 5u,
    SRX_SN_SYS__REACTOR__REACTORERROR_SN_SYS__REACTOR__POOLUNDERFLOW = 6u
};

enum srx_srxd__DaemonError {
    SRX_SRXD__DAEMONERROR_SRXD__ABIMISMATCH = 0u,
    SRX_SRXD__DAEMONERROR_SRXD__POOLEXHAUSTED = 1u,
    SRX_SRXD__DAEMONERROR_SRXD__STALESESSION = 2u,
    SRX_SRXD__DAEMONERROR_SRXD__DRAINACTIVE = 3u
};

enum srx_vcs__VcsError {
    SRX_VCS__VCSERROR_VCS__WORKTREEFULL = 0u,
    SRX_VCS__VCSERROR_VCS__UNSIGNEDCOMMIT = 1u,
    SRX_VCS__VCSERROR_VCS__FORCEPUSHMAINDENIED = 2u,
    SRX_VCS__VCSERROR_VCS__INVALIDPARENT = 3u
};

typedef struct srx_agent__AgentSession {
    uint64_t session_id;
    uint32_t remaining_fuel;
    uint64_t policy_allow_mask;
    uint32_t committed_batches;
    uint64_t phase;
    uint32_t journal_seq;
} srx_agent__AgentSession_t;
SRX_STATIC_ASSERT(sizeof(srx_agent__AgentSession_t) == 48u, "srx_agent__AgentSession_t size");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, session_id) == 0u, "srx_agent__AgentSession_t.session_id");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, remaining_fuel) == 8u, "srx_agent__AgentSession_t.remaining_fuel");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, policy_allow_mask) == 16u, "srx_agent__AgentSession_t.policy_allow_mask");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, committed_batches) == 24u, "srx_agent__AgentSession_t.committed_batches");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, phase) == 32u, "srx_agent__AgentSession_t.phase");
SRX_STATIC_ASSERT(offsetof(srx_agent__AgentSession_t, journal_seq) == 40u, "srx_agent__AgentSession_t.journal_seq");

typedef struct srx_editor__EditorEditOp {
    uint32_t start_byte;
    uint32_t end_byte;
    uint32_t insert_len;
    uint32_t lines_delta;
} srx_editor__EditorEditOp_t;
SRX_STATIC_ASSERT(sizeof(srx_editor__EditorEditOp_t) == 16u, "srx_editor__EditorEditOp_t size");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorEditOp_t, start_byte) == 0u, "srx_editor__EditorEditOp_t.start_byte");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorEditOp_t, end_byte) == 4u, "srx_editor__EditorEditOp_t.end_byte");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorEditOp_t, insert_len) == 8u, "srx_editor__EditorEditOp_t.insert_len");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorEditOp_t, lines_delta) == 12u, "srx_editor__EditorEditOp_t.lines_delta");

typedef struct srx_editor__EditorViewport {
    uint32_t first_line;
    uint32_t line_count;
    uint32_t byte_len;
    uint64_t revision;
} srx_editor__EditorViewport_t;
SRX_STATIC_ASSERT(sizeof(srx_editor__EditorViewport_t) == 24u, "srx_editor__EditorViewport_t size");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorViewport_t, first_line) == 0u, "srx_editor__EditorViewport_t.first_line");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorViewport_t, line_count) == 4u, "srx_editor__EditorViewport_t.line_count");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorViewport_t, byte_len) == 8u, "srx_editor__EditorViewport_t.byte_len");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorViewport_t, revision) == 16u, "srx_editor__EditorViewport_t.revision");

typedef struct srx_editor__EditorBufferState {
    uint32_t byte_len;
    uint32_t line_count;
    uint64_t revision;
    uint8_t dirty;
} srx_editor__EditorBufferState_t;
SRX_STATIC_ASSERT(sizeof(srx_editor__EditorBufferState_t) == 24u, "srx_editor__EditorBufferState_t size");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorBufferState_t, byte_len) == 0u, "srx_editor__EditorBufferState_t.byte_len");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorBufferState_t, line_count) == 4u, "srx_editor__EditorBufferState_t.line_count");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorBufferState_t, revision) == 8u, "srx_editor__EditorBufferState_t.revision");
SRX_STATIC_ASSERT(offsetof(srx_editor__EditorBufferState_t, dirty) == 16u, "srx_editor__EditorBufferState_t.dirty");

typedef struct srx_kit__KitBudget {
    uint64_t surface;
    uint32_t rss_kib;
    uint32_t frame_us;
    uint32_t theme_token_id;
} srx_kit__KitBudget_t;
SRX_STATIC_ASSERT(sizeof(srx_kit__KitBudget_t) == 24u, "srx_kit__KitBudget_t size");
SRX_STATIC_ASSERT(offsetof(srx_kit__KitBudget_t, surface) == 0u, "srx_kit__KitBudget_t.surface");
SRX_STATIC_ASSERT(offsetof(srx_kit__KitBudget_t, rss_kib) == 8u, "srx_kit__KitBudget_t.rss_kib");
SRX_STATIC_ASSERT(offsetof(srx_kit__KitBudget_t, frame_us) == 12u, "srx_kit__KitBudget_t.frame_us");
SRX_STATIC_ASSERT(offsetof(srx_kit__KitBudget_t, theme_token_id) == 16u, "srx_kit__KitBudget_t.theme_token_id");

typedef struct srx_lint__SentenceMetrics {
    uint64_t kind;
    uint32_t word_count;
    uint32_t max_noun_cluster;
    uint8_t has_filler_verb;
    uint8_t has_contraction;
    uint8_t has_secret_prefix;
} srx_lint__SentenceMetrics_t;
SRX_STATIC_ASSERT(sizeof(srx_lint__SentenceMetrics_t) == 24u, "srx_lint__SentenceMetrics_t size");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, kind) == 0u, "srx_lint__SentenceMetrics_t.kind");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, word_count) == 8u, "srx_lint__SentenceMetrics_t.word_count");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, max_noun_cluster) == 12u, "srx_lint__SentenceMetrics_t.max_noun_cluster");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, has_filler_verb) == 16u, "srx_lint__SentenceMetrics_t.has_filler_verb");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, has_contraction) == 17u, "srx_lint__SentenceMetrics_t.has_contraction");
SRX_STATIC_ASSERT(offsetof(srx_lint__SentenceMetrics_t, has_secret_prefix) == 18u, "srx_lint__SentenceMetrics_t.has_secret_prefix");

typedef struct srx_arr_u64_16 {
    uint64_t data[16u];
} srx_arr_u64_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u64_16_t) == 128u, "srx_arr_u64_16_t size");

typedef struct srx_sn_sys__spsc__SpscRing16 {
    srx_arr_u64_16_t buf;
    uint32_t head;
    uint32_t tail;
    uint32_t len;
} srx_sn_sys__spsc__SpscRing16_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_sys__spsc__SpscRing16_t) == 144u, "srx_sn_sys__spsc__SpscRing16_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__spsc__SpscRing16_t, buf) == 0u, "srx_sn_sys__spsc__SpscRing16_t.buf");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__spsc__SpscRing16_t, head) == 128u, "srx_sn_sys__spsc__SpscRing16_t.head");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__spsc__SpscRing16_t, tail) == 132u, "srx_sn_sys__spsc__SpscRing16_t.tail");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__spsc__SpscRing16_t, len) == 136u, "srx_sn_sys__spsc__SpscRing16_t.len");

typedef struct srx_pty__PtyTerm16 {
    uint32_t cols;
    uint32_t rows;
    uint32_t cursor_col;
    uint32_t cursor_row;
    srx_sn_sys__spsc__SpscRing16_t tx_ring;
    uint32_t dropped_ctl;
} srx_pty__PtyTerm16_t;
SRX_STATIC_ASSERT(sizeof(srx_pty__PtyTerm16_t) == 168u, "srx_pty__PtyTerm16_t size");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, cols) == 0u, "srx_pty__PtyTerm16_t.cols");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, rows) == 4u, "srx_pty__PtyTerm16_t.rows");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, cursor_col) == 8u, "srx_pty__PtyTerm16_t.cursor_col");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, cursor_row) == 12u, "srx_pty__PtyTerm16_t.cursor_row");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, tx_ring) == 16u, "srx_pty__PtyTerm16_t.tx_ring");
SRX_STATIC_ASSERT(offsetof(srx_pty__PtyTerm16_t, dropped_ctl) == 160u, "srx_pty__PtyTerm16_t.dropped_ctl");

typedef struct srx_arr_u32_16 {
    uint32_t data[16u];
} srx_arr_u32_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u32_16_t) == 64u, "srx_arr_u32_16_t size");

typedef struct srx_sn_base__lease__SlabPool16 {
    srx_arr_u32_16_t states;
    srx_arr_u32_16_t gens;
    uint32_t draining_cap;
    uint32_t live_count;
    uint32_t draining_count;
} srx_sn_base__lease__SlabPool16_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__lease__SlabPool16_t) == 140u, "srx_sn_base__lease__SlabPool16_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__lease__SlabPool16_t, states) == 0u, "srx_sn_base__lease__SlabPool16_t.states");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__lease__SlabPool16_t, gens) == 64u, "srx_sn_base__lease__SlabPool16_t.gens");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__lease__SlabPool16_t, draining_cap) == 128u, "srx_sn_base__lease__SlabPool16_t.draining_cap");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__lease__SlabPool16_t, live_count) == 132u, "srx_sn_base__lease__SlabPool16_t.live_count");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__lease__SlabPool16_t, draining_count) == 136u, "srx_sn_base__lease__SlabPool16_t.draining_count");

typedef struct srx_sn_sys__reactor__BlockFfiPools {
    uint32_t net_active;
    uint32_t net_cap;
    uint32_t fs_active;
    uint32_t fs_cap;
    uint32_t db_active;
    uint32_t db_cap;
} srx_sn_sys__reactor__BlockFfiPools_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_sys__reactor__BlockFfiPools_t) == 24u, "srx_sn_sys__reactor__BlockFfiPools_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, net_active) == 0u, "srx_sn_sys__reactor__BlockFfiPools_t.net_active");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, net_cap) == 4u, "srx_sn_sys__reactor__BlockFfiPools_t.net_cap");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, fs_active) == 8u, "srx_sn_sys__reactor__BlockFfiPools_t.fs_active");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, fs_cap) == 12u, "srx_sn_sys__reactor__BlockFfiPools_t.fs_cap");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, db_active) == 16u, "srx_sn_sys__reactor__BlockFfiPools_t.db_active");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__BlockFfiPools_t, db_cap) == 20u, "srx_sn_sys__reactor__BlockFfiPools_t.db_cap");

typedef struct srx_arr_handle_u64_16 {
    uint64_t data[16u];
} srx_arr_handle_u64_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_handle_u64_16_t) == 128u, "srx_arr_handle_u64_16_t size");

typedef struct srx_arr_u8_16 {
    uint8_t data[16u];
} srx_arr_u8_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_16_t) == 16u, "srx_arr_u8_16_t size");

typedef struct srx_sn_sys__reactor__CoreReactor16 {
    srx_sn_base__lease__SlabPool16_t pool;
    srx_arr_u32_16_t fd_ids;
    srx_arr_u64_16_t cancel_deadlines_ns;
    srx_arr_handle_u64_16_t lease_raws;
    srx_arr_u8_16_t slot_states;
    uint64_t wait_mode;
    uint32_t escalated_count;
    uint32_t stuck_fd_escalations;
    uint32_t slab_exhausted_events;
    uint32_t post_free_writes;
} srx_sn_sys__reactor__CoreReactor16_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_sys__reactor__CoreReactor16_t) == 504u, "srx_sn_sys__reactor__CoreReactor16_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, pool) == 0u, "srx_sn_sys__reactor__CoreReactor16_t.pool");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, fd_ids) == 140u, "srx_sn_sys__reactor__CoreReactor16_t.fd_ids");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, cancel_deadlines_ns) == 208u, "srx_sn_sys__reactor__CoreReactor16_t.cancel_deadlines_ns");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, lease_raws) == 336u, "srx_sn_sys__reactor__CoreReactor16_t.lease_raws");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, slot_states) == 464u, "srx_sn_sys__reactor__CoreReactor16_t.slot_states");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, wait_mode) == 480u, "srx_sn_sys__reactor__CoreReactor16_t.wait_mode");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, escalated_count) == 488u, "srx_sn_sys__reactor__CoreReactor16_t.escalated_count");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, stuck_fd_escalations) == 492u, "srx_sn_sys__reactor__CoreReactor16_t.stuck_fd_escalations");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, slab_exhausted_events) == 496u, "srx_sn_sys__reactor__CoreReactor16_t.slab_exhausted_events");
SRX_STATIC_ASSERT(offsetof(srx_sn_sys__reactor__CoreReactor16_t, post_free_writes) == 500u, "srx_sn_sys__reactor__CoreReactor16_t.post_free_writes");

typedef struct srx_srxd__DaemonState16 {
    srx_sn_base__lease__SlabPool16_t pool;
    srx_arr_u32_16_t session_kinds;
    uint32_t abi_version;
    uint32_t active_sessions;
    uint64_t total_accepted;
} srx_srxd__DaemonState16_t;
SRX_STATIC_ASSERT(sizeof(srx_srxd__DaemonState16_t) == 224u, "srx_srxd__DaemonState16_t size");
SRX_STATIC_ASSERT(offsetof(srx_srxd__DaemonState16_t, pool) == 0u, "srx_srxd__DaemonState16_t.pool");
SRX_STATIC_ASSERT(offsetof(srx_srxd__DaemonState16_t, session_kinds) == 140u, "srx_srxd__DaemonState16_t.session_kinds");
SRX_STATIC_ASSERT(offsetof(srx_srxd__DaemonState16_t, abi_version) == 204u, "srx_srxd__DaemonState16_t.abi_version");
SRX_STATIC_ASSERT(offsetof(srx_srxd__DaemonState16_t, active_sessions) == 208u, "srx_srxd__DaemonState16_t.active_sessions");
SRX_STATIC_ASSERT(offsetof(srx_srxd__DaemonState16_t, total_accepted) == 216u, "srx_srxd__DaemonState16_t.total_accepted");

typedef struct srx_vcs__VcsGraph16 {
    uint32_t active_mask;
    srx_arr_u32_16_t parent_idx;
    uint32_t commit_count;
    uint8_t require_ssh_sign;
} srx_vcs__VcsGraph16_t;
SRX_STATIC_ASSERT(sizeof(srx_vcs__VcsGraph16_t) == 76u, "srx_vcs__VcsGraph16_t size");
SRX_STATIC_ASSERT(offsetof(srx_vcs__VcsGraph16_t, active_mask) == 0u, "srx_vcs__VcsGraph16_t.active_mask");
SRX_STATIC_ASSERT(offsetof(srx_vcs__VcsGraph16_t, parent_idx) == 4u, "srx_vcs__VcsGraph16_t.parent_idx");
SRX_STATIC_ASSERT(offsetof(srx_vcs__VcsGraph16_t, commit_count) == 68u, "srx_vcs__VcsGraph16_t.commit_count");
SRX_STATIC_ASSERT(offsetof(srx_vcs__VcsGraph16_t, require_ssh_sign) == 72u, "srx_vcs__VcsGraph16_t.require_ssh_sign");

srx_agent__AgentSession_t sn_agent__agent_new(uint64_t sn_v_session_id, uint32_t sn_v_fuel, uint64_t sn_v_policy_allow_mask);
uint32_t sn_agent__agent_phase_code(uint64_t sn_v_p);
typedef struct srx_res_u32_agent__AgentError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_agent__AgentError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_agent__AgentError_t) == 16u, "srx_res_u32_agent__AgentError_t size");

srx_res_u32_agent__AgentError_t sn_agent__agent_authorize_tool(const srx_agent__AgentSession_t * sn_v_a, uint32_t sn_v_tool_bit);
srx_res_u32_agent__AgentError_t sn_agent__agent_commit_cas_batch(srx_agent__AgentSession_t * sn_v_a, uint32_t sn_v_batch_k, uint32_t sn_v_fuel_cost);
srx_res_u32_agent__AgentError_t sn_agent__agent_transition_phase(srx_agent__AgentSession_t * sn_v_a, uint64_t sn_v_next_phase);
srx_res_u32_agent__AgentError_t sn_agent__agent_record_journal_step(srx_agent__AgentSession_t * sn_v_a, uint32_t sn_v_expected_seq);
srx_editor__EditorBufferState_t sn_editor__editor_new(uint32_t sn_v_initial_bytes, uint32_t sn_v_initial_lines);
typedef struct srx_res_editor__EditorViewport_editor__EditorError {
    uint8_t is_ok;
    union {
        srx_editor__EditorViewport_t ok;
        uint64_t err;
    } data;
} srx_res_editor__EditorViewport_editor__EditorError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_editor__EditorViewport_editor__EditorError_t) == 32u, "srx_res_editor__EditorViewport_editor__EditorError_t size");

srx_res_editor__EditorViewport_editor__EditorError_t sn_editor__editor_apply_edit(srx_editor__EditorBufferState_t * sn_v_b, srx_editor__EditorEditOp_t sn_v_op);
void sn_editor__editor_mark_saved(srx_editor__EditorBufferState_t * sn_v_b);
typedef struct srx_res_u32_kit__KitError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_kit__KitError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_kit__KitError_t) == 16u, "srx_res_u32_kit__KitError_t size");

srx_res_u32_kit__KitError_t sn_kit__kit_validate_budget(const srx_kit__KitBudget_t * sn_v_b);
uint64_t sn_lint__lint_check_sentence(const srx_lint__SentenceMetrics_t * sn_v_m);
srx_sn_sys__spsc__SpscRing16_t sn_sn_sys__spsc__spsc_new(void);
uint32_t sn_sn_sys__spsc__spsc_len(const srx_sn_sys__spsc__SpscRing16_t * sn_v_r);
uint8_t sn_sn_sys__spsc__spsc_is_empty(const srx_sn_sys__spsc__SpscRing16_t * sn_v_r);
uint8_t sn_sn_sys__spsc__spsc_is_full(const srx_sn_sys__spsc__SpscRing16_t * sn_v_r);
typedef struct srx_res_u32_sn_sys__spsc__RingError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_sys__spsc__RingError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_sys__spsc__RingError_t) == 16u, "srx_res_u32_sn_sys__spsc__RingError_t size");

srx_res_u32_sn_sys__spsc__RingError_t sn_sn_sys__spsc__spsc_push(srx_sn_sys__spsc__SpscRing16_t * sn_v_r, uint64_t sn_v_value);
typedef struct srx_opt_u64 {
    uint8_t is_some;
    uint64_t value;
} srx_opt_u64_t;
SRX_STATIC_ASSERT(sizeof(srx_opt_u64_t) == 16u, "srx_opt_u64_t size");

srx_opt_u64_t sn_sn_sys__spsc__spsc_pop(srx_sn_sys__spsc__SpscRing16_t * sn_v_r);
typedef struct srx_res_pty__PtyTerm16_pty__PtyError {
    uint8_t is_ok;
    union {
        srx_pty__PtyTerm16_t ok;
        uint64_t err;
    } data;
} srx_res_pty__PtyTerm16_pty__PtyError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_pty__PtyTerm16_pty__PtyError_t) == 176u, "srx_res_pty__PtyTerm16_pty__PtyError_t size");

srx_res_pty__PtyTerm16_pty__PtyError_t sn_pty__pty_new(uint32_t sn_v_cols, uint32_t sn_v_rows);
typedef struct srx_res_u32_pty__PtyError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_pty__PtyError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_pty__PtyError_t) == 16u, "srx_res_u32_pty__PtyError_t size");

srx_res_u32_pty__PtyError_t sn_pty__pty_resize(srx_pty__PtyTerm16_t * sn_v_p, uint32_t sn_v_cols, uint32_t sn_v_rows);
srx_res_u32_pty__PtyError_t sn_pty__pty_enqueue_byte(srx_pty__PtyTerm16_t * sn_v_p, uint8_t sn_v_byte);
srx_opt_u64_t sn_pty__pty_drain_next(srx_pty__PtyTerm16_t * sn_v_p);
srx_sn_base__lease__SlabPool16_t sn_sn_base__lease__slab_new(uint32_t sn_v_draining_cap);
typedef struct srx_res_handle_u64_sn_base__lease__LeaseError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_sn_base__lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_sn_base__lease__LeaseError_t) == 16u, "srx_res_handle_u64_sn_base__lease__LeaseError_t size");

srx_res_handle_u64_sn_base__lease__LeaseError_t sn_sn_base__lease__slab_acquire(srx_sn_base__lease__SlabPool16_t * sn_v_pool);
typedef struct srx_res_sn_base__lease__LeaseState_sn_base__lease__LeaseError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__lease__LeaseState_sn_base__lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__lease__LeaseState_sn_base__lease__LeaseError_t) == 16u, "srx_res_sn_base__lease__LeaseState_sn_base__lease__LeaseError_t size");

srx_res_sn_base__lease__LeaseState_sn_base__lease__LeaseError_t sn_sn_base__lease__slab_state_of(const srx_sn_base__lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
typedef struct srx_res_u32_sn_base__lease__LeaseError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_base__lease__LeaseError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_base__lease__LeaseError_t) == 16u, "srx_res_u32_sn_base__lease__LeaseError_t size");

srx_res_u32_sn_base__lease__LeaseError_t sn_sn_base__lease__slab_begin_drain(srx_sn_base__lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
srx_res_u32_sn_base__lease__LeaseError_t sn_sn_base__lease__slab_complete_drain(srx_sn_base__lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
srx_res_u32_sn_base__lease__LeaseError_t sn_sn_base__lease__slab_release_live(srx_sn_base__lease__SlabPool16_t * sn_v_pool, uint64_t sn_v_lease);
typedef struct srx_res_u64_sn_base__math__TrapKind {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_u64_sn_base__math__TrapKind_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u64_sn_base__math__TrapKind_t) == 16u, "srx_res_u64_sn_base__math__TrapKind_t size");

srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_div_u64(uint64_t sn_v_a, uint64_t sn_v_b);
srx_res_u64_sn_base__math__TrapKind_t sn_sn_base__math__trap_rem_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_add_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_sub_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint64_t sn_sn_base__math__wrap_mul_u64(uint64_t sn_v_a, uint64_t sn_v_b);
uint32_t sn_sn_base__math__saturating_add_u32(uint32_t sn_v_a, uint32_t sn_v_b);
uint32_t sn_sn_base__math__saturating_sub_u32(uint32_t sn_v_a, uint32_t sn_v_b);
srx_sn_sys__reactor__BlockFfiPools_t sn_sn_sys__reactor__block_pools_new(uint32_t sn_v_net_cap, uint32_t sn_v_fs_cap, uint32_t sn_v_db_cap);
typedef struct srx_res_u32_sn_sys__reactor__ReactorError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_sys__reactor__ReactorError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_sys__reactor__ReactorError_t) == 16u, "srx_res_u32_sn_sys__reactor__ReactorError_t size");

srx_res_u32_sn_sys__reactor__ReactorError_t sn_sn_sys__reactor__block_pools_acquire(srx_sn_sys__reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
srx_res_u32_sn_sys__reactor__ReactorError_t sn_sn_sys__reactor__block_pools_release(srx_sn_sys__reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
uint32_t sn_sn_sys__reactor__block_pools_active(const srx_sn_sys__reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
srx_sn_sys__reactor__CoreReactor16_t sn_sn_sys__reactor__reactor_new(uint32_t sn_v_draining_cap, uint64_t sn_v_wait_mode);
typedef struct srx_res_handle_u64_sn_sys__reactor__ReactorError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_sn_sys__reactor__ReactorError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_sn_sys__reactor__ReactorError_t) == 16u, "srx_res_handle_u64_sn_sys__reactor__ReactorError_t size");

srx_res_handle_u64_sn_sys__reactor__ReactorError_t sn_sn_sys__reactor__reactor_submit_io(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint32_t sn_v_fd_id);
srx_res_u32_sn_sys__reactor__ReactorError_t sn_sn_sys__reactor__reactor_cancel_io(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_lease, uint64_t sn_v_now_ns, uint64_t sn_v_drain_timeout_ns);
srx_res_u32_sn_sys__reactor__ReactorError_t sn_sn_sys__reactor__reactor_complete_io(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_lease);
uint32_t sn_sn_sys__reactor__reactor_escalated_count(const srx_sn_sys__reactor__CoreReactor16_t * sn_v_r);
uint8_t sn_sn_sys__reactor__reactor_has_unreported_escalations(const srx_sn_sys__reactor__CoreReactor16_t * sn_v_r);
uint32_t sn_sn_sys__reactor__reactor_sweep_stuck_drains_capped(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_now_ns, srx_arr_u32_16_t * sn_v_out_fds, uint32_t sn_v_max_out);
uint32_t sn_sn_sys__reactor__reactor_sweep_stuck_drains(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_now_ns, srx_arr_u32_16_t * sn_v_out_fds);
uint32_t sn_sn_sys__reactor__reactor_complete_escalated_fd(srx_sn_sys__reactor__CoreReactor16_t * sn_v_r, uint32_t sn_v_fd_id);
srx_srxd__DaemonState16_t sn_srxd__daemon_new(void);
typedef struct srx_res_u32_srxd__DaemonError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_srxd__DaemonError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_srxd__DaemonError_t) == 16u, "srx_res_u32_srxd__DaemonError_t size");

srx_res_u32_srxd__DaemonError_t sn_srxd__daemon_verify_handshake(const srx_srxd__DaemonState16_t * sn_v_d, uint32_t sn_v_caller_abi);
typedef struct srx_res_handle_u64_srxd__DaemonError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_srxd__DaemonError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_srxd__DaemonError_t) == 16u, "srx_res_handle_u64_srxd__DaemonError_t size");

srx_res_handle_u64_srxd__DaemonError_t sn_srxd__daemon_open_session(srx_srxd__DaemonState16_t * sn_v_d, uint32_t sn_v_caller_abi, uint32_t sn_v_kind);
srx_res_u32_srxd__DaemonError_t sn_srxd__daemon_drain_session(srx_srxd__DaemonState16_t * sn_v_d, uint64_t sn_v_h);
srx_res_u32_srxd__DaemonError_t sn_srxd__daemon_finish_drain(srx_srxd__DaemonState16_t * sn_v_d, uint64_t sn_v_h);
srx_res_u32_srxd__DaemonError_t sn_srxd__daemon_close_session(srx_srxd__DaemonState16_t * sn_v_d, uint64_t sn_v_h);
srx_vcs__VcsGraph16_t sn_vcs__vcs_new(void);
typedef struct srx_res_u32_vcs__VcsError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_vcs__VcsError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_vcs__VcsError_t) == 16u, "srx_res_u32_vcs__VcsError_t size");

srx_res_u32_vcs__VcsError_t sn_vcs__vcs_open_worktree(srx_vcs__VcsGraph16_t * sn_v_g, uint32_t sn_v_slot, uint32_t sn_v_parent);
srx_res_u32_vcs__VcsError_t sn_vcs__vcs_record_commit(srx_vcs__VcsGraph16_t * sn_v_g, uint8_t sn_v_signed, uint8_t sn_v_is_main, uint8_t sn_v_force_push);
srx_res_u32_vcs__VcsError_t sn_vcs__vcs_close_worktree(srx_vcs__VcsGraph16_t * sn_v_g, uint32_t sn_v_slot);
uint32_t sn_sharbh_core_parity_suite(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SHARBH_CORE_H */
