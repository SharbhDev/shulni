---
name: hyperplan
description: "Run deep architecture and trade-off planning across Shulni, Prangri, and Sharbh seams."
---

Inspect `principles/README.md`, `adr/README.md`, `specs/README.md`, and `.srx/gates.yaml`.
Identify hard invariants (`SN-INV-01`, zero hidden GC, zero `'a` lifetimes, zero macros).
Compare at least two designs across `Backend Tier 1` (ISO C11), `Backend Tier 2` (`WASI 0.3`), and `FoundationBridge`.
Record rejected alternatives and failure modes in a new `adr/NNNN-<slug>.md` or `plan/` epic.
Do not alter code before aligning on trade-offs and gate crosswalks.

<!-- srx:door:generated -->
