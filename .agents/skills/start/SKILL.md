---
name: start
description: "Start a contributor branch or portable worktree and run baseline Shulni checks."
disable-model-invocation: true
---

1. Work on a branch inside your fork, or create a portable worktree from `origin/main`:
   ```sh
   git worktree add -b feat/<slug> "${SRX_WORKTREE_ROOT:-../worktrees}/shulni-<slug>" origin/main
   ```
2. Install local Git hooks with `cargo xtask install-hooks`.
3. Verify any non-empty Git identity (`git config user.name` and `git config user.email`).
   Maintainers keep `gpg.format=ssh` and `commit.gpgsign=true`.
   External fork contributors may leave SSH commit signing optional.
4. Run `cargo xtask agents check` and `cargo xtask gates check` before making edits.
5. Read [learn/quickstart.md](./learn/quickstart.md) for standalone pure-Rust checks.

<!-- srx:door:generated -->
