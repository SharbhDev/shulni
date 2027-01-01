# Shulni Feature Freeze and Refused Anti-Features

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Freeze Ledger
* **Standard:** ASD-STE100 Issue 9
* **References:** [Core Principles](../principles/README.md) | [Roadmap](../design/roadmap.md) | [DEFERRED.md](../DEFERRED.md)

This document locks the planned feature contract through `v1.0.0` (`SN-FF-*`) and records features permanently excluded from Shulni (`SN-AF-*`).

## 1. Frozen Core Features (`SN-FF-001` to `SN-FF-033`)

| ID | Feature | Target | Status |
| :--- | :--- | :--- | :--- |
| `SN-FF-001` | Pure-Rust `#![forbid(unsafe_code)]` bootstrap compiler (`srx-sn`) | `v0.0.1` | Live |
| `SN-FF-002` | Canonical formatter (`fmt`, 4 spaces, LF, sorted effects) | `v0.0.1` | Live |
| `SN-FF-003` | Control flow: `if`/`else if`, `loop`, `while`, `continue`, early `return` | `v0.0.1` | Live |
| `SN-FF-004` | Unsigned modular math + overflow/shift traps (`>= 64`) | `v0.0.1` | Live |
| `SN-FF-005` | Eight wave-0 effect rows (`Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, `Entropy`) | `v0.0.1` | Live |
| `SN-FF-006` | `SN-IR-01` public seam completeness & `EFF_LEAK` rejection | `v0.0.1` | Live |
| `SN-FF-007` | `SN-IR-02` zero effect recursion (`G11`) | `v0.0.1` | Live |
| `SN-FF-008` | `SN-IR-03` suspension safety (`G12`) | `v0.0.1` | Live |
| `SN-FF-009` | `SN-IR-04` / `SN-INV-01` affine `Secret<T>` opacity (`G17.6`) | `v0.0.1` | Live |
| `SN-FF-010` | `SN-IR-05` Tarjan SCC `Tier 0` check (`p99 <= 100 ms`, `G1`) | `v0.0.1` | Live |
| `SN-FF-011` | `Backend Tier 1` strict ISO C11 (`sn-emit-core`, `G9`) | `v0.0.1` | Live |
| `SN-FF-012` | Tracked `<crate>/abi/<crate>.h` with `SRX_ABI_VERSION = 1u` (`G16`) | `v0.0.1` | Live |
| `SN-FF-013` | `edit-CAS` `@fn:k` leases & `K <= 4` atomic batch rollback (`G15`) | `v0.0.1` | Live |
| `SN-FF-014` | Hash-free JSONL diagnostics with `fix_kind` & human-approval flags | `v0.0.1` | Live |
| `SN-FF-015` | `<= 2,000`-token `stdlib-index` & `llguidance` EBNF export | `v0.0.1` | Live |
| `SN-FF-016` | Deterministic source maps & `map-trap` with `K-INV-12` scrub (`G7`) | `v0.0.1` | Live |
| `SN-FF-017` | Machine-readable `graph`, `budget`, and `fix-plan` JSON CLI | `v0.0.1` | Live |
| `SN-FF-018` | `sn-base` `#![no_std]` arenas, `SlabPool`, checked math, `PqcEngine` | `v0.0.1` | Live (Rust) |
| `SN-FF-019` | `sn-sys` `#![no_std]` `RCT`/`APT` entropy, `CoreReactor`, `SpscRing` | `v0.0.1` | Live (Rust) |
| `SN-FF-020` | Exact `guide.rs` EBNF parity with `frontend.rs` | `v0.1.0` | Implemented (`t-v01-ebnf-sync`) |
| `SN-FF-021` | Full typed `Result<T, E>`, `Option<T>`, tagged enums, fixed arrays | `v0.1.0` | Implemented (`t-v01-real-types`) |
| `SN-FF-022` | Full multi-block `Yield` state-machine hoisting & live-slice offsets | `v0.1.0` | Implemented (`t-v01-yield-hoisting`) |
| `SN-FF-023` | `sn.toml` package manifest & module import graph | `v0.2.0` | Implemented (`t-v02-modules`) |
| `SN-FF-024` | Monomorphized generics & closed static interfaces | `v0.2.0` | Implemented (`t-v02-generics`) |
| `SN-FF-025` | Non-storable second-class `&`/`&mut` params & `Handle<T>` checks | `v0.2.0` | Implemented (`t-v02-borrows-handles`) |
| `SN-FF-026` | `.sn`-native `sn-base` and `sn-sys` stdlib modules | `v0.2.0` | Implemented (`t-v02-sn-stdlib`) |
| `SN-FF-027` | Host all `10` `Prangri` `pn-*` crates (`G4`, `G6`, `G13`, `G14`) | `v0.2.0` | In Progress (`stdlib/prangri-core` 10 `pn-*` kernels live; HW `G14` in `SN-DEF-007`) |
| `SN-FF-028` | `Backend Tier 2` `wasm32`/`WASI 0.3` emitter (`sn-emit-wasm`, `G10`) | `v0.3.0` | Implemented (`t-v03-wasm-backend`) |
| `SN-FF-029` | Coarse-grained `FoundationBridge` codegen & host dispatch seams | `v0.3.0` | Implemented (`crates/sn-bridge`) |
| `SN-FF-030` | Host `Sharbh` ADE core (`srxd`, `srx-pty`, `srx-editor`, `srx-agent`, `srx-vcs`, `srx-lint`) | `v0.3.0` | In Progress (`stdlib/sharbh-core` 7 ADE kernels incl. `srx-kit` live) |
| `SN-FF-031` | Full `Stage 2a == Stage 2b` self-host (`G8`), `sn-lsp`, DWARF v5 | `v0.4.0` | In Progress (`sn-lsp` workspace-wide, DWARF v5 / `name` sections, 64-sample `wave4/selfhost` with `I8`–`I64`, unary `-`, `Handle<T>`, `const Bool`, 2-deep nested `match`, struct-payload `match` inference, multi-segment `use` and qualified calls, block-bodied `let-if`, field borrows, `127/128` functions, `stage2_core.wasm = 260,709 B`, 34 verbatim production files incl. full 11/11 `prangri-core`, 8/8 `sharbh-core`, and 5/5 `sn-sys` parity suites plus 4/6 `sn-base` kernels, and 4-module `Stage 2a->2b==2c` fixed point; full `G8` deferred in `SN-DEF-008`) |
| `SN-FF-032` | Public `v1.0.0` freeze, `SHA-256` registry, `72 h` soak, SBOM/attestation | `v1.0.0` | In Progress (`crates/sn-reg`, `srx-sn --depot`, `sn-lsp --depot` air-gapped `sn.depot.yaml` workflow, CycloneDX `1.6` + DSSE release, `9` fuzz targets, and 6-crate soak CI live; `72 h` soak and `10M` libFuzzer runs planned) |
| `SN-FF-033` | Isolated `sn-shader` WGSL verifier and deterministic `SRXSPK01` pack (`ADR-0014`) | `v0.0.1` | Implemented (`crates/sn-shader`, `--stdio`, `--pack`, `--verify-pack`) |

## 2. Refused Anti-Features (`SN-AF-001` to `SN-AF-012`)

| ID | Refused Feature | Reason |
| :--- | :--- | :--- |
| `SN-AF-001` | Tracing garbage collector | Violates `RP2350` zero-heap determinism and deterministic latency. |
| `SN-AF-002` | Implicit heap reference counting | Adds hidden heap free-lists unfit for zero-heap MCU targets. |
| `SN-AF-003` | Explicit `'a` lifetime annotations | Primary friction trap for `7B`–`14B` models and cyclic UI graphs. |
| `SN-AF-004` | Procedural macros | Obscures types, effects, and stack frames from humans and LLMs. |
| `SN-AF-005` | Exceptions / unwinding | Breaks predictable C11 lowering and `RP2350` control flow. |
| `SN-AF-006` | Multi-shot resumable continuations | Risks hidden heap cloning and breaks deterministic replay. |
| `SN-AF-007` | `setjmp` / `longjmp` | Violates `G9` strict ISO C11 state-machine lowering. |
| `SN-AF-008` | GNU C extensions (`&&label`, stmt exprs) | Breaks MSVC and strict `-std=c11 -pedantic-errors`. |
| `SN-AF-009` | Constant-time crypto inside Backend Tier 1 ISO C11 | Optimizing compilers break CT guarantees and erase `zeroize`. |
| `SN-AF-010` | Ambient global I/O or clocks | Violates `SN-P03` explicit capability effects. |
| `SN-AF-011` | Binary-only AST replacing Git text | Breaks `git diff`, `git blame`, and three-way PR review. |
| `SN-AF-012` | `cbindgen` or `z3-sys` linking | Banned licenses (`MPL-2.0`) or heavy non-Tier-0 solver deps. |
