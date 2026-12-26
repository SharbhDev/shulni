---
diataxis: troubleshooting
scope: shipped_001
paths:
  - "crates/srx-sn/probes/blood/main.sn"
  - "crates/sn-xtask/src/hook.rs"
symbols:
  - "srx-sn"
  - "cargo xtask docs check"
diagnostics:
  - "EFF_LEAK"
  - "SN_IR_02"
  - "SN_INV_01"
  - "C11_NO_CRYPTO"
  - "SN_NO_TRAP_VIOLATION"
  - "CAS_EFFECT_LOCKED"
---
# Shulni Troubleshooting Guide

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Cookbook: Check](./cookbook-check.md)

Use this guide to fix common compiler and Git hook errors.
Each card lists the exact error, the cause, the fix steps, and one verify command.

## `EFF_LEAK`

<a id="EFF_LEAK"></a>

### 1. Exact Error

```sh verify=output
file.sn:4:5: [EFF_LEAK] Function calls an effect absent from its effect row.
# Exit code: 1
```

### 2. Cause

A function calls an effectful callee, but its `! { ... }` row omits that effect.
`srx-sn` blocks undeclared effect grants before backend emit.

### 3. Fix

1. Read the diagnostic message and identify the missing effect name.
2. Add the required effect to the function `! { ... }` row or remove the call.
3. Review the change before commit because `EFF_LEAK` requires `signature_widening`.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- check crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0
```

## `SN_IR_02`

<a id="SN_IR_02"></a>

### 1. Exact Error

```sh verify=output
file.sn:10:1: [SN_IR_02] Recursion or unbounded control flow is forbidden.
# Exit code: 1
```

### 2. Cause

A function violates the bounded-stack or bounded-loop IR rule.
MCU and strict profiles forbid recursive call cycles.

### 3. Fix

1. Inspect the call cycle with `srx-sn graph`.
2. Rewrite the recursion as a bounded loop with an explicit iteration cap.
3. Run `srx-sn budget` to verify stack-frame limits.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- graph --json crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0 with acyclic SCC summary
```

## `SN_INV_01`

<a id="SN_INV_01"></a>

### 1. Exact Error

```sh verify=output
file.sn:8:5: [SN_INV_01] Secret<T> or unsafe primitive crossed a forbidden boundary.
# Exit code: 1
```

### 2. Cause

Source code leaks `Secret<T>`, uses a forbidden crypto call, or bypasses cryptographic opacity rules.
This invariant blocks secret leakage before Stage 1 ISO C11 emit.

### 3. Fix

1. Keep `Secret<T>` inside a `CryptoArena` or `SecretLease` scope.
2. Remove direct prints, comparisons, or unapproved crypto primitives.
3. Run `srx-sn check` on the updated module.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- check crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0
```

## `C11_NO_CRYPTO`

<a id="C11_NO_CRYPTO"></a>

### 1. Exact Error

```sh verify=output
file.sn:3:1: [C11_NO_CRYPTO] Crypto primitive is forbidden in Stage 1 C11 emit.
# Exit code: 1
```

### 2. Cause

A module emits a cryptographic operation to Stage 1 ISO C11 output.
`srx-sn` blocks C11 crypto emission to protect `SN-INV-01`.

### 3. Fix

1. Move cryptographic work behind the approved `sn-base` or host boundary.
2. Keep the emitted C11 module free of secret-bearing primitives.
3. Re-run `emit-c11` after the edit.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- emit-c11 --out-dir target/sn/blood --abi-dir target/sn/blood/abi crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0
```

## `SN_NO_TRAP_VIOLATION`

<a id="SN_NO_TRAP_VIOLATION"></a>

### 1. Exact Error

```sh verify=output
file.sn:6:5: [SN_NO_TRAP_VIOLATION] Trapping operation inside a no-trap function.
# Exit code: 1
```

### 2. Cause

A function marked no-trap contains an operation that can trap at runtime.
`srx-sn` rejects unguarded arithmetic, index, or contract traps on that path.

### 3. Fix

1. Replace trapping calls with checked variants or explicit `else` fallbacks.
2. Remove calls to untrusted extern functions inside the no-trap path.
3. Run `srx-sn check` to confirm zero violations.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- check crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0
```

## `CAS_EFFECT_LOCKED`

<a id="CAS_EFFECT_LOCKED"></a>

### 1. Exact Error

```sh verify=output
file.sn:1:1: [CAS_EFFECT_LOCKED] Edit-CAS patch alters a locked effect row.
# Exit code: 2
```

### 2. Cause

An `edit-CAS` patch attempts to widen or modify a locked effect row.
The compiler returns exit code `2` and blocks the patch.

### 3. Fix

1. Inspect the current symbol handle and hashes with `cas-index`.
2. Rebase the patch against the locked effect row.
3. Request human review before any capability change.

### 4. Verify

```sh verify=cmd
cargo run -p srx-sn -- cas-index crates/srx-sn/probes/blood/main.sn
```

```sh verify=output
# Exit code: 0 with handle and hash JSON
```

## Missing DCO `Signed-off-by:` Trailer

<a id="DCO_MISSING"></a>

### 1. Exact Error

```sh verify=output
commit-msg failed: missing Signed-off-by: trailer.
# Exit code: 1
```

### 2. Cause

The commit message lacks a DCO 1.1 `Signed-off-by: Name <email>` trailer.
The local `.githooks/commit-msg` hook rejects unsigned DCO commits.

### 3. Fix

1. Run `git commit -s` to append your DCO trailer.
2. Confirm `git config user.name` and `git config user.email` match your identity.
3. Push only after local hooks pass.

### 4. Verify

```sh verify=external
git log -n 1 --format=%B
```

```sh verify=output
Signed-off-by: Your Name <you@example.com>
```
