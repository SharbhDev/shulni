---
description: "Perform a read-only cold review against Shulni principles and invariants."
---

Arguments: `$ARGUMENTS` (commit SHA, branch range, `HEAD`, or `--pr <n>`).

This door is strictly read-only. Do not write to GitHub or Git.

1. Inspect only the target diff and affected contracts.
   For `--pr <n>`, call read-only `cargo xtask flow pr inspect <n> --diff`. Never check out or run `cargo` on untrusted fork branches.
2. Audit against `principles/` (`SN-P01` to `SN-P12`), `DEFERRED.md`, and `specs/`:
   - Zero lifetime leaks, zero hidden GC, zero C11 UB, and intact `SN-INV-01`.
   - Zero `edit-CAS` drift and zero external deps in `sn-xtask`.
   - Sole `Apache-2.0` (`LLVM-exception` strictly on `crates/sn-base`).
   - ASD-STE100 Issue 9 prose and regression tests.
3. Assign one verdict (`SAFE`, `SAFE-WITH-NOTES`, `CONCERN`, or `DAMAGING`).
   Deterministic checks govern advisory review notes.
4. Report a table of file, invariant, finding, severity, and verdict. Route `CONCERN` and `DAMAGING` items forward through `/fix`.

<!-- srx:door:generated -->
