/* Freestanding RP2350 link glue for the G5 post-link SRAM receipt (`cargo xtask bench sram --receipt`).
 * Binds the `probes/rp2350/main.sn` externs to the `spsc_harness.c` ring and gives one reset entry
 * that reaches both core entry points, so the link closes with zero undefined symbols.
 * Strict ISO C11. Zero dynamic allocation. Zero recursion.
 */

#include <stdint.h>

typedef struct srx_spsc srx_spsc_t;
void srx_spsc_init(srx_spsc_t *q);
int srx_spsc_try_push(srx_spsc_t *q, uint64_t value);
int srx_spsc_try_pop(srx_spsc_t *q, uint64_t *out);

uint8_t sn_core0_step(uint32_t sn_v_seq, uint64_t sn_v_payload);
uint32_t sn_core1_drain(uint32_t sn_v_limit);

/* Opaque ring storage; size matches `srx_spsc_t` (two 32-bit indices + 1024 x u64 slots). */
static _Alignas(8) unsigned char g_ring_storage[8u + 1024u * 8u];

static srx_spsc_t *ring(void) {
    return (srx_spsc_t *)(void *)g_ring_storage;
}

uint8_t spsc_push(uint32_t seq, uint64_t payload) {
    (void)seq;
    return (uint8_t)(srx_spsc_try_push(ring(), payload) != 0);
}

uint64_t spsc_pop(void) {
    uint64_t out = 0u;
    if (srx_spsc_try_pop(ring(), &out) == 0) {
        return 0u;
    }
    return out;
}

void wfe_tick(void) {
    __asm__ volatile("wfe");
}

/* Reset entry for the receipt link. Core 1 runs `sn_core1_drain`; core 0 runs `sn_core0_step`. */
void sn_rp2350_reset(void) {
    uint32_t seq = 0u;
    srx_spsc_init(ring());
    for (;;) {
        (void)sn_core0_step(seq, (uint64_t)seq + 1u);
        (void)sn_core1_drain(1u);
        seq += 1u;
    }
}
