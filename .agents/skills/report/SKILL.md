---
name: report
description: "Generate concise gate, dossier, documentation, and release-readiness status reports."
---

Run `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask agents check`, `cargo xtask gates check`, and `cargo xtask changelog check`.
Inspect `VERSION`, `plan/README.md`, `DEFERRED.md`, and `.srx/gates.yaml`.
Report verified pass/fail counts, open blockers, and exact file paths without speculation.
Do not claim `unmeasured` benchmarks or pending gates as complete.

<!-- srx:door:generated -->
