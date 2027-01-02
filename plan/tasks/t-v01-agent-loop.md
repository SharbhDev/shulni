<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v01-agent-loop"
kind = "task"
title = "Ship the v0.1.0 agent edit loop"
status = "done"
priority = "p1"
epic = "e-v01-bootstrap"
depends_on = ["t-v01-compiler-hardening"]

[ext]
milestone = "v0.1.0"
satisfies_gates = ["G2", "G15"]
```

# Ship the v0.1.0 agent edit loop

Rewrite `llms.txt` as an operator procedure. Ship a minimal `SKILL.md` for the first probe edit. Default MCP writes to preview and copy. Commit only after the reviewed digest matches. Add a thin `search` and `execute` facade over the six live MCP tools. Publish a 60-second `probes/blood/main.sn` repair demo. Place live `G0`, `G2`, and `G5` receipts on the first screen. Keep canonical `.sn` source as the authority.

* **Slice 1 (done):** Added `cas::preview_batch_patch_with_config`, defaulted MCP `shulni_cas_patch` and `shulni_fix` writes to preview-and-copy with `reviewed_digest` verification, and added the `search` and `execute` facade over the six live MCP tools.
* **Slice 2 (done):** Rewrote generated `llms.txt` as an operator procedure. Shipped `.agents/skills/agent-edit/SKILL.md`. Published `cargo xtask demo agent-edit` on `probes/blood/main.sn`. Placed live `G0`, `G2`, and `G5` receipts on the README and site first screen. Canonical `.sn` source stays the authority.
* **Follow-up:** The site first screen now shows live `G0`, `G2`, `G5`, and `G14` receipts.
