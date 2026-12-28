#ifndef SRX_ABI_CAS_H
#define SRX_ABI_CAS_H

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

enum srx_CasStatus {
    SRX_CASSTATUS_CASOK = 0u,
    SRX_CASSTATUS_CASSTALEEPOCH = 1u,
    SRX_CASSTATUS_CASSTALEBODYHASH = 2u,
    SRX_CASSTATUS_CASSTALESIGHASH = 3u,
    SRX_CASSTATUS_CASSTALEFILEHASH = 4u,
    SRX_CASSTATUS_CASSPLITREQUIRED = 5u,
    SRX_CASSTATUS_CASCACHEEVICTNEEDED = 6u
};

enum srx_CasFixKind {
    SRX_CASFIXKIND_FIXMECHANICAL = 0u,
    SRX_CASFIXKIND_FIXSIGNATUREWIDENING = 1u,
    SRX_CASFIXKIND_FIXCAPABILITYCHANGE = 2u,
    SRX_CASFIXKIND_FIXSTALEHANDLE = 3u,
    SRX_CASFIXKIND_FIXSPLITREQUIRED = 4u,
    SRX_CASFIXKIND_FIXPQCUNSAFE = 5u
};

typedef struct srx_CasLeasePod {
    uint64_t prompt_epoch;
    uint32_t fn_index;
    uint32_t pad0;
    uint64_t body_hash64;
    uint64_t sig_hash64;
    uint64_t file_hash64;
} srx_CasLeasePod_t;
SRX_STATIC_ASSERT(sizeof(srx_CasLeasePod_t) == 40u, "srx_CasLeasePod_t size");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, prompt_epoch) == 0u, "srx_CasLeasePod_t.prompt_epoch");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, fn_index) == 8u, "srx_CasLeasePod_t.fn_index");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, pad0) == 12u, "srx_CasLeasePod_t.pad0");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, body_hash64) == 16u, "srx_CasLeasePod_t.body_hash64");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, sig_hash64) == 24u, "srx_CasLeasePod_t.sig_hash64");
SRX_STATIC_ASSERT(offsetof(srx_CasLeasePod_t, file_hash64) == 32u, "srx_CasLeasePod_t.file_hash64");

typedef struct srx_CasBatchPod {
    uint32_t batch_len;
    uint32_t max_batch;
    uint64_t total_cache_bytes;
    uint64_t max_cache_bytes;
} srx_CasBatchPod_t;
SRX_STATIC_ASSERT(sizeof(srx_CasBatchPod_t) == 24u, "srx_CasBatchPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_CasBatchPod_t, batch_len) == 0u, "srx_CasBatchPod_t.batch_len");
SRX_STATIC_ASSERT(offsetof(srx_CasBatchPod_t, max_batch) == 4u, "srx_CasBatchPod_t.max_batch");
SRX_STATIC_ASSERT(offsetof(srx_CasBatchPod_t, total_cache_bytes) == 8u, "srx_CasBatchPod_t.total_cache_bytes");
SRX_STATIC_ASSERT(offsetof(srx_CasBatchPod_t, max_cache_bytes) == 16u, "srx_CasBatchPod_t.max_cache_bytes");

typedef struct srx_CasDiagPolicyPod {
    uint32_t fix_kind;
    uint8_t auto_fixable;
    uint8_t requires_human_approval;
    uint16_t pad0;
} srx_CasDiagPolicyPod_t;
SRX_STATIC_ASSERT(sizeof(srx_CasDiagPolicyPod_t) == 8u, "srx_CasDiagPolicyPod_t size");
SRX_STATIC_ASSERT(offsetof(srx_CasDiagPolicyPod_t, fix_kind) == 0u, "srx_CasDiagPolicyPod_t.fix_kind");
SRX_STATIC_ASSERT(offsetof(srx_CasDiagPolicyPod_t, auto_fixable) == 4u, "srx_CasDiagPolicyPod_t.auto_fixable");
SRX_STATIC_ASSERT(offsetof(srx_CasDiagPolicyPod_t, requires_human_approval) == 5u, "srx_CasDiagPolicyPod_t.requires_human_approval");
SRX_STATIC_ASSERT(offsetof(srx_CasDiagPolicyPod_t, pad0) == 6u, "srx_CasDiagPolicyPod_t.pad0");

uint32_t sn_cas_max_batch_fns(void);
uint64_t sn_cas_max_cache_bytes(void);
uint32_t sn_cas_validate_batch_len(uint32_t sn_v_batch_len);
uint32_t sn_cas_check_lease(srx_CasLeasePod_t sn_v_lease, uint64_t sn_v_expect_epoch, uint64_t sn_v_expect_body, uint64_t sn_v_expect_sig, uint64_t sn_v_expect_file);
uint8_t sn_cas_needs_eviction(uint64_t sn_v_total_bytes, uint64_t sn_v_max_bytes);
uint64_t sn_cas_evict_bytes(uint64_t sn_v_total_bytes, uint64_t sn_v_entry_bytes);
srx_CasDiagPolicyPod_t sn_cas_fix_policy(uint32_t sn_v_fix_kind);
uint32_t sn_cas_exit_code_for_status(uint32_t sn_v_status);

#ifdef __cplusplus
}
#endif

#endif /* SRX_ABI_CAS_H */
