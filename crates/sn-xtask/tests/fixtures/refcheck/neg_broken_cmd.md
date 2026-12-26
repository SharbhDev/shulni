---
diataxis: howto
scope: shipped_001
paths:
  - "probe.sn"
symbols:
  - "srx-sn"
diagnostics:
  - "EFF_LEAK"
---
# Broken Command Fixture

```sh verify=cmd
srx-sn non-existent-cmd probe.sn
```
