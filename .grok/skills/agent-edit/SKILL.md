---
name: agent-edit
description: Check one Shulni probe, preview one edit-CAS patch, and commit only after the reviewed digest matches.
---

# First Probe Edit

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Use this skill for the first bounded edit of `probes/blood/main.sn`.
Canonical `.sn` source stays the authority. Do not edit emitted C11 bytes.

## Procedure

1. Check the probe with `srx-sn check probes/blood/main.sn`.
2. Index leases with `srx-sn cas-index --cache-dir target/sn-cache --epoch 0 probes/blood/main.sn`.
3. Call MCP `search` to pick one of the six live `shulni_*` tools.
4. Call MCP `execute` on `shulni_cas_patch` with default preview mode.
5. Copy `preview_source` and `reviewed_digest`. Keep the original file intact.
6. Commit only with `commit:true` and the matching `reviewed_digest`.
7. Check the same probe again.
8. Run `cargo xtask demo agent-edit` for the 60-second repair loop.
