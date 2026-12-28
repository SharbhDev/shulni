/*
 * Minimal strict ISO C11 host driver for tools/sn-cli (`t-v02-sn-cli`).
 * Canonical CLI logic lives in tools/sn-cli/src/main.sn (pure Shulni).
 * Compile with: -std=c11 -pedantic-errors -Werror
 */

#include "sn_cli.h"

#include <errno.h>
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int parse_u64_strict(const char *raw, uint64_t *out) {
    char *end = NULL;
    unsigned long long val = 0ull;
    if (raw == NULL || raw[0] == '\0' || raw[0] == '-' || raw[0] == '+') {
        return 0;
    }
    if (raw[0] == ' ' || raw[0] == '\t') {
        return 0;
    }
    errno = 0;
    val = strtoull(raw, &end, 10);
    if (errno == ERANGE || end == raw || end == NULL || *end != '\0') {
        return 0;
    }
    *out = (uint64_t)val;
    return 1;
}

static void print_usage(FILE *stream) {
    fputs(
        "Usage: sn-cli <command> [args]\n"
        "\n"
        "Commands:\n"
        "  self-check                     Run built-in sn_base and sn_sys checks\n"
        "  arena-probe <len> [seed]       Check FrameArena256 bounds and checksum (1..=256)\n"
        "  pqc-check <wire_id> <profile>  Validate PQC suite (profile: host | rp2350)\n"
        "  ring-bench <rounds> [seed]     Exercise SpscRing16 push/pop rounds (1..=65536)\n"
        "  --version                      Print version and ABI version\n"
        "  --help                         Show this help text\n",
        stream);
}

void host_emit_kv(uint32_t key_id, uint64_t value) {
    switch (key_id) {
        case 1u:
            printf("abi_version=%" PRIu64 "\n", value);
            break;
        case 2u:
            printf("arena_remaining=%" PRIu64 "\n", value);
            break;
        case 3u:
            printf("arena_checksum=0x%016" PRIx64 "\n", value);
            break;
        case 4u:
            printf("pqc_wire_id=%" PRIu64 "\n", value);
            break;
        case 5u:
            printf("pqc_profile_mcu=%" PRIu64 "\n", value);
            break;
        case 6u:
            printf("ring_rounds=%" PRIu64 "\n", value);
            break;
        case 7u:
            printf("ring_checksum=0x%016" PRIx64 "\n", value);
            break;
        default:
            printf("key_%" PRIu32 "=%" PRIu64 "\n", key_id, value);
            break;
    }
}

void host_emit_status(uint32_t cmd_id, uint32_t rc) {
    if (rc == 0u) {
        printf("status=ok cmd=%" PRIu32 "\n", cmd_id);
    } else {
        fprintf(stderr, "status=err cmd=%" PRIu32 " rc=%" PRIu32 "\n", cmd_id, rc);
    }
}

int main(int argc, char **argv) {
    uint64_t arg0 = 0u;
    uint64_t arg1 = 0u;
    uint32_t rc = 0u;

    if (argc < 2) {
        print_usage(stderr);
        return 64;
    }
    if (strcmp(argv[1], "--help") == 0 || strcmp(argv[1], "-h") == 0 ||
        strcmp(argv[1], "help") == 0) {
        print_usage(stdout);
        return 0;
    }
    if (strcmp(argv[1], "--version") == 0 || strcmp(argv[1], "-V") == 0) {
        printf("sn-cli 0.2.0 (abi=%" PRIu32 ")\n", sn_sn_cli_abi_version());
        return 0;
    }
    if (strcmp(argv[1], "self-check") == 0) {
        if (argc != 2) {
            print_usage(stderr);
            return 64;
        }
        rc = sn_sn_cli_run(0u, 0u, 0u);
        return (int)rc;
    }
    if (strcmp(argv[1], "arena-probe") == 0) {
        if (argc < 3 || argc > 4) {
            print_usage(stderr);
            return 64;
        }
        if (!parse_u64_strict(argv[2], &arg0)) {
            fprintf(stderr, "error: invalid <len> argument\n");
            return 64;
        }
        if (argc == 4 && !parse_u64_strict(argv[3], &arg1)) {
            fprintf(stderr, "error: invalid [seed] argument\n");
            return 64;
        }
        rc = sn_sn_cli_run(1u, arg0, arg1);
        return (int)rc;
    }
    if (strcmp(argv[1], "pqc-check") == 0) {
        if (argc != 4) {
            print_usage(stderr);
            return 64;
        }
        if (!parse_u64_strict(argv[2], &arg0)) {
            fprintf(stderr, "error: invalid <wire_id> argument\n");
            return 64;
        }
        if (strcmp(argv[3], "host") == 0) {
            arg1 = 0u;
        } else if (strcmp(argv[3], "rp2350") == 0) {
            arg1 = 1u;
        } else {
            fprintf(stderr, "error: profile must be 'host' or 'rp2350'\n");
            return 64;
        }
        rc = sn_sn_cli_run(2u, arg0, arg1);
        return (int)rc;
    }
    if (strcmp(argv[1], "ring-bench") == 0) {
        if (argc < 3 || argc > 4) {
            print_usage(stderr);
            return 64;
        }
        if (!parse_u64_strict(argv[2], &arg0)) {
            fprintf(stderr, "error: invalid <rounds> argument\n");
            return 64;
        }
        if (argc == 4 && !parse_u64_strict(argv[3], &arg1)) {
            fprintf(stderr, "error: invalid [seed] argument\n");
            return 64;
        }
        rc = sn_sn_cli_run(3u, arg0, arg1);
        return (int)rc;
    }

    print_usage(stderr);
    return 64;
}
