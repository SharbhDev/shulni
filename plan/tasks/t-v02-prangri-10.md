<!-- srx:plan:meta -->
```toml
schema_version = 1
key = "t-v02-prangri-10"
kind = "task"
title = "Host all 10 Prangri pn-* runtime crates in Shulni"
status = "in_progress"
priority = "p1"
epic = "e-v02-prangri-host"
depends_on = ["t-v02-sn-stdlib", "t-v01-hw-probes"]

[ext]
milestone = "v0.2.0"
satisfies_gates = ["G4", "G6", "G13", "G14", "G16"]
```

# Host all 10 Prangri pn-* runtime crates in Shulni

Migrate `pn-core`, `pn-diff`, `pn-layout`, `pn-platform`, `pn-render`, `pn-sbc`, `pn-seam`, `pn-shell`, `pn-web`, and `pn-widgets`.

* **Completed:** `SharbhDev/prangri` (`851728b`) hosts all `10/10` Prangri runtime crates as multi-module Wave 3 `.sn` packages (`pn_seam`, `pn_core`, `pn_widgets`, `pn_layout`, `pn_render`, `pn_platform`, `pn_diff`, `pn_web`, `pn_sbc`, and `pn_shell`). All `10` Wave 2 modules (`168/168` `@no_trap` functions, `60/60` obligations), all `10` Wave 3 packages (`356/356` `@no_trap` functions, `585/585` obligations), `examples/shulni` (`5/5` `@no_trap` functions), and `probes/sbc/main.sn` (`2/2` proved) pass `sn-verify --strict-no-trap` under `SHULNI_SHA=4c04692` (`sn-verify-v1.22/v2.19`, `0` warnings, `0` unknown, `0` refuted). All `21/21` C11 ABI headers (`SRX_ABI_VERSION=1u`) match byte-for-byte. The `10`-package `pn-wave3-soak` reports `0` mismatches (`p99_us=74 < 8,333`), `pn-ffi-bench` measures `p99_ns=917`, and the `20`-target `wasm32` gate measures `78,711 B` gzip (`173,855 B` raw) with zero `wgpu` or `naga`. Headless `G13` and `G14` SBC probes pass in CI.
* **Remaining:** Run physical Raspberry Pi Zero 2 W (`G4`, `G14`) and KMS/DRM (`G13`) checks, then retire duplicate Rust oracle crates after soak sign-off.
