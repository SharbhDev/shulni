/*
 * Strict ISO C11/C23 libFuzzer harness for emitted wave4/stage2/cas.c.
 */

#include "cas.h"

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

static volatile uint64_t g_fuzz_sink = 0u;

static uint64_t read_u64_wrap(const uint8_t *data, size_t size, size_t off) {
    uint64_t v = 0u;
    size_t i = 0u;
    if (size == 0u) {
        return 0u;
    }
    for (i = 0u; i < 8u; ++i) {
        v |= (uint64_t)data[(off + i) % size] << (i * 8u);
    }
    return v;
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    srx_CasLeasePod_t lease = SRX_ZERO_INIT;
    uint64_t epoch = 0u;
    uint64_t body = 0u;
    uint64_t sig = 0u;
    uint64_t file_h = 0u;
    uint64_t total = 0u;
    uint64_t entry = 0u;
    uint64_t max_bytes = sn_cas_max_cache_bytes();
    uint64_t acc = 0u;

    if (data == NULL && size > 0u) {
        return 0;
    }

    if (sn_cas_max_batch_fns() != 4u) {
        abort();
    }

    epoch = read_u64_wrap(data, size, 0u);
    body = read_u64_wrap(data, size, 8u);
    sig = read_u64_wrap(data, size, 16u);
    file_h = read_u64_wrap(data, size, 24u);
    total = read_u64_wrap(data, size, 32u);
    entry = read_u64_wrap(data, size, 40u);

    lease.prompt_epoch = epoch;
    lease.fn_index = (size > 0u) ? (uint32_t)data[0] : 0u;
    lease.pad0 = 0u;
    lease.body_hash64 = body;
    lease.sig_hash64 = sig;
    lease.file_hash64 = file_h;

    if (sn_cas_check_lease(lease, epoch, body, sig, file_h) != SRX_CASSTATUS_CASOK) {
        abort();
    }

    acc ^= (uint64_t)sn_cas_check_lease(lease, epoch ^ 1u, body, sig, file_h);
    acc ^= (uint64_t)sn_cas_check_lease(lease, epoch, body ^ 1u, sig, file_h);
    acc ^= (uint64_t)sn_cas_check_lease(lease, epoch, body, sig ^ 1u, file_h);
    acc ^= (uint64_t)sn_cas_check_lease(lease, epoch, body, sig, file_h ^ 1u);

    if (sn_cas_evict_bytes(total, entry) > total) {
        abort();
    }

    acc ^= (uint64_t)sn_cas_needs_eviction(total, max_bytes);
    if (size > 0u) {
        uint32_t kind = (uint32_t)(data[0] % 8u);
        srx_CasDiagPolicyPod_t pol = sn_cas_fix_policy(kind);
        acc ^= (uint64_t)pol.fix_kind + (uint64_t)pol.auto_fixable +
               (uint64_t)pol.requires_human_approval;
        acc ^= (uint64_t)sn_cas_validate_batch_len((uint32_t)data[0]);
        acc ^= (uint64_t)sn_cas_exit_code_for_status((uint32_t)(data[0] % 10u));
    }

    g_fuzz_sink ^= acc;
    return 0;
}
