---
diataxis: howto
scope: shipped_001
paths:
  - "crates/srx-sn/probes/blood/main.sn"
symbols:
  - "srx-sn"
  - "cargo xtask docs check"
diagnostics:
  - "FMT_DRIFT"
  - "EFF_LEAK"
---
# Cookbook: Check and Emit a Shulni Module

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Troubleshooting](./troubleshooting.md)

Use this cookbook to format, check, inspect, and emit one `.sn` module offline.
Every command runs with stable Rust `1.92.0+` and zero external tool downloads.

## Prerequisites

* Clone `shulni` and install stable Rust `1.92.0+`.
* Verify your Rust toolchain version first.

```sh verify=external
rustup --version
```

```sh verify=output
rustup 1.28.0
```

## Step 1: Verify Canonical Formatting

Check `crates/srx-sn/probes/blood/main.sn` for `FMT_DRIFT` before type-checking:

```sh verify=cmd
cargo run -p srx-sn -- fmt --check crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0
```

## Step 2: Type-Check and Effect-Check

Run the compiler check and emit machine-readable JSON diagnostics.
Any undeclared effect call stops compilation with `EFF_LEAK`.

```sh verify=cmd
cargo run -p srx-sn -- check --json crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0 with JSON summary
```

## Step 3: Emit Strict ISO C11 and ABI Headers

Emit C11 source files and ABI headers into `target/sn/blood`:

```sh verify=cmd
cargo run -p srx-sn -- emit-c11 --out-dir target/sn/blood --abi-dir target/sn/blood/abi crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0 with generated .c and .h artifacts
```

## Step 4: Verify Repository Docs and Reference Facts

Run offline doc checks and reference validation before you commit:

```sh verify=cmd
cargo xtask docs check
```

```sh verify=output
OK: docs check passed.
```
