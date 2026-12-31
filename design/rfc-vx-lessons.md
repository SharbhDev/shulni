# Vx Architectural Lessons and Four-Track Evaluation Brief

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Date:** `2026-12-31`
* **Standard:** ASD-STE100 Issue 9
* **References:** [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Landscape](./landscape.md) | [Dossier Catalog](../dossiers/README.md) | [Vx Dossier](../dossiers/vx/README.md) | [Mojo Dossier](../dossiers/mojo/README.md) | [FTLC Brief](./rfc-ftlc-lessons.md) | [Feature Freeze](../features/freeze.md) | [Floor Principle](../principles/floor.md) | [DEFERRED.md](../DEFERRED.md) | [Gates Ledger](../.srx/gates.yaml) | [Compiler Spec](../specs/sn.md) | [Blood Matrix](./rfc-blood-matrix.md) | [Hardware Probes](../plan/tasks/t-v01-hw-probes.md) | [G5 Receipt](../bench/rp2350/SRAM_RECEIPT.md)

---

## Overview

**Vx** (`vx-lang/Vx`, [vxlang.org](https://vxlang.org/), spoken "vee-ex") is a young heterogeneous-systems language. Types record where data lives. A declared machine file records capacity. The compiler refuses a bad placement before codegen. This brief records what **Shulni (`sn` / `.sn`)** can learn from Vx. Shulni is the explicit-effect systems language of this repository. Rank 1–3 invariants stay intact. `SN-P07` keeps a `512 MiB` SBC (`<= 32 MiB` idle `VmRSS`) and a `256 KiB` RP2350 SRAM floor. Memory stays 3-Stratum with zero `'a` (`SN-AF-003`). The compiler keeps zero procedural macros (`SN-AF-004`) and zero `Tier 0` solvers (`SN-AF-012`, `G1` `p99 <= 100 ms`). `Backend Tier 1` stays ISO C11 (`G9`). `SN-INV-01` keeps affine `Secret<T>`. Frozen counts stay `18 + 7` gates, `6` C11 toolchains, and `30` `G2` tasks. Gate `G5` is the RP2350 SRAM gate. It stays `harness_ready` until evidence review closes.

Vx is a peer programming language. The FTLC no-dossier Track 2 does not apply. FTLC is a C23/C++23 compiler. Vx belongs in `dossiers/` under the Post-`G2` Routing Policy (`1 row = 1 repo`). This session records docs receipts only. Compiler fail-closed `RP2350` estimate work stays after estimator completeness. That later work must not delay [`t-v01-hw-probes`](../plan/tasks/t-v01-hw-probes.md).

```mermaid
flowchart LR
    T1["Now: Docs brief, dossier, and catalog"] --> G5["Post-link G5 remains the only MCU pass"]
    T2["dossiers/vx plus atomic count bump"] --> G5
    T3["After estimator completeness: fail-closed RP2350 estimate"] --> G5
    T4["Host-only GPU/NPU kernels; refuse Vx imports"] --> G5
```

### Five facts a reader needs first

1. Vx types residency (`Memory::CPU_DRAM`, `Memory::GPU_HBM`, `Memory::NPU_HBM`) and checks working-set fit against a `fleet/*.vx` machine file (`E6009`, `E6010`).
2. Shulni can learn fail-closed fit checks and diagnostics that name the missing seam. Shulni refuses Vx placement types, MLIR, in-check solvers, GPU loops, autodiff, region borrows, and macros.
3. Catalog primary verdict is `Supersede` for MCU, SBC, and ADE authoring. ADE means Sharbh agent leaves. GPU or NPU kernels stay host-only. Mojo keeps GPU/MLIR `Interop`. Catalog tables keep one of four values.
4. Today `srx-sn budget` is advisory. A later `check --profile rp2350` and `pkg-check --profile rp2350` may reject a complete `rp2350_estimated_sram_bytes` above `256 KiB`. Only a measured post-link `G5` receipt may pass. `SN-DEF-007` is still open.
5. `srx-sn budget` always adds default `CryptoArena` `24 KiB` and dual ISR `4096 B`. `within_rp2350_sram` is an estimate flag from `budget`. Recursion sets that flag false. The flag is not a `G5` receipt.

---

## Verified Vx External Baseline

Pin live facts to tag [`v0.0.7`](https://github.com/vx-lang/Vx/releases/tag/v0.0.7) (published `2026-12-11`), the `LICENSE` file, `fleet/cortex-m7.vx`, and the GitHub API snapshot on `2026-12-31`. README now claims `v0.0.8`. The newest GitHub tag and latest release remain `v0.0.7`. `ROADMAP.md` and the paper [https://arxiv.org/abs/2611.32217](https://arxiv.org/abs/2611.32217) (`v1`, `2026-11-24`) also drift from the tag. Do not treat those texts as `v0.0.7` evidence. Peer facts live in [`dossiers/vx/README.md`](../dossiers/vx/README.md).

* **Upstream snapshot (`2026-12-31`):** [`vx-lang/Vx`](https://github.com/vx-lang/Vx) | `362` stars | `51` forks | pushed `2026-12-31` | `960` open issues | language Rust | homepage [vxlang.org](https://vxlang.org/).
* **License:** `LICENSE` is `Apache-2.0 WITH LLVM-exception`. GitHub SPDX is `NOASSERTION`. Cite the file, not the badge. [`NOTICE`](https://github.com/vx-lang/Vx/blob/main/NOTICE) asks for credit when ideas are reused. That request is not a license condition. Shulni still copies no Vx source (`SN-P01`).
* **Solver:** `v0.0.7` defaults to a solver written in Vx. `z3` is optional (`VX_SOLVER=z3`). README install text and the paper still describe Z3 as required.
* **C ABI:** Host `extern fn` export exists on x86-64 and AArch64. Struct passing landed in [#4393](https://github.com/vx-lang/Vx/pull/4393) and [#4403](https://github.com/vx-lang/Vx/pull/4403). The live book page "Calling Vx from C" still lists numbers, `bool`, and raw pointers. `ROADMAP.md` §7 still marks C ABI export open. Cite the PRs for struct export. Do not treat the book type list as current. MCU export is moot because Cortex-M7 has no backend. RISC-V struct-by-value remains open.
* **MCU model:** [`fleet/cortex-m7.vx`](https://github.com/vx-lang/Vx/blob/main/fleet/cortex-m7.vx) models STM32H743: `512 KiB` AXI SRAM as `HBM`, `128 KiB` DTCM as `SMEM`, `arch: thumbv7em`. The file states that Vx emits no code for that part. Placement and capacity checks run in the frontend. There is no RP2350 fleet file. Issue [#4305](https://github.com/vx-lang/Vx/issues/4305) tracks RISC-V Linux and lists riscv32 and microcontrollers as out of scope.
* **Fleet count:** README still says `16` machine files. The live `fleet/` listing on `2026-12-31` holds `18` `.vx` files, including host files and `admit.vx`. Count from the listing. Do not lock `16`.
* **Backends:** CPU x86-64/AArch64, NVIDIA PTX, Apple Metal, Apple Neural Engine, remote worker. No MCU object output. No `Backend Tier 1` ISO C11 path.
* **PQC package:** Tag `v0.0.7` `packages/vx_pqc` holds `field.vx`, `pack.vx`, `poly.vx`, `sha3.vx`, and `tests/`. Live `main` adds ML-KEM, hybrid X25519MLKEM768, SLH-DSA, FN-DSA check, SHA-2, SHAKE x4, and related NTT files. Live `packages/vx_pqc/README.md` still lists ML-DSA as not yet done. That package is not `SN-INV-01` opacity and not an external `-fno-lto` archive.
* **Head-to-head vs Shulni:** `Unmeasured`.

```mermaid
flowchart TD
    Src["Vx source plus fleet machine file"] --> Place["Placement, visibility, and capacity check"]
    Place --> MLIR["MLIR vx dialect"]
    MLIR --> CPU["Host CPU LLVM"]
    MLIR --> GPU["NVIDIA, Metal, or ANE"]
    Place --> MCU["Cortex-M7 model with no codegen"]
```

---

## Analysis

### Ideal Final Result

Shulni keeps `.sn` as the authoring language on the SBC, MCU, and ADE floor. `Backend Tier 1` keeps ISO C11. A later complete `RP2350` estimate can reject oversize work and name required bytes, the limit, and the margin. Post-link `G5` remains the only SRAM pass. GPU and NPU kernels stay optional host work. Shulni emits no PTX, Metal, or MLIR. This land records Vx as a peer language and moves live catalog strings to `25` dossiers.

### Clock Table

| Command or receipt | Today | Later target | Cannot prove |
| :--- | :--- | :--- | :--- |
| `srx-sn budget` | Advisory JSON. `"advisory": true`. Always fills RP2350 fields, including `within_rp2350_sram`. Recursion sets that flag false. With no `--max-*-bytes` limit, exit stays `0` even when that flag is false. A green exit is not a `G5` pass. | Stays advisory. | `G5` pass. |
| `srx-sn check --profile rp2350` | Frontend and IR. MCU profile forbids `Alloc` and rejects recursive SCCs with `MCU_REC`. No SRAM sum. | May fail closed on a complete estimate. | Linked image fit. |
| `srx-sn pkg-check --profile rp2350` | Same as `check` for packages. | Same fail-closed rule as `check`. | Linked image fit. |
| `cargo xtask bench sram` | Without `--receipt`, the harness compiles `-c` to `probe.o`, reads `.su` frames for `sn_core0_step` and `sn_core1_drain`, and adds default SPSC `8200 B` on top of object `.data/.bss`. Missing `arm-none-eabi-size` leaves `.data/.bss` at `0`. Missing `arm-none-eabi-gcc`, `arm-none-eabi-nm`, or `--c-file` returns `unmeasured` and exit `0`. | Remains a diagnostic path. | A green `unmeasured` exit is not a pass. Path closure. |
| `cargo xtask bench sram --receipt` | Links `probe.elf`, walks `.ci` call graphs, takes frame bytes from `.ci` labels, and reads ELF `.data/.bss`. `--receipt` needs a path. Gate evidence is [`bench/rp2350/SRAM_RECEIPT.md`](../bench/rp2350/SRAM_RECEIPT.md): `36,972 / 262,144 B`. Missing toolchain fails the receipt. Specs still say post-link `.su`/`.stack_sizes`. [`specs/memory.md`](../specs/memory.md) still says unflagged `bench sram` writes that receipt. | Remains `G5` authority after evidence review. | Frontend estimate. |
| `check --profile host` | Unchanged. Default profile. | Stays unchanged. | MCU SRAM fit. |

Live formula in `crates/srx-sn/src/inspect.rs`:

`rp2350_estimated_sram_bytes = structs + frames + core0 + core1 + ISR + SPSC + .data/.bss + CryptoArena`

CLI `budget` uses default params. Those defaults leave SPSC, `.bss`, `core0`, and `core1` at `0`. `CryptoArena` defaults to `24576 B`. `--max-sram-bytes` compares `combined_sram` (structs plus frames), not the RP2350 estimate. `--profile` on `budget` does not change SRAM math. It still selects the check that must pass first, so MCU `Alloc` or `MCU_REC` can fail before any SRAM sum. `within_rp2350_sram` also requires `stack_bounded`. Estimated bytes still sum all frames. The live `G5` receipt sums dual-core worst-case paths, ELF `.data/.bss`, ISR `4096 B`, and `CryptoArena` `24576 B`. It does not add SPSC a second time. [`t-v01-hw-probes`](../plan/tasks/t-v01-hw-probes.md) records the post-link receipt `36,972 / 262,144 B`. The receipt names `arm-none-eabi-gcc 16.2.0`. The receipt `.bss` is `8224 B` and already holds `SpscRing` storage. Gate `G5` stays `harness_ready` until evidence review closes. [`specs/sn.md`](../specs/sn.md) still describes `budget` as `256 KiB` RP2350 SRAM checks. [`.srx/reference-facts.yaml`](../.srx/reference-facts.yaml) still says `budget` checks SRAM budgets and does not name `advisory`.

### Critical Findings and Blockers (7-Lens Goldfish Review)

* **Blocker 1 — Land only from live `origin/main`; keep the local usability draft out:** The primary checkout is behind `origin/main` and holds uncommitted `design/usability.md`. Live FTLC brief is `Status: Active`. Author this land in a detached worktree at `origin/main` `781b4ac2`. Do not mix usability files into a Vx landing.
* **Blocker 2 — A 25th dossier needs one atomic catalog bump:** This land moves live catalog strings to `25` dossiers, a `26`-language matrix, and Group 1 `15`. Surfaces: `dossiers/README.md`, `dossiers/sources.md`, `design/landscape.md`, `design/README.md`, and `crates/sn-site/src/ingest.rs`. Ingest landscape summary now says `26-language matrix`. Historical RFCs and ADR-0009 that froze `24` now carry a dated snapshot note or drop `24` from protected counts. Phase 2A now carries that snapshot. Dossier count is a coordination surface, not a protected freeze. Protected counts stay `18 + 7`, `6`, and `30`.
* **Blocker 3 — Split verdict collides with the catalog 4-value rule:** [`dossiers/README.md`](../dossiers/README.md) and [`design-refresh`](../.agents/skills/design-refresh/SKILL.md) require one of `Supersede`, `Foundation`, `Interop`, or `Disqualified`. Author resolution: catalog and landscape use primary `Supersede`. GPU or NPU kernels stay host-only. Mojo keeps GPU/MLIR `Interop`. Do not invent a fifth verdict. Do not write two equal catalog cells.
* **Blocker 4 — Cortex-M7 `512 KiB` admission is not RP2350 `G5`:** Shulni floor is RP2350, `<= 256 KiB` static SRAM, zero heap, default `24 KiB` `CryptoArena`, `4096 B` ISR. Vx models a different MCU, a different ISA, and a `2x` larger SRAM number, with no backend. Treat M7 as a lesson that capacity can fail before codegen. Map any later Shulni check to RP2350 constants already in `inspect.rs`. Frontend reject may be conservative. Only `G5` may pass.
* **Blocker 5 — This session must not ship fail-closed SRAM:** Live `check` and `pkg-check` do not compute the budget. `budget` stays `"advisory": true`. Conformance asserts that flag. Later work waits for estimator completeness. Do not delay `t-v01-hw-probes`. `SN-DEF-007` remains open for gate review. Do not edit `srx-sn`, `inspect.rs`, or gates in this docs wave.
* **Blocker 6 — Incomplete estimator must not become a G5 stand-in:** Inventive catalyst C4: fail-close on default-0 SPSC and `.bss` undercounts against `G5`. The live receipt charges `CryptoArena` `24576 B` and records `.bss` `8224 B`. A later reject must complete inputs or refuse unknown buckets. `bench sram` without `--receipt` still exits `0` on `unmeasured`. Unmeasured is not a pass.
* **Major 1 — Stale Vx facts will poison the dossier:** Do not write "Vx has no C ABI". Do not write "Vx still requires Z3". Do not copy GitHub `NOASSERTION`. Do not lock fleet count `16`. Do not treat paper `v1` as `v0.0.7`.
* **Major 2 — Refuse invariant collisions:** Do not import placement types, MLIR, GPU `across` loops, autodiff, macros, region/NLL borrows, or in-check solvers. "Region" in Vx means a lexical block. Shulni `SN-P08` already owns arenas. Copying either vocabulary collides. `vx_pqc` does not satisfy `SN-INV-01`.
* **Major 3 — GPU/NPU kernels stay host-only:** CUDA, Metal, LLVM 22, and a live GPU context cannot sit on the `512 MiB` SBC (`<= 32 MiB` idle `VmRSS`) or RP2350 floor. Do not add Vx, LLVM, or `z3` to `.srx/c11-toolchains.yaml` or `Cargo.toml`. Do not auto-download Vx.
* **Major 4 — Later check must stay solver-free and MCU-only:** An O(AST) estimate may reject. It must not grow SMT (`G1`). Remeasure `G1` after that later change. `--profile host` stays unchanged. Name a JSONL diagnostic (`code`, `file`, `line`, `col`, handle) and a `.srx/reference-facts.yaml` row before compiler work starts.
* **Major 5 — YAGNI: existing G5, budget, Mojo, and FTLC already cover most lessons:** Zoom-out Goldfish asked for a brief-only land. Author resolution: land the dossier and the atomic catalog bump. Keep compiler work later.
* **Major 6 — Brief and dossier must not duplicate refresh surfaces:** The dossier owns peer facts, six frameworks, and the verdict. This brief owns Shulni tracks, refusals, and the later SRAM lock. Catalogs own one-line takeaways and counts. Do not write `concepts_brief.md`.
* **Nit — Group placement:** Vx is closest to Mojo in Group 1. Put Vx in Group 1 unless a later gate records a Group 2 reason.
* **Nit — Credit:** Cite Vx, [vxlang.org](https://vxlang.org/), and the GitHub repo when this brief reuses capacity-admission ideas. Do not copy fleet syntax or compiler source.

### Four-Track Go / No-Go Evaluation and Kill Criteria

| Track | Horizon | Verdict | Concrete Scope | Explicit Kill / Stop Criteria |
| :--- | :--- | :--- | :--- | :--- |
| **Track 1: Docs brief** | Immediate | **Go (this file)** | Record lessons, refusals, clocks, and later compiler lock. This RFC is registered in `design/README.md`. | Stop if the brief claims a live fail-closed MCU check, equates M7 with `G5`, or copies Vx types. |
| **Track 2: `dossiers/vx/`** | Immediate | **Go (invert FTLC Track 2)** | Full Tier-1 dossier: live snapshot, six frameworks, toolchain contract, `## How Shulni Surpasses or Uses This`. Atomic catalog, sources, landscape, design index, ingest, and `CHANGELOG.d` updates. Catalog primary verdict is `Supersede`. | Kill if the land leaves any live `24` catalog string, omits frameworks, or uses two equal catalog verdicts. |
| **Track 3: Fail-closed RP2350 estimate** | After estimator completeness; do not delay `t-v01-hw-probes` | **Proposed (zero code now)** | Later `check --profile rp2350` and `pkg-check --profile rp2350` may reject when a complete estimate exceeds `256 KiB`, including default `CryptoArena` and ISR. Completeness must match `G5` buckets: charge ELF `.data/.bss` once, keep `SpscRing` inside that bucket, and use named core path stacks. Do not add SPSC on top of receipt `.bss`. Completeness is still open: receipt `.bss` comes from the post-link ELF, `check` is frontend-only, `core0`/`core1` default to `0`, JSONL code is unnamed, and `check` aggregation is unspecified. Live `inspect.rs` still sums structs and all frames. `budget` stays advisory. `--profile host` unchanged. Measured `G5` remains the only pass. Name the JSONL code and `.srx/reference-facts.yaml` row before compiler work. | Kill if SPSC/`.bss`/`core0`/`core1` stay silent `0`, if SPSC is added on top of receipt `.bss`, if the check uses `combined_sram` or `--max-sram-bytes`, if frontend pass is called `G5`, if `G1` `p99` exceeds `100 ms`, or if work delays hardware probes. |
| **Track 4: GPU/NPU kernels and refused imports** | Host-only, later | **Conditional Go (out-of-band)** | Optional external kernels. Mojo already owns GPU/MLIR `Interop`. Vx kernels must not create a second unlabeled kernel host. Refuse placement types, MLIR, solvers, GPU loops, autodiff, region borrows, and macros. | Kill if Vx enters C11 toolchains, CI, or `Backend Tier 1`. Kill if those kernels sit on the misery floor. |

### Inventive Contradictions and Transforms

| ID | Track | Contradiction | Transform Pattern | Proposed Shulni Mechanism |
| :--- | :--- | :--- | :--- | :--- |
| **C1** | Track 3 | Earlier fail-closed fit vs authoritative post-link `G5`. | Segmentation, Extraction | Ladder: frontend may reject; `budget` stays advisory; `G5` remains the only pass. No fleet language. One RP2350 floor. |
| **C2** | Track 2 | Peer coverage vs leftover `24` strings. | Intermediary, Preliminary Action | Treat count as derived cardinality. One atomic docs wave. Date or drop every historical `24` freeze. |
| **C3** | Track 2 / 4 | Supersede authoring vs refusal to host GPU/NPU. | Segmentation by domain | `.sn` authors MCU/SBC/ADE. GPU/NPU stays optional host work. Catalog keeps one primary cell: `Supersede`. |
| **C4** | Track 3 | Fail-closed reject vs incomplete estimate inputs. | Preliminary Action, Beforehand Cushioning | Match `G5` buckets: `.data/.bss` once, named core path stacks, ISR, and `CryptoArena`. Refuse unknown buckets. Do not add SPSC on top of receipt `.bss`. Do not fail-close today's default-0 estimator. |
| **C5** | Track 1 / 3 | Learn Vx now vs later compiler work vs open probes. | Extraction, Segmentation | Docs receipts now. Compiler after estimator completeness. Do not delay probes. Do not implement Track 3 in this session. |
| **C6** | Track 1 / 2 | FTLC brief shape vs Vx as a language. | Segmentation, Extraction | Brief owns Shulni decisions. Dossier owns peer facts. Do not copy FTLC Track 2 No-Go onto Vx. |

### Secondary Trade-Offs, Failure Modes, and Rollback Boundaries

* **Secondary Trade-Offs:** A docs land rewrites five catalog files plus ingest strings and historical RFC counts. A later estimate and live `G5` can disagree after C11 lowering. Live `G5` always charges `CryptoArena` `24576 B`, including vault-free images. A pinned RP2350 floor is less general than Vx machine files. That loss is accepted.
* **Failure Mode 1 — Catalog split:** A 25th directory with a leftover `24` title ships a false site index. Mitigate with one atomic commit and a human count audit. Do not treat `docs check` as a count oracle.
* **Failure Mode 2 — Estimate mistaken for `G5`:** Agents that skip `"advisory": true` will report a gate pass from `within_rp2350_sram`. Mitigate in docs now. Later diagnostics must say estimate, not pass.
* **Failure Mode 3 — Supply-chain auto-fetch:** Never `curl | sh` Vx. Never vendor LLVM 22, CUDA, or `z3`.
* **Failure Mode 4 — Stale Vx snapshot:** Re-verify stars, push date, tag, and LICENSE on the dossier land date. README, ROADMAP, and the paper will drift again.
* **Rollback:** Docs rollback deletes `dossiers/vx/`, deletes this brief if required, and restores every count string. Compiler rollback later reverts check, catalog diagnostic, and reference-facts together. Leave `budget` `"advisory": true` in both directions. Keep usability drafts out of both sets.

---

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Record Vx as a live-verified peer language and the Shulni lessons that survive Rank 1–3 invariants.
  * Invert FTLC Track 2: Vx enters `dossiers/` as a peer language.
  * Name the SRAM clocks and the later fail-closed contract without implementing it.
  * Credit Vx for capacity-admission ideas. Keep clean-room refusal of Vx source.
* **Out-of-Scope Non-Goals:**
  * Compiler, `inspect.rs`, `catalog.rs`, or gates edits in this session.
  * Copying Vx placement types, `fleet/*.vx` syntax, MLIR, GPU loops, autodiff, macros, or in-check solvers.
  * Treating Cortex-M7 admission, `within_rp2350_sram`, or advisory `budget` as `G5`.
  * Adding Vx to `.srx/c11-toolchains.yaml` or CI.
  * Changing frozen counts `18 + 7`, `6`, or `30`.

---

## Alternatives Weighed

* **`Supersede` with no GPU/NPU carve-out:** Rejected by the author after the live Vx floor review. Unscoped `Supersede` claims replacement of PTX, HBM, NPU, and autodiff work that Shulni does not host.
* **`Interop` only, like Mojo:** Rejected by the author. That cell hides the MCU/SBC/ADE authoring lesson. Vx has no MCU backend. Shulni does author that floor.
* **Catalog cell with two equal verdicts:** Rejected. Catalog and landscape keep primary `Supersede`. GPU or NPU kernels stay host-only. Mojo keeps GPU/MLIR `Interop`.
* **Brief only, defer `dossiers/vx/`:** Rejected by the author after Goldfish review. Vx is a peer language. The dossier lands with the atomic count bump.
* **Copy FTLC Track 2 No-Go:** Rejected. FTLC is a compiler. Vx is a language.
* **Fail-close today's default-0 estimator now:** Rejected. Incomplete SPSC and `.bss` undercount `G5`. This session is docs-only. Later work still needs complete inputs.
* **Replace `G5` with a frontend estimate or Vx `fleet/` files:** Rejected. `SN-P07` and post-link `G5` stay. Shulni already declares the RP2350 cap in gates.
* **Put Z3 or a Vx-style solver in `Tier 0`:** Rejected. `SN-AF-012` and `G1`. Optional `cvc5` stays out-of-process Verify Lane V2.
* **Author from the stale primary checkout:** Rejected. That tree would rewind live docs and could insert `design/usability.md`.

---

## Key Decisions & Staging for Next Steps

1. **Docs-only receipt now:** Land this brief, `dossiers/vx/`, and the atomic catalog bump. Do not commit unless asked. Do not implement Track 3.
2. **Peer routing:** Vx is a language. Track 2 is Go. Catalog primary verdict is `Supersede`.
3. **Locked later compiler track:** MCU `check` and `pkg-check` may reject a complete RP2350 estimate only after completeness closes. Match `G5` buckets: charge `.data/.bss` once, keep `SpscRing` inside that bucket, and name core path stacks. Refuse unknown buckets. Do not add SPSC `8200 B` on top of receipt `.bss`. Name the JSONL code and reference-facts row first. `budget` stays advisory. Measured `G5` stays the only pass. Host profile stays unchanged. Do not delay `t-v01-hw-probes`.
4. **Closed Goldfish gates:** (a) dossier plus atomic `24`→`25`; (b) one primary catalog verdict `Supersede`; (c) later estimator completeness stays a Track 3 kill rule. Track 3 stays Proposed. Completeness blockers remain: receipt `.bss` has no frontend source, JSONL code is unnamed, and `check` aggregation is unspecified.
5. **Credit:** Cite the Vx Project when capacity-admission lessons move into Shulni docs.

---

## What this brief must not claim

* Vx is a Shulni MCU backend, or Cortex-M7 admission proves RP2350 `G5`.
* `512 KiB` M7 SRAM is the Shulni floor.
* This docs session makes `--profile rp2350` `check` or `pkg-check` fail closed.
* `--profile host` changes.
* A frontend capacity reject equals a `G5` pass.
* Catalog count stays `24` after a dossier land.
* FTLC's dossier No-Go applies to Vx.
* Vx has no C ABI, or Vx C ABI is already a Shulni `FoundationBridge` header seam.
* `v0.0.7` still requires Z3 for all contracts.
* Paper [`https://arxiv.org/abs/2611.32217`](https://arxiv.org/abs/2611.32217) describes `v0.0.7`.
* GitHub SPDX `NOASSERTION` means unlicensed.
* Shulni will host GPU loops, autodiff, MLIR, placement types, region borrows, or macros.
* `vx_pqc` satisfies `SN-INV-01`.
* Head-to-head Shulni vs Vx performance. Unmeasured stays `Unmeasured`.
* Frozen counts change.
* Compiler work, `SN-DEF-007` closure, or `t-v01-hw-probes` movement.
