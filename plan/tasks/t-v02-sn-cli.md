<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v02-sn-cli"
kind = "task"
title = "Ship one .sn CLI program"
status = "todo"
priority = "p1"
epic = "e-v02-prangri-host"
depends_on = ["t-v02-sn-stdlib"]

[ext]
milestone = "v0.2.0"
satisfies_gates = ["G0", "G15"]
```

# Ship one .sn CLI program

Ship one host `.sn` CLI program after the native stdlib lands. The program checks, emits, and runs on the host. Keep the source in Git as canonical `.sn` text.
