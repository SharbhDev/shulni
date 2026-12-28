/*
 * G5/G11 RP2350 dual-core lock-free SPSC ring buffer harness (ISO C11).
 * Strict ISO C11: compile with -std=c11 -pedantic-errors -Werror -ffp-contract=off.
 */

#ifdef __cplusplus
#include <atomic>
#else
#include <stdatomic.h>
#endif
#include <stddef.h>
#include <stdint.h>

#ifndef SRX_STATIC_ASSERT
#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#define SRX_STATIC_ASSERT(cond, msg) static_assert(cond, msg)
#else
#define SRX_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)
#endif
#endif

#define SRX_SPSC_CAP 1024u
#define SRX_SPSC_MASK (SRX_SPSC_CAP - 1u)

typedef struct srx_spsc {
#ifdef __cplusplus
    std::atomic<uint32_t> head;
    std::atomic<uint32_t> tail;
#else
    _Atomic uint32_t head;
    _Atomic uint32_t tail;
#endif
    uint64_t slots[SRX_SPSC_CAP];
} srx_spsc_t;

SRX_STATIC_ASSERT((SRX_SPSC_CAP & SRX_SPSC_MASK) == 0u, "SPSC capacity must be power of two");
SRX_STATIC_ASSERT(sizeof(srx_spsc_t) <= 262144u, "SRAM <= 256 KiB");

void srx_spsc_init(srx_spsc_t *q) {
    size_t i = 0u;
    if (q == NULL) {
        return;
    }
#ifdef __cplusplus
    q->head.store(0u, std::memory_order_relaxed);
    q->tail.store(0u, std::memory_order_relaxed);
#else
    atomic_init(&q->head, 0u);
    atomic_init(&q->tail, 0u);
#endif
    for (i = 0u; i < SRX_SPSC_CAP; ++i) {
        q->slots[i] = 0u;
    }
}

int srx_spsc_try_push(srx_spsc_t *q, uint64_t value) {
    uint32_t head = 0u;
    uint32_t tail = 0u;
    uint32_t next = 0u;
    if (q == NULL) {
        return 0;
    }
#ifdef __cplusplus
    head = q->head.load(std::memory_order_relaxed) & SRX_SPSC_MASK;
    tail = q->tail.load(std::memory_order_acquire) & SRX_SPSC_MASK;
#else
    head = atomic_load_explicit(&q->head, memory_order_relaxed) & SRX_SPSC_MASK;
    tail = atomic_load_explicit(&q->tail, memory_order_acquire) & SRX_SPSC_MASK;
#endif
    next = (head + 1u) & SRX_SPSC_MASK;
    if (next == tail) {
        return 0;
    }
    q->slots[head] = value;
#ifdef __cplusplus
    q->head.store(next, std::memory_order_release);
#else
    atomic_store_explicit(&q->head, next, memory_order_release);
#endif
    return 1;
}

int srx_spsc_try_pop(srx_spsc_t *q, uint64_t *out) {
    uint32_t tail = 0u;
    uint32_t head = 0u;
    if (q == NULL || out == NULL) {
        return 0;
    }
#ifdef __cplusplus
    tail = q->tail.load(std::memory_order_relaxed) & SRX_SPSC_MASK;
    head = q->head.load(std::memory_order_acquire) & SRX_SPSC_MASK;
#else
    tail = atomic_load_explicit(&q->tail, memory_order_relaxed) & SRX_SPSC_MASK;
    head = atomic_load_explicit(&q->head, memory_order_acquire) & SRX_SPSC_MASK;
#endif
    if (tail == head) {
        return 0;
    }
    *out = q->slots[tail];
#ifdef __cplusplus
    q->tail.store((tail + 1u) & SRX_SPSC_MASK, std::memory_order_release);
#else
    atomic_store_explicit(&q->tail, (tail + 1u) & SRX_SPSC_MASK, memory_order_release);
#endif
    return 1;
}

#ifdef SRX_RP2350_STANDALONE
#include <stdio.h>

#ifdef SRX_RP2350_FULL_OPS
#define SRX_SPSC_OPS 10000000u
#else
#define SRX_SPSC_OPS 100000u
#endif

static srx_spsc_t g_ring;

int main(void) {
    uint32_t i = 0u;
    uint64_t expected_sum = 0u;
    uint64_t actual_sum = 0u;
    srx_spsc_init(NULL);
    srx_spsc_init(&g_ring);
    if (srx_spsc_try_push(NULL, 1u) != 0 || srx_spsc_try_pop(NULL, &expected_sum) != 0 ||
        srx_spsc_try_pop(&g_ring, NULL) != 0) {
        fprintf(stderr, "spsc null guard failed\n");
        return 1;
    }
    for (i = 0u; i < SRX_SPSC_OPS; ++i) {
        uint64_t val = (uint64_t)i + 1u;
        uint64_t got = 0u;
        expected_sum += val;
        if (!srx_spsc_try_push(&g_ring, val)) {
            fprintf(stderr, "spsc push drop at op %u\n", i);
            return 1;
        }
        if (!srx_spsc_try_pop(&g_ring, &got) || got != val) {
            fprintf(stderr, "spsc pop mismatch at op %u\n", i);
            return 1;
        }
        actual_sum += got;
    }
    if (expected_sum != actual_sum) {
        fprintf(stderr, "spsc checksum mismatch\n");
        return 1;
    }
    printf("rp2350 spsc ok: ops=%u drops=0 bytes=%lu\n",
           SRX_SPSC_OPS, (unsigned long)sizeof(srx_spsc_t));
    return 0;
}
#endif
