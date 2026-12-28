---
description: "Triage pending Shulni failures, plan tasks, and GitHub issues."
---

Arguments: `$ARGUMENTS` (optional `--plan-only`, `--label <name>`, `--type <Bug|Feature>`).

1. Read failing C11 conformance, Miri, sn-site, or G0-G17 gate logs.
2. Run `cargo xtask flow issue fetch --json` (passing any `--label` or `--type` filter).
3. Classify each issue as `Mechanical`, `SignatureWidening`, `CapabilityChange`, `StaleHandle`, `SplitRequired`, or `PqcUnsafe`.
4. Link actionable defects to a `plan/tasks/` item and `.srx/gates.yaml` gate ID.
5. Record deferred items in `DEFERRED.md` with an exit criterion and owner milestone.
6. Present a concise decision table and stop before writes under `--plan-only`.
7. After explicit approval, apply `cargo xtask flow issue claim <n>` or `cargo xtask flow issue comment <n> --body "<question>" --clarify`.

<!-- srx:door:generated -->
