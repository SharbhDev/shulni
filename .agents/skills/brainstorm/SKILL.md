---
name: brainstorm
description: "Run read-only ideation to align scope before Shulni planning or drafting."
disable-model-invocation: true
---

Arguments: `<argument>` (concept, problem statement, or target path).

1. Do not edit tracked files during `/brainstorm`.
   Write notes only to gitignored `.srx/runs/<run_id>/brainstorm.md`. Redact secrets.
2. Read the affected principles, specifications, ADRs, and crates.
   Ground each option in live code and in these boundaries:
   - `SN-P01` to `SN-P12` and `SN-INV-01`.
   - Zero hidden GC, zero `'a` lifetimes, and zero macros.
   - `Prangri` and Sharbh seam compatibility, and `RP2350` SRAM limits.
3. Ask short alignment questions through native multiple-choice prompts.
   Prefix Option 0 with `(Recommended)`.
4. Record decisions, non-goals, key risks, and rejected options in the notes file.
5. Hand off to `/hyperplan` or `/spec`.
   Wait for explicit human confirmation before any tracked file write.

<!-- srx:door:generated -->
