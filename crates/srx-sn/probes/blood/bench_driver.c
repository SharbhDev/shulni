/*
 * G0 Blood effect-overhead ISO C11 benchmark driver (`design/rfc-blood-matrix.md`).
 * Strict ISO C11: compile with -std=c11 -pedantic-errors -Werror -ffp-contract=off.
 */

#ifndef SRX_BLOOD_HEADER
#define SRX_BLOOD_HEADER "blood.h"
#endif

#include SRX_BLOOD_HEADER

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

extern uint64_t srx_blood_baseline_run(uint32_t rounds, uint64_t seed);
extern uint64_t srx_blood_switch_run(uint32_t rounds, uint64_t seed);

#ifndef SRX_BENCH_ITERS
#define SRX_BENCH_ITERS 10000u
#endif

#ifndef SRX_BENCH_ROUNDS
#define SRX_BENCH_ROUNDS 100000u
#endif

static volatile uint64_t g_sink = 0u;
static uint64_t g_emitted = 0u;
static uint64_t g_ticks = 0u;

void io_emit(uint64_t value) {
    g_emitted = value;
    g_sink ^= value;
}

uint64_t timer_tick(void) {
    g_ticks += 1u;
    return g_ticks;
}

static uint64_t now_ns(void) {
    struct timespec ts;
    uint64_t sec = 0u;
    uint64_t nsec = 0u;
    if (timespec_get(&ts, TIME_UTC) == 0 || ts.tv_sec < 0 || ts.tv_nsec < 0) {
        return 0u;
    }
    sec = (uint64_t)ts.tv_sec;
    nsec = (uint64_t)ts.tv_nsec;
    if (sec > (UINT64_MAX - nsec) / 1000000000ull) {
        return UINT64_MAX;
    }
    return (sec * 1000000000ull) + nsec;
}

static size_t pct_idx(size_t count, unsigned pct) {
    uint64_t idx = ((uint64_t)count * (uint64_t)pct) / 100ull;
    if (count == 0u) {
        return 0u;
    }
    if (idx >= (uint64_t)count) {
        return count - 1u;
    }
    return (size_t)idx;
}

#if defined(SRX_ENABLE_ARM64_CYCLES) && defined(__aarch64__) && !defined(__STRICT_ANSI__)
static uint64_t read_arm64_cycles(void) {
    uint64_t val = 0u;
    __asm__ __volatile__("mrs %0, cntvct_el0" : "=r"(val));
    return val;
}
#endif

static int cmp_u64(const void *a, const void *b) {
    uint64_t ua = *(const uint64_t *)a;
    uint64_t ub = *(const uint64_t *)b;
    return (ua > ub) - (ua < ub);
}

int main(void) {
    const uint64_t seed = 0x243f6a8885a308d3ull;
    const uint32_t rounds = (uint32_t)SRX_BENCH_ROUNDS;
    uint64_t *c11_ns = NULL;
    uint64_t *sw_ns = NULL;
    uint64_t *sn_ns = NULL;
    uint64_t expected = 0u;
    uint64_t switch_val = 0u;
    uint64_t actual = 0u;
    uint32_t i = 0u;

    g_ticks = 0u;
    g_emitted = 0u;
    expected = srx_blood_baseline_run(rounds, seed);
    switch_val = srx_blood_switch_run(rounds, seed);
    actual = sn_dispatch_batch(rounds, seed);

    if (actual != expected || switch_val != expected || g_ticks < 1u || g_emitted != expected) {
        fprintf(stderr,
                "blood parity mismatch: expected=0x%016llx switch=0x%016llx actual=0x%016llx emitted=0x%016llx ticks=%llu\n",
                (unsigned long long)expected,
                (unsigned long long)switch_val,
                (unsigned long long)actual,
                (unsigned long long)g_emitted,
                (unsigned long long)g_ticks);
        return 1;
    }

    if ((uint64_t)(SRX_BENCH_ITERS) == 0ull ||
        (uint64_t)(SRX_BENCH_ITERS) > (uint64_t)(SIZE_MAX / sizeof(uint64_t))) {
        fprintf(stderr, "invalid SRX_BENCH_ITERS\n");
        return 2;
    }

    c11_ns = (uint64_t *)malloc((size_t)SRX_BENCH_ITERS * sizeof(uint64_t));
    sw_ns = (uint64_t *)malloc((size_t)SRX_BENCH_ITERS * sizeof(uint64_t));
    sn_ns = (uint64_t *)malloc((size_t)SRX_BENCH_ITERS * sizeof(uint64_t));
    if (c11_ns == NULL || sw_ns == NULL || sn_ns == NULL) {
        free(c11_ns);
        free(sw_ns);
        free(sn_ns);
        fprintf(stderr, "bench allocation failed\n");
        return 2;
    }

    for (i = 0u; i < 8u; ++i) {
        g_sink ^= srx_blood_baseline_run(rounds, seed);
        g_sink ^= srx_blood_switch_run(rounds, seed);
        g_sink ^= sn_dispatch_batch(rounds, seed);
    }

    for (i = 0u; i < (uint32_t)SRX_BENCH_ITERS; ++i) {
        uint64_t t0 = now_ns();
        uint64_t r = srx_blood_baseline_run(rounds, seed);
        uint64_t t1 = now_ns();
        g_sink ^= r;
        c11_ns[i] = (t1 >= t0) ? (t1 - t0) : 0u;
    }

    for (i = 0u; i < (uint32_t)SRX_BENCH_ITERS; ++i) {
        uint64_t t0 = now_ns();
        uint64_t r = srx_blood_switch_run(rounds, seed);
        uint64_t t1 = now_ns();
        g_sink ^= r;
        sw_ns[i] = (t1 >= t0) ? (t1 - t0) : 0u;
    }

    for (i = 0u; i < (uint32_t)SRX_BENCH_ITERS; ++i) {
        uint64_t t0 = now_ns();
        uint64_t r = sn_dispatch_batch(rounds, seed);
        uint64_t t1 = now_ns();
        g_sink ^= r;
        sn_ns[i] = (t1 >= t0) ? (t1 - t0) : 0u;
    }

    qsort(c11_ns, (size_t)SRX_BENCH_ITERS, sizeof(uint64_t), cmp_u64);
    qsort(sw_ns, (size_t)SRX_BENCH_ITERS, sizeof(uint64_t), cmp_u64);
    qsort(sn_ns, (size_t)SRX_BENCH_ITERS, sizeof(uint64_t), cmp_u64);

    {
        size_t iters = (size_t)SRX_BENCH_ITERS;
        uint64_t c_p50 = c11_ns[pct_idx(iters, 50u)];
        uint64_t c_p95 = c11_ns[pct_idx(iters, 95u)];
        uint64_t c_p99 = c11_ns[pct_idx(iters, 99u)];
        uint64_t w_p50 = sw_ns[pct_idx(iters, 50u)];
        uint64_t w_p95 = sw_ns[pct_idx(iters, 95u)];
        uint64_t w_p99 = sw_ns[pct_idx(iters, 99u)];
        uint64_t s_p50 = sn_ns[pct_idx(iters, 50u)];
        uint64_t s_p95 = sn_ns[pct_idx(iters, 95u)];
        uint64_t s_p99 = sn_ns[pct_idx(iters, 99u)];
        double overhead_pct = (c_p50 > 0u)
                                  ? (((double)s_p50 - (double)c_p50) * 100.0) / (double)c_p50
                                  : 0.0;
        double overhead_vs_switch_pct = (w_p50 > 0u)
                                            ? (((double)s_p50 - (double)w_p50) * 100.0) / (double)w_p50
                                            : 0.0;
        printf("blood_parity ok checksum=0x%016llx rounds=%u iters=%u "
               "c11_p50=%lluns c11_p95=%lluns c11_p99=%lluns "
               "switch_p50=%lluns switch_p95=%lluns switch_p99=%lluns "
               "sn_p50=%lluns sn_p95=%lluns sn_p99=%lluns "
               "overhead_pct=%.2f overhead_vs_switch_pct=%.2f\n",
               (unsigned long long)expected,
               (unsigned)rounds,
               (unsigned)SRX_BENCH_ITERS,
               (unsigned long long)c_p50,
               (unsigned long long)c_p95,
               (unsigned long long)c_p99,
               (unsigned long long)w_p50,
               (unsigned long long)w_p95,
               (unsigned long long)w_p99,
               (unsigned long long)s_p50,
               (unsigned long long)s_p95,
               (unsigned long long)s_p99,
               overhead_pct,
               overhead_vs_switch_pct);
    }

#if defined(SRX_ENABLE_ARM64_CYCLES) && defined(__aarch64__) && !defined(__STRICT_ANSI__)
    printf("arm64_cycles=%llu\n", (unsigned long long)read_arm64_cycles());
#endif

    free(c11_ns);
    free(sw_ns);
    free(sn_ns);
    return 0;
}
