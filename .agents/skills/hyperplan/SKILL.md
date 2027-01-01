---
name: hyperplan
description: "Run read-only parallel research and a cold-context plan audit for Shulni."
disable-model-invocation: true
---

Arguments: `<argument>` (goal statement or plan item; optional `--full`).

1. Do not edit tracked files during `/hyperplan`.
   Write all output to gitignored `.srx/runs/<run_id>/`. Redact secrets.
2. Run `/map`, or reuse a `map.yaml` that matches the current `HEAD`.
3. Read `principles/README.md`, `adr/README.md`, `specs/README.md`, and `.srx/gates.yaml`.
   Check each proposal against these boundaries:
   - `SN-P01` to `SN-P12` and `SN-INV-01`.
   - Zero hidden GC, zero `'a` lifetimes, and zero macros.
   - `Prangri` and Sharbh seam compatibility, and `RP2350` SRAM limits.
4. Start parallel read-only scouts for code, specifications, and plan items.
   Give external scouts no private repository files.
5. Compare at least two designs across `Backend Tier 1` (ISO C11), `Backend Tier 2` (`WASI 0.3`), and `FoundationBridge`.
   Write `decision-brief.md` with failure modes, rejected options, file ownership, and acyclic task dependencies.
6. Start fresh cold-context reviewers on the brief only. Do not give them scout logs.
   Cover design, code facts, implementation readiness, and style.
   With `--full`, add scope, comprehension, and alternative-design reviewers.
   If subagents are unavailable, review in one session and record `single_session_degraded`.
7. Present the brief, findings table, and proposed `plan/` or `adr/` changes.
   Wait for explicit human confirmation before any tracked file write.

<!-- srx:door:generated -->
