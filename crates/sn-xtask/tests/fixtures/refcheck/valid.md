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
# Valid Fixture

```sh verify=cmd
cargo run -p srx-sn -- check --json probe.sn
```

```sh verify=external
git status
```

```sh verify=output
OK
```

Reference `EFF_LEAK` and `SRX_SN_BIN` safely.
