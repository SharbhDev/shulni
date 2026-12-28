---
name: worktree-commit
description: Create a dedicated Shulni worktree, verify SSH-signed commits, rebase, push to Tantrh/shulni main, and clean up.
---

# Shulni Worktree Commit Workflow

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Use this skill for every parallel or multi-commit change inside `Tantrh/shulni`.

## Procedure

1. Fetch latest `origin/main` inside the Shulni repository.
2. Create a detached worktree at `~/Knowledge/worktrees/shulni-<slug>` from `origin/main`.
3. Do not create a task branch. Keep trunk-based development on `main`.
4. Do not use `/tmp` or share the submodule checkout across concurrent sessions.
5. Set worktree identity to GitHub username `sarvex` and `sarvex@tantrh.com`.
6. Run `git config core.hooksPath .githooks` inside the worktree.
7. Verify both `user.name` and `user.email` before each commit.
8. Run `cargo xtask hook pre-commit` and targeted crate tests.
9. Stage only files for one logical change and commit with SSH signing active.
10. Write the commit message without agent names or agent trailers.
11. Do not pass `--no-verify` or `--no-gpg-sign`.
12. Fetch `origin/main`, run `git rebase origin/main`, and push with `git push origin HEAD:main`.
13. Do not force-push `main`.
14. Remove the worktree after push succeeds.
