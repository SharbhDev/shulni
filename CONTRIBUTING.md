# Contributing to Shulni

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

## Getting Started

Read these files before you open a pull request:

* [learn/quickstart.md](./learn/quickstart.md) for the five-minute standalone quickstart.
* [learn/README.md](./learn/README.md) for role-based onboarding guides and key terms.
* [README.md](./README.md) for the project overview and Trika role.
* [AGENTS.md](./AGENTS.md) for license boundaries, writing rules, and Git policy.
* [CONDUCT.md](./CONDUCT.md) for community expectations.

## Local Branch, Worktree, and Hook Setup

1. Work on a branch inside your fork, or create a portable worktree from `origin/main`:

   ```sh
   git worktree add -b feat/<slug> "${SRX_WORKTREE_ROOT:-../worktrees}/shulni-<slug>" origin/main
   ```

2. Install local Git hooks (zero external `srx-flow` binary required):

   ```sh
   cargo xtask install-hooks
   ```

3. Verify your Git identity (`user.name` and `user.email`):

   ```sh
   git config user.name
   git config user.email
   ```

   Any non-empty name and email are accepted on external forks.

## Commit and Signing Rules

* Every commit must include a DCO 1.1 `Signed-off-by: Name <email>` trailer (`git commit -s`). Zero CLA is required.
* **External fork contributors:** SSH commit signing is optional on pull requests.
* **Maintainers:** SSH commit and tag signing (`gpg.format=ssh`, `commit.gpgsign=true`) are enforced server-side on `main` and release tags.
* Make one atomic commit per logical change.
* Never pass `--no-verify`.
* Write documentation and messages in ASD-STE100 Issue 9 style.
* Edit agent rules and front-doors only under `.agents/`, then run `cargo xtask agents render`.

## Required Verification Before Commit

Run the checks that match your changes:

```sh
cargo run -p srx-sn -- check crates/srx-sn/probes/blood/main.sn
cargo xtask agents check
cargo xtask hook pre-commit
cargo test --workspace
```

Before opening a full PR touching compiler, docs, or site code, run:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask docs check
cargo xtask plan check
cargo xtask gates check
cargo xtask changelog check
cargo xtask site check
```

## AI-Assisted Contributions

* Start with `/start` ([.agents/doors/start.md](./.agents/doors/start.md)) and finish with `/land` ([.agents/doors/land.md](./.agents/doors/land.md)).
* Review every AI-generated diff yourself before pushing.
* Keep `cargo xtask agents check` green across all six runtimes.
