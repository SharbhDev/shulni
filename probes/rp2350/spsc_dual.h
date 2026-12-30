#ifndef SN_SPSC_DUAL_H
#define SN_SPSC_DUAL_H

#include <stdint.h>

#define SRX_SPSC_DUAL_OPS UINT32_C(10000000)

typedef struct srx_spsc_receipt {
    uint32_t producer_core;
    uint32_t consumer_core;
    uint32_t pushes;
    uint32_t pops;
    uint32_t mismatches;
    uint32_t missing;
    uint32_t queue_empty;
    uint32_t ring_bytes;
    uint64_t elapsed_us;
} srx_spsc_receipt_t;

/* Supply these three operations in the platform runner. */
uint32_t srx_spsc_core_id(void);
uint64_t srx_spsc_now_us(void);
int srx_spsc_start_core1(void (*entry)(void));

int srx_spsc_run_dual_core(srx_spsc_receipt_t *receipt);

#endif
