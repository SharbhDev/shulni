# Shulni Intern Onboarding Guide

* **Author:** Sarvex Jatasra
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Developer Handbook](./developer.md) | [CONTRIBUTING](../CONTRIBUTING.md)

Welcome to **Shulni (`sn` / `.sn`)**. This guide takes you from a fresh fork to your first verified DCO-signed commit.

## 1. Repository Layout

| Directory | Purpose |
| :--- | :--- |
| `crates/sn-base/` | `#![no_std]` zero-alloc core library (`FrameArena`, `SlabPool`, `Secret<T>`). |
| `crates/sn-sys/` | `#![no_std]` system primitives (`SpscRing`, `CoreReactor`, SP 800-90B entropy). |
| `crates/srx-sn/` | Zero-dependency Stage 1 bootstrap compiler (`frontend`, `ir`, `c11`, `cas`). |
| `crates/sn-xtask/` | Zero-dependency pure-Rust repo automation (`cargo xtask`). |
| `crates/sn-site/` | Static portal builder for `shulni.dev`. |
| `plan/` | Git-native epics, tasks, and Mermaid DAG. |

## 2. First Local Check Loop

Create a detached worktree from `origin/main` (`${SRX_WORKTREE_ROOT:-../worktrees}/shulni-<slug>`). Do not create a task branch:

```sh
cargo xtask install-hooks
cargo run -p srx-sn -- check probes/blood/main.sn
cargo test --workspace
cargo xtask docs check
cargo xtask plan check
cargo xtask agents check
cargo xtask gates check
cargo xtask changelog check
```

## 3. Your First Change Workflow

```mermaid
flowchart LR
    WT["Fork branch or portable worktree"] --> Edit["Make one small logical edit"]
    Edit --> Check["Run cargo xtask hook pre-commit"]
    Check --> Commit["Commit with git commit -s (DCO 1.1)"]
    Commit --> Push["Rebase onto origin/main and push"]
```

* Commit with `git commit -s` so the DCO 1.1 `Signed-off-by:` trailer passes `commit-msg`.
* External fork contributors may leave SSH commit signing optional.
* Maintainers keep `gpg.format=ssh` and `commit.gpgsign=true` on `main` and release tags.
* Never pass `--no-verify`.
* Never edit projected files (`AGENTS.md`, `GEMINI.md`, `.claude/`, `.cursor/`, `.gemini/`, `.grok/`, `.opencode/`) by hand; edit `.agents/` and run `cargo xtask agents render`.
* Read [developer.md](./developer.md) next before modifying compiler code.
