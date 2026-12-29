#include "rp2350_threads.h"
#include "../../../../probes/rp2350/spsc_harness.c"

#include <pthread.h>
#include <sched.h>

#define PACKETS 100000u
#define MAX_IDLE 1000000u

static srx_spsc_t ring;
#ifdef __cplusplus
static std::atomic<int> failed{0};
#else
static _Atomic int failed;
#endif
static uint32_t next_received = 1u;

static int has_failed(void) {
#ifdef __cplusplus
    return failed.load();
#else
    return atomic_load(&failed);
#endif
}

static void set_failed(void) {
#ifdef __cplusplus
    failed.store(1);
#else
    atomic_store(&failed, 1);
#endif
}

uint8_t spsc_push(uint32_t seq, uint64_t payload) {
    return (uint8_t)(payload == seq && srx_spsc_try_push(&ring, payload));
}

uint64_t spsc_pop(void) {
    uint64_t payload = 0u;
    if (srx_spsc_try_pop(&ring, &payload)) {
        if (payload != next_received++) {
            set_failed();
        }
    }
    return payload;
}

void wfe_tick(void) {}

static void *produce(void *context) {
    (void)context;
    for (uint32_t seq = 1u, idle = 0u; seq <= PACKETS && !has_failed();) {
        if (sn_core0_step(seq, seq)) {
            ++seq;
            idle = 0u;
        } else if (++idle == MAX_IDLE) {
            set_failed();
        } else {
            (void)sched_yield();
        }
    }
    return NULL;
}

int main(void) {
    pthread_t producer;
    srx_spsc_init(&ring);
    if (pthread_create(&producer, NULL, produce, NULL) != 0) {
        return 1;
    }
    for (uint32_t idle = 0u; next_received <= PACKETS && !has_failed();) {
        if (sn_core1_drain(16u) != 0u) {
            idle = 0u;
        } else if (++idle == MAX_IDLE) {
            set_failed();
        } else {
            (void)sched_yield();
        }
    }
    if (pthread_join(producer, NULL) != 0) {
        return 1;
    }
    return has_failed() || next_received != PACKETS + 1u;
}
