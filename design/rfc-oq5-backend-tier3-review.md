# Consolidated 5-Stage Goldfish Review Report: `design/rfc-oq5-backend-tier3.md`

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Resolved (reconciled to Phase 0-first `Linux aarch64` `ELF64` decision gate)
* **Date:** `2026-12-29`
* **Standard:** ASD-STE100 Issue 9
* **References:** [OQ-5 Tier 3 RFC](./rfc-oq5-backend-tier3.md) | [FTLC Lessons Brief](./rfc-ftlc-lessons.md) | [ADR-0004](../adr/0004-wasm-backend.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [C23 Backend Design](./c23-backend.md) | [Asset-Gen RFC](./rfc-sn-asset-gen.md) | [Gates Ledger](../.srx/gates.yaml) | [DEFERRED.md](../DEFERRED.md)

---

## Executive Verdict

* **Verdict:** **Resolved — Reconciled to Phase 0-First `Linux aarch64` `ELF64` Decision Gate (`Status: Proposed`).**
* **Semantic Split Reviewed:** `FeatureRange: 1..237`, `DetailedRange: 238..291` in [design/rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md).
* **Decisive Finding:** Committed `macos-aarch64` `c11-devloop` receipts in [design/rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) show `run_p50_ms` takes `60.5%` to `79.9%` of total time. Even a `0 ms` compiler and linker cap speedup at `1.25x` to `1.65x`, below `2.0x`.
* **Consolidated Deduplicated Counts:** `11` Blockers (`A-01` to `A-11`), `8` Majors (`A-12` to `A-19`), `6` Nits (`A-20` to `A-25`).

| Stage | Reviewers | Raw Findings | Stage Verdict |
| :--- | :--- | :--- | :--- |
| **Stage 5 (Initial Zoom Out)** | `egm-zoom-out`, `egm-inventive-catalyst` | `3` Blocker, `5` Major, `3` Nit | Fail: `T_run` dominates baseline; `stage0_entry.sn` & guard flaws |
| **Stage 6 (Comprehension)** | `egm-comprehension` | `0` Blocker, `9` Major, `2` Nit | Pass with revisions: undefined terms & phase collision |
| **Stage 7 (Critic Review)** | `egm-design`, `egm-structural`, `egm-style` | `5` Blocker, `8` Major, `6` Nit | Block: trap, ABI, `Mach-O`/`ELF64`, guard, and `T_run` gaps |
| **Stage 8 (Intermediate Zoom Out)** | `egm-zoom-out` | `3` Blocker, `5` Major, `2` Nit | Fail: collapse to lean Phase 0-first `Linux aarch64` gate |
| **Stage 9 (Implementation Readiness)** | `egm-implementation-readiness`, `egm-codebase-details`, `egm-style` | `5` Blocker, `4` Major, `3` Nit | Block: `compiler/srx-sn/`, `sn.lock`, `stage0_min.c`, `bench_devloop.rs` |

> **Stage 8 Note:** Stage 8 ran while `oq5-stage7-critic.md` was still being saved and inspected Stages 5 and 6 only; all `19` Stage 7 findings are merged cleanly below.

---

## Stage 6 Naive-Reader Paraphrase (Verbatim)

### What this proposes
This RFC proposes an opt-in, post-`v0.4.0` native code generator called `Backend Tier 3` (`OQ-5`) to speed up host development and agent edit-compile-run loops. It lives as canonical `.sn` modules inside `compiler/srx-sn/`, stays excluded from the `Stage 0` C seed (`bootstrap/stage0/stage0_min.c`), and begins only after gate `G8` (`SN-DEF-008`, self-hosting parity) closes and a Phase 0 benchmark confirms a Go decision (`T_c11_o0 > 120 ms` and `T_link < 0.5 * T_c11_o0`). Version `v1` pilots `aarch64` (`macOS` `Mach-O` and `Linux` `ELF64`) by emitting one deterministic relocatable object (`pkg.o`) and calling one OS linker so external `-fno-lto` cryptographic `.a` archives and `FoundationBridge` Rust FFI leaves remain intact. `x86-64` (`ELF64` and `PE/COFF`) follows only if `aarch64` reaches `>= 2.0x` warm speedup over `Backend Tier 1` + `clang -std=c11 -O0` on `10k LOC` and passes `10,000/10,000` differential parity against `Backend Tier 1` (`clang + UBSan`), while release builds, sanitizers, bare-metal MCUs, and crypto code remain permanently on `Backend Tier 1`.

### How the existing system works, per this document
Shulni (`sn` / `.sn`) currently merges each package into a single module (`LoadedPackage.merged_module`), runs `Tier 0` checks in process (`G1`, `p99 <= 100 ms`), and relies on `Backend Tier 1` (`sn-emit-core`), a strict ISO `C11 ∩ C23 ∩ C++23` emitter, plus an external C compiler (`clang -O0`, `gcc`, or `cl.exe`) for every native edit-compile-run loop. Alongside `Backend Tier 1`, `Backend Tier 2` (`sn-emit-wasm`) targets freestanding `wasm32` / `WASI 0.3`. The compiler is migrating from the Rust oracle (`Stage 1`, `crates/srx-sn/`) toward a self-hosted `.sn` compiler (`compiler/srx-sn/`) seeded by `bootstrap/stage0/stage0_min.c` (`Stage 0`), with `compiler/srx-sn/src/stage0_entry.sn` governing which subsystems enter the seed. Cryptographic routines live in external `-fno-lto` `.a` archives to prevent optimizing codegen from removing `zeroize`, and packages call Rust leaves through coarse `FoundationBridge` FFI seams (`SRX_ABI_VERSION 1u`) and `crates/sn-sys` / `crates/sn-bridge`.

---

## Consolidated Action Items (Deduplicated by Severity)

### Blockers (`A-01` to `A-11`)

* **`A-01` — Fix Phase 0 Go/No-Go equation and cite committed `T_run` baseline (`Stages 5, 6, 7, 8, 9`):** Existing `macos-aarch64` `c11-devloop` receipts show `run_p50_ms` takes `60.5%` to `79.9%` of total time (`1.25x`–`1.65x` ceiling even at `0 ms` compile+link). Replace the broken `T_c11_o0 <= 120 ms` / `T_link >= 0.5 * T_c11_o0` rule with `T_emit_t3 + T_link + T_run_t3 <= 0.5 * (T_emit_c11 + T_cc_o0 + T_link + T_run_c11_o0)` (or separate compile+link KPI), decompose `T_exec_first` vs `T_exec_warm` (`iters >= 20`) on `Linux` and `macOS`, and ground the `120 ms` threshold.
* **`A-02` — Fix `stage0_entry.sn` exclusion and missing `stage0_min.c` (`Stages 5, 6, 7, 8, 9`):** `crates/sn-xtask/src/compiler.rs:8` hardcodes `STAGE0_EXPORT_ROOTS`; `stage0_entry.sn` does not control seed inclusion. Also `bootstrap/stage0/stage0_min.c` does not exist yet (created in `ADR-0009` Phase 2). Require seed creation as a precondition, exclude native modules from `STAGE0_EXPORT_ROOTS` and `stage0_entry.sn`'s import graph, verify via regenerated seed check, and complement existing `cargo xtask gates check-seed-guard`.
* **`A-03` — Fix eligibility guard (`HostOsSlab`/`McuStaticVault` and `Secret<T>`) (`Stages 5, 6, 7, 8, 9`):** Lines `143`, `182`, `221`, and `251` drop `HostOsSlab` and `McuStaticVault` (`backend_common.rs:13–14` `FORBIDDEN_BACKEND_CRYPTO_TOKENS`) and ban `Secret<T>`, breaking `CUJ 2` opaque `uint64_t` handle forwarding into `-fno-lto` `.a` archives (`specs/sn.md` §4). Reuse `f.attrs.is_crypto_leaf` + `FORBIDDEN_BACKEND_CRYPTO_TOKENS` across `fn`, `extern fn`, `struct`, `enum`, and `! {PqcKem, PqcSign, Entropy}` checks.
* **`A-04` — Fix `TrapSink::Inline` (`abort()` vs `brk #1`) and `SnFaultKind` (`Stages 6, 7, 9`):** Hosted `Backend Tier 1` emits `abort()` (`SIGABRT`), not `brk #1` (`SIGTRAP`), while `clang + UBSan` exits `1` or aborts. `crates/srx-sn/src/fault.rs:9–21` defines `11` discriminants (`1..=11`, no `unreachable`). `aarch64` `sdiv`/`udiv` does not trap natively. Align inline trap behavior, specify explicit divide guards, and define trap-category parity mapping.
* **`A-05` — Resolve `compiler/srx-sn/` readiness, `sn.lock`, and `abi/srx_sn_compiler.h` (`Stages 8, 9`):** `compiler/srx-sn/` holds only `4` pure `! {}` policy/self-check `.sn` files (zero IR, CLI, file I/O, or process-spawn shims). Updating `stage0_entry.sn` and `main.sn` also breaks `compiler/srx-sn/sn.lock`, `compiler/srx-sn/abi/srx_sn_compiler.h`, and `srx_sn_compiler_self_check` (`gates_conformance.rs`). List post-`G8` prerequisites or defer exact file splits.
* **`A-06` — Fix `Mach-O` and `ELF64` object/relocation contracts (`Stages 7, 9`):** If retained in `v1` or follow-on design, specify `_` prefixing, `ARM64_RELOC_ADDEND`, scaled/unscaled `PAGEOFF12`, `LC_BUILD_VERSION`, and `LC_SYMTAB`/`nlist_64` for `Mach-O`, plus `.note.GNU-stack`, `RELA` `r_addend`, and `R_AARCH64_JUMP26` for `ELF64`.
* **`A-07` — Fix `AAPCS64` Darwin and `Win64` `PE/COFF` ABI gaps (`Stage 7`):** Specify Darwin `x18` reservation, stack packing, narrow-arg extension, `x8` `sret`, `HFA`, `x29`/`x30`, and callee-saved registers. Defer `Win64` `.pdata`/`.xdata`, `COFF` relocs, and `XMM6`–`XMM15` callee-saved rules to a future `v2` RFC.
* **`A-08` — Pilot `Linux aarch64 ELF64` only and cut YAGNI (`Stages 5, 6, 7, 8`):** Dual `Mach-O` + `ELF64` doubles `v1` surface before proving `>= 2.0x`. Pilot `Linux aarch64 ELF64` first, and remove `native_x86_64.sn`, `obj_coff.sn`, `exec_elf64.sn`, and `TrapSink::Platform` from the active `v1` plan (move to `Future Improvements`).
* **`A-09` — Specify concrete `bench_devloop.rs` Phase 0 extensions (`Stages 5, 9`):** `crates/sn-xtask/src/bench_devloop.rs` currently fuses compile+link and lacks `link_p50/p95/p99_ms`, `run_p95/p99_ms`, and `total_p95/p99_ms`. Pin `--measure-link`, target unit (`fixture_10k`), `clang -c` + link commands, `evaluate_oq5_phase0_gate`, and post-`G8` `--srx-sn <path>`.
* **`A-10` — Close zero-decision CLI, contract, diagnostic, and buffer gaps (`Stages 6, 7, 9`):** Define `--backend native` CLI contract (default `Backend Tier 1`), interaction with `SRX_SN_BACKEND` (`exit 4`) vs guard rejection (`exit 1`), `--contracts=erase|trap`, `requires ... else`, diagnostic JSONL format, overflow behavior, and PRNG/timeout rules.
* **`A-11` — Collapse to a lean Phase 0-first decision gate (`Stage 8`):** Do not bolt incremental `.o` caches, dev `.so` hosts, custom arena matrices, or throwaway Rust drift tests onto a pre-Phase-0 RFC. Keep Phase 0 first and defer deep codegen layout until Go passes.

### Majors (`A-12` to `A-19`)

* **`A-12` — Fix OS linker contract (`cc`, archive order, OS symlinks) (`Stages 6, 7, 9`):** Standardize on `cc` driver (links CRT/`libc`/`libSystem`), drop unpinned `lld` and `Win64` `link.exe` from `v1`, place `pkg.o` before `.a` (left-to-right GNU `ld`), and allow OS/system-compiler symlinks while checking package inputs.
* **`A-13` — Align host allocation policy and specify lowering scope (`Stages 5, 7`):** Replace `"fixed-capacity buffers and zero recursion, matching sn-base rules"` with post-`G8` `compiler/srx-sn/` host `! {Alloc}` arena policy (`rfc-oracle-retirement.md:141`). State lowering scope for regalloc, `Yield` `Frame_<fn>`, `F32`/`F64`, slices, and `.data`/`.bss`/`.cstring`.
* **`A-14` — Extend existing `sn_diff.rs` instead of new `tier3_parity.rs` (`Stages 5, 8`):** Reuse `crates/sn-xtask/src/sn_diff.rs` (`DEFAULT_SAMPLES = 10_000`, `3,527` LOC) with a `--backend native` lane.
* **`A-15` — Add three simpler alternatives and drop `PT_DYNAMIC` error (`Stages 5, 7, 8`):** Compare `Backend Tier 2` (`wasm32`), in-process IR evaluation, and cached `Tier 1` `.o` / Status Quo in `Alternatives Considered`. Remove `PT_DYNAMIC` from static `ELF64` rationale (`line 211`).
* **`A-16` — Add missing `Risks and Mitigations` rows (`Stage 7`):** Cover page-size variance (`4/16/64 KiB`), GNU `ld` left-to-right archive order, silent dev/release drift, `FoundationBridge` ABI layout, and `K-INV-12` linker stderr scrubbing.
* **`A-17` — Add explicit `NFR` operational limits (`Stage 7`):** Record `MAX_SN_FILE_BYTES`, symbol/section caps, `255` trap sites/fn (if platform mode ever applies), linker timeout, and `K-INV-12` redaction.
* **`A-18` — Fix Verification Plan, CI runners, and allowlist bullets (`Stage 9`):** Replace missing `tests/compiler` `G15` check with `srx-sn stdlib-index --max-tokens 2000`. Add `fmt`/`clippy`/`test` for `sn-xtask` and `tests/compiler`, exact `ubuntu-24.04-arm` + `macos-latest` `continue-on-error: true` CI labels, `design/README.md` registration for any bench receipt, one-path-per-bullet allowlists, and exact `specs/sn.md` §6 rows.
* **`A-19` — Fix `Phase 2` collision, `10k LOC` fixture, and `C4` runtime bound (`Stages 5, 6, 8`):** Eliminate `Phase 2` numbering collision, name `fixture_10k`, note `pkg.o` 1-line edit cost, and add explicit `T_run_t3 <= T_run_c11_o0` bound.

### Nits (`A-20` to `A-25`)

* **`A-20` — Define cold-reader terms and internal paths (`Stages 6, 7, 8`):** Gloss `FTLC`, `Track 3`, `C1`, `C4`, `Tier 0`, `Rank 1`, `HostOsSlab`, `McuStaticVault`, `LLGUIDANCE_EBNF`, `stdlib-index`, `SN-AF-004`, `ADR-0006` (add to `References`), `Stage 2c_src`, and repo paths for cited symbols.
* **`A-21` — Fix `crates/srx-sn/` EOL wording and `adr/NNNN` No-Go path (`Stages 5, 6, 8, 9`):** Reword `crates/srx-sn/` `"untouched"` for post-`G8` EOL, use `adr/NNNN-oq5-backend-tier3.md`, and record both Go and No-Go verdicts there.
* **`A-22` — Trim low-level relocation/opcode weeds (`Stage 5`):** Keep Technical Plan at ABI/object altitude until Phase 0 Go passes.
* **`A-23` — Fix ASD-STE100 Issue 9 length, syntax, and idioms (`Stages 7, 9`):** Split over-limit sentences (`lines 172, 240, 244, 259, 265`), replace uppercase `AND`/semicolons/`"Halt at No-Go"`/`"receipt lands"`/`"matching sn-base rules"`.
* **`A-24` — Sync linker list, ISA naming, Mermaid labels, and `Gates` table (`Stage 7`):** Sync linker list across `Q3`/Mermaid/`§4`/Phase 2, normalize `aarch64` vs Darwin `arm64`, update Mermaid labels, convert dense `Gates` bullet to a table, and drop `"fast"`/`"naive"`.
* **`A-25` — Fix minor wording and baseline notes (`Stages 5, 6, 8`):** Clarify `"Phases 1–4"`, note `bench_devloop.rs` exists, state `Backend Tier 1` default, clarify `sn-emit-core`/`wasm` and `sn.toml`, and note `gcc` maps to Apple clang on `macos-aarch64`.

---

## Traceability Matrix

| Action ID | Severity | Raw Stage Findings Mapped |
| :--- | :--- | :--- |
| `A-01` | Blocker | `S5-1`, `S6-6`, `S7-1`, `S8-1`, `S9-4` |
| `A-02` | Blocker | `S5-2`, `S6-9`, `S7-7`, `S8-2`, `S9-3` |
| `A-03` | Blocker | `S5-3`, `S6-4`, `S7-3`, `S8-3`, `S9-7` |
| `A-04` | Blocker | `S6-3`, `S7-2`, `S9-5` |
| `A-05` | Blocker | `S8-2`, `S9-1`, `S9-2` |
| `A-06` | Blocker | `S7-4`, `S9-5` |
| `A-07` | Blocker | `S7-5` |
| `A-08` | Blocker | `S5-7`, `S6-10`, `S7-13`, `S8-5`, `S8-6` |
| `A-09` | Blocker | `S5-1`, `S9-4` |
| `A-10` | Blocker | `S6-9`, `S7-11`, `S9-5` |
| `A-11` | Blocker | `S8-4` |
| `A-12` | Major | `S6-5`, `S7-6`, `S9-10` |
| `A-13` | Major | `S5-6`, `S7-8` |
| `A-14` | Major | `S5-8`, `S8-7` |
| `A-15` | Major | `S5-4`, `S7-9`, `S8-8` |
| `A-16` | Major | `S7-10` |
| `A-17` | Major | `S7-12` |
| `A-18` | Major | `S9-6`, `S9-8`, `S9-9` |
| `A-19` | Major | `S5-5`, `S5-11`, `S6-2`, `S8-10` |
| `A-20` | Nit | `S6-1`, `S6-7`, `S7-15`, `S8-10` |
| `A-21` | Nit | `S5-10`, `S6-8`, `S8-9`, `S9-11` |
| `A-22` | Nit | `S5-9` |
| `A-23` | Nit | `S7-14`, `S7-19`, `S9-12` |
| `A-24` | Nit | `S7-16`, `S7-17`, `S7-18` |
| `A-25` | Nit | `S5-10`, `S6-11`, `S8-10` |

---

## Resolution Status (`2026-12-29`)

All `25` consolidated action items (`A-01` to `A-25`) are remediated in [design/rfc-oq5-backend-tier3.md](./rfc-oq5-backend-tier3.md) (`Status: Proposed`):

* **Phase 0-first `Linux aarch64` `ELF64` pilot (`A-01`, `A-08`, `A-09`, `A-11`, `A-19`):** Cited committed `macos-aarch64` `c11-devloop` receipts (`60.5%`–`79.9%` `run_p50_ms`), collapsed `v1` to `Linux aarch64` `ELF64` plus host `cc`, added `-O1`/`-O2` reference lanes, pinned `p50` paired-run sums and `Linux aarch64` tie-break, and recorded both Go and No-Go verdicts in `adr/0012-oq5-backend-tier3.md`.
* **Stage 0 & `compiler/srx-sn/` readiness (`A-02`, `A-05`, `A-21`):** Left `stage0_entry.sn`, `abi/srx_sn_compiler.h`, and `bootstrap/stage0/stage0_min.c` untouched (zero seed diff), cited `STAGE0_EXPORT_ROOTS` (`crates/sn-xtask/src/compiler.rs:8`), noted `4` pure `! {}` files in `compiler/srx-sn/src/`, and clarified `crates/srx-sn/` EOL posture.
* **Crypto guard, ABI, `ELF64`, traps & CLI (`A-03`, `A-04`, `A-06`, `A-07`, `A-10`, `A-12`, `A-13`):** Reused `is_crypto_leaf` and `FORBIDDEN_BACKEND_CRYPTO_TOKENS` (`crates/srx-sn/src/backend_common.rs:13-20`), preserved opaque `Secret<T>` handle forwarding and `srx_sn_ct_eq` calls, matched `abort()` (`c11.rs:1080-1096`), added `sdiv`/`udiv`/`srem`/`ShiftRange` guards, specified `SHT_SYMTAB` partitioning, `R_AARCH64_ABS64`/GOT relocs, `AAPCS64` `HFA`/`d8`–`d15`, and host `cc` with Linux symlink exemption.
* **Reuse, alternatives, risks, NFRs, verification & STE100 (`A-14`..`A-25`):** Reused `crates/sn-xtask/src/sn_diff.rs` (`--backend native`), added split-opt/Tier 2/evaluator alternatives, updated Risks/NFRs, fixed excluded-workspace `--manifest-path` commands, glossed all cold-reader terms, converted Gates to a table, and passed `cargo xtask docs check`.

### Second-Pass Re-Audit Delta (`2026-12-29`, Fixed In-Place)

One parallel Goldfish re-audit pass (`Stages 5, 6, 7, 9`) verified the rewrite and flagged residual deltas, all fixed in place (1-audit convergence cap):

* **Mermaid guard flow (`Stage 6 #1`):** Separated default `c11` selection from opt-in `--backend native` fail-closed guard rejection (`exit 1`, `TIER3_INELIGIBLE`).
* **`SRX_SN_BACKEND` vs `--backend` exit codes (`Stages 5, 6, 7, 9`):** Separated legacy `crates/srx-sn/src/main.rs:353-406` (`exit 3`), post-`G8` `BackendInvalid` (`exit 2`), retired `=rust` (`STAGE0_EXIT_ORACLE_RETIRED = 4`), invalid `--backend` (`exit 2`), and guard/cap rejection (`exit 1`, `fix_kind: "capability_change"`).
* **Phase 0 statistic, `-O1`/`-O2`, Rule 2 & 2-OS rule (`Stages 5, 6, 7, 9`):** Dropped redundant Rule 2, pinned `p50` paired sums and `T_exec_first`/`T_exec_warm`, separated Checkpoint 0 vs Checkpoint 2, added `-O1`/`-O2` and split-opt comparison, noted existing `--srx-sn` in `bench_devloop.rs:201,379-388`, and made `Linux aarch64` govern `v1`.
* **Zero seed diff & `CUJ 2` PQC stubs (`Stages 6, 7, 9`):** Kept `stage0_entry.sn` untouched so `git diff --exit-code bootstrap/stage0/stage0_min.c` stays true; allowed opaque PQC `extern fn` stubs and callers forwarding `Secret<T>` handles plus `srx_sn_ct_eq` calls.
* **`ELF64`, `AAPCS64`, traps & Linux symlinks (`Stages 5, 7, 9`):** Partitioned `STB_LOCAL` before `STB_GLOBAL` with `SHT_SYMTAB.sh_info`, added `R_AARCH64_ABS64` and GOT relocs, corrected `HFA`/`d8`–`d15`/variadic rules, added `srem`/`ShiftRange` guards, fixed `c11.rs:1080-1096` (`abort()` at `1087`), removed invalid `64 KiB` `ET_REL` claim, and exempted Linux `cc` symlinks from `depot.rs:13-25`.
* **Commands, counts, definitions & STE100 (`Stages 5, 6, 7, 9`):** Updated `wasm.rs` to `4,975` lines, fixed `sn_diff.rs` CLI args (`--baseline`/`--candidate`/`--fn`, normalized `{ok, trapped}`), added `--manifest-path` for excluded `crates/sn-xtask` and `tests/compiler` (`fmt`/`clippy`/`test`), glossed `G2`/`capability_change`/`mcu-static-vault`/`crates/sn-sys`/`crates/sn-bridge`/`dossiers/`/`unprefixed`/`Stage 2c_src`, marked Phase 1 filenames provisional, and split long/passive sentences.
