---
diataxis: howto
scope: shipped_001
paths:
  - "Cargo.toml"
  - ".srx/gates.yaml"
symbols:
  - "cargo xtask install-hooks"
  - "cargo xtask gates check"
  - "cargo xtask learn"
diagnostics:
  - "EFF_LEAK"
---
# Cookbook: Ship Your First Signed PR in 15 Minutes

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Cookbook: Verify](./cookbook-verify.md)

Use this cookbook to prepare a clean branch, run offline checks, and open a signed DCO pull request.
All commands run locally with stable Rust `1.92.0+`.

## Prerequisites

* Fork and clone `Tantrh/shulni`, then install stable Rust `1.92.0+`.
* Check your Rust toolchain version first.

```sh verify=external
rustup --version
```

```sh verify=output
rustup 1.28.0
```

## Step 1: Install Hooks and Check Identity

Install repository Git hooks and verify your DCO identity:

```sh verify=cmd
cargo xtask install-hooks
```

## Step 2: Validate Gates and Docs

Run gates and documentation checks before you commit:

```sh verify=cmd
cargo xtask gates check
```

```sh verify=cmd
cargo xtask docs check
```

## Step 3: List Onboarding Katas

Confirm all twelve offline katas are registered:

```sh verify=cmd
cargo xtask learn list
```

## Step 4: Check Excluded Flagship and Site Crates

Test excluded crates directly with `--manifest-path`:

```sh verify=external
cargo test --manifest-path crates/sn-flagship/Cargo.toml
```

## Step 5: Commit with DCO Sign-Off

Stage only your owned files and commit with `-s`:

```sh verify=external
git add <owned-paths>
git commit -s -m "docs(learn): describe your change"
```

Push your branch to your fork and open a pull request on GitHub.

## Next Steps

* Practice [Onboarding Katas](./katas.yaml) in `.srx/learn-scratch/`.
* Return to the [Shulni Learning Hub](./README.md) or [Cookbook: C11](./cookbook-c11.md).
