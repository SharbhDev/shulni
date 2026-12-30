# Pi Zero 2 W Echo Probe

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Hardware run pending
* **Standard:** ASD-STE100 Issue 9

The G14 probe has 224 source lines: four in Shulni and 220 in the driver.
The child process reads a sequence number from a pipe and calls the Shulni echo function.
When no input is available, the child blocks in `read`. The child has no timer or timeout API.
This fixture does not run Prangri or test display hardware.

## Build and run

Run these commands from the repository root.

```sh
cargo build -p srx-sn
out=target/g14-pizero
target/debug/srx-sn emit-c11 probes/pizero/echo.sn --out-dir "$out" --abi-dir "$out"
wc -l probes/pizero/echo.sn probes/pizero/driver.c
cc -std=c11 -pedantic-errors -Werror -Wall -Wextra -O2 -I"$out" \
  "$out/echo.c" probes/pizero/driver.c -o "$out/echo-probe"
"$out/echo-probe"
```

For a cross-build, use the following compiler instead of `cc`.
Use `aarch64-linux-gnu-gcc` or `zig cc -target aarch64-linux-gnu`.
Copy the resulting binary to a physical Pi Zero 2 W with 64-bit Raspberry Pi OS.
Use the compiler's matching Linux user-space ABI.

```sh
./echo-probe --hardware > g14-receipt.txt
```

Record the command exit status. Append the Git commit, source line count, compiler version, OS release, board revision, and binary SHA-256 to the receipt.
Commit the receipt under `probes/pizero/`. Do not use a host smoke receipt as gate evidence.

## Metrics

* The parent sends 300 samples at 30 Hz. Each round trip must return the same sequence number.
* The child does not receive events during the 250 ms idle sample.
* `vmrss_kib` is the higher of two Linux `VmRSS` samples: after idle and after the active run.
* `cpu_percent` is child user and system time divided by active elapsed time. The parent does not enter this calculation.
* `echo_p99_ns` is the nearest-rank 99th percentile of the pipe round trips.
* `idle_posix_timers` is the child timer count from `/proc/<pid>/timers` at the end of the idle sample.
* `-1` marks unavailable counters. Hardware mode cannot pass with either counter unavailable.

Hardware mode checks the Pi model and CPU architecture before it runs. It passes at at most 32 MiB VmRSS, 5% CPU, and 40 ms p99 with zero idle timers. The 24 MiB target is advisory.

## Local checks

The macOS arm64 smoke and the Zig 0.14.1 aarch64 Linux cross-build passed.
The macOS binary refused `--hardware`. A physical receipt remains pending.
