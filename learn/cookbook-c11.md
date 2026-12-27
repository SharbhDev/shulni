---
diataxis: howto
scope: shipped_001
paths:
  - "crates/srx-sn/probes/blood/main.sn"
  - "crates/srx-sn/probes/rp2350/main.sn"
symbols:
  - "srx-sn"
  - "cargo xtask docs check"
diagnostics:
  - "FMT_DRIFT"
  - "EFF_LEAK"
---
# Cookbook: Emit Strict ISO C11 and Verify Katas

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Cookbook: Check](./cookbook-check.md)

Use this cookbook to emit strict ISO C11 from `.sn` probes and verify all five onboarding katas offline.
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

## Step 1: Check the RP2350 Probe

Run `srx-sn check` on `crates/srx-sn/probes/rp2350/main.sn`:

```sh verify=cmd
cargo run -p srx-sn -- check crates/srx-sn/probes/rp2350/main.sn
```

## Step 2: Emit Strict ISO C11

Generate C11 source and ABI headers into `target/sn/rp2350`:

```sh verify=cmd
cargo run -p srx-sn -- emit-c11 --out-dir target/sn/rp2350 --abi-dir target/sn/rp2350/abi crates/srx-sn/probes/rp2350/main.sn
```

## Step 3: Verify All Onboarding Katas

Run all five offline katas inside `.srx/learn-scratch/`:

```sh verify=cmd
cargo xtask learn check --all
```

## Step 4: Verify Documentation Rules

Confirm ASD-STE100 style rules, headers, and generated markers:

```sh verify=cmd
cargo xtask docs check
```

## Next Steps

* Practice [Onboarding Katas](./katas.yaml) in `.srx/learn-scratch/`.
* Return to the [Shulni Learning Hub](./README.md) or [Cookbook: Check](./cookbook-check.md).
