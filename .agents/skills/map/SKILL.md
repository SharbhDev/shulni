---
name: map
description: "Build a read-only map of Shulni crates, modules, gates, and dependencies."
disable-model-invocation: true
---

Arguments: `<argument>` (optional crate, directory, or symbol scope).

1. Do not edit tracked files during `/map`. Do not create `AGENTS.md` files.
2. Read `Cargo.toml`, `crates/`, `plan/README.md`, and `.srx/gates.yaml` for the requested scope.
   Trace boundaries across `sn-base`, `sn-sys`, `srx-sn`, `sn-xtask`, `sn-site`, `compiler/`, and `stdlib/`.
   Report how each `.sn` wave module maps to `ModuleSeam` (`abi/*.h`) headers and gates.
3. Flag version drift in excluded crates and missing dependency edges.
4. Write `.srx/runs/<run_id>/map.yaml` with `git_head`, `completeness` (`partial` or `full`), crate boundaries, and entry points. Redact secrets.
5. Return a summary of at most `1,500` tokens for `/hyperplan`.

<!-- srx:door:generated -->
