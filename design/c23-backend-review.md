# Consolidated 5-Stage Goldfish Review Report: `design/c23-backend.md`

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Resolved (reconciled to `C11 ∩ C23` segmented core)
* **Date:** `2026-12-28`
* **Standard:** ASD-STE100 Issue 9
* **References:** [C23 Backend Design](./c23-backend.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [FTLC Brief](./rfc-ftlc-lessons.md) | [ADR-0001](../adr/0001-stage1-c11.md) | [Toolchains](../.srx/c11-toolchains.yaml) | [Gates Ledger](../.srx/gates.yaml) | [Feature Freeze](../features/freeze.md) | [DEFERRED.md](../DEFERRED.md)

---

## Resolution Status (`2026-12-28`)

All action items (`A-01`–`A-25`) are resolved by aligning [design/c23-backend.md](./c23-backend.md) (`ADR-0010`), [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md) (`ADR-0009`), and [design/rfc-ftlc-lessons.md](./rfc-ftlc-lessons.md) on the minimal ISO `C11 ∩ C23` segmented core (`SRX_ABI_VERSION 1u`, `bootstrap/stage0/stage0_min.c`, 3-CC DDC across `GCC`/`Clang`/`MSVC`, Phase 0 escaping + shared `CcDriver` helpers + non-blocking Linux `-std=c23` CI, Phase 1 post-`v0.4.0` probed private-TU `#embed`/`<stdckdint.h>`, and FTLC strictly out-of-band post-`SN-DEF-007`).

### Second-Pass Re-Audit Delta (`2026-12-28`, Fixed In-Place)

* **Stage 5 (`egm-zoom-out`, `egm-inventive-catalyst`):** `0` Blockers (`PASS WITH REVISIONS`). Resolved all 3 Majors and 2 Nits: unconditional `sn_f_` private field prefixing (zero 59-keyword byte table in `emit.sn`) + keyword rejection on `pub` ABI fields; local helper inside `bridge_contract.rs` to stay compatible with `ADR-0009` removing `[dev-dependencies] srx-sn`; zero new frontend/IR/EBNF checked-math intrinsics (`c11.rs`-only lowering); cleaned stale links in `rfc-ftlc-lessons.md`; added `OUT_CAP = 16384` verification check.
* **Stage 6 (`egm-comprehension`):** Resolved `G9`->`G8` 3-CC DDC typo, defined `SRX_SN_C_STD=c11|c23` selector contract, reconciled harness count (`7` C-compiler drivers, `g2.rs` text-only), aligned `math.sn` description and `checked-overflow` naming, fixed `/permissive-` note, and trimmed glossary noise.
* **Stage 7 (`egm-design`, `egm-structural`, `egm-style`):** Fixed Blocker `B1` (`#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L` on both Phase 1 probes plus nested `__has_embed("...") == __STDC_EMBED_FOUND__`), `C11_IDENT_KEYWORD` diagnostic (replacing `SN-IR-01`), `-Wall -Wextra` retention, `ClangCl` `/MD` ASan DLL check, `Phase 1` prerequisite alignment (`G8` + `SN-DEF-007`), `AGENTS.md` link, `Date` alignment, and ASD-STE100 tightening.
* **Stage 9 (`egm-implementation-readiness`, `egm-codebase-details`, `egm-style`):** Fixed all 3 Blockers (`SRX_SN_C_STD` contract, closed ISO C11/C23 keyword list, removed `g2.rs` C-compiler refactor), plus `bridge_contract.rs` / `schema.rs` local keyword list, `emit.sn` `put_consts` & `ST_LET` leading-`_` rules, `CompileOpts` / `SanMode` / `sn_diff.rs` `ExprParser::parse_postfix` / `bench.rs` non-override rules, `ci.yml` `continue-on-error: true` + `apt-get gcc-14` + SHA-pinned action refs, `ADR-0009` reservation note, `>= 4096 B` `#embed` threshold + `--embed-dir=`, and excluded-crate `fmt`/`clippy` checks in Verification Plan.

---

## Executive Verdict

* **Initial Pass Verdict (Superseded by `2026-12-28` Resolution & Re-Audit):** **FAIL — Reconcile Canon & Remediate Blockers Before Implementation.**
* **Semantic Split Reviewed:** `FeatureRange: 1..271`, `DetailedRange: 272..340` in [design/c23-backend.md](./c23-backend.md).
* **Consolidated Deduplicated Counts:** `11` Blockers (`A-01` to `A-11`), `9` Majors (`A-12` to `A-20`), `5` Nits (`A-21` to `A-25`).

| Stage | Reviewers | Raw Findings | Stage Verdict |
| :--- | :--- | :--- | :--- |
| **Stage 5 (Initial Zoom Out)** | `egm-zoom-out`, `egm-inventive-catalyst` | `1` Blocker, `8` Major, `1` Nit | Reconcile canon; apply TRIZ segmentation |
| **Stage 6 (Comprehension)** | `egm-comprehension` | `9` Major, `2` Nit | Fix contradictions, prefixes, and undefined terms |
| **Stage 7 (Critic Review)** | `egm-design`, `egm-structural`, `egm-style` | `4` Blocker, `7` Major, `4` Nit | Fix escaping, Clang floor, Windows flags, style |
| **Stage 8 (Intermediate Zoom Out)** | `egm-zoom-out` | `2` Blocker, `4` Major, `1` Nit | Simplification required; do not cut over Phase 1 pre-`v0.4.0` |
| **Stage 9 (Implementation Readiness)** | `egm-implementation-readiness`, `egm-codebase-details`, `egm-style` | `10` Blocker, `7` Major, `4` Nit | Not ready for implementation (`10` codebase blockers) |

---

## Stage 6 Naive-Reader Paraphrase (Verbatim)

### What this proposes

This document proposes migrating Shulni's C backend (`Backend Tier 1` / `sn-emit-core`) from strict ISO C11 to strict ISO C23 (`ADR-0010`) across both private `.c` implementation files and public `abi/*.h` headers ahead of the `v0.4.0` self-hosting milestone (`G8`). The work is divided into three sequential phases: Phase 0 fixes latent C23 keyword collisions in both the Rust emitter (`c11.rs`) and self-hosted emitter (`emit.sn`) and refactors six C compiler-driver harnesses onto a three-way `GnuClang` / `ClangCl` / `MsvcCl` model. Phase 1 cuts `.c` and `abi/*.h` emission over to strict ISO C23 (`static_assert`, `enum : uint32_t`, `static constexpr`, `{}`), bumps `SRX_ABI_VERSION` directly from `1u` to `2u` (keeping `Bool` as `uint8_t` over FFI and avoiding `unreachable()` after `sn_platform_trap`), switches Windows from native MSVC `cl.exe` to `clang-cl >= 19` (`/clang:-std=c23`, shifting bootstrap Diverse Double-Compiling from 3 compilers to 2: `GCC` + `Clang` across 3 OSes), regenerates 13 committed `abi/*.h` headers, and updates CI, docs, and badge generation. Phase 2 (post-`v0.4.0`) adds preprocessor-probed C23 optimizations (`[[unsequenced]]`/`[[reproducible]]` on verified pure `@no_trap` functions, `<stdckdint.h>` checked arithmetic, and `#embed` for static tables) inside private `.c` files while keeping a `C23 Core` baseline for `GCC >= 14.2` and `Clang >= 18`.

### How the existing system works, per this document

Per this document, the Shulni compiler (`srx-sn`, alongside a self-hosted emitter in `wave4/selfhost/src/emit.sn`) lowers typed SSA IR (`ir.rs`) through `Backend Tier 1` (`crates/srx-sn/src/c11.rs`) into strict ISO C11 `.c` files and public `abi/*.h` headers (`SRX_ABI_VERSION 1u`, `_Static_assert`, `uint8_t` for `Bool`), with `crates/sn-bridge/src/codegen.rs` also emitting headers and 13 `abi/*.h` headers committed in-tree (`5` in `sn-bridge`, `8` across `srx-sn` waves). Six Rust test and tooling harnesses (`conformance.rs`, `wasm_g10.rs`, `bridge_contract.rs`, `sn_diff.rs`, `soundness.rs`, `bench.rs`) duplicate compiler detection using an `is_msvc` boolean check (`cl` / `cl.exe` -> `/std:c11`, else `-std=c11`) that mishandles `clang-cl`, while `.srx/c11-toolchains.yaml` lists six target toolchains including Windows `cl.exe`, Linux/macOS `clang`/`gcc`, and bare-metal `GCC 14.2` (`RP2350` ARM and `RV32`). The `.sn` frontend currently permits identifiers that are C23 keywords (`bool`, `nullptr`, `constexpr`, `typeof`, etc.), but `c11.rs` emits struct and tagged-enum union payload field names raw and `emit.sn` escapes only `signed` while seven emitter paths bypass escaping. Existing project invariants isolate external `-fno-lto` PQC `.a` archives from `Backend Tier 1`, keep `sn_platform_trap` non-`_Noreturn` to preserve `SN_TRAP_HOST_MOCK`, cross-check C output differentially against `Backend Tier 2` (`wasm32`/`WASI 0.3`), and freeze manifest counts in `.srx/c11-toolchains.yaml` (`6`), `.srx/gates.yaml` (`18 + 7`), and `tasks.yaml` (`30`).

---

## Consolidated Action Items (Deduplicated by Severity)

### Blockers (`A-01` to `A-11`)

* **`A-01` — Reconcile direct canon contradiction with active [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md) (`Stages 5, 7, 8, 9`):** `design/c23-backend.md` cites superseded [design/rfc-rust-to-shulni-migration.md](./rfc-rust-to-shulni-migration.md) (`stage0_min.c`), while active `Proposed` [design/rfc-oracle-retirement.md](./rfc-oracle-retirement.md) claims `adr/0010-c23-cpp23-ftlc-backend.md` for a mutually exclusive C23/C++23 + FTLC + `stage0.cc` + 4-CC DDC strategy. Establish one canonical `ADR-0010` direction across both documents before writing any code.
* **`A-02` — Re-evaluate pre-`v0.4.0` Phase 1 cutover vs. segmented `C11 ∩ C23` core (`Stages 5, 8`):** Phase 1 forces a breaking `SRX_ABI_VERSION 2u` bump with zero wire-layout change, breaks `design/gtm.md` C11/MSVC/`bindgen` drop-in consumers, collapses `G8` DDC from 3-CC to 2-CC, and forces `Clang >= 19` + Windows `clang-cl` `/MD` ASan plumbing solely for syntactic C23 sugar (`static_assert`, `enum : uint32_t`, `static constexpr`, `{}`). Decide explicitly whether to adopt Stage 5/8 TRIZ Segmentation (keep `abi/*.h` and `stage0` in `C11 ∩ C23` at `SRX_ABI_VERSION 1u` with 3-CC DDC, and restrict C23 enhancements to private `.c` TUs) or accept the full remediation list `A-03` through `A-11`.
* **`A-03` — Complete `c11.rs` identifier escaping across all 7 expression/access sites and `sn_diff.rs` (`Stages 5, 6, 7, 9`):** Step 1 escapes only struct/union declarations and `offsetof`. Add all 7 expression/statement sites in `crates/srx-sn/src/c11.rs` (`2864`, `2902`, `3687`, `3795`, `3821`, `3837`, `4023`, `4407`), cover `sn_diff.rs` driver access sites (`2595`, `2616`, `2750`, `2766`, `2804`, `2816`), change `"Suffix"` to `"Prefix"` (`sn_f_<name>`), make escaping bijective (preventing `bool` vs. `sn_f_bool` collisions), and specify `emit_extern_proto` and `sn-bridge` `PodField` keyword rules.
* **`A-04` — Complete `wave4/selfhost/src/emit.sn` escaping, `sn.lock`, and Phase 1 `SRX_ABI_VERSION` hardcodes (`Stages 6, 7, 8, 9`):** Add 4 omitted emit sites in `emit.sn` (`1564`, `2274`, `2279`, `2980`, `2997`, `3004`), align field prefixing (`put_field_ident` emitting `sn_f_` to match `c11.rs`, or simplify variable escaping to unconditional `sn_v_` instead of a 59-keyword byte table), refresh `crates/srx-sn/wave4/selfhost/sn.lock`, and in Phase 1 update `emit.sn:160` (`#define SRX_ABI_VERSION 1u` ASCII byte table) and `emit.sn:1303` (`cn_val == 1` guard).
* **`A-05` — Add the omitted 7th compiler harness (`g3_lint_shadow.rs`), refactor 10 bypassing `conformance.rs` sites, and add the Phase 1 harness flip (`Stages 5, 6, 8, 9`):** Add `crates/srx-sn/tests/g3_lint_shadow.rs` (`find_c11_cc`, `compile_c11`, line `239` ABI check), route the 10 bypassing `if tc.is_msvc` sites in `conformance.rs` (`1345`–`8704`) through `C11Toolchain`, collapse 7 duplicated drivers into 2 shared helpers (`crates/srx-sn` + `crates/sn-xtask`), and add an explicit Phase 1 step switching all 7 harnesses to `-std=c23` / `/clang:-std=c23` and probing `clang-cl` before `cl` on Windows when `SRX_SN_CC` is unset.
* **`A-06` — Expand Step 16 from `13` to all `16` committed `abi/*.h` headers (`Stage 9`):** Add the 3 CI-checked `stdlib/` headers (`stdlib/sharbh-core/abi/sharbh_core.h`, `stdlib/sn-base/abi/sn_base.h`, `stdlib/sn-sys/abi/sn_sys.h`).
* **`A-07` — Add all `8` omitted committed `.c` runtime/driver files and `wave4/stage2/emitter.sn:174` (`Stages 5, 7, 9`):** Update `SRX_ABI_VERSION == 1u` assertions and `verify_header_prefix` checks in `wave1/lint/runtime.c`, `wave1/proto/parity_runner.c`, `wave3/runtime/runtime_harness.c`, `wave4/stage2/{stage2,parser,checker,emitter}_driver.c`, `wave4/stage2/srx_sn_stage2.c`, and `wave4/stage2/emitter.sn:174`.
* **`A-08` — Complete `SRX_ABI_VERSION` bump across dependent `stdlib` `.sn`, `sn.lock`, `c11.rs:397`, and `inspect.rs:183` (`Stages 6, 7, 9`):** Fix Technical Plan §3 (`schema.rs` re-exports `sn_base::SRX_ABI_VERSION`), add `stdlib/sn-sys/src/lib.sn:117`, `stdlib/sharbh-core/src/lib.sn:122,128`, `stdlib/sn-sys/sn.lock`, `stdlib/sharbh-core/sn.lock`, `crates/srx-sn/src/c11.rs:397`, and decide `crates/srx-sn/src/inspect.rs:183` (`"abi_version":1` vs. `2`).
* **`A-09` — Add omitted `crates/sn-xtask/src/g2.rs` and test assertions across `bench.rs`, `codegen.rs`, `bridge_contract.rs`, and `conformance.rs` (`Stage 9`):** Update `g2.rs` (`803`, `1618`, `1682`, `2107`, `2149`, `2151`), `bench.rs:264`, `codegen.rs:658`, `bridge_contract.rs:90–92, 909, 1002`, and 10 `conformance.rs` assertions (`135`–`4833`).
* **`A-10` — Resolve Zero-Decision gaps in Steps 13 and 15 (`c11.rs` and `codegen.rs`) (`Stages 7, 9`):** In `c11.rs`, specify `static constexpr` eligibility, C symbol naming, `Expr::Ident` emission, and `-Werror` unused handling; enumerate all 13 `{0}` -> `{}` sites; specify plain unit enums (`emit_enum_def:1236`); and specify `.map.yaml` `ParsedSourceMap` parsing (or drop `c_std` churn). In `codegen.rs`, correct range to `296–391` (`355–364` struct asserts) and remove the phantom `enum : uint32_t` requirement.
* **`A-11` — Fix `Alternatives Rule` violations and contradictory stale line numbers (`Stages 5, 6, 7, 8, 9`):** Remove bare `"Rejected by author"` / `"Rejected during Goldfish review"` attributions lacking linked issues/PRs (`Alternatives A–H`), anchor rejections in technical trade-offs, and remove or verify every source line number (`c11.rs:1274, 1298–1304, 1312–1317`, `emit.sn:118–126`, `conformance.rs:700–929`, `codegen.rs:296–391`, `bridge_contract.rs:90–92`).

### Majors (`A-12` to `A-20`)

* **`A-12` — Fix upstream `Clang >= 19` floor for `static constexpr` and Apple Clang version separation (`Stage 7`):** Upstream `Clang 18` rejects C23 `static constexpr` (WG14 N3018 landed in `Clang 19`). Raise upstream Clang floor to `>= 19` (or drop `static constexpr`) and distinguish Apple Clang `>= 17.0` from upstream LLVM `>= 19`.
* **`A-13` — Fix Windows `ClangCl` strict conformance (`/clang:-pedantic-errors`) and ASan CRT (`/MD`) linkage (`Stage 7`):** Add `/clang:-pedantic-errors`, verify `/permissive-` under C23 `/WX`, specify `/MD` when linking `clang_rt.asan_dynamic-x86_64.dll`, and update `conformance.rs:733` `push_san_args` to dispatch on `CcDriver` instead of `cfg!(target_os = "windows")`.
* **`A-14` — Fix Phase 2 soundness & phantom dependencies (`[[unsequenced]]`, `<stdckdint.h>`, `sn-asset-gen`) (`Stages 6, 7, 8, 9`):** Either drop `[[unsequenced]]`/`[[reproducible]]` (Stage 8: merged single-TU `.c` already gets intra-TU IPO) or add `--contracts=erase` / non-aliasing proofs and specify `[[reproducible]]`; specify how `<stdckdint.h>` maps to `stdlib/sn-base/src/math.sn` (no `trap_*` intrinsics exist today); mark `sn-asset-gen` as a Track 4 prerequisite and define `#embed` path resolution and `#else` array fallback.
* **`A-15` — Complete normative ledger & `brand/narrative.yaml` synchronization (`Stages 5, 7, 9`):** If Phase 1 executes, add `.srx/gates.yaml` threshold wording (`G9`/`G10`/`G16`, keeping `18 + 7`), `features/freeze.md` (`SN-FF-011`/`012`, `SN-AF-008`), `AGENTS.md`/`GEMINI.md` §2, all 6 `brand/narrative.yaml` fields (lines `8, 9, 11, 15, 16, 25`), `main.rs` `print_usage()`, and extending `badge_escape` (`docs.rs:1169`) with `.replace('·', "%C2%B7")`.
* **`A-16` — Add dedicated `## Risks and Mitigations` H2 section (`Stage 7`):** Address `libclang < 18/19` `bindgen` failures, 2-CC DDC Trusting-Trust mitigations, Tier 1 vs. Tier 2 cross-compiler divergence, and `ubuntu-latest` `gcc-14` provisioning.
* **`A-17` — Complete CI provisioning and Verification Plan gates (`Stages 7, 9`):** Specify pinned LLVM `19+` / ASan DLL `PATH` on `windows-latest` and `apt-get install gcc-14` on `ubuntu-24.04`. Add non-workspace tests (`--manifest-path crates/sn-{xtask,verify,site}/Cargo.toml`), `emit.sn` keyword-collision test, `emit-c` CLI alias test, `G16` arbitrary-`uint8_t` `Bool` test, and `aarch64-apple-darwin` `version_min` update.
* **`A-18` — Fix `MSan` scope claim, colliding `CUJ 1`/`CUJ 5` references, `C23 Core` definition, and `Tier 2` overloading (`Stages 6, 7`):** Restrict `MSan` to Linux Clang only (not macOS/GCC), qualify external CUJs as `[design/shulni.md](./shulni.md) CUJ 1` and `CUJ 5`, define `C23 Core` explicitly once, and rename `Tier 2 C23` to `Probed C23 Extensions` to avoid colliding with `Backend Tier 2` (`wasm32`).
* **`A-19` — Fix heading hierarchy (`H3` after `---`), status metadata, and ASD-STE100 sentence length (`Stages 7, 8`):** Promote `### Additional Resources` and `### Future Improvements` to `##`, align `Status` to `Draft` while iterating, sync top `References` with active RFCs and `specs/`, strip raw C macro blocks from `Technical Plan`, and split 45–74 word sentences to `<= 25` words.
* **`A-20` — Define project-specific terms inline for cold readers (`Stage 6`):** Briefly gloss `Rank 1–3 invariants`, `SN-DEF-007`, `SN-AF-004`, `Sharbh`/`Prangri`/`Track A`/`Track B`, `FoundationBridge`, `Stage 2a/2b/2c`, `Tier 0`, `SN_TRAP_HOST_MOCK`, `@no_trap`, `! {}`, `LLGUIDANCE_EBNF`, and `IrTy` on first use.

### Nits (`A-21` to `A-25`)

* **`A-21` — Fix broken path `probes/rp2350/sn_trap_rp2350.c` (`Stage 9`):** Use `crates/srx-sn/probes/rp2350/sn_trap_rp2350.c`.
* **`A-22` — Move Step 22 out of numbered repo steps and clarify `guide.rs`/`sn-site` C11 display strings (`Stage 9`):** Convert Step 22 to a `Cross-Repo Rollout Note` callout and state display-string scope in Step 20.
* **`A-23` — Deduplicate `Open Questions` vs. Alternatives E/F and repeated flag tuples (`Stage 7`):** Replace verbatim repetition with cross-references; calibrate `Tier 0` latency phrasing (`c11.rs` emission does not run in `Tier 0`).
* **`A-24` — Fix passive voice, subjective adverbs, and horizontal rule dividers (`Stage 7`):** Convert passive clauses to active voice, drop `"cleanly"`/`"superficially"`, and place `---` dividers consistently.
* **`A-25` — Bind acronyms and link `tasks.yaml` (`Stage 6`):** Bind `Diverse Double-Compiling (DDC)`, identify `FTLC` on first mention, gloss `SN-P05`/`G10` on first use, and link `crates/srx-sn/bench/llm/tasks.yaml`.

---

## Traceability Matrix

| Action ID | Severity | Raw Stage Findings Mapped |
| :--- | :--- | :--- |
| `A-01` | Blocker | `S5-1`, `S7-2`, `S8-1`, `S9-11` |
| `A-02` | Blocker | `S5-2`, `S5-3`, `S5-4`, `S5-9`, `S8-2` |
| `A-03` | Blocker | `S5-5`, `S6-4`, `S7-1`, `S9-1` |
| `A-04` | Blocker | `S6-4`, `S6-6`, `S7-1`, `S8-4`, `S9-2` |
| `A-05` | Blocker | `S5-6`, `S6-5`, `S8-3`, `S9-3`, `S9-7`, `S9-10` |
| `A-06` | Blocker | `S9-4` |
| `A-07` | Blocker | `S5-7`, `S7-7`, `S9-5` |
| `A-08` | Blocker | `S6-3`, `S7-7`, `S9-6` |
| `A-09` | Blocker | `S9-7` |
| `A-10` | Blocker | `S7-7`, `S8-6`, `S9-8`, `S9-9` |
| `A-11` | Blocker | `S5-8`, `S6-2`, `S7-3`, `S7-4`, `S8-6`, `S9-19` |
| `A-12` | Major | `S7-5` |
| `A-13` | Major | `S7-6` |
| `A-14` | Major | `S6-10`, `S7-8`, `S8-5`, `S9-12`, `S9-13` |
| `A-15` | Major | `S5-7`, `S5-10`, `S7-8`, `S8-7`, `S9-14`, `S9-15` |
| `A-16` | Major | `S7-9` |
| `A-17` | Major | `S7-9`, `S9-16`, `S9-17` |
| `A-18` | Major | `S6-1`, `S6-9`, `S7-11` |
| `A-19` | Major | `S5-8`, `S7-10`, `S7-11`, `S8-6` |
| `A-20` | Major | `S6-7`, `S6-8` |
| `A-21` | Nit | `S9-18` |
| `A-22` | Nit | `S9-20`, `S9-21` |
| `A-23` | Nit | `S7-12`, `S7-13` |
| `A-24` | Nit | `S7-14`, `S7-15` |
| `A-25` | Nit | `S6-11` |
