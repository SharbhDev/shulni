---
name: land
description: "Verify changes, commit with DCO 1.1 trailer, rebase, push, and clean up."
disable-model-invocation: true
---

Arguments: `<argument>` (optional `<slug>`, optional `--reviewed-head <40-hex>`).

1. Confirm you are inside a detached worktree (`${SRX_WORKTREE_ROOT:-../worktrees}/shulni-<slug>`).
   Do not create or push a branch. Always land on `origin/main`.
2. Run `cargo xtask hook pre-commit`.
   If you edited `crates/sn-site/` or site-rendered docs, also run `cargo xtask site check`.
3. Stage only task-scoped files.
   Commit with a DCO 1.1 trailer: `git commit -s -m "<type>(<scope>): <summary>"`.
   Use GitHub username `sarvex` and `sarvex@tantrh.com` for maintainer commits.
   Write the commit message without agent names or agent trailers.
   Maintainers sign commits on `main` and tags with SSH (`commit.gpgsign=true`).
   Never pass `--no-verify`.
4. Run a cold-context review on `git diff origin/main..HEAD`.
   Fix each blocker in a new commit, then review again.
   Skip this step only when `--reviewed-head` matches live `git rev-parse HEAD`.
5. Fetch `origin` and rebase onto `origin/main`.
   Always land on `origin/main` with `git push origin HEAD:main`.
   Do not force-push `main`.
   Maintainers verify the signature with `git log -n 1 --format=fuller --show-signature`.
6. Remove any temporary worktree with `git worktree remove <path>` and run `git worktree prune`.

<!-- srx:door:generated -->
