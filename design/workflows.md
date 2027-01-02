# Shulni Agentic Compiler Development Workflows

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Workflow
* **Standard:** ASD-STE100 Issue 9
* **References:** [AGENTS.md](../AGENTS.md) | [Roadmap](./roadmap.md) | [Plan DAG](../plan/README.md) | [Core Principles](../principles/README.md)

This document defines the workflow for humans and agents developing **Shulni (`sn` / `.sn`)** inside `Tantrh/shulni`.

```mermaid
flowchart LR
    S["/start: Dedicated Worktree"] --> B["Edit Code, Specs, or Docs"]
    B --> C["/check: cargo xtask + 3-OS C11"]
    C --> R["/review: Cold EGM Audit vs SN-P01..P12"]
    R --> L["/land: Atomic SSH-Signed Commit + Push"]
    L --> P["Parent sharbh Parity Runner Check"]
```

## 1. Worktree and Identity Discipline

* Create one isolated detached worktree per task at `~/Knowledge/worktrees/shulni-<slug>` from `origin/main`.
* Always land on `origin/main`. Use detached worktrees. Do not create branches.
* Never share one mutable working tree across parallel sessions.
* Verify `git config user.name` equals `sarvex` and `git config user.email` equals `sarvex@tantrh.com`.
* Keep `gpg.format=ssh` and `commit.gpgsign=true`. Never pass `--no-gpg-sign` or `--no-verify`.
* Install hooks with `cargo xtask install-hooks` (sets `git config core.hooksPath .githooks`, compatible with Git submodules).

## 2. Verification Matrix Before Landing

| Scope Changed | Required Commands |
| :--- | :--- |
| **Compiler (`srx-sn`), `sn-base`, `sn-sys`** | `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo test --release -p srx-sn --test conformance` (with `SRX_SN_CC=gcc` on Linux). |
| **Tooling (`sn-xtask`)** | `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml -- --check`, `cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings`, `cargo test --manifest-path crates/sn-xtask/Cargo.toml`. |
| **Docs, Principles, Dossiers, Plan** | `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask gates check`. |
| **Agent Rules & Doors (`.agents/`)** | `cargo xtask agents render`, `cargo xtask agents check`. |
| **Static Site (`sn-site`)** | `cargo xtask site check` (verifies `website` and `gh-pages`, gzip caps, `llms-full.txt`, STE-100 copy, zero broken links). |
| **Cross-Repo ABI Seams (`abi/*.h`)** | Run `cargo xtask sn parity-lint`, `parity-proto`, `parity-sbc`, `parity-runtime`, and `bootstrap-stage2` from `Tantrh/sharbh`. |
| **`G2` Agentic Benchmark & `G15` Token Caps** | `cargo xtask g2 --count-bpe-only --model qwen2.5-coder:7b --srx-sn target/release/srx-sn`, `cargo xtask g2 --suite default\|edit-xyz --backend llama-server --grammar-sn --seeds 3`. |

Agents inspect, repair, and connect to `srx-sn` with `srx-sn repo-map`, `srx-sn fix`, `srx-sn mcp`, and `--max-diagnostics` / `--no-diag-cap` (see [specs/sn.md](../specs/sn.md)).

## 3. Canonical `.agents/` Doors

All canonical rules and command templates live under `.agents/`. Project across agent runtimes (`AGENTS.md`, `GEMINI.md`, `.claude/`, `.cursor/`, `.gemini/`, `.codex/`, `.grok/`, `.opencode/`) with `cargo xtask agents render`.

| Door | Purpose |
| :--- | :--- |
| `/start` | Create worktree, verify Git identity, run `gates check`. |
| `/check` | Run full Rust, C11, docs, plan, agents, gates, and site checks. |
| `/spec` | Update `specs/` and `adr/` while keeping `Backend Tier 1/2/3` and `Stage 1/2a/2b` distinct. |
| `/fix` | Run read-only intake (`validate-intake --profile shulni`), PR audit (`pr inspect`/`review`), or Red-First `shulni-fix-<n>-<slug>` fixes. |
| `/triage` | Classify failures and GitHub issues into `Mechanical`, `SignatureWidening`, `CapabilityChange`, `StaleHandle`, `SplitRequired`, or `PqcUnsafe`. |
| `/review` | Perform strictly read-only cold review against `SN-P01`–`SN-P12` and `DEFERRED.md` (including `--pr <n>`). |
| `/ship` | Pick next ready task from `plan/README.md`, implement, verify, and sync DAG. |
| `/scout` | Refresh live-verified peer language dossiers and `design/landscape.md`. |
| `/brainstorm` | Stress-test proposed language changes against permanent invariants. |
| `/map` | Build a read-only map of crates, `.sn` modules, gates, and dependencies. |
| `/hyperplan` | Run parallel research, compare designs, and audit the plan in a cold context. |
| `/recast` | Study an upstream project in Room A, then verify its clean-room bundle for `/ship`. |
| `/onboard` | Give a read-only tour of the layout, quickstart, and katas. |
| `/report` | Report readiness, or draft, redact, and file a bug or feature issue. |
| `/land` | Run `pre-commit` + `site check` (with optional `--reviewed-head <40-hex>`), commit with DCO + SSH sign, rebase, land on `origin/main`, and clean the worktree. |
| `/promote` | Audit landed commits and advance the `shulni` submodule pin in `Tantrh/sharbh`. |

Shulni delegates `cargo xtask flow` and `cargo xtask agents render|check` to canonical `srx-flow` ([Sharbh unified `/fix` workflow design](https://github.com/Tantrh/sharbh/blob/main/design/fix.md)).

## 4. Protected Paths and Cross-Repo Lockstep

* Do not rename or move the `.sn` files under `probes/`, `wave1/`, `wave3/`, or `wave4/` referenced by `Tantrh/sharbh` (`crates/srx-xtask/src/sn.rs`).
* Keep `brand/themes/shulni.toml` byte-identical to `Tantrh/sharbh` (`brand/themes/shulni.toml`).
* Keep `.srx/gates.yaml` at `18 + 7` entries, `.srx/c11-toolchains.yaml` at `6` entries, and `tasks.yaml` at `30` entries.
