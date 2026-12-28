/*
 * G0 Blood effect-overhead ISO C11 baseline (`design/rfc-blood-matrix.md`).
 * Strict ISO C11: compile with -std=c11 -pedantic-errors -Werror -ffp-contract=off.
 */

#include <stddef.h>
#include <stdint.h>

typedef uint64_t (*srx_blood_handler_fn)(uint64_t acc, uint64_t step);

static uint64_t srx_blood_mix_add(uint64_t acc, uint64_t step) {
    uint64_t v = acc + (step * 11400714819323198485ull) + 1u;
    return v ^ (v >> 17u);
}

static uint64_t srx_blood_mix_rot(uint64_t acc, uint64_t step) {
    uint64_t v = acc ^ (step + 0x9e3779b97f4a7c15ull);
    return (v << 13u) | (v >> 51u);
}

static uint64_t srx_blood_mix_fold(uint64_t acc, uint64_t step) {
    uint64_t v = acc + ((step ^ 0xbf58476d1ce4e5b9ull) * 0x94d049bb133111ebull);
    return v ^ (v >> 31u);
}

uint64_t srx_blood_baseline_run(uint32_t rounds, uint64_t seed) {
    static const srx_blood_handler_fn table[3] = {
        srx_blood_mix_add,
        srx_blood_mix_rot,
        srx_blood_mix_fold
    };
    uint64_t acc = seed;
    uint32_t i = 0u;
    for (i = 0u; i < rounds; ++i) {
        size_t slot = (size_t)(i % 3u);
        acc = table[slot](acc, (uint64_t)i + 1u);
    }
    return acc;
}

uint64_t srx_blood_switch_run(uint32_t rounds, uint64_t seed) {
    uint64_t acc = seed;
    uint32_t i = 0u;
    for (i = 0u; i < rounds; ++i) {
        uint64_t step = (uint64_t)i + 1u;
        switch (i % 3u) {
        case 0u:
            acc = srx_blood_mix_add(acc, step);
            break;
        case 1u:
            acc = srx_blood_mix_rot(acc, step);
            break;
        default:
            acc = srx_blood_mix_fold(acc, step);
            break;
        }
    }
    return acc;
}

#ifdef SRX_BLOOD_BENCH
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#ifndef SRX_BENCH_ITERS
#define SRX_BENCH_ITERS 10000u
#endif

#ifndef SRX_BENCH_ROUNDS
#define SRX_BENCH_ROUNDS 100000u
#endif

static int srx_blood_cmp_u64(const void *a, const void *b) {
    uint64_t ua = *(const uint64_t *)a;
    uint64_t ub = *(const uint64_t *)b;
    return (ua > ub) - (ua < ub);
}

static uint64_t srx_blood_now_ns(void) {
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

static size_t srx_blood_pct_idx(size_t count, unsigned pct) {
    uint64_t idx = ((uint64_t)count * (uint64_t)pct) / 100ull;
    if (count == 0u) {
        return 0u;
    }
    if (idx >= (uint64_t)count) {
        return count - 1u;
    }
    return (size_t)idx;
}

#if defined(__cplusplus) || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
static_assert((uint64_t)(SRX_BENCH_ITERS) > 0ull, "SRX_BENCH_ITERS must be positive");
#else
_Static_assert((uint64_t)(SRX_BENCH_ITERS) > 0ull, "SRX_BENCH_ITERS must be positive");
#endif

int main(void) {
    volatile uint64_t sink = 0u;
    uint64_t samples[SRX_BENCH_ITERS];
    uint32_t it = 0u;
    for (it = 0u; it < 16u; ++it) {
        sink ^= srx_blood_baseline_run(SRX_BENCH_ROUNDS, 0x243f6a8885a308d3ull);
    }
    for (it = 0u; it < SRX_BENCH_ITERS; ++it) {
        uint64_t t0 = srx_blood_now_ns();
        uint64_t r = srx_blood_baseline_run(SRX_BENCH_ROUNDS, 0x243f6a8885a308d3ull);
        uint64_t t1 = srx_blood_now_ns();
        sink ^= r;
        samples[it] = (t1 >= t0) ? (t1 - t0) : 0u;
    }
    qsort(samples, SRX_BENCH_ITERS, sizeof(samples[0]), srx_blood_cmp_u64);
    printf("c11_baseline p50=%lluns p95=%lluns p99=%lluns iters=%u rounds=%u sink=0x%016llx\n",
           (unsigned long long)samples[srx_blood_pct_idx((size_t)SRX_BENCH_ITERS, 50u)],
           (unsigned long long)samples[srx_blood_pct_idx((size_t)SRX_BENCH_ITERS, 95u)],
           (unsigned long long)samples[srx_blood_pct_idx((size_t)SRX_BENCH_ITERS, 99u)],
           (unsigned)SRX_BENCH_ITERS,
           (unsigned)SRX_BENCH_ROUNDS,
           (unsigned long long)sink);
    return 0;
}
#endif
#ifdef SRX_BLOOD_STANDALONE
#include <stdio.h>

int main(void) {
    uint64_t first = srx_blood_baseline_run(100000u, 0x243f6a8885a308d3ull);
    uint64_t second = srx_blood_baseline_run(100000u, 0x243f6a8885a308d3ull);
    if (first == 0u || first != second) {
        fprintf(stderr, "blood baseline checksum check failed\n");
        return 1;
    }
    printf("blood baseline ok: checksum=0x%016llx rounds=100000\n",
           (unsigned long long)first);
    return 0;
}
#endif
