# Shulni Learning Hub

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Overview](../README.md) | [CONTRIBUTING.md](../CONTRIBUTING.md) | [AGENTS.md](../AGENTS.md) | [Plan Dashboard](../plan/README.md)

Start with **Shulni (`sn` / `.sn`)** in five minutes.
Every command below runs locally with stable Rust `1.92.0+` and zero external tool downloads.

## Three Entry Doors

| Door | Purpose | Action |
| :--- | :--- | :--- |
| **1. First Run** | Check a `.sn` probe and run stdlib verification locally. | Follow [quickstart.md](./quickstart.md) or run `/onboard` ([.agents/doors/onboard.md](../.agents/doors/onboard.md)). |
| **2. Practice** | Run offline `srx-sn check` katas in `.srx/learn-scratch/` (not an OS sandbox). | Run `cargo xtask learn list` ([katas.yaml](./katas.yaml)). |
| **3. Start Work** | Open a detached worktree from `origin/main` and check hooks. | Run `/start` ([.agents/doors/start.md](../.agents/doors/start.md)). |
| **4. Land Work** | Verify changes, add a DCO 1.1 trailer, rebase, and land on `origin/main`. | Run `/land` ([.agents/doors/land.md](../.agents/doors/land.md)). |

## Key Terms

* **Vyuha:** Four sibling repositories under `Tantrh`: `sharbh` (ADE), `shulni` (language), `prangri` (UI toolkit), and `mandrh` (OS substrate).
* **Trika:** Three sibling repositories under `Tantrh`: `sharbh` (ADE), `shulni` (language), and `prangri` (UI toolkit).
* **Lexical arenas:** Scoped memory regions that replace lifetime annotations and garbage collection.
* **Explicit effects:** Function-level `! { ... }` rows listing allowed I/O, timer, task, allocation, FFI, and crypto effects.
* **`edit-CAS`:** Content-addressed function-lease patching designed for safe local AI edits.
* **`SN-INV-01`:** Cryptographic opacity invariant keeping `Secret<T>` out of Stage 1 ISO C11 output.
* **DCO 1.1:** Developer Certificate of Origin trailer (`Signed-off-by: Name <email>`) added by `git commit -s`.

## Role-Based Guides

| Guide | Audience | Focus |
| :--- | :--- | :--- |
| [quickstart.md](./quickstart.md) | First-time contributors | Five-minute `srx-sn check`, stdlib verification, hooks, and AI rules. |
| [agent-edit.md](./agent-edit.md) | Local agents | First probe check, previewed `edit-CAS` repair, and digest-matched commit. |
| [cookbook-check.md](./cookbook-check.md) | First-time contributors | Format, check, emit C11, and validate docs offline. |
| [cookbook-c11.md](./cookbook-c11.md) | Compiler and embedded engineers | Emit strict ISO C11 for `rp2350`, inspect ABI headers, and check katas. |
| [cookbook-verify.md](./cookbook-verify.md) | All contributors | Validate `.srx/gates.yaml`, agent sync, docs checks, and all ten katas. |
| [cookbook-wasm.md](./cookbook-wasm.md) | Runtime and web engineers | Check blood probe, SRAM budgets, katas, and static portal outputs. |
| [cookbook-pr.md](./cookbook-pr.md) | First-time contributors | Install hooks, verify gates and katas, and open a DCO PR in 15 minutes. |
| [troubleshooting.md](./troubleshooting.md) | All contributors | Four-part cards for compiler diagnostics and DCO hook failures. |
| [intern.md](./intern.md) | New contributors | Repository layout, detached worktree setup, first checks, and DCO commits. |
| [developer.md](./developer.md) | Compiler and stdlib engineers | `srx-sn` pipeline, 3-Stratum rules, `edit-CAS`, C11 conformance, and `sn-site`. |
| [architect.md](./architect.md) | Systems architects | `ModuleSeam`, `FoundationBridge`, `Backend Tier 1/2/3`, bootstrap, and `SN-INV-01`. |
| [manager.md](./manager.md) | Engineering and product leads | Dual-gate governance, `plan/` DAG, `DEFERRED.md`, GTM KPIs, and `Apache-2.0` policy. |

## Vyuha Learning Portals

* **Sharbh ADE (`sr` / `srx`):** [sharbh.dev/learn/](https://sharbh.dev/learn/) · [Tantrh/sharbh](https://github.com/Tantrh/sharbh)
* **Prangri Toolkit (`pn`):** [prangri.dev/learn/](https://prangri.dev/learn/) · [Tantrh/prangri](https://github.com/Tantrh/prangri)
* **Mandrh Substrate (`mn`):** [mandrh.dev/learn/](https://mandrh.dev/learn/) · [Tantrh/mandrh](https://github.com/Tantrh/mandrh)
* **Contributing Policy:** [CONTRIBUTING.md](../CONTRIBUTING.md)
