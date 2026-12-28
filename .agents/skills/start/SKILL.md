---
name: start
description: "Start a detached worktree from origin/main and run baseline Shulni checks."
disable-model-invocation: true
---

1. Create a detached worktree from `origin/main`:
   ```sh
   git worktree add --detach "${SRX_WORKTREE_ROOT:-../worktrees}/shulni-<slug>" origin/main
   ```
2. Do not create a task branch. Keep trunk-based development on `main`.
3. Install local Git hooks with `cargo xtask install-hooks`.
4. Verify Git identity (`git config user.name` and `git config user.email`).
   Maintainers use GitHub username `sarvex` and `sarvex@tantrh.com`.
   Maintainers keep `gpg.format=ssh` and `commit.gpgsign=true`.
   External fork contributors may leave SSH commit signing optional.
5. Run `cargo xtask agents check` and `cargo xtask gates check` before making edits.
6. Read [learn/quickstart.md](./learn/quickstart.md) for standalone pure-Rust checks.

<!-- srx:door:generated -->
