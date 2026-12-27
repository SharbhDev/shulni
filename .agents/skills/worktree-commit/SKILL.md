---
name: worktree-commit
description: Create a dedicated Shulni worktree, verify SSH-signed commits, rebase, push to Tantrh/shulni main, and clean up.
---

# Shulni Worktree Commit Workflow

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Use this skill for every parallel or multi-commit change inside `Tantrh/shulni`.

## Procedure

1. Fetch latest `origin/main` inside the Shulni repository.
2. Create a dedicated worktree at `~/Knowledge/worktrees/shulni-<slug>` branched from `origin/main`.
3. Do not use `/tmp` or share the submodule checkout across concurrent sessions.
4. Set repo-local identity to `Sarvex ☠ Jatasra` and `sarvex.jatasra@gmail.com`.
5. Run `git config core.hooksPath .githooks` inside the worktree.
6. Verify both `user.name` and `user.email` before each commit.
7. Run `cargo xtask hook pre-commit` and targeted crate tests.
8. Stage only files for one logical change and commit with SSH signing active.
9. Do not pass `--no-verify` or `--no-gpg-sign`.
10. Fetch `origin/main`, run `git rebase origin/main`, and push with `git push origin HEAD:main`.
11. Do not force-push `main`.
12. Remove the worktree and delete the merged local branch after push succeeds.
