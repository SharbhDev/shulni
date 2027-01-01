---
name: promote
description: "Audit landed Shulni commits and advance the Sharbh submodule pin."
disable-model-invocation: true
---

Arguments: `<argument>` (optional `<commit>`, optional `--dry-run`).

Shulni lands directly on `origin/main`. It has no Refinery queue.
This door promotes landed commits to the `./shulni` submodule pin in `Tantrh/sharbh`.

1. Fetch `origin` here and in the Sharbh repository. Select `<commit>` or `origin/main`.
2. Read the current pin with `git ls-tree origin/main shulni` in Sharbh.
   Stop if the selected commit is not on `origin/main` here or does not descend from the pin.
3. Run `cargo xtask flow issue ci-status --commit <sha>`. Stop unless CI is `green`.
4. Run `/check` in a detached worktree at the selected commit.
5. List `git log --oneline <pin>..<sha>`.
   Run a cold-context review on `git diff <pin>..<sha>`.
   Flag interactions between commits, `ModuleSeam` ABI drift, bootstrap-stage drift, and invariant regressions.
6. Present the pin range, CI state, and findings. Stop under `--dry-run`.
   Wait for explicit human confirmation.
7. Create a detached Sharbh worktree with `cargo xtask flow start shulni-pin` from the Sharbh repository.
   Update only the `shulni` gitlink. Follow the Sharbh `AGENTS.md` identity and commit rules.
   Commit `chore(deps): bump shulni submodule to <short-sha>` with SSH signing and a DCO trailer.
8. Rebase and push `HEAD:main` in Sharbh without force-push.
   Remove both worktrees. Report the old pin, new pin, and Sharbh commit.

<!-- srx:door:generated -->
