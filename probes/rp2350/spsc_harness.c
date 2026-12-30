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

#ifdef SRX_RP2350_DUAL_CORE
#include "spsc_dual.h"

SRX_STATIC_ASSERT(ATOMIC_INT_LOCK_FREE == 2, "dual-core harness requires lock-free word atomics");
#define SRX_SPSC_TIMEOUT_US UINT64_C(60000000)
#define SRX_SPSC_NO_CORE UINT32_MAX

static srx_spsc_t dual_ring;
static _Atomic unsigned int dual_start;
static _Atomic unsigned int dual_done;
static uint64_t dual_deadline;
static uint32_t dual_consumer_core;
static uint32_t dual_pops;
static uint32_t dual_mismatches;

static void dual_consume(void) {
    while (atomic_load_explicit(&dual_start, memory_order_acquire) == 0u) {}
    dual_consumer_core = srx_spsc_core_id();
    if (dual_consumer_core == 1u) {
        while (dual_pops < SRX_SPSC_DUAL_OPS) {
            uint64_t value;
            if (srx_spsc_try_pop(&dual_ring, &value)) {
                ++dual_pops;
                dual_mismatches += value != (uint64_t)dual_pops;
            } else if (srx_spsc_now_us() >= dual_deadline) {
                break;
            }
        }
    }
    atomic_store_explicit(&dual_done, 1u, memory_order_release);
}

int srx_spsc_run_dual_core(srx_spsc_receipt_t *receipt) {
    const uint64_t start = srx_spsc_now_us();
    *receipt = (srx_spsc_receipt_t){
        .producer_core = srx_spsc_core_id(),
        .consumer_core = SRX_SPSC_NO_CORE,
        .missing = SRX_SPSC_DUAL_OPS,
        .ring_bytes = (uint32_t)sizeof dual_ring,
    };
    srx_spsc_init(&dual_ring);
    dual_deadline = start + SRX_SPSC_TIMEOUT_US;
    atomic_store_explicit(&dual_start, 1u, memory_order_release);
    if (receipt->producer_core != 0u || !srx_spsc_start_core1(dual_consume)) {
        return 0;
    }
    while (receipt->pushes < SRX_SPSC_DUAL_OPS) {
        if (srx_spsc_try_push(&dual_ring, (uint64_t)receipt->pushes + 1u)) {
            ++receipt->pushes;
        } else if (srx_spsc_now_us() >= dual_deadline) {
            break;
        }
    }
    unsigned int done;
    do {
        done = atomic_load_explicit(&dual_done, memory_order_acquire);
    } while (done == 0u && srx_spsc_now_us() < dual_deadline);
    receipt->elapsed_us = srx_spsc_now_us() - start;
    if (done == 0u) {
        return 0;
    }
    receipt->consumer_core = dual_consumer_core;
    receipt->pops = dual_pops;
    receipt->missing -= dual_pops;
    receipt->mismatches = dual_mismatches;
    uint64_t extra;
    receipt->queue_empty = srx_spsc_try_pop(&dual_ring, &extra) == 0;
    return receipt->consumer_core == 1u && receipt->pushes == SRX_SPSC_DUAL_OPS &&
           receipt->missing == 0u && receipt->mismatches == 0u && receipt->queue_empty != 0u;
}
#endif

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
