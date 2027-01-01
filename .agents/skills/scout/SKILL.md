---
name: scout
description: "Audit contemporary agentic and systems languages and refresh dossiers."
disable-model-invocation: true
---

Arguments: `<argument>` (optional `--slug <slug>`, `--discover`, `--limit <n>`, `--plan-only`).

1. Run `srx-dossier audit --repo .` to rank shallow dossiers. Select the given slug or the weakest entries.
2. Under `--discover`, search for languages that `dossiers/README.md` does not list. Show candidates before you add one.
3. Verify upstream URLs, SPDX licenses, release tags, and metrics from live primary sources.
   Never rely on `T0` model memory. Mark unmeasured comparisons as `Unmeasured`.
4. Stop before file edits under `--plan-only`.
5. Follow the `design-refresh` skill to update `dossiers/<slug>/README.md` and the index files.
   Follow the `research` skill when a dossier needs a new literature record.
6. Run a cold-context review for citation accuracy, license facts, and ASD-STE100 clarity.
7. Run `srx-dossier check --repo .` and `cargo xtask docs check --strict`.

<!-- srx:door:generated -->
