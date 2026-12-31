# FTLC Architectural Lessons and Four-Track Evaluation Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Landscape](./landscape.md) | [Dossier Catalog](../dossiers/README.md) | [C11 Dossier](../dossiers/c11/README.md) | [Feature Freeze](../features/freeze.md) | [Principles](../principles/README.md) | [DEFERRED.md](../DEFERRED.md) | [Gates Ledger](../.srx/gates.yaml) | [Oracle Retirement](./rfc-oracle-retirement.md) | [C23/C++23 Backend Design](./c23-backend.md) | [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) | [ADR-0012](../adr/0012-oq5-backend-tier3.md) | [Phase 0 Receipt](./rfc-oq5-backend-tier3-bench.md) | [Phase 1.5 Receipt](./rfc-sn-asset-gen-bench.md) | [Phase 2A RFC](./rfc-sn-asset-gen-phase2a.md)

---

## Overview

**FTLC** (*Faster Than Light Compiler*, [rysana-os/ftlc](https://github.com/rysana-os/ftlc)) is a single-process C23 and C++23 compiler built by Rysana, Inc. for rapid coding-agent build loops. This brief evaluates four FTLC-derived tracks for **Shulni (`sn` / `.sn`)** under a strict split horizon while keeping every Rank 1–3 Shulni invariant intact: external `-fno-lto` PQC `.a` linking (`SN-P02`, `SN-INV-01`), `FoundationBridge` FFI (`SN-P10`), strict ISO C11 with sanitizers (`G9`), zero syntax plugins (`SN-AF-004`, `SN-P03`, `SN-P04`, `SN-P12`), and frozen manifest counts (`18 + 7` gates, `6` C11 toolchains, `30` `G2` tasks).

Most of FTLC's headline speedup eliminates repeated C/C++ `#include` preprocessing across hundreds of translation units. Shulni already merges packages into one module (`crates/srx-sn/src/pkg.rs`) and runs in-process `Tier 0` checks (`G1`, `p99 <= 100 ms`). `Backend Tier 1` uses the full ISO `C11 ∩ C23 ∩ C++23` polyglot core ([ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md), superseding [ADR-0010](../adr/0010-c23-backend.md), `SRX_ABI_VERSION 1u`, 3-CC DDC) documented in [c23-backend.md](./c23-backend.md). Therefore, Shulni keeps FTLC strictly out-of-band and extracts narrow lessons rather than adopting a closed-world linker or native plugins.

```mermaid
flowchart LR
    T1["v0.1-v0.3: Out-of-Band C11 Dev Benchmark"] --> G8["v0.4.0 Gate: Stage 2a == Stage 2b (G8)"]
    T2["Immediate: No-Go on dossiers/ftlc/"] --> G8
    G8 --> T3["Post-v0.4 OQ-5: Dual-Mode Backend Tier 3"]
    G8 --> T4["Post-v0.4: Manifest-Pinned sn-asset-gen"]
```

---

## Verified FTLC External Baseline

* **Upstream & Release:** [rysana-os/ftlc](https://github.com/rysana-os/ftlc), released by Rysana, Inc. in late December 2026 (FTLC name and logo are trademarks of Rysana, Inc.).
* **License:** Permissive `MIT` with a runtime exception (compiled binaries and linked runtime carry no compiler restrictions; derived LLVM libc and Arm math routines use `Apache-2.0 WITH LLVM-exception`).
* **Pipeline Model:** Single-process compilation across all CPU cores with `-O3`-class output by default. It parses headers once, defers machine-code generation until the whole program is visible, and emits static executables for Linux (`ELF` `x64`/`a64`), macOS (`Mach-O` `a64`), Windows (`PE` `x64`), and `wasm32-wasi`/`wasm64-wasi`.
* **Standards & Hard Limits:** Defaults to C23 with GNU extensions (accepts `-std=c11`) and C++23. It rejects `.a`, `.so`, and `.o` archive inputs, ships no `UBSan`/`ASan`/`MSan`/`TSan` sanitizers, and omits bare-metal MCU targets (`thumbv8m.main-none-eabi`, `riscv32imac-unknown-none-elf`).
* **Plugins:** Native plugins compile directly into the compiler binary (`plugins/build.sh`). Plugins read arbitrary files (`__load("file")`), inspect types, generate code, and add custom backtick syntax (`data` for JSON/CSV/TOML, `sql`, `regex`).
* **Empirical Evidence:** Rysana reported ~`405x` geometric-mean speedups over GCC 16 on multi-TU C++ builds. Independent single-core testing by Daniel Lemire across 13 parsing and compression libraries measured `4.1 s` vs. `169 s` for GCC 16.2 `-O3` (`41x` faster build) with generated code averaging ~`8%` slower at runtime and early-stage C/C++ edge-case failures.

---

## Analysis

### Ideal Final Result

Shulni preserves fast agentic edit-compile-run iteration without sacrificing external `-fno-lto` PQC `.a` linking, `FoundationBridge` FFI, strict ISO C11 sanitizer verification, or static `llguidance` grammar parity. Any C11 dev-loop speedup stays strictly out-of-band until proven empirically against `clang -std=c11 -O0`. Post-`v0.4.0` (`OQ-5`), `Backend Tier 3` adopts single-process whole-package native emission with a single-object thin link for external `.a` seams, while manifest-pinned pre-lowering (`sn-asset-gen`) compiles static data into canonical plain-text `.sn` with zero compiler plugins.

### Critical Findings and Blockers (7-Lens Goldfish Review)

* **Blocker 1 — FTLC breaks `G9`, `SN-P02`, `SN-P10`, and frozen manifest counts if treated as a core toolchain:** [.srx/c11-toolchains.yaml](../.srx/c11-toolchains.yaml) pins exactly `6` toolchains, enforced in both `crates/sn-xtask/src/gates.rs` (`EXPECTED_TOOLCHAINS = 6`) and `crates/sn-site/src/ingest.rs`. FTLC lacks sanitizers (`G9`), bare-metal MCU targets (`G5`, `-ffreestanding`, `-fstack-usage`), and `.a`/`.o` linking (`SN-INV-01` `-fno-lto` PQC archives and `FoundationBridge`). In `crates/srx-sn/src/c11.rs`, `emit_c11_with_options` emits `extern uint8_t srx_sn_ct_eq(...)`, `extern fn` prototypes, and `sn_platform_trap` under `TrapSink::Platform`; none of these link under FTLC without full C sources on one command line. Keep FTLC strictly out-of-band.
* **Blocker 2 — Adding `dossiers/ftlc/README.md` breaks the Post-`G2` Routing Policy and site invariants:** [dossiers/README.md](../dossiers/README.md) restricts `dossiers/` to verified peer programming languages (`1 row = 1 repo`) and routes backends to `adr/`. FTLC is a C23/C++23 compiler implementation, not a programming language. Adding `dossiers/ftlc/` breaks the `24`-dossier catalog, the `25`-row [design/landscape.md](./landscape.md) matrix, and `crates/sn-site/src/ingest.rs` (`"Peer Language Dossier Catalog (24)"`). Dated snapshot (`2026-12-30`): those counts record the FTLC land. Track 2 still refuses `dossiers/ftlc/`. Live counts live in [dossiers/README.md](../dossiers/README.md).
* **Blocker 3 — Copying FTLC's zero-archive model into `Backend Tier 3` breaks Rank 1 secrecy and Rank 3 seams:** `SN-P02` (`G17.3`) mandates external `-fno-lto` `.a` crypto archives so optimizing codegen cannot inline or erase `zeroize`. `SN-P10` (`G16`) and [rfc-oracle-retirement.md](./rfc-oracle-retirement.md) require linking Rust `FoundationBridge` crates and shrunk-in-place `crates/sn-sys` / `crates/sn-bridge` leaves.
* **Blocker 4 — Fused native plugins (`__load`, backtick syntax) violate four invariants at once:** They violate `SN-AF-004` (no procedural macros), `SN-P03` / `SN-AF-010` (ambient compile-time filesystem I/O), `SN-P04` / `ADR-0006` (air-gapped `SHA-256` `sn.lock` determinism), and `SN-P12` / `G2` / `G15` (1:1 `LLGUIDANCE_EBNF` parity in `crates/srx-sn/src/guide.rs` and `MAX_STDLIB_INDEX_TOKENS = 2000` in `crates/sn-site/src/ingest.rs`).
* **Major 1 — Headline 41x–405x C++ speedups do not transfer linearly to Shulni single-TU C11:** `crates/srx-sn/src/pkg.rs` (`LoadedPackage.merged_module`) already merges a package into one module, and `crates/srx-sn/src/c11.rs` emits one `.c`/`.h` pair including only `<stddef.h>` and `<stdint.h>` (plus optional `<string.h>`). Per `SN-P06`, Track 1 must benchmark `ftlc -std=c11` against `clang -std=c11 -O0` (the real fast dev-loop baseline), not only `gcc -O3`.
* **Major 2 — Pure-Rust tooling check forbids shell benchmark scripts:** `crates/sn-xtask/src/docs.rs` (`check_no_shell_scripts`) rejects `.sh`, `.bash`, and `.ps1` files under `scripts/` or `benches/`. Track 1 must live in pure-Rust `std`-only `crates/sn-xtask/src/bench.rs` using `O_NOFOLLOW | O_NONBLOCK` I/O.
* **Major 3 — Runtime throughput loss (~8%) threatens `G0` and `RP2350` budgets:** Lemire's ~`8%` runtime slowdown consumes most of `G0` (`<= 10%` ARM64 overhead), and FTLC lacks `-fstack-usage` (`G5` `<= 256 KiB` SRAM, `G17.4` `<= 64 KiB` Flash). Meanwhile, `crates/srx-sn/src/wasm.rs` (`4,985` LOC, `#![forbid(unsafe_code)]`, zero deps) already demonstrates clean single-process binary emission from Shulni Typed SSA IR.
* **Major 4 — Critical-path protection (`SN-DEF-007`, `SN-DEF-008`) and clean-room hygiene (`SN-P01`):** Active blockers in [DEFERRED.md](../DEFERRED.md) are physical hardware/LLM runs (`SN-DEF-007`) and full `G8` self-hosting (`SN-DEF-008`). Do not vendor FTLC code or binaries, and block any Track 1–4 work that delays `v0.1.0`–`v0.4.0` gates.
* **Nit — Terminology and secret-scan hygiene:** Keep `Tier 0 Check` (`G1`, in-process `srx-sn check`), `Backend Tier 1/2/3` (`sn-emit-core`, `sn-emit-wasm`, `OQ-5`), and `Stage 1/2a/2b` (`G8` self-host) strictly separate. Reuse `SECRET_DIAGNOSTIC_PREFIXES` (`crates/srx-sn/src/c11.rs`, `K-INV-12`) on all Track 4 asset inputs.

### Four-Track Go / No-Go Evaluation and Kill Criteria

| Track | Horizon | Verdict | Concrete Scope | Explicit Kill / Stop Criteria |
| :--- | :--- | :--- | :--- | :--- |
| **Track 1: FTLC C11/C23 Dev-Loop Benchmark** | Post-`SN-DEF-007` (confirmed non-blocking) | **Conditional Go (Out-of-Band Only)** | Add `cargo xtask bench c11-devloop` in `crates/sn-xtask/src/bench.rs` comparing `clang -O0`, `clang -O2`, `gcc -O2`, and optional `--ftlc-bin` across both `ftlc -std=c11` (today) and `ftlc -std=c23` (once Phase 0 C23-clean output from [c23-backend.md](./c23-backend.md) lands) on pure-`.sn`, non-crypto `TrapSink::Inline` units (`stdlib/sn-base` `math`/`slice`/`lease` and fixtures). Zero changes to `.srx/c11-toolchains.yaml` or CI gates. | Archive if: (1) `ftlc -std=c11`/`-std=c23` fails `sn-emit-core` idioms or diverges from `clang + UBSan` output checksum; (2) warm compile-run speedup over `clang -O0` is `< 2.0x` on `10k LOC` single-TU output; (3) FTLC upstream stalls or needs `> 1` day of workarounds; or (4) work delays `SN-DEF-007`/`SN-DEF-008`. |
| **Track 2: `dossiers/` Placement** | Immediate | **No-Go (`dossiers/` Unchanged)** | Confirmed decision: do not add `dossiers/ftlc/` and do not edit `dossiers/c11/README.md` until FTLC matures. The `24` count is the FTLC-land snapshot. Record this evaluation in `design/rfc-ftlc-lessons.md` and defer any `adr/` record to post-`v0.4.0` `OQ-5`. | Re-open only if FTLC becomes a distinct standalone programming language (not a C/C++ compiler) passing live `design-refresh` verification. |
| **Track 3: `Backend Tier 3` (`OQ-5`) Lessons** | Post-`v0.4.0` (after `G8`) | **Checkpoint 0 `go` ([ADR-0012](../adr/0012-oq5-backend-tier3.md) Accepted — Zero Pre-`G8` Code)** | Specified in [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md) (review [resolved](./rfc-oq5-backend-tier3-review.md)). Governing `linux-aarch64` run `52560227805` ([receipt](./rfc-oq5-backend-tier3-bench.md)) passed Checkpoint 0 (`headroom_ratio = 0.9497`, `link_ratio = 0.0490`) after `c11.rs` `NewlineCursor` cut CPU emit time `24.5x`. `v1` pilots `Linux aarch64` `ELF64` `pkg.o` plus host `cc` after `G8`. | Archive `Backend Tier 3` at Checkpoint 2 if pilot misses `<= 309.163 ms` total or `<= 0.622 ms` warm run (`C4`), if `sn_diff.rs` finds any mismatch across `10,000` samples, or if work harms `SN-P05`. |
| **Track 4: Plugin-Free Static Data (`sn-asset-gen`)** | Post-`v0.4.0` (`v1` implemented; Phase 2A post-`G8`) | **Implemented (`v1`) / Phase 1.5 `go` (3-OS)** | Implemented in standalone pure-Rust `std`-only `crates/sn-asset-gen` ([rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md), review [resolved](./rfc-sn-asset-gen-review.md)). 3-OS Phase 1.5 receipts (`macos-aarch64`, `linux-x86_64` GCC 15.2/Clang 20.1, `windows-x86_64` MSVC 19.52/MinGW GCC 15.2/Clang 20.1) in [rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md) pass Gate A/B/C (`go`). Post-`G8` Phase 2A RFC ([rfc-sn-asset-gen-phase2a.md](./rfc-sn-asset-gen-phase2a.md)) and review ([resolved](./rfc-sn-asset-gen-phase2a-review.md)) are landed. | Defer or drop Phase 2 if any format alters `LLGUIDANCE_EBNF`, pushes `stdlib-index` above `2,000` tokens (`G15`), pushes `srx-sn check` above `100 ms` (`G1`), breaks `G5`/`G10` parity, or drifts toward arbitrary user plugins (`SN-AF-004`). |

### Inventive Contradictions and Transforms

| ID | Track | Contradiction | Transform Pattern | Proposed Shulni Mechanism |
| :--- | :--- | :--- | :--- | :--- |
| **C1** | Track 3 | Single-process whole-program native emission vs. mandatory linking of external `-fno-lto` PQC `.a` (`SN-P02`) and `FoundationBridge` (`SN-P10`). | Segmentation, Taking Out, Intermediary | **Unified `pkg.o` Thin Link (`v1`) + Direct-Exec Deferred:** [rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md) emits one deterministic `Linux aarch64` `ELF64` `pkg.o` and runs one host `cc` linker call (`pkg.o` before `.a`) for both pure and FFI/PQC packages. Direct zero-`extern` `exec_elf64.sn` moves to `Future Improvements` (`T_link_t3 >= 25%`). |
| **C2** | Track 4 | Compile-time validated static data/schemas (zero `! {Alloc}`) vs. zero plugins (`SN-AF-004`), zero ambient compile I/O (`SN-P03`), air-gap determinism (`SN-P04`), and `1:1` EBNF parity (`SN-P12`). | Prior Action, Segmentation, Universality | **Standalone Pre-Lowering (`crates/sn-asset-gen`):** [rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md) reads `sn.assets.toml` offline (`depot.rs` safe-open checks, `K-INV-12`), emits plain `.sn` (`raw_bytes`/`csv` `v1`) with `src_sha256` headers, and verifies drift via `sn-asset-gen --check`. Zero compiler or grammar changes in `v1`. |
| **C3** | Track 1 | Fast non-sanitizer dev compilation (`ftlc`) vs. `G9` strict ISO C11 and UBSan/ASan soundness. | Dynamics, Prior Counteraction | **Two-Speed Lane with Oracle Checksum:** Keep `ftlc` strictly out-of-band in `xtask bench` and verify every run's exit code and output checksum against `clang -std=c11 -fsanitize=undefined,address`. |
| **C4** | Track 3 | Fast dev-loop native codegen (~`8%` slower runtime) vs. `G0` (`<= 10%` overhead) and `G5`/`G17.4` `RP2350` SRAM/Flash caps. | Local Quality (Profile Split) | **Profile-Split Backend Ladder:** Position `Tier 3` first as an opt-in fast dev/agent native tier while `Backend Tier 1` stays permanent for release builds, `G9` sanitizers, `RP2350` size/stack proofs, and `G8` 3-CC DDC (`GCC`, `Clang`, and native `MSVC` on `C11 ∩ C23` `stage0_min.c` per [c23-backend.md](./c23-backend.md)). `FTLC` cannot serve as a DDC compiler until it passes `G9` with archive linking. |

### Secondary Trade-Offs, Failure Modes, and Rollback Boundaries

* **Secondary Trade-Offs:** Track 1 adds ~`150`–`250` LOC to `crates/sn-xtask/src/bench.rs`; treat `ftlc` strictly as a black-box `-std=c11` CLI with zero emitter hacks in `crates/srx-sn/src/c11.rs`. Track 3's single-object `pkg.o` thin link adds a small constant link cost (~`15`–`40 ms`) on FFI packages to preserve `SN-P02` and `SN-P10`. Track 4's committed `src/gen/*.sn` files add diff lines when schemas change, bounded by `max_rodata_bytes` and canonical `srx-sn fmt`.
* **Failure Mode 1 — Silent FTLC miscompilation or dialect drift (Track 1):** Mitigate by comparing every benchmark output checksum against `clang + UBSan` and forbidding C11 emitter workarounds for FTLC quirks.
* **Failure Mode 2 — Air-gap or supply-chain violation (`ADR-0006`, `SN-P01`):** Never auto-download `ftlc` in `xtask` or CI; require an explicit local `--ftlc-bin` / `SRX_BENCH_FTLC_BIN` path and zero references in `Cargo.toml`, `deny.toml`, `.srx/c11-toolchains.yaml`, or `.github/workflows/ci.yml`.
* **Failure Mode 3 — Stale generated assets or leaked secrets in `.rodata` (Track 4):** Mitigate by running `sn-asset-gen --check` in CI (in-memory regeneration and byte-for-byte diff, exiting `1` on drift or orphans), scanning `sn.assets.toml` and inputs against `SECRET_DIAGNOSTIC_PREFIXES` (`K-INV-12`), and blocking `Secret<T>` / `@crypto_leaf`.
* **Rollback & Isolation Boundaries:** Track 1 reverts in one commit by deleting `c11-devloop` from `crates/sn-xtask/src/bench.rs` with zero compiler or CI impact. Track 2 leaves `dossiers/` and `sn-site` dossier counts untouched. Track 3 stays behind `G8` and an explicit post-`v0.4.0` `OQ-5` ADR with `Backend Tier 1` permanent. Track 4 lives in standalone `crates/sn-asset-gen` and `sn.assets.toml` with zero cost to packages omitting it.

---

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Define an out-of-band, pure-Rust `xtask` benchmark specification (`Track 1`) testing optional `ftlc -std=c11` against `clang -O0`, `clang -O2`, and `gcc -O2` on pure-`.sn` non-crypto C11 units.
  * Settle `dossiers/` routing (`Track 2`): keep FTLC out of `dossiers/` per the Post-`G2` Routing Policy.
  * Record dual-mode single-object `Backend Tier 3` constraints (`Track 3`) for post-`v0.4.0` `OQ-5`.
  * Define a plugin-free, manifest-pinned `sn-asset-gen` pre-lowering pattern (`Track 4`) for compile-time typed static data without grammar or macro changes.
  * Preserve all Rank 1–3 invariants, frozen manifest counts, and `SN-DEF-007`/`SN-DEF-008` schedules.
* **Out-of-Scope Non-Goals:**
  * Adding `ftlc` to `.srx/c11-toolchains.yaml`, CI gates, or required developer toolchains.
  * Creating `dossiers/ftlc/README.md`.
  * Implementing `Backend Tier 3` codegen before `v0.4.0` `G8` closes.
  * Adding compiler plugins, `__load("file")` intrinsics, procedural macros, or custom syntax literals to `.sn`.
  * Vendoring or redistributing FTLC source code or binaries.

---

## Alternatives Weighed

* **Add `ftlc` as a 7th target in `.srx/c11-toolchains.yaml` or replace `clang`/`gcc` for `G9`:** Rejected. Breaks frozen toolchain count (`6`) in `crates/sn-xtask/src/gates.rs` and `crates/sn-site/src/ingest.rs`, drops `UBSan`/`ASan`/`MSan`/`TSan` (`G9`), drops `RP2350` bare-metal targets (`G5`), and breaks `-fno-lto` `.a` linking (`G17.3`).
* **Create a standalone `dossiers/ftlc/README.md` peer dossier:** Rejected. Violates [dossiers/README.md](../dossiers/README.md) Post-`G2` Routing Policy (FTLC is a C/C++ compiler, not a peer language).
* **Add a shell script (`scripts/bench-ftlc.sh` or `benches/ftlc.sh`):** Rejected. Fails `crates/sn-xtask/src/docs.rs` (`check_no_shell_scripts`) and violates `AGENTS.md` pure-Rust tooling rules.
* **Build `Backend Tier 3` before `v0.4.0` (`G8`) or absorb PQC/Rust FFI from source to drop `.a` linking:** Rejected. Violates `adr/0004-wasm-backend.md`, `SN-P02` (`G17.3`), `SN-P10` (`G16`), and diverts work from `SN-DEF-007`/`SN-DEF-008`.
* **Adopt fused native compiler plugins (`plugins/build.sh`), `__load`, or backtick DSL literals:** Rejected. Violates `SN-AF-004`, `SN-P03`, `SN-P04`, and `SN-P12` (`LLGUIDANCE_EBNF` parity).
* **Add a runtime JSON/TOML/regex parser to `sn-base` instead of `sn-asset-gen` pre-lowering:** Rejected for static tables. Violates `G5` (`RP2350` zero-heap `256 KiB` SRAM budget) and shifts static schema errors to runtime.

---

## Key Decisions & Staging for Next Steps

1. **Frozen Invariant Boundary:** Never add FTLC to `.srx/c11-toolchains.yaml` or run it on `@crypto_leaf` or `FoundationBridge` code.
2. **Dossier Routing (`Track 2`, Confirmed):** Do not add `dossiers/ftlc/` and do not edit [dossiers/c11/README.md](../dossiers/c11/README.md) until FTLC matures. The `24` count is the FTLC-land snapshot.
3. **Track 1 Runner Implemented (`15691d3`, `ad372eb`, `6ddec671`, `35fffc56`, `ADR-0011`):** Pure-Rust `cargo xtask bench c11-devloop` lives in `crates/sn-xtask/src/bench_devloop.rs`. It supports `--measure-link`, `clang_c11_o1`, decomposed `OQ-5` Phase 0 timings (`T_emit_c11`, `T_cc_o0`, `T_link_t1`, `T_exec_first`, `T_exec_warm`), and optional `ftlc_c11`/`ftlc_c23`/`ftlc_cpp23` gates. Commit `35fffc56` replaced `c11.rs` `.lines().count()` rescans with `NewlineCursor` (`24.5x` CPU speedup) and added `.github/workflows/oq5-bench.yml`.
4. **Post-`v0.4.0` Staging (`Tracks 3 & 4`):** Track 4 `v1` is implemented in standalone `crates/sn-asset-gen` ([rfc-sn-asset-gen.md](./rfc-sn-asset-gen.md), [review](./rfc-sn-asset-gen-review.md)). All three OS Phase 1.5 receipts (`macos-aarch64`, `linux-x86_64` GCC 15.2/Clang 20.1, `windows-x86_64` MSVC 19.52/MinGW GCC 15.2/Clang 20.1) pass Gate A/B/C (`go`) in [rfc-sn-asset-gen-bench.md](./rfc-sn-asset-gen-bench.md). The post-`G8` Phase 2A RFC ([rfc-sn-asset-gen-phase2a.md](./rfc-sn-asset-gen-phase2a.md)) and review ([resolved](./rfc-sn-asset-gen-phase2a-review.md)) are landed. Track 3 passed Checkpoint 0 (`go`, `linux-aarch64` run `52560227805`, [receipt](./rfc-oq5-backend-tier3-bench.md), [ADR-0012](../adr/0012-oq5-backend-tier3.md)). Both implementations wait on `G8` (`SN-DEF-008`).

---

## Track 1 Baseline Receipt (`10,000` LOC, `C11 / C23 / C++23`)

Measured on `macos-aarch64` (`Apple clang version 21.0.0`, `gcc` wrapper maps to Apple clang) with `iters = 5`, `warmup = 1`, `loc = 10000`, `seed = 42`.
Oracle sanitizer: `-fsanitize=address,undefined -fno-sanitize-recover=all`.
All `ftlc_c11`, `ftlc_c23`, and `ftlc_cpp23` lanes report `unmeasured` (`ftlc_bin_not_supplied`).

| Unit | Lane | Compile p50 (ms) | Run p50 (ms) | Total p50 (ms) | Oracle Checksum |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `sn_base_pkg` | `clang_c11_o0` | `125.160` | `404.572` | `522.521` | `cd3227de...` (ok) |
| `sn_base_pkg` | `clang_c11_o2` | `181.961` | `53.026` | `255.955` | `cd3227de...` (ok) |
| `sn_base_pkg` | `clang_c23_o0` | `109.084` | `298.269` | `402.670` | `cd3227de...` (ok) |
| `sn_base_pkg` | `clang_c23_o2` | `180.243` | `51.209` | `219.053` | `cd3227de...` (ok) |
| `sn_base_pkg` | `clangxx_cpp23_o0` | `128.345` | `394.568` | `523.182` | `cd3227de...` (ok) |
| `sn_base_pkg` | `clangxx_cpp23_o2` | `179.401` | `22.992` | `200.269` | `cd3227de...` (ok) |
| `sn_base_pkg` | `gcc_c11_o2` | `180.268` | `21.974` | `209.891` | `cd3227de...` (ok) |
| `sn_base_slice` | `clang_c11_o0` | `83.763` | `301.371` | `385.154` | `2e4443e3...` (ok) |
| `sn_base_slice` | `clang_c11_o2` | `98.591` | `21.628` | `122.696` | `2e4443e3...` (ok) |
| `sn_base_slice` | `clang_c23_o0` | `83.233` | `308.772` | `386.011` | `2e4443e3...` (ok) |
| `sn_base_slice` | `clang_c23_o2` | `96.979` | `20.131` | `116.975` | `2e4443e3...` (ok) |
| `sn_base_slice` | `clangxx_cpp23_o0` | `88.198` | `359.627` | `454.487` | `2e4443e3...` (ok) |
| `sn_base_slice` | `clangxx_cpp23_o2` | `93.803` | `25.185` | `118.988` | `2e4443e3...` (ok) |
| `sn_base_slice` | `gcc_c11_o2` | `99.690` | `26.057` | `127.093` | `2e4443e3...` (ok) |
| `sn_base_lease` | `clang_c11_o0` | `74.085` | `298.310` | `373.267` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `clang_c11_o2` | `90.673` | `19.811` | `111.350` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `clang_c23_o0` | `84.245` | `298.700` | `382.945` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `clang_c23_o2` | `93.433` | `18.957` | `112.390` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `clangxx_cpp23_o0` | `90.006` | `308.231` | `398.236` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `clangxx_cpp23_o2` | `99.058` | `19.963` | `118.771` | `3ef4c73d...` (ok) |
| `sn_base_lease` | `gcc_c11_o2` | `101.822` | `19.044` | `123.681` | `3ef4c73d...` (ok) |
| `fixture_10k` | `clang_c11_o0` | `228.525` | `313.502` | `517.951` | `82eaf32c...` (ok) |
| `fixture_10k` | `clang_c11_o2` | `387.977` | `135.188` | `523.431` | `82eaf32c...` (ok) |
| `fixture_10k` | `clang_c23_o0` | `158.637` | `362.412` | `524.800` | `82eaf32c...` (ok) |
| `fixture_10k` | `clang_c23_o2` | `270.046` | `24.082` | `293.071` | `82eaf32c...` (ok) |
| `fixture_10k` | `clangxx_cpp23_o0` | `157.688` | `341.542` | `523.757` | `82eaf32c...` (ok) |
| `fixture_10k` | `clangxx_cpp23_o2` | `275.674` | `19.320` | `294.960` | `82eaf32c...` (ok) |
| `fixture_10k` | `gcc_c11_o2` | `330.218` | `23.503` | `355.725` | `82eaf32c...` (ok) |

*Full oracle SHA-256 values:*
`sn_base_pkg` `cd3227de0adfc4c18ddeb6e2c4b178f780fa5832fafcb7f562a938cbff892f8b`,
`sn_base_slice` `2e4443e31fce9987b1b751b44b61a1646bb84daaa5fc281adc7a7bea46a27ea9`,
`sn_base_lease` `3ef4c73dc09a4b453bbca80ce7a86123316fbaecaa1e18d124aea8a0f6a31dea`,
`fixture_10k` `82eaf32c8b9382a1af530805d46aff2c6f33f384068e704263eeabd14f76be77`.

*Kill-gate status:* `ftlc_c11`, `ftlc_c23`, and `ftlc_cpp23` are `unmeasured` (`kill_floor = 2.0`, `reason = "ftlc_bin_not_supplied"`).
