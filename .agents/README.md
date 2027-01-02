# Canonical Shulni Agent Instructions (`.agents/`)

This directory holds the single source of truth for Shulni agent rules, command doors, hand-authored skills, and hook configs.
Do not edit projected files (`AGENTS.md`, `GEMINI.md`, `.claude/`, `.gemini/`, `.cursor/`, `.codex/`, `.grok/`, `.opencode/`) by hand.

## Canonical Sources

| Path | Role |
| :--- | :--- |
| [rules/shulni.md](./rules/shulni.md) | Workspace rules, invariants, license allowlist, ASD-STE100 standard, and Git policy. |
| [doors/](./doors/) | Command templates for Shulni agent runtimes. |
| [skills/](./skills/) | Generated door skills plus four hand-authored skills (`agent-edit`, `worktree-commit`, `research`, `design-refresh`) mirrored to `.claude/skills/` and `.grok/skills/`. |
| [hooks.yaml](./hooks.yaml) | Best-effort UX hygiene hook config for Antigravity. |

## Door List (`16`)

`brainstorm`, `check`, `fix`, `hyperplan`, `land`, `map`, `onboard`, `promote`, `recast`, `report`, `review`, `scout`, `ship`, `spec`, `start`, `triage`.

## Commands

Run `cargo xtask agents render` after each change to `.agents/`.
Run `cargo xtask agents check` to verify the door list and check the generated files.
