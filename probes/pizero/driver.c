/* POSIX transport and measurement for the Shulni echo probe. */
#define _POSIX_C_SOURCE 200809L
#define _DEFAULT_SOURCE
#define _DARWIN_C_SOURCE
#include "echo.h"

#include <errno.h>
#include <inttypes.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { HZ = 30, SAMPLES = HZ * 10, IDLE_MS = 250 };
#define NS_PER_S UINT64_C(1000000000)

static uint64_t now_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        perror("clock_gettime");
        exit(1);
    }
    return (uint64_t)ts.tv_sec * NS_PER_S + (uint64_t)ts.tv_nsec;
}

static bool sleep_until(uint64_t deadline) {
    uint64_t now = now_ns();
    while (now < deadline) {
        const uint64_t delta = deadline - now;
        const struct timespec delay = {(time_t)(delta / NS_PER_S), (long)(delta % NS_PER_S)};
        if (nanosleep(&delay, NULL) != 0 && errno != EINTR) {
            return false;
        }
        now = now_ns();
    }
    return true;
}

/* One writer sends one word per pipe. POSIX makes these writes atomic. */
static bool send_word(int fd, uint32_t word) {
    ssize_t count;
    do {
        count = write(fd, &word, sizeof word);
    } while (count < 0 && errno == EINTR);
    return count == (ssize_t)sizeof word;
}

static int run_probe(int input, int output) {
    for (;;) {
        uint32_t word;
        const ssize_t count = read(input, &word, sizeof word);
        if (count == 0) {
            return 0;
        }
        if (count < 0 && errno == EINTR) {
            continue;
        }
        if (count != (ssize_t)sizeof word || !send_word(output, sn_echo_sequence(word))) {
            return 1;
        }
    }
}

static bool exchange(int output, int input, uint32_t word) {
    struct pollfd ready = {input, POLLIN, 0};
    uint32_t received = 0;
    return send_word(output, word) && poll(&ready, 1, 1000) == 1 &&
           (ready.revents & POLLIN) != 0 &&
           read(input, &received, sizeof received) == (ssize_t)sizeof received &&
           received == word;
}

static int cmp_u64(const void *a, const void *b) {
    const uint64_t lhs = *(const uint64_t *)a;
    const uint64_t rhs = *(const uint64_t *)b;
    return (lhs > rhs) - (lhs < rhs);
}

static double cpu_seconds(struct timeval tv) {
    return (double)tv.tv_sec + (double)tv.tv_usec / 1e6;
}

#if defined(__linux__) && defined(__aarch64__)
static bool is_pi_zero_2w(void) {
    FILE *model = fopen("/proc/device-tree/model", "r");
    char text[128] = {0};
    if (model == NULL) {
        return false;
    }
    const size_t n = fread(text, 1, sizeof text - 1, model);
    fclose(model);
    return n > 0 && strncmp(text, "Raspberry Pi Zero 2 W", sizeof "Raspberry Pi Zero 2 W" - 1) == 0;
}
#else
static bool is_pi_zero_2w(void) {
    return false;
}
#endif

#ifdef __linux__
static long proc_metric(pid_t pid, bool timers) {
    char path[80];
    snprintf(path, sizeof path, "/proc/%ld/%s", (long)pid, timers ? "timers" : "status");
    FILE *file = fopen(path, "r");
    if (file == NULL) {
        return -1;
    }
    char line[256];
    long value = timers ? 0 : -1;
    while (fgets(line, sizeof line, file) != NULL) {
        if (timers && strncmp(line, "ID:", 3) == 0) {
            ++value;
        } else if (!timers && sscanf(line, "VmRSS: %ld kB", &value) == 1) {
            break;
        }
    }
    if (ferror(file)) {
        value = -1;
    }
    fclose(file);
    return value;
}
#endif

static bool measure_active(int output, int input, uint64_t *latency, uint64_t *wall) {
    const uint64_t start = now_ns();
    for (uint32_t i = 0; i < SAMPLES; ++i) {
        if (!sleep_until(start + NS_PER_S * (i + 1) / HZ)) {
            return false;
        }
        const uint64_t begin = now_ns();
        if (!exchange(output, input, i)) {
            return false;
        }
        latency[i] = now_ns() - begin;
    }
    *wall = now_ns() - start;
    return true;
}

static int measure(pid_t child, int output, int input, bool board) {
    uint64_t latency[SAMPLES];
    uint64_t wall;
    long rss_kib = -1;
    long idle_timers = -1;
    bool ok = exchange(output, input, UINT32_MAX) &&
              sleep_until(now_ns() + UINT64_C(1000000) * IDLE_MS);
    if (ok) {
        struct pollfd quiet = {input, POLLIN, 0};
        ok = poll(&quiet, 1, 0) == 0;
    }
#ifdef __linux__
    idle_timers = proc_metric(child, true);
    const long idle_rss = proc_metric(child, false);
#endif
    ok = ok && measure_active(output, input, latency, &wall);
#ifdef __linux__
    const long active_rss = proc_metric(child, false);
    if (idle_rss >= 0 && active_rss >= 0) {
        rss_kib = active_rss > idle_rss ? active_rss : idle_rss;
    }
#endif
    close(output);
    close(input);
    int status = 0;
    struct rusage usage;
    pid_t waited;
    do {
        waited = wait4(child, &status, 0, &usage);
    } while (waited < 0 && errno == EINTR);
    if (!ok || waited != child || !WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        fputs("Pi Zero echo probe: sample or worker failed\n", stderr);
        return 1;
    }
    qsort(latency, SAMPLES, sizeof latency[0], cmp_u64);
    const double cpu = 100.0 * (cpu_seconds(usage.ru_utime) + cpu_seconds(usage.ru_stime)) /
                       ((double)wall / (double)NS_PER_S);
    const uint64_t p99_ns = latency[(99 * SAMPLES + 99) / 100 - 1];
    const bool pass = board && rss_kib >= 0 && rss_kib <= 32768 &&
                      cpu <= 5.0 && p99_ns <= UINT64_C(40000000) && idle_timers == 0;
    printf("schema_version=1\nmode=%s\nsamples=%u\nrate_hz=%u\nwall_ns=%" PRIu64
           "\nvmrss_kib=%ld\ncpu_percent=%.4f\necho_p99_ns=%" PRIu64
           "\nidle_posix_timers=%ld\nstatus=%s\n",
           board ? "pi_zero_2_w_aarch64" : "host_smoke", (unsigned)SAMPLES, (unsigned)HZ,
           wall, rss_kib, cpu, p99_ns, idle_timers, board ? (pass ? "PASS" : "FAIL") : "SMOKE");
    return board && !pass;
}

int main(int argc, char **argv) {
    const bool board = argc == 2 && strcmp(argv[1], "--hardware") == 0;
    if ((!board && argc != 1) || (board && !is_pi_zero_2w())) {
        fputs("Run without options for a smoke test, or use --hardware on a Pi Zero 2 W.\n", stderr);
        return 2;
    }
    int request[2];
    int response[2];
    if (signal(SIGPIPE, SIG_IGN) == SIG_ERR || pipe(request) != 0 || pipe(response) != 0) {
        perror("probe setup");
        return 1;
    }
    const pid_t child = fork();
    if (child < 0) {
        perror("fork");
        return 1;
    }
    if (child == 0) {
        close(request[1]);
        close(response[0]);
        _exit(run_probe(request[0], response[1]));
    }
    close(request[0]);
    close(response[1]);
    return measure(child, request[1], response[0], board);
}
