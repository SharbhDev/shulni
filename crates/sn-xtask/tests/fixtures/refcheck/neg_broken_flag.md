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
# Broken Flag Fixture

```sh verify=cmd
srx-sn check --unknown-flag probe.sn
```
