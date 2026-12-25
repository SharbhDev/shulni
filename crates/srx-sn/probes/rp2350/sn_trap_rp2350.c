/* Freestanding RP2350 & host-mock platform trap shim for srx-sn (--trap-sink=platform).
 * Strict ISO C11. Zero dynamic allocation. Portable across thumbv8m.main and riscv32imac.
 */

#include <stdatomic.h>
#include <stdint.h>

#define SN_TRAP_MAGIC 0x534E4654u /* "SNFT" */

typedef struct sn_trap_record {
    uint32_t magic;
    uint32_t fault_kind_word;
    uint32_t site_id;
    uint32_t checksum;
} sn_trap_record_t;

_Static_assert(sizeof(sn_trap_record_t) == 16u, "sn_trap_record_t must be 16 bytes");

#if (defined(__GNUC__) || defined(__clang__)) && !defined(__APPLE__) && !defined(_WIN32) && !defined(SN_TRAP_HOST_MOCK)
__attribute__((section(".noinit"), aligned(4)))
#endif
static sn_trap_record_t sn_trap_record;

static _Atomic uint32_t sn_trap_lock = 0u;

static uint32_t sn_fnv1a_32_u32(uint32_t h, uint32_t v) {
    uint32_t i = 0u;
    while (i < 4u) {
        uint32_t b = (v >> (i * 8u)) & 0xFFu;
        h ^= b;
        h *= 0x01000193u;
        i += 1u;
    }
    return h;
}

static uint32_t sn_trap_checksum(uint32_t magic, uint32_t fault_kind_word, uint32_t site_id) {
    uint32_t h = 0x811C9DC5u;
    h = sn_fnv1a_32_u32(h, magic);
    h = sn_fnv1a_32_u32(h, fault_kind_word);
    h = sn_fnv1a_32_u32(h, site_id);
    return h;
}

/* Non-_Noreturn per ISO C11 6.7.4p8 so host-mock tests can safely return. */
void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id) {
    uint32_t expected = 0u;
    if (atomic_compare_exchange_strong_explicit(
            &sn_trap_lock,
            &expected,
            1u,
            memory_order_acq_rel,
            memory_order_acquire)) {
        sn_trap_record.fault_kind_word = fault_kind_word;
        sn_trap_record.site_id = site_id;
        sn_trap_record.checksum = sn_trap_checksum(SN_TRAP_MAGIC, fault_kind_word, site_id);
        atomic_thread_fence(memory_order_release);
        sn_trap_record.magic = SN_TRAP_MAGIC;
    }
#if !defined(SN_TRAP_HOST_MOCK)
    {
        volatile uint8_t sn_halt = 1u;
        while (sn_halt != 0u) {
        }
    }
#endif
}

static void sn_trap_clear_record_volatile(void) {
    volatile uint32_t *vp = (volatile uint32_t *)&sn_trap_record;
    vp[0] = 0u;
    vp[1] = 0u;
    vp[2] = 0u;
    vp[3] = 0u;
    atomic_thread_fence(memory_order_release);
}

int sn_trap_read_and_clear_boot_record(
    uint32_t watchdog_reason,
    uint32_t *out_fault_kind_word,
    uint32_t *out_site_id) {
    int valid = 0;
    uint32_t magic = *(volatile const uint32_t *)&sn_trap_record.magic;
    atomic_thread_fence(memory_order_acquire);
    uint32_t fw = *(volatile const uint32_t *)&sn_trap_record.fault_kind_word;
    uint32_t sid = *(volatile const uint32_t *)&sn_trap_record.site_id;
    uint32_t sum = *(volatile const uint32_t *)&sn_trap_record.checksum;
    if (watchdog_reason != 0u && magic == SN_TRAP_MAGIC &&
        sum == sn_trap_checksum(magic, fw, sid)) {
        if (out_fault_kind_word != (uint32_t *)0) {
            *out_fault_kind_word = fw;
        }
        if (out_site_id != (uint32_t *)0) {
            *out_site_id = sid;
        }
        valid = 1;
    }
    sn_trap_clear_record_volatile();
    atomic_store_explicit(&sn_trap_lock, 0u, memory_order_release);
    return valid;
}
