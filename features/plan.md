# Shulni Git-Native Plan Specification (`plan/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Plan Dashboard](../plan/README.md) | [Scripts Policy](../scripts/README.md)

This document specifies the metadata format, DAG validation rules, and sync commands for Shulni's Git-native backlog under `plan/`.

## 1. Directory Layout

* `plan/epics/<key>.md` — milestone-level epics (`e-*`).
* `plan/tasks/<key>.md` — atomic work items (`t-*`) linked to one parent epic.
* `plan/README.md` — generated dashboard holding metrics, Mermaid DAG, and Kanban tables.

## 2. Metadata Block (`<!-- srx:plan:meta -->`)

Each epic and task file includes a machine-parsed metadata block checked by `cargo xtask plan check`:

```markdown
<!-- srx:plan:meta -->
key: t-example
title: Example Task Title
status: todo
priority: p1
epic: e-v01-bootstrap
milestone: v0.1.0
depends_on: []
satisfies_gates: [G1]
```

## 3. Allowed Status Values and Validation Rules

* Status values: `backlog`, `todo`, `in_progress`, `review`, `blocked`, `done`.
* Every `key` must be unique across all epics and tasks.
* Every `epic` reference and `depends_on` key must resolve to an existing file.
* The dependency graph must contain zero cycles (verified by `crates/sn-xtask/src/plan.rs`).
* Run `cargo xtask plan sync` after editing any epic or task file.
* Run `cargo xtask plan check` before committing to confirm zero drift.
