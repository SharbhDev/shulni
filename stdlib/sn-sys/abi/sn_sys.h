#ifndef SRX_ABI_SN_SYS_H
#define SRX_ABI_SN_SYS_H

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

enum srx_sn_base__crypto__CryptoSuite {
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__X25519MLKEM768 = 0u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__XWING = 1u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__MLDSA65ED25519SHA512 = 2u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__SLHDSAVERIFYONLY = 3u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__XCHACHA20POLY1305 = 4u,
    SRX_SN_BASE__CRYPTO__CRYPTOSUITE_SN_BASE__CRYPTO__AES256GCMSIVHOSTONLY = 5u
};

enum srx_sn_base__crypto__TargetProfile {
    SRX_SN_BASE__CRYPTO__TARGETPROFILE_SN_BASE__CRYPTO__HOST = 0u,
    SRX_SN_BASE__CRYPTO__TARGETPROFILE_SN_BASE__CRYPTO__MCURP2350 = 1u
};

enum srx_sn_base__crypto__CryptoError {
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDDOMAINTAG = 0u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__BUFFERTOOSMALL = 1u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__VERIFICATIONFAILED = 2u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__ENTROPYFAULT = 3u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__VAULTEXHAUSTED = 4u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__MCUSUITEFORBIDDEN = 5u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__DOWNGRADEREJECTED = 6u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDHANDLE = 7u,
    SRX_SN_BASE__CRYPTO__CRYPTOERROR_SN_BASE__CRYPTO__INVALIDENVELOPEVERSION = 8u
};

enum srx_entropy__SiliconStepping {
    SRX_ENTROPY__SILICONSTEPPING_ENTROPY__HOSTOS = 0u,
    SRX_ENTROPY__SILICONSTEPPING_ENTROPY__RP2350A2 = 1u,
    SRX_ENTROPY__SILICONSTEPPING_ENTROPY__RP2350A4 = 2u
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

enum srx_reactor__IdleWaitMode {
    SRX_REACTOR__IDLEWAITMODE_REACTOR__WFIWFETICKLESS = 0u,
    SRX_REACTOR__IDLEWAITMODE_REACTOR__EPOLLKQUEUEIOCPWAIT = 1u
};

enum srx_reactor__BlockPoolKind {
    SRX_REACTOR__BLOCKPOOLKIND_REACTOR__NET = 0u,
    SRX_REACTOR__BLOCKPOOLKIND_REACTOR__FS = 1u,
    SRX_REACTOR__BLOCKPOOLKIND_REACTOR__DB = 2u
};

enum srx_reactor__ReactorError {
    SRX_REACTOR__REACTORERROR_REACTOR__SLABEXHAUSTED = 0u,
    SRX_REACTOR__REACTORERROR_REACTOR__STALEGENERATION = 1u,
    SRX_REACTOR__REACTORERROR_REACTOR__INVALIDSLOT = 2u,
    SRX_REACTOR__REACTORERROR_REACTOR__NOTLIVE = 3u,
    SRX_REACTOR__REACTORERROR_REACTOR__NOTDRAINING = 4u,
    SRX_REACTOR__REACTORERROR_REACTOR__POOLEXHAUSTED = 5u,
    SRX_REACTOR__REACTORERROR_REACTOR__POOLUNDERFLOW = 6u
};

enum srx_sn_base__math__TrapKind {
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__ADDOVERFLOW = 0u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__SUBUNDERFLOW = 1u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__MULOVERFLOW = 2u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVBYZERO = 3u,
    SRX_SN_BASE__MATH__TRAPKIND_SN_BASE__MATH__DIVOVERFLOW = 4u
};

enum srx_spsc__RingError {
    SRX_SPSC__RINGERROR_SPSC__RINGFULL = 0u
};

typedef struct srx_arr_u8_6 {
    uint8_t data[6u];
} srx_arr_u8_6_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_6_t) == 6u, "srx_arr_u8_6_t size");

typedef struct srx_arr_u8_2 {
    uint8_t data[2u];
} srx_arr_u8_2_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_2_t) == 2u, "srx_arr_u8_2_t size");

typedef struct srx_sn_base__crypto__PqcSuiteMeta {
    uint32_t abi_version;
    uint32_t client_share_bytes;
    uint32_t server_share_bytes;
    uint32_t xwing_label_len;
    srx_arr_u8_6_t xwing_label;
    srx_arr_u8_2_t reserved;
} srx_sn_base__crypto__PqcSuiteMeta_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcSuiteMeta_t) == 24u, "srx_sn_base__crypto__PqcSuiteMeta_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, abi_version) == 0u, "srx_sn_base__crypto__PqcSuiteMeta_t.abi_version");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, client_share_bytes) == 4u, "srx_sn_base__crypto__PqcSuiteMeta_t.client_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, server_share_bytes) == 8u, "srx_sn_base__crypto__PqcSuiteMeta_t.server_share_bytes");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, xwing_label_len) == 12u, "srx_sn_base__crypto__PqcSuiteMeta_t.xwing_label_len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, xwing_label) == 16u, "srx_sn_base__crypto__PqcSuiteMeta_t.xwing_label");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcSuiteMeta_t, reserved) == 22u, "srx_sn_base__crypto__PqcSuiteMeta_t.reserved");

typedef struct srx_arr_u8_4 {
    uint8_t data[4u];
} srx_arr_u8_4_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_4_t) == 4u, "srx_arr_u8_4_t size");

typedef struct srx_sn_base__crypto__PqcEnvelopeHeader {
    srx_arr_u8_4_t magic;
    uint16_t version;
    uint16_t suite_id;
    uint64_t key_id;
    uint32_t aad_len;
    uint32_t ct_len;
} srx_sn_base__crypto__PqcEnvelopeHeader_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcEnvelopeHeader_t) == 24u, "srx_sn_base__crypto__PqcEnvelopeHeader_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, magic) == 0u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.magic");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, version) == 4u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.version");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, suite_id) == 6u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.suite_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, key_id) == 8u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.key_id");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, aad_len) == 16u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.aad_len");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcEnvelopeHeader_t, ct_len) == 20u, "srx_sn_base__crypto__PqcEnvelopeHeader_t.ct_len");

typedef struct srx_sn_base__crypto__PqcVersionFloor {
    uint16_t min_version;
} srx_sn_base__crypto__PqcVersionFloor_t;
SRX_STATIC_ASSERT(sizeof(srx_sn_base__crypto__PqcVersionFloor_t) == 2u, "srx_sn_base__crypto__PqcVersionFloor_t size");
SRX_STATIC_ASSERT(offsetof(srx_sn_base__crypto__PqcVersionFloor_t, min_version) == 0u, "srx_sn_base__crypto__PqcVersionFloor_t.min_version");

typedef struct srx_entropy__EntropyHealth {
    uint64_t stepping;
    uint32_t rct_cutoff;
    uint8_t rct_has_last;
    uint8_t rct_last;
    uint32_t rct_run_len;
    uint32_t apt_cutoff;
    uint8_t apt_has_ref;
    uint8_t apt_ref;
    uint32_t apt_window_count;
    uint32_t apt_matches;
    uint32_t startup_samples;
    uint32_t startup_target;
    uint64_t bytes_since_reseed;
    uint8_t power_loss_reseed_required;
    uint8_t faulted;
} srx_entropy__EntropyHealth_t;
SRX_STATIC_ASSERT(sizeof(srx_entropy__EntropyHealth_t) == 64u, "srx_entropy__EntropyHealth_t size");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, stepping) == 0u, "srx_entropy__EntropyHealth_t.stepping");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, rct_cutoff) == 8u, "srx_entropy__EntropyHealth_t.rct_cutoff");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, rct_has_last) == 12u, "srx_entropy__EntropyHealth_t.rct_has_last");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, rct_last) == 13u, "srx_entropy__EntropyHealth_t.rct_last");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, rct_run_len) == 16u, "srx_entropy__EntropyHealth_t.rct_run_len");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, apt_cutoff) == 20u, "srx_entropy__EntropyHealth_t.apt_cutoff");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, apt_has_ref) == 24u, "srx_entropy__EntropyHealth_t.apt_has_ref");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, apt_ref) == 25u, "srx_entropy__EntropyHealth_t.apt_ref");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, apt_window_count) == 28u, "srx_entropy__EntropyHealth_t.apt_window_count");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, apt_matches) == 32u, "srx_entropy__EntropyHealth_t.apt_matches");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, startup_samples) == 36u, "srx_entropy__EntropyHealth_t.startup_samples");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, startup_target) == 40u, "srx_entropy__EntropyHealth_t.startup_target");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, bytes_since_reseed) == 48u, "srx_entropy__EntropyHealth_t.bytes_since_reseed");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, power_loss_reseed_required) == 56u, "srx_entropy__EntropyHealth_t.power_loss_reseed_required");
SRX_STATIC_ASSERT(offsetof(srx_entropy__EntropyHealth_t, faulted) == 57u, "srx_entropy__EntropyHealth_t.faulted");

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

typedef struct srx_reactor__BlockFfiPools {
    uint32_t net_active;
    uint32_t net_cap;
    uint32_t fs_active;
    uint32_t fs_cap;
    uint32_t db_active;
    uint32_t db_cap;
} srx_reactor__BlockFfiPools_t;
SRX_STATIC_ASSERT(sizeof(srx_reactor__BlockFfiPools_t) == 24u, "srx_reactor__BlockFfiPools_t size");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, net_active) == 0u, "srx_reactor__BlockFfiPools_t.net_active");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, net_cap) == 4u, "srx_reactor__BlockFfiPools_t.net_cap");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, fs_active) == 8u, "srx_reactor__BlockFfiPools_t.fs_active");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, fs_cap) == 12u, "srx_reactor__BlockFfiPools_t.fs_cap");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, db_active) == 16u, "srx_reactor__BlockFfiPools_t.db_active");
SRX_STATIC_ASSERT(offsetof(srx_reactor__BlockFfiPools_t, db_cap) == 20u, "srx_reactor__BlockFfiPools_t.db_cap");

typedef struct srx_arr_u64_16 {
    uint64_t data[16u];
} srx_arr_u64_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u64_16_t) == 128u, "srx_arr_u64_16_t size");

typedef struct srx_arr_handle_u64_16 {
    uint64_t data[16u];
} srx_arr_handle_u64_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_handle_u64_16_t) == 128u, "srx_arr_handle_u64_16_t size");

typedef struct srx_arr_u8_16 {
    uint8_t data[16u];
} srx_arr_u8_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u8_16_t) == 16u, "srx_arr_u8_16_t size");

typedef struct srx_reactor__CoreReactor16 {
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
} srx_reactor__CoreReactor16_t;
SRX_STATIC_ASSERT(sizeof(srx_reactor__CoreReactor16_t) == 504u, "srx_reactor__CoreReactor16_t size");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, pool) == 0u, "srx_reactor__CoreReactor16_t.pool");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, fd_ids) == 140u, "srx_reactor__CoreReactor16_t.fd_ids");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, cancel_deadlines_ns) == 208u, "srx_reactor__CoreReactor16_t.cancel_deadlines_ns");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, lease_raws) == 336u, "srx_reactor__CoreReactor16_t.lease_raws");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, slot_states) == 464u, "srx_reactor__CoreReactor16_t.slot_states");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, wait_mode) == 480u, "srx_reactor__CoreReactor16_t.wait_mode");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, escalated_count) == 488u, "srx_reactor__CoreReactor16_t.escalated_count");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, stuck_fd_escalations) == 492u, "srx_reactor__CoreReactor16_t.stuck_fd_escalations");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, slab_exhausted_events) == 496u, "srx_reactor__CoreReactor16_t.slab_exhausted_events");
SRX_STATIC_ASSERT(offsetof(srx_reactor__CoreReactor16_t, post_free_writes) == 500u, "srx_reactor__CoreReactor16_t.post_free_writes");

typedef struct srx_spsc__SpscRing16 {
    srx_arr_u64_16_t buf;
    uint32_t head;
    uint32_t tail;
    uint32_t len;
} srx_spsc__SpscRing16_t;
SRX_STATIC_ASSERT(sizeof(srx_spsc__SpscRing16_t) == 144u, "srx_spsc__SpscRing16_t size");
SRX_STATIC_ASSERT(offsetof(srx_spsc__SpscRing16_t, buf) == 0u, "srx_spsc__SpscRing16_t.buf");
SRX_STATIC_ASSERT(offsetof(srx_spsc__SpscRing16_t, head) == 128u, "srx_spsc__SpscRing16_t.head");
SRX_STATIC_ASSERT(offsetof(srx_spsc__SpscRing16_t, tail) == 132u, "srx_spsc__SpscRing16_t.tail");
SRX_STATIC_ASSERT(offsetof(srx_spsc__SpscRing16_t, len) == 136u, "srx_spsc__SpscRing16_t.len");

typedef struct srx_arr_u16_16 {
    uint16_t data[16u];
} srx_arr_u16_16_t;
SRX_STATIC_ASSERT(sizeof(srx_arr_u16_16_t) == 32u, "srx_arr_u16_16_t size");

typedef struct srx_vault__McuVault8 {
    srx_sn_base__lease__SlabPool16_t pool;
    srx_entropy__EntropyHealth_t entropy;
    srx_sn_base__crypto__PqcVersionFloor_t floor;
    uint64_t profile;
    srx_arr_u16_16_t slot_suites;
    srx_arr_u32_16_t slot_task_ids;
    srx_arr_handle_u64_16_t slot_handles;
    uint32_t active_keys;
    uint32_t revoked_count;
} srx_vault__McuVault8_t;
SRX_STATIC_ASSERT(sizeof(srx_vault__McuVault8_t) == 456u, "srx_vault__McuVault8_t size");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, pool) == 0u, "srx_vault__McuVault8_t.pool");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, entropy) == 144u, "srx_vault__McuVault8_t.entropy");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, floor) == 208u, "srx_vault__McuVault8_t.floor");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, profile) == 216u, "srx_vault__McuVault8_t.profile");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, slot_suites) == 224u, "srx_vault__McuVault8_t.slot_suites");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, slot_task_ids) == 256u, "srx_vault__McuVault8_t.slot_task_ids");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, slot_handles) == 320u, "srx_vault__McuVault8_t.slot_handles");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, active_keys) == 448u, "srx_vault__McuVault8_t.active_keys");
SRX_STATIC_ASSERT(offsetof(srx_vault__McuVault8_t, revoked_count) == 452u, "srx_vault__McuVault8_t.revoked_count");

srx_sn_base__crypto__PqcSuiteMeta_t sn_sn_base__crypto__suite_metadata(void);
uint16_t sn_sn_base__crypto__suite_wire_id(uint64_t sn_v_suite);
typedef struct srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t) == 16u, "srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t size");

srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__suite_from_wire_id(uint16_t sn_v_id);
typedef struct srx_res_u32_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_sn_base__crypto__CryptoError_t) == 16u, "srx_res_u32_sn_base__crypto__CryptoError_t size");

srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_suite_for_profile(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_sign_suite(uint64_t sn_v_suite, uint64_t sn_v_profile);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_x25519_mlkem768_shares(uint32_t sn_v_client_len, uint32_t sn_v_server_len);
srx_sn_base__crypto__PqcEnvelopeHeader_t sn_sn_base__crypto__envelope_header_new(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__envelope_header_validate(const srx_sn_base__crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile);
srx_sn_base__crypto__PqcVersionFloor_t sn_sn_base__crypto__version_floor_new_v1(void);
typedef struct srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        srx_sn_base__crypto__PqcVersionFloor_t ok;
        uint64_t err;
    } data;
} srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t) == 16u, "srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t size");

srx_res_sn_base__crypto__PqcVersionFloor_sn_base__crypto__CryptoError_t sn_sn_base__crypto__version_floor_from_persisted(uint16_t sn_v_min_version);
uint16_t sn_sn_base__crypto__version_floor_min(const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_sn_base__crypto__version_floor_latch_v2(srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
uint16_t sn_sn_base__crypto__version_floor_observe_caps(srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor, uint64_t sn_v_cap_flags);
typedef struct srx_res_u16_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint16_t ok;
        uint64_t err;
    } data;
} srx_res_u16_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u16_sn_base__crypto__CryptoError_t) == 16u, "srx_res_u16_sn_base__crypto__CryptoError_t size");

srx_res_u16_sn_base__crypto__CryptoError_t sn_sn_base__crypto__version_floor_check(const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor, uint16_t sn_v_version);
srx_sn_base__crypto__PqcEnvelopeHeader_t sn_sn_base__crypto__envelope_header_new_v2(uint64_t sn_v_suite, uint64_t sn_v_key_id, uint32_t sn_v_aad_len, uint32_t sn_v_ct_len);
srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_sn_base__crypto__envelope_header_validate_with_floor(const srx_sn_base__crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint64_t sn_v_profile, const srx_sn_base__crypto__PqcVersionFloor_t * sn_v_floor);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_slhdsa_192s_wire(uint32_t sn_v_pk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
srx_res_u32_sn_base__crypto__CryptoError_t sn_sn_base__crypto__validate_compsig_wire(uint32_t sn_v_vk_len, uint32_t sn_v_sig_len, uint32_t sn_v_ctx_len);
uint32_t sn_entropy__stepping_startup_target(uint64_t sn_v_s);
srx_entropy__EntropyHealth_t sn_entropy__entropy_new(uint64_t sn_v_stepping);
typedef struct srx_res_entropy__EntropyHealth_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        srx_entropy__EntropyHealth_t ok;
        uint64_t err;
    } data;
} srx_res_entropy__EntropyHealth_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_entropy__EntropyHealth_sn_base__crypto__CryptoError_t) == 72u, "srx_res_entropy__EntropyHealth_sn_base__crypto__CryptoError_t size");

srx_res_entropy__EntropyHealth_sn_base__crypto__CryptoError_t sn_entropy__entropy_with_cutoffs(uint64_t sn_v_stepping, uint32_t sn_v_rct_cutoff, uint32_t sn_v_apt_cutoff);
uint8_t sn_entropy__entropy_is_ready(const srx_entropy__EntropyHealth_t * sn_v_e);
srx_res_u32_sn_base__crypto__CryptoError_t sn_entropy__entropy_feed_raw_sample(srx_entropy__EntropyHealth_t * sn_v_e, uint8_t sn_v_sample);
void sn_entropy__entropy_notify_power_loss(srx_entropy__EntropyHealth_t * sn_v_e);
void sn_entropy__entropy_reset_and_reseed(srx_entropy__EntropyHealth_t * sn_v_e);
srx_res_u32_sn_base__crypto__CryptoError_t sn_entropy__entropy_consume_budget(srx_entropy__EntropyHealth_t * sn_v_e, uint64_t sn_v_out_len);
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
srx_reactor__BlockFfiPools_t sn_reactor__block_pools_new(uint32_t sn_v_net_cap, uint32_t sn_v_fs_cap, uint32_t sn_v_db_cap);
typedef struct srx_res_u32_reactor__ReactorError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_reactor__ReactorError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_reactor__ReactorError_t) == 16u, "srx_res_u32_reactor__ReactorError_t size");

srx_res_u32_reactor__ReactorError_t sn_reactor__block_pools_acquire(srx_reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
srx_res_u32_reactor__ReactorError_t sn_reactor__block_pools_release(srx_reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
uint32_t sn_reactor__block_pools_active(const srx_reactor__BlockFfiPools_t * sn_v_p, uint64_t sn_v_kind);
srx_reactor__CoreReactor16_t sn_reactor__reactor_new(uint32_t sn_v_draining_cap, uint64_t sn_v_wait_mode);
typedef struct srx_res_handle_u64_reactor__ReactorError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_reactor__ReactorError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_reactor__ReactorError_t) == 16u, "srx_res_handle_u64_reactor__ReactorError_t size");

srx_res_handle_u64_reactor__ReactorError_t sn_reactor__reactor_submit_io(srx_reactor__CoreReactor16_t * sn_v_r, uint32_t sn_v_fd_id);
srx_res_u32_reactor__ReactorError_t sn_reactor__reactor_cancel_io(srx_reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_lease, uint64_t sn_v_now_ns, uint64_t sn_v_drain_timeout_ns);
srx_res_u32_reactor__ReactorError_t sn_reactor__reactor_complete_io(srx_reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_lease);
uint32_t sn_reactor__reactor_escalated_count(const srx_reactor__CoreReactor16_t * sn_v_r);
uint8_t sn_reactor__reactor_has_unreported_escalations(const srx_reactor__CoreReactor16_t * sn_v_r);
uint32_t sn_reactor__reactor_sweep_stuck_drains_capped(srx_reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_now_ns, srx_arr_u32_16_t * sn_v_out_fds, uint32_t sn_v_max_out);
uint32_t sn_reactor__reactor_sweep_stuck_drains(srx_reactor__CoreReactor16_t * sn_v_r, uint64_t sn_v_now_ns, srx_arr_u32_16_t * sn_v_out_fds);
uint32_t sn_reactor__reactor_complete_escalated_fd(srx_reactor__CoreReactor16_t * sn_v_r, uint32_t sn_v_fd_id);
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
srx_spsc__SpscRing16_t sn_spsc__spsc_new(void);
uint32_t sn_spsc__spsc_len(const srx_spsc__SpscRing16_t * sn_v_r);
uint8_t sn_spsc__spsc_is_empty(const srx_spsc__SpscRing16_t * sn_v_r);
uint8_t sn_spsc__spsc_is_full(const srx_spsc__SpscRing16_t * sn_v_r);
typedef struct srx_res_u32_spsc__RingError {
    uint8_t is_ok;
    union {
        uint32_t ok;
        uint64_t err;
    } data;
} srx_res_u32_spsc__RingError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_u32_spsc__RingError_t) == 16u, "srx_res_u32_spsc__RingError_t size");

srx_res_u32_spsc__RingError_t sn_spsc__spsc_push(srx_spsc__SpscRing16_t * sn_v_r, uint64_t sn_v_value);
typedef struct srx_opt_u64 {
    uint8_t is_some;
    uint64_t value;
} srx_opt_u64_t;
SRX_STATIC_ASSERT(sizeof(srx_opt_u64_t) == 16u, "srx_opt_u64_t size");

srx_opt_u64_t sn_spsc__spsc_pop(srx_spsc__SpscRing16_t * sn_v_r);
srx_vault__McuVault8_t sn_vault__vault_new(uint64_t sn_v_profile, uint64_t sn_v_stepping);
srx_res_u32_sn_base__crypto__CryptoError_t sn_vault__vault_feed_entropy(srx_vault__McuVault8_t * sn_v_v, uint8_t sn_v_sample);
uint8_t sn_vault__vault_is_ready(const srx_vault__McuVault8_t * sn_v_v);
uint16_t sn_vault__vault_min_envelope_version(const srx_vault__McuVault8_t * sn_v_v);
uint16_t sn_vault__vault_observe_caps(srx_vault__McuVault8_t * sn_v_v, uint64_t sn_v_cap_flags);
typedef struct srx_res_handle_u64_sn_base__crypto__CryptoError {
    uint8_t is_ok;
    union {
        uint64_t ok;
        uint64_t err;
    } data;
} srx_res_handle_u64_sn_base__crypto__CryptoError_t;
SRX_STATIC_ASSERT(sizeof(srx_res_handle_u64_sn_base__crypto__CryptoError_t) == 16u, "srx_res_handle_u64_sn_base__crypto__CryptoError_t size");

srx_res_handle_u64_sn_base__crypto__CryptoError_t sn_vault__vault_keygen_handle(srx_vault__McuVault8_t * sn_v_v, uint64_t sn_v_suite, uint32_t sn_v_task_id);
srx_res_u32_sn_base__crypto__CryptoError_t sn_vault__vault_authorize_sign(const srx_vault__McuVault8_t * sn_v_v, uint64_t sn_v_handle, uint64_t sn_v_suite);
srx_res_u32_sn_base__crypto__CryptoError_t sn_vault__vault_revoke_slot(srx_vault__McuVault8_t * sn_v_v, uint64_t sn_v_handle);
srx_res_sn_base__crypto__CryptoSuite_sn_base__crypto__CryptoError_t sn_vault__vault_open_envelope_header(srx_vault__McuVault8_t * sn_v_v, const srx_sn_base__crypto__PqcEnvelopeHeader_t * sn_v_hdr, uint8_t sn_v_auth_ok);
void sn_vault__vault_notify_power_loss(srx_vault__McuVault8_t * sn_v_v);
uint32_t sn_sn_sys_parity_suite(void);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_SN_SYS_H */
