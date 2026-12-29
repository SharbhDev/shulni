# Shulni Sensible Defaults

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

Shulni ships zero-config, fail-closed defaults across every compiler and runtime surface.

| Surface | Default Behavior | Security / Failure Behavior |
| :--- | :--- | :--- |
| **`srx-sn check`** | Zero SMT solver; Tarjan SCC memoization (`p99 <= 100 ms`). | Rejects undeclared effects, recursion, and `Secret<T>` leaks. |
| **`srx-sn fmt`** | 4 ASCII spaces, LF endings, alphabetically sorted `! { ... }`. | `--check` exits `1` without mutating files. |
| **`srx-sn emit-c11`** | `-std=c11 -pedantic-errors -Werror -ffp-contract=off`. | Refuses `@crypto_leaf`, raw `Secret<T>` bytes, and `setjmp`. |
| **`srx-sn cas-patch`** | Sidecar cache in `target/sn-cache/` (`<= 50 MiB` LRU). | Fails closed with exit `2` on stale `@fn:k` lease or `K > 4`. |
| **`edit-CAS` JSONL** | Hash-free 1-line JSONL with `fix_kind`. | Sets `auto_fixable: false` on widening, capability, or PQC fixes. |
| **`sn-sys::entropy`** | SP 800-90B-aligned `RCT`/`APT` health checks enabled. | Fails closed with `Err(EntropyFault)` on sensor anomaly. |
| **`sn-sys::reactor`** | `PERIODIC_IDLE_TIMERS = 0`, `SQPOLL_ENABLED = false`. | Returns `Err(SlabExhausted)` when `Draining` hits cap. |
| **Memory profile** | Lexical arenas; zero heap on `RP2350`. | Rejects `! {Alloc}` on MCU profiles at compile time. |
| **CLI colors** | Respects `NO_COLOR` and `TERM=dumb` before ANSI/TrueColor. | Emits zero SGR escape codes under `NO_COLOR`. |
