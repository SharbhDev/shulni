/*
 * Deterministic strict ISO C11 smoke driver for fuzz/c11/ libFuzzer harnesses.
 * Compile with: -std=c11 -pedantic-errors -Werror -fsanitize=undefined
 */

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

extern int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size);

static uint64_t splitmix64_next(uint64_t *state) {
    uint64_t z = (*state += 0x9e3779b97f4a7c15ull);
    z = (z ^ (z >> 30u)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27u)) * 0x94d049bb133111ebull;
    return z ^ (z >> 31u);
}

int main(void) {
    static const size_t k_lengths[] = {
        2u, 3u, 4u, 7u, 8u, 15u, 16u, 31u, 32u, 63u, 64u, 128u, 256u, 512u, 1024u
    };
    uint8_t buf[1024];
    uint8_t empty = 0u;
    uint64_t rng = 0x51a7c0de12345678ull;
    size_t i = 0u;

    /* 1. Empty input. */
    if (LLVMFuzzerTestOneInput(&empty, 0u) != 0) {
        fprintf(stderr, "smoke failed on empty input\n");
        return 1;
    }

    /* 2. Exhaustive single-byte sweep. */
    for (i = 0u; i < 256u; ++i) {
        uint8_t b = (uint8_t)i;
        if (LLVMFuzzerTestOneInput(&b, 1u) != 0) {
            fprintf(stderr, "smoke failed on single byte %zu\n", i);
            return 1;
        }
    }

    /* 3. Boundary lengths with deterministic pattern bytes. */
    for (i = 0u; i < sizeof(k_lengths) / sizeof(k_lengths[0]); ++i) {
        size_t len = k_lengths[i];
        size_t j = 0u;
        for (j = 0u; j < len; ++j) {
            buf[j] = (uint8_t)(splitmix64_next(&rng) & 0xffu);
        }
        if (LLVMFuzzerTestOneInput(buf, len) != 0) {
            fprintf(stderr, "smoke failed on boundary length %zu\n", len);
            return 1;
        }
    }

    /* 4. 1,024 deterministic PRNG buffers of length 1..=256. */
    for (i = 0u; i < 1024u; ++i) {
        size_t len = 1u + (size_t)(splitmix64_next(&rng) % 256u);
        size_t j = 0u;
        for (j = 0u; j < len; ++j) {
            buf[j] = (uint8_t)(splitmix64_next(&rng) & 0xffu);
        }
        if (LLVMFuzzerTestOneInput(buf, len) != 0) {
            fprintf(stderr, "smoke failed on PRNG case %zu (len=%zu)\n", i, len);
            return 1;
        }
    }

    return 0;
}
