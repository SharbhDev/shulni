/* Print one firmware receipt or host-smoke receipt from the same queue test. */
#define _POSIX_C_SOURCE 200809L
#include "spsc_dual.h"

#include <inttypes.h>
#include <stdio.h>

#ifdef SRX_RP2350_PICO_SDK
#include "pico/multicore.h"
#include "pico/stdlib.h"
#define SRX_SPSC_MODE "rp2350_arm_dual_core"

uint32_t srx_spsc_core_id(void) {
    return get_core_num();
}

uint64_t srx_spsc_now_us(void) {
    return time_us_64();
}

int srx_spsc_start_core1(void (*entry)(void)) {
    multicore_launch_core1(entry);
    return 1;
}
#else
#include <pthread.h>
#include <stdlib.h>
#include <time.h>
#define SRX_SPSC_MODE "host_threads"

static _Thread_local uint32_t active_core;
static void (*host_entry)(void);
static pthread_t host_thread;

uint32_t srx_spsc_core_id(void) {
    return active_core;
}

uint64_t srx_spsc_now_us(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        abort();
    }
    return (uint64_t)ts.tv_sec * UINT64_C(1000000) + (uint64_t)ts.tv_nsec / UINT64_C(1000);
}

static void *host_consumer(void *arg) {
    (void)arg;
    active_core = 1;
    host_entry();
    return NULL;
}

int srx_spsc_start_core1(void (*entry)(void)) {
    host_entry = entry;
    return pthread_create(&host_thread, NULL, host_consumer, NULL) == 0;
}
#endif

int main(void) {
#ifdef SRX_RP2350_PICO_SDK
    stdio_init_all();
#endif
    srx_spsc_receipt_t r;
    const int passed = srx_spsc_run_dual_core(&r);
#ifndef SRX_RP2350_PICO_SDK
    if (passed && pthread_join(host_thread, NULL) != 0) {
        return 1;
    }
#endif
    printf("schema_version=1\nmode=%s\noperations=%" PRIu32
           "\nproducer_core=%" PRIu32 "\nconsumer_core=%" PRIu32
           "\npushes=%" PRIu32 "\npops=%" PRIu32 "\nmissing=%" PRIu32
           "\nsequence_mismatches=%" PRIu32 "\nqueue_empty=%" PRIu32
           "\nring_bytes=%" PRIu32 "\nelapsed_us=%" PRIu64 "\nstatus=%s\n",
           SRX_SPSC_MODE, SRX_SPSC_DUAL_OPS, r.producer_core, r.consumer_core,
           r.pushes, r.pops, r.missing, r.mismatches, r.queue_empty, r.ring_bytes, r.elapsed_us,
           passed ? "PASS" : "FAIL");
    return !passed;
}
