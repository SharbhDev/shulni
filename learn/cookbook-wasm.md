---
diataxis: howto
scope: shipped_001
paths:
  - "crates/srx-sn/probes/blood/main.sn"
  - "crates/sn-site/Cargo.toml"
symbols:
  - "srx-sn"
  - "cargo xtask site check"
  - "cargo xtask learn"
diagnostics:
  - "EFF_LEAK"
---
# Cookbook: Check Blood Probe, Budgets, and Site

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Cookbook: Verify](./cookbook-verify.md)

Use this cookbook to type-check the blood probe, verify static memory budgets, and validate site builds offline.
Every command runs locally with stable Rust `1.92.0+`.

## Prerequisites

* Clone `shulni` and install stable Rust `1.92.0+`.
* Verify your Rust toolchain version first.

```sh verify=external
rustup --version
```

```sh verify=output
rustup 1.28.0
```

## Step 1: Check the Blood Probe

Parse, type-check, and effect-check `crates/srx-sn/probes/blood/main.sn`:

```sh verify=cmd
cargo run -p srx-sn -- check crates/srx-sn/probes/blood/main.sn
```

## Step 2: Check Static SRAM Budgets

Evaluate stack-frame and SRAM budgets on the RP2350 probe:

```sh verify=cmd
cargo run -p srx-sn -- budget crates/srx-sn/probes/rp2350/main.sn
```

## Step 3: List Onboarding Katas

Confirm all ten offline katas are registered in `learn/katas.yaml`:

```sh verify=cmd
cargo xtask learn list
```

## Step 4: Verify Static Portal Outputs

Build and verify website and GitHub Pages static outputs offline:

```sh verify=cmd
cargo xtask site check
```

## Next Steps

* Practice [Onboarding Katas](./katas.yaml) in `.srx/learn-scratch/`.
* Return to the [Learn Index](./README.md) or [Cookbook: Check](./cookbook-check.md).
