---
diataxis: howto
scope: shipped_001
paths:
  - "Cargo.toml"
  - ".srx/gates.yaml"
symbols:
  - "cargo xtask gates check"
  - "cargo xtask docs check"
  - "cargo xtask learn"
diagnostics:
  - "EFF_LEAK"
---
# Cookbook: Verify Gates, Agents, and Katas

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Cookbook: C11](./cookbook-c11.md)

Use this cookbook to validate `.srx/gates.yaml`, verify agent sync, and check all ten onboarding katas offline.
Every command runs locally with stable Rust `1.92.0+` and zero external tool downloads.

## Prerequisites

* Clone `shulni` and install stable Rust `1.92.0+`.
* Verify your Rust toolchain version first.

```sh verify=external
rustup --version
```

```sh verify=output
rustup 1.28.0
```

## Step 1: Validate Gates Manifest

Check `.srx/gates.yaml` and zero-entitlement invariants:

```sh verify=cmd
cargo xtask gates check
```

## Step 2: Check Agent Config Sync

Confirm projected agent configs match canonical `.agents/` sources:

```sh verify=cmd
cargo xtask agents check
```

## Step 3: List Onboarding Katas

Confirm all ten offline katas are registered in `learn/katas.yaml`:

```sh verify=cmd
cargo xtask learn list
```

## Step 4: Verify Documentation Rules

Confirm ASD-STE100 headers, links, ABI checks, and refcheck rules:

```sh verify=cmd
cargo xtask docs check
```

## Next Steps

* Practice [Onboarding Katas](./katas.yaml) in `.srx/learn-scratch/`.
* Continue to [Cookbook: WASM](./cookbook-wasm.md) or return to the [Learn Index](./README.md).
