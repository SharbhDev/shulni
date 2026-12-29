# Shulni Five-Minute Quickstart

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [CONTRIBUTING.md](../CONTRIBUTING.md) | [Shulni Spec](../specs/sn.md) | [Plan Dashboard](../plan/README.md)

Use this guide to build, check, and test **Shulni (`sn` / `.sn`)** locally with stable Rust `1.92.0+`.

## 1. Standalone Pure-Rust Check (No External Tools)

Run the compiler probe check first. You do not need `srx-flow` or `cvc5` for this step.

```bash
cargo run -p srx-sn -- check probes/blood/main.sn
cargo xtask verify stdlib --strict-no-trap --summary
cargo test --workspace
```

Install local Git hooks and check agent projections without external binaries:

```bash
cargo xtask install-hooks
cargo xtask agents check
cargo xtask docs check
```

## 2. Optional: Emit Strict ISO C11 and Inspect Output

Emit strict ISO C11 and ABI headers from the same probe:

```bash
cargo run -p srx-sn -- emit-c11 --out-dir target/sn/blood --abi-dir target/sn/blood/abi probes/blood/main.sn
```

## 3. AI-Assisted Contributors

Canonical agent rules and front-doors live under `.agents/`.
Coding-agent runtimes, including Grok, share the same projections (`cargo xtask agents check`).

* Run `/start` ([.agents/doors/start.md](../.agents/doors/start.md)) before editing.
* Run `/land` ([.agents/doors/land.md](../.agents/doors/land.md)) to land on `origin/main`.
* Commit every change with a DCO 1.1 trailer (`git commit -s`).
* Review every AI-generated diff yourself before you land on `origin/main`.
* Do not create branches. Use detached worktrees only.
* Do not edit generated command files directly; edit `.agents/` and run `cargo xtask agents render`.

## 4. Next Steps

* Pick a role guide from [learn/README.md](./README.md).
* Follow [agent-edit.md](./agent-edit.md) for the 60-second `probes/blood/main.sn` repair demo.
* Follow [cookbook-check.md](./cookbook-check.md) for a step-by-step check and C11 emit workflow.
* Follow [cookbook-pr.md](./cookbook-pr.md) to ship your first signed DCO pull request in 15 minutes.
* Check [troubleshooting.md](./troubleshooting.md) for compiler diagnostics and hook errors.
* Read [CONTRIBUTING.md](../CONTRIBUTING.md) for fork and maintainer signing rules.
* Try the interactive drills and live studio at [shulni.dev/learn/](https://shulni.dev/learn/).
