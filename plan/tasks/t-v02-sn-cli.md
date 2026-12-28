<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v02-sn-cli"
kind = "task"
title = "Ship one .sn CLI program"
status = "done"
priority = "p1"
epic = "e-v02-prangri-host"
depends_on = ["t-v02-sn-stdlib"]

[ext]
milestone = "v0.2.0"
satisfies_gates = ["G0", "G15"]
```

# Ship one .sn CLI program

Ship one host `.sn` CLI program after the native stdlib lands. The program checks, emits, and runs on the host. Keep the source in Git as canonical `.sn` text.

* **Completed:** Shipped [`tools/sn-cli`](../../tools/sn-cli/README.md) with canonical `.sn` source (`src/main.sn`), manifest (`sn.toml`), lockfile (`sn.lock`), tracked `G16` ABI header (`abi/sn_cli.h`), and strict ISO C11 host driver (`host/main.c`). It imports `sn_base` and `sn_sys` for `self-check`, `arena-probe`, `pqc-check`, and `ring-bench`. Verified with `srx-sn` (`fmt --check`, `pkg-lock --check`, `pkg-check --locked`, `pkg-emit-c11`, `pkg-emit-wasm`), strict ISO C11+UBSan host execution (`gates_conformance::tools_sn_cli_checks_emits_and_runs_on_host`), and Lane V1 strict `@no_trap` proof (`verify_lane_v1::tools_sn_cli_package_passes_strict_no_trap_verification`).
