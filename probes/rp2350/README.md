# RP2350 Dual-Core SPSC Probe

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Hardware run pending
* **Standard:** ASD-STE100 Issue 9

Core 0 sends the integers 1 through 10,000,000. Core 1 checks every integer in order.
The queue uses acquire and release operations on 32-bit indices.
After a full queue or an empty queue, the core retries until the 60-second deadline.
The runner reports a pass only if the counts match, no sequence mismatch occurs, and the queue is empty.

## Build and run on an RP2350

Install CMake, Pico SDK 2.2.0 and its dependencies, and an Arm embedded compiler with its standard C library.
Set `PICO_SDK_PATH` to the Pico SDK checkout.
Run these commands from the repository root.

```sh
cmake -S probes/rp2350 -B target/rp2350-spsc -DCMAKE_BUILD_TYPE=Release
cmake --build target/rp2350-spsc
arm-none-eabi-size -A target/rp2350-spsc/spsc_probe.elf
```

Connect the Pico 2 UART before you reset the board. Use UART0 TX on GP0, ground, and 115200 baud, 8N1.
Flash `target/rp2350-spsc/spsc_probe.uf2`. Capture the schema-version-1 receipt from the UART.
Record the Git commit, board revision, SDK commit, compiler version, clock rate, and ELF SHA-256.
Commit the receipt under `probes/rp2350/`.

The physical receipt must report `mode=rp2350_arm_dual_core`, cores `0` and `1`, and `10000000` pushes and pops.
It must report zero `missing`, zero `sequence_mismatches`, `queue_empty=1`, and `status=PASS`.
`ring_bytes` describes only the queue. Use the linker map and stack analysis for the full 256 KiB SRAM clause.

## Local checks

The host threads use the same dual-core queue code. Their receipt is not hardware evidence.

```sh
mkdir -p target/rp2350-spsc-smoke
cc -std=c11 -pedantic-errors -Werror -O2 -pthread -DSRX_RP2350_DUAL_CORE \
  probes/rp2350/spsc_harness.c probes/rp2350/spsc_runner.c -o target/rp2350-spsc-smoke/host
target/rp2350-spsc-smoke/host
arm-none-eabi-gcc -std=c11 -pedantic-errors -Werror -O2 -ffreestanding \
  -mcpu=cortex-m33 -mthumb -DSRX_RP2350_DUAL_CORE -c probes/rp2350/spsc_harness.c \
  -o target/rp2350-spsc-smoke/queue.o
arm-none-eabi-readelf -A target/rp2350-spsc-smoke/queue.o
```

On macOS arm64, the host threads received 10,000,000 values with zero missing values, no sequence mismatches, and an empty queue.
GCC 16.2.0 emitted a Thumb v8-M Mainline object with no external atomic helper calls.
The Pico SDK firmware link and physical run remain pending.

## Checked Shulni call sites

Shulni has no function-pointer type. Calls have a named target. Static interface methods resolve during compilation.
The Wave 0 IR has named call instructions and no indirect-call instruction.
`cargo test -p srx-sn --test g11_indirect_calls` checks package and standalone `.sn` sources.
It checks the named calls and matches all current IR instruction types.
It also checks that the compiler rejects a value call and reports `SN_IR_02` for `call_indirect`.
The test excludes the three intentionally invalid kata starters.
The C runner passes a core entry to the Pico SDK. It is not part of the Shulni corpus.
