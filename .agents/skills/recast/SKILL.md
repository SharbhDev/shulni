---
name: recast
description: "Run two-phase Room A/B walkthroughs and verify bundles for /ship."
disable-model-invocation: true
---

Arguments: `<argument>` (`study <owner/repo> --scope "<feature>" [--ref <ref>] [--approve-spdx <spdx>]` or `verify <bundle-dir> --key <key> --confirm-spec-sha256 <64-hex> [--room-a-dir <path>]`).

Use strict Room A/B separation. Never study upstream source code and edit `shulni` in one session.

### Mode 1: `study` (Room A)

1. Disable `ecc-memory` and `ck` MCP memory plugins before you start.
2. Run host-installed `labs-sync open <owner/repo> [--ref <ref>] [--approve-spdx <spdx>]`.
   Stop if the license gate rejects the target. Route proprietary or source-available lookups to `/scout`.
3. Read only the scoped upstream behavior inside `$SRX_ROOM_A_DIR`.
   Do not copy source code, prompts, templates, license headers, or `file:line` citations.
4. Write only `spec.md` and `oracle.yaml` into `~/.local/state/srx/recast/<run-id>/`.
   Start `spec.md` with a title and the `Author`, `Version`, `Status`, and `Standard` headers that `cargo xtask docs check` requires.
   Keep `spec.md` within `65,536` bytes with `mermaid` diagrams only and all five required H2 headings: `## Overview`, `## Observable Behavior`, `## Inputs and Outputs`, `## Edge Cases`, `## Invariants`.
   Keep `oracle.yaml` within `65,536` bytes and `64` cases with zero fenced blocks.
5. Run `labs-sync close --bundle <bundle-dir>` to delete the checkout and write `receipt.json`.
6. Unmount Room A, print `spec_sha256` and `receipt_sha256`, and stop for human review.

### Mode 2: `verify` (Room B, Fresh Session)

1. Run `srx-flow recast verify --bundle <bundle-dir> [--room-a-dir <path>] --copy-to plan/recast/<key> --confirm-spec-sha256 <64-hex> --json`.
   Stop on any non-zero exit code. Do not copy `receipt.json` into Git.
2. Add `plan/tasks/<key>.md`, then run `cargo xtask plan sync` and `cargo xtask plan check`.
   Link `plan/recast/<key>/spec.md` and `plan/recast/<key>/oracle.yaml`.
   Cite `ExitClass` and a `P-06` trigger for `Foundation` targets.
3. Do not create worktrees or Rust tests inside `/recast`.
4. Print `Next step: /ship <key>`. Send dossier audits to `/scout`.

<!-- srx:door:generated -->
