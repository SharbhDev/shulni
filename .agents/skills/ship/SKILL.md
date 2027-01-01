---
name: ship
description: "Take one ready Shulni plan item from design review through tests to origin/main."
disable-model-invocation: true
---

Arguments: `<argument>` (optional `<task-key>`, optional `--dry-run`).

1. Run `cargo xtask flow doctor` and `cargo xtask plan check`. Stop on failure.
2. Select the given item, or the next ready item in `plan/README.md` whose dependencies are complete.
   Stop under `--dry-run` after you show the item and its acceptance criteria.
3. Run `/start <slug>` to open a detached worktree from `origin/main`.
4. Before you edit code, read the item, its `specs/` and `adr/` links, and its gate in `.srx/gates.yaml`.
   Run cold-context reviewers for design, scope, and readiness. Resolve each contradiction.
5. Write failing tests first for the happy path, errors, and fail-closed limits. Apply the smallest change that passes.
   Ask a human after two failed attempts on the same check. Never weaken an assertion or a lint.
6. Update the records:
   - Add `CHANGELOG.d/<YYYYMMDD>-<slug>.md`.
   - Set the task status in `plan/tasks/`, then run `cargo xtask plan sync`.
   - Run `cargo xtask docs sync`.
7. Run `/check`. Commit the scoped files with `git commit -s`.
   Run `/review origin/main..HEAD` in a cold context.
   Fix each `CONCERN` and `DAMAGING` finding in a new commit. Then run `/check` and the review again.
8. Run `/land --reviewed-head <40-hex>` with the reviewed `HEAD`.
   Keep `VERSION` at its current value. Do not create a release tag without explicit maintainer approval.
9. Report the item, tests, review verdict, and landed commit. Use `/promote` to advance the Sharbh pin.

<!-- srx:door:generated -->
