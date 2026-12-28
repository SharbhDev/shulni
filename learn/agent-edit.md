# First Probe Edit

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Learn Index](./README.md) | [Quickstart](./quickstart.md) | [Agent Skill](../.agents/skills/agent-edit/SKILL.md)

Use this guide for the first bounded edit of `probes/blood/main.sn`.
Canonical `.sn` source stays the authority. Do not edit emitted C11 bytes.

## 60-Second Repair Demo

Run the demo from the repository root:

```bash
cargo xtask demo agent-edit
```

The demo checks a blood-probe copy, fails a broken `mix_add`, previews one `@fn:k` patch, and checks again.
Preview keeps the original `.sn` file intact.

## Operator Steps

1. Check the probe with `srx-sn check probes/blood/main.sn`.
2. Index leases with `srx-sn cas-index`.
3. Preview one MCP `shulni_cas_patch` write.
4. Commit only after the reviewed digest matches.
5. Check the same probe again.
