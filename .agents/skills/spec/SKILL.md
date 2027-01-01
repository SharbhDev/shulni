---
name: spec
description: "Draft or update a Shulni specification, ADR, or grammar rule with cold checks."
disable-model-invocation: true
---

Update `specs/` and `adr/` together when grammar, IR, ABI, or backend contracts change.
Keep `Backend Tier 1/2/3` distinct from `Stage 1/2a/2b` bootstrap stages.
Verify `cargo xtask docs check` and `cargo xtask gates check` pass.

<!-- srx:door:generated -->
