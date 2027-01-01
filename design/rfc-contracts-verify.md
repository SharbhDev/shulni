# Opt-In Function Contracts, Contract-Locked `edit-CAS`, and Stateless Diff Verification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Implemented
* **Date:** `2026-12-23`
* **Standard:** ASD-STE100 Issue 9
* **References:** [rfc-blood-matrix.md](./rfc-blood-matrix.md) | [ADR-0005](../adr/0005-trinity-authority.md) | [Fire Dossier](../dossiers/fire/README.md) | [SN-P05 Soundness](../principles/soundness.md) | [specs/sn.md](../specs/sn.md) | [specs/memory.md](../specs/memory.md)

---

## Overview

This design hardens existing `requires` and `ensures` syntax in **Shulni (`sn` / `.sn`)**. It stops contract weakening during local `7B`–`14B` coding-model `edit-CAS` loops. It keeps static verification outside `Check Tier 0` and outside `G8` compiler self-hosting. Phase A (`3077106`) and Phase B (`6e9f979`) are live on `main`.

[design/rfc-blood-matrix.md](./rfc-blood-matrix.md) owns shared `Phase 0` `edit-CAS` cache layout (`target/sn-cache/leases/`), fail-closed `v1` lease errors, `CompileConfig`, recursive `Secret<T>` taint, and `inspect::scrub_secret_text`. This design supersedes `rfc-blood-matrix.md` Q1 on C11 contract lowering. It defaults `emit-c11` to `--contracts=erase`, places runtime traps behind opt-in `--contracts=trap`, and keeps contracts out of `body_hash`.

Three separate tracks define the scope:

1. **Phase 0 (`v0.1.0` Contract Hygiene in `crates/srx-sn`):** Validate `requires` and `ensures` in `Check Tier 0` (`p99 <= 100 ms`, zero SMT). Fix parsing, `result` binding, purity, `SN-INV-01` opacity, and `cas-patch --lock-contracts`.
2. **Near-Term Equivalence Loops (`v0.1.0`–`v0.2.0`):** Pair stateless `cas-patch --lock-contracts --emit-candidate` with stateless `cargo xtask sn-diff` host C11 + UBSan equivalence testing. `srx-agent` in `Tantrh/sharbh` runs the retry loop ([ADR-0005](../adr/0005-trinity-authority.md)).
3. **Deferred Static Verification (Post-`v0.2.0` / Post-`v0.4.0`):** Specify future static lanes (`Verify Lane V1` and optional `cvc5` `Verify Lane V2`) in a later RFC once prerequisites land. Keep both lanes outside `crates/srx-sn` and `G8` self-hosting ([SN-P05](../principles/soundness.md)).

### Terminology Disambiguation

| Term | Exact Meaning in This Design |
| :--- | :--- |
| **`Phase 0`** | Pre-benchmark `v0.1.0` defect-repair track shared with [design/rfc-blood-matrix.md](./rfc-blood-matrix.md). Distinct from `Stage 1/2a/2b`. |
| **`Check Tier 0`** | Mandatory `srx-sn check` static pass (`G1`: `p99 <= 100 ms` on `10k LOC`, zero SMT, zero external crates). |
| **`Backend Tier 1 / 2 / 3`** | Strict ISO C11 (`sn-emit-core`), `wasm32`/`WASI 0.3` (`sn-emit-wasm`), and direct native emitters (`OQ-5` in `specs/sn.md`). |
| **`Stage 1 / 2a / 2b`** | Compiler self-hosting bootstrap stages (`G8`: bit-identical `Stage 2a == Stage 2b`). |
| **`Verify Lane V1 / V2`** | Future static verification lanes outside `crates/srx-sn`: pure-Rust `V1` bounds checker and optional out-of-process `cvc5` `V2` (replacing `SN-P05`'s legacy `Tier 2` label). |
| **`edit-CAS`** | Sidecar `@fn:k` lease and atomic patch workflow (`cas-index` writes leases under `target/sn-cache/leases/`; `cas-patch` validates hashes before swap). Distinct from `BLAKE3` `content store`. |
| **`K-INV-12`** | Diagnostic hygiene invariant that strips secrets, host paths, and raw 64-character hex hashes from emitted text via `inspect::scrub_secret_text`. |
| **`@crypto_leaf` / `Rank 1`** | Attribute marking constant-time cryptographic leaves excluded from C11 lowering. `Rank 1` denotes Shulni's non-negotiable security principles (`SN-P02`, `SN-INV-01`). |
| **`FixKind::PqcUnsafe`** | Human-gated diagnostic class for post-quantum cryptography (`PQC`) and affine `Secret<T>` opacity violations. |
| **`Prangri`** | Left Wing GPU GUI toolkit (`10` runtime crates) hosted on Shulni in `v0.2.0`. |

---

## The Problem

Auditing [Fire v0.0.3.12](../dossiers/fire/README.md) (a `Z3`-backed contract language) surfaced four concrete defects between Shulni `v0.0.1` and safe agent-driven optimization:

1. **Contracts parse and format, then disappear:** `frontend.rs`, `guide.rs` (`llguidance` grammar-constrained decoding), `pkg.rs`, and `T-12` (`contract_parse_check` in `crates/srx-sn/bench/llm/tasks.yaml`) accept `requires` and `ensures`. However, `ir.rs` drops `FnDecl.contracts`. A contract can inspect `Secret<T>` (`SN-INV-01` bypass) or call `! {Io}` functions and still pass `srx-sn check`.
2. **Parser, binder, and `edit-CAS` blind spots break agent locks:** `parse_fn` leaves `allow_struct_lit = true` during contract parsing, so an uppercase identifier before `{` consumes the function body. `ensures` lacks a reserved `result` binder in `pkg.rs` and `mono.rs`. Contracts sit outside `sig_hash`, `cmd_check --json` and `cmd_pkg_check --json` fabricate `@fn:{i}` from diagnostic index `i`, and `cmd_cas_patch` lacks post-edit contract-lock checks. An agent can weaken `ensures` to `true` without human approval (`SN-P03`).
3. **Partial contracts allow Goodhart's Law specification gaming:** Pure scalar or slice-length clauses rarely capture full functional equivalence. Without an equivalence check against the baseline body, a `7B`–`14B` model optimizing `ensures result <= buf.len` can return `0` and pass contract checks while breaking behavior.
4. **Adding a static prover to `crates/srx-sn` now breaks core invariants:** Mandatory `Z3`, `Zig`, `Python`, or `Lean 4` breaks `SN-P01`, `SN-AF-012` (`z3-sys` ban in [features/freeze.md](../features/freeze.md)), `G1` (`<= 100 ms`), and `512 MiB` Single-Board Computer (`SBC`) memory limits (`G4`). Building a custom solver inside `crates/srx-sn` before `SN-DEF-005` (`.sn`-native `sn-base` and `sn-sys` stdlib) and complete typed SSA CFG lowering enlarges `G8` self-hosting and stalls `t-v01-hw-probes` and `Prangri` hosting.

---

## Goals

* **G-1 (Zero silent drops in `Check Tier 0`):** Parse, resolve, type-check (`Bool`), purity-check (`! {}`), and `SN-INV-01`-check every contract in `srx-sn check` and `srx-sn pkg-check`. Keep `G1` (`p99 <= 100 ms` on `10k LOC`, zero SMT) and fix `parse_fn` and `result` scoping.
* **G-2 (Contract-locked `edit-CAS` with zero Stage 2 ABI churn):** Fold canonical span-free `contract_hash` into `sig_hash` without altering `PatchOp`'s 5-tuple or `wave4/stage2/cas.sn` (`abi/cas.h`, `G16`). Validate candidate patches in memory under `cas-patch --lock-contracts`, reject contract edits with `FixKind::ContractChange` (`requires_human_approval: true`), support `--emit-candidate <path>`, and emit assigned `@fn:k` handles in `check --json` and `pkg-check --json`.
* **G-3 (Stateless zero-solver equivalence testing for `7B`–`14B` loops):** Provide opt-in host-only `emit-c11 --contracts=trap` and stateless `cargo xtask sn-diff`. Detect `return 0` spec gaming on host C11 + UBSan with `K-INV-12` secret-scrubbed, hash-free JSONL output and explicit non-proof verdicts (`equiv_sampled | refuted | inconclusive | unsupported`).
* **G-4 (Explicit scope accounting and zero protected-ledger churn):** Keep [DEFERRED.md](../DEFERRED.md) shrink-only (zero new rows) and document `Check Tier 0` contract scope in [specs/sn.md](../specs/sn.md). Preserve protected counts in `.srx/gates.yaml` (`18` primary + `7` PQC gates), `.srx/c11-toolchains.yaml` (`6` toolchains), `crates/srx-sn/bench/llm/tasks.yaml` (`30` `G2` tasks), [features/freeze.md](../features/freeze.md), and `brand/themes/shulni.toml`.
* **G-5 (Isolated post-`v0.2.0`/`v0.4.0` static verification boundary):** Keep `crates/srx-sn` free of solver code and `RP2350` builds at `0 B` runtime overhead (`G5`), reserving `Verify Lane V1` and `V2` for a future excluded crate after `SN-DEF-005`, typed SSA CFG, and `G8` land.

## Non-Goals

* Mandatory `Z3`, `cvc5`, `Zig`, `Python`, `Go`, or `Lean 4` in core `crates/srx-sn` builds or CI, or linking `z3-sys` (`SN-AF-012`).
* Creating a new `crates/sn-verify` crate, dual LRU proof cache (`target/sn-verify-cache/`), or `V1`/`V2` engines in `v0.1.0`–`v0.2.0`.
* User-defined function calls, quantifiers (`forall`/`exists`), proof tactics (`by decide`), `old(...)` heap predicates, or `match`/`if`/loop expressions inside `Phase 0` contracts.
* Verifying effectful functions (`! {Io, Timer, Task, Alloc, BlockFfi, PqcKem, PqcSign, Entropy}`), cyclic `Handle<T>` graphs ([specs/memory.md](../specs/memory.md)), `Prangri` UI trees, or `@crypto_leaf` kernels.
* Iterative optimization loop orchestration inside `Tantrh/shulni` (`Tantrh/sharbh` `srx-agent` owns loops per [ADR-0005](../adr/0005-trinity-authority.md)).
* Proof-guided elision of `Backend Tier 1` C11 division, shift, overflow, or bounds traps (`G9`).

---

## Resolved Decisions and Open Questions

No open questions remain. Local decisions use RFC-scoped IDs (`CV-Q1`, `CV-Q2`) to avoid colliding with `OQ-1` and `OQ-2` in [specs/sn.md](../specs/sn.md).

* **CV-Q1 (How should host `--contracts=trap` report `requires` vs. `ensures` traps?):** Reuse `sn_trap()` and existing `sn_ret` lowering with narrowest-span `.map.yaml` line lookup in `map-trap --line`. This adds zero new C runtime symbols and keeps `specs/sn.md` exit codes unchanged.
* **CV-Q2 (Where should the zero-dependency C11 differential equivalence runner live in `v0.1.0`?):** Place a stateless, cache-free `cargo xtask sn-diff` subcommand in existing excluded `crates/sn-xtask`. This avoids premature `crates/sn-verify` and cache maintenance while serving both standalone `shulni` CI and `srx-agent`.

---

## Critical User Journeys (CUJs)

### CUJ 1: Fail-Closed `Check Tier 0` Contract Validation

* **Given:** A `.sn` module contains `requires` and `ensures` clauses. One clause ends in an uppercase constant before `{`, one reads `result` in `ensures`, and one references a `Secret<T>` parameter or mutates a parameter used in `ensures`.
* **When:** A developer or CI runs `srx-sn check --json <file.sn>` or `srx-sn pkg-check --json <sn.toml>`.
* **Then:** `parse_fn` parses the contract without consuming `{` as a struct literal. `ir.rs` binds `result` to the return type, validates `Bool` typing, rejects the `Secret<T>` and parameter-mutation clauses with assigned `@fn:k` handles, finishes `10k LOC` in `p99 <= 100 ms` with zero SMT, and exits with code `1`.

### CUJ 2: Contract-Locked `7B`–`14B` Optimization Loop (`edit-CAS` and `sn-diff`)

* **Given:** A pure scalar or fixed-array function with `requires`/`ensures` has a persisted lease in `target/sn-cache/leases/`. `srx-agent` optimizes the body using a local `7B`–`14B` model.
* **When:** Attempt 1 weakens `ensures` to `true` via `srx-sn cas-patch --lock-contracts`. Attempt 2 keeps contracts unchanged, rewrites the body to `return 0`, emits a candidate via `--emit-candidate`, and runs `cargo xtask sn-diff`. Attempt 3 submits a valid optimization, passes `sn-diff`, and commits via `cas-patch --lock-contracts`.
* **Then:** Attempt 1 fails in memory with exit code `2` and `FixKind::ContractChange` (`requires_human_approval: true`) without touching disk. Attempt 2 fails `cargo xtask sn-diff` with `verdict: "refuted"` and a 1-line `K-INV-12`-scrubbed counterexample (`inputs=(0, 255) old=42 new=0`), leaving the workspace untouched. Attempt 3 preserves `contract_hash`, passes `Check Tier 0` and `sn-diff` (`equiv_sampled`), commits atomically, and adds `0 B` overhead on `RP2350`.

### CUJ 3: Future Isolated Static Verification (Post-`v0.2.0` / Post-`v0.4.0`)

* **Given:** A pure `.sn` module compiles after `SN-DEF-005` (`.sn`-native stdlib) and complete typed SSA CFG land.
* **When:** A developer opts into a future excluded verifier (`sn-verify --json --mode=fast <file.sn>` or post-`v0.4.0` `--mode=smt --solver=cvc5 --rlimit=500000 <file.sn>`).
* **Then:** The verifier checks exact `Backend Tier 1` C11 fixed-width bitvector semantics (`QF_BV`), emits `K-INV-12`-scrubbed hash-free JSONL verdicts, leaves `emit-c11` and `G8` `Stage 2a == Stage 2b` unchanged, and keeps core `crates/srx-sn` free of solver crates.

---

## Technical Plan (Architecture)

### 1. System Architecture and Authority Seams

Responsibilities split across three boundaries matching [ADR-0005](../adr/0005-trinity-authority.md) without enlarging `G8` self-hosting:

```mermaid
flowchart LR
    Agent["Tantrh/sharbh srx-agent (7B-14B Loop)"] --> CAS["srx-sn cas-patch --lock-contracts (--emit-candidate)"]
    Src["Canonical .sn Source"] --> T0["crates/srx-sn (Check Tier 0: Parse, Purity, SN-INV-01, contract_hash)"]
    T0 --> Leases["target/sn-cache/leases/ (Phase 0 Sidecars)"]
    Leases --> CAS
    CAS --> Agent
    T0 --> C11["srx-sn emit-c11 (Default Erase / Host-Only --contracts=trap)"]
    C11 --> Diff["crates/sn-xtask (cargo xtask sn-diff: Stateless C11 + UBSan)"]
    Diff --> Agent
    T0 -.-> Future["Future Post-v0.2.0/v0.4.0 Excluded Verifier (V1 / V2)"]
```

* **`crates/srx-sn` (Workspace Member, Exposes `src/lib.rs`, Self-Hosted in `v0.4.0`):** Owns `Check Tier 0` contract validation, `contract_hash`, stateless `cas-patch --lock-contracts`, and `Backend Tier 1` C11 emission. Keeps zero external Cargo dependencies and zero SMT code.
* **`crates/sn-xtask` (Existing Excluded `std`-Only Host Tooling, Never Self-Hosted):** Hosts stateless `cargo xtask sn-diff` for standalone `shulni` CI and `srx-agent`. Reuses `srx-sn` CLI output and host C11 toolchains with zero extra crates and zero verification cache.
* **`Tantrh/sharbh` (`srx-agent`):** Owns iterative `7B`–`14B` prompt retries, turn caps (`<= 3` per target), and performance scoring over `srx-sn` and `sn-diff` JSONL results.

### 2. `Check Tier 0` Contract Hardening (`crates/srx-sn`)

All contract checks execute in `O(AST)` time inside `srx-sn check` and `srx-sn pkg-check` with zero solver calls (`G1`: `p99 <= 100 ms` on `10k LOC`):

1. **Exact `contract_expr` Parity (`SN-FF-020`):** Enforce one identical pure expression subset across `frontend.rs`, `ir.rs`, and `guide.rs` (`LLGUIDANCE_EBNF`). Allow scalar/bool/comparison/arithmetic operators, parameters, `result` (inside `ensures` only), literals, field access, `.len`, and fixed-array indexing. Forbid user-defined function calls, `extern fn` calls, `if`, `match`, `loop`, blocks, borrows, `?`, `F32`/`F64`, and bare struct literals. Disallowing user calls closes indirect contract weakening and non-termination without a transitive call-graph hash.
2. **Return Binder and Mutation Safety:** Reserve `result` inside `ensures` scopes across `pkg.rs` (including `impl` methods), `mono.rs`, and `ir.rs`. Reject parameters named `result` on functions with `ensures`, reject `result` on `Unit`-returning functions, reject `const result` collisions, and reject mutating any parameter referenced in `ensures`.
3. **Explicit Name Resolution, Typing, and `SN-INV-01` Opacity:** Resolve every identifier inside contracts explicitly rather than falling back to `U64`. Require `Bool` type. Reject contracts on `@crypto_leaf` functions, reject `ct_eq` in contracts, and apply [rfc-blood-matrix.md](./rfc-blood-matrix.md)'s recursive `Secret<T>` taint check (`FixKind::PqcUnsafe`).
4. **Canonical Contract Hashing and Handle Reporting:** Compute span-free `contract_hash` (`sha256_hex("")` when empty; ordered `(is_ensures, resolved_canonical_expr)` otherwise) and fold it into `sig_hash` (not `body_hash`). Callee `sig_hash` inclusion in `dep_env_hash` (`rfc-blood-matrix.md`) invalidates callers automatically. Resolve `@fn:k` handles from parsed AST spans (fallback `"@file"`) in both `cmd_check --json` and `cmd_pkg_check --json`.

### 3. Contract-Locked `edit-CAS` with Zero Stage 2 ABI Break

Building on [rfc-blood-matrix.md](./rfc-blood-matrix.md)'s `target/sn-cache/leases/<epoch>_<path_hash16>.yaml` layout, fail-closed `v1` rejection in `cas-patch` (rebuild in `cas-index` only), and `inspect::scrub_secret_text`:

* **Zero ABI Churn:** Keep `PatchOp` as the canonical 5-tuple (`specs/sn.md` §5) and leave `crates/srx-sn/wave4/stage2/cas.sn`, `abi/cas.h`, and `srx_sn_stage2.c` untouched (`G16`).
* **In-Memory Lock Validation (`cas-patch --lock-contracts`):** Parse and `Check Tier 0`-lower both the verified pre-patch file and the spliced candidate in memory before disk writes. Verify single-`FnDecl` splice boundaries, unchanged `body_hash`/`sig_hash` on all non-leased sibling items, and matching `contract_hash`, `sig_hash`, and `inferred_effect_hash` on leased handles.
* **Accurate `FixKind` Routing:** Emit `FixKind::ContractChange` (`"contract_change"`, `auto_fixable: false`, `requires_human_approval: true`, exit `2`) on `contract_hash` drift, `FixKind::SignatureWidening` on non-contract `sig_hash` drift, and `FixKind::CapabilityChange` on `inferred_effect_hash` drift.
* **Pre-Commit Staging (`--emit-candidate <path>`):** Allow `srx-agent` to validate a locked candidate and write the merged candidate buffer to a temp path for `cargo xtask sn-diff` without dirtying the workspace file on disk.

### 4. `Backend Tier 1` C11 Lowering and Host-Only Traps

* **Default (`--contracts=erase`):** Emits byte-identical ISO C11 and `abi/*.h` headers (`0 B` SRAM/flash on `RP2350`, `G5`, `G16`). Safety traps (`sn_div_u64`, `sn_shl_u64`, bounds checks) stay intact (`G9`).
* **Opt-In Host Mode (`--contracts=trap`):** Compiles only when `--profile` is host (`HostOsSlab`) and rejects `--profile rp2350` or `@crypto_leaf` contracts at compile time. Emits `requires` guards at function entry and `ensures` guards along existing `sn_ret` return epilogues (covering early `return`, `?`, and `Yield` state machines, skipping return binding on `IrTy::Unit`) using `sn_trap()`.
* **Accurate Source-Map Lookup (`CV-Q1`):** Emit `.map.yaml` entries for each contract span and update `lookup_trap_by_c_line` to return the narrowest containing `[c_start_line, c_end_line]` range without altering `lookup_trap_by_c_symbol`.

### 5. Stateless Host Differential Equivalence (`cargo xtask sn-diff`, `CV-Q2`)

`cargo xtask sn-diff --baseline <old.sn> --candidate <new.sn> --fn @fn:k [--seed <u64>] [--samples <n>] --json` runs completely stateless over an ephemeral temp directory with zero cache files:

* **Eligibility and Isolation:** Accepts pure (`! {}`), public, non-`@crypto_leaf`, non-`Secret<T>` functions over scalar, fixed-array, and plain-struct value types; returns `verdict: "unsupported"` otherwise (including private `static` functions). Isolates baseline and candidate C11 symbols via separate translation units or C preprocessor rename (`-D<fn>=v0_<fn>`), requiring zero `c11.rs` symbol-prefixing.
* **Precondition Filtering and Execution:** Evaluates pure `requires` predicates in the C11 driver before invoking `v0` and `v1` so out-of-domain boundary vectors (`0, 1, MIN, MAX, MAX-1`) and `10^4` deterministic PRNG inputs skip cleanly instead of aborting on `sn_trap()`. Compares return values field-by-field (avoiding `memcmp` on struct padding). Compiles with the host C11 compiler (GCC/Clang `-fsanitize=undefined,address` or MSVC flags matching `conformance.rs` `C11Toolchain`) and guards execution with a pure-`std` wall-clock timeout (no `unsafe` `setrlimit`).
* **Honest Non-Proof Verdicts (`SN-P06`):** Emits `K-INV-12`-scrubbed, hash-free JSONL with `h` (assigned `@fn:k`), `verdict` (`equiv_sampled | refuted | inconclusive | unsupported`), `valid_samples`, `total_samples`, `verify_ms`, and a capped 1-line concrete counterexample (`cex`). Returns `inconclusive` when valid inputs fall below the minimum threshold (`100` valid samples) or on timeout.

---

## Alternatives Considered

### Alternative A: Keep Status Quo (Parse and Silently Drop `requires`/`ensures`)

* **Pros:** Zero immediate code changes to `FnIr` or `cas.rs`.
* **Cons:** Leaves an active `SN-INV-01` secret-opacity bypass, an effect-purity bypass, the greedy-`{` `parse_fn` bug, missing `result` scoping, and unhashed contracts in `edit-CAS`.
* **Reason for Rejection:** Silent dropping turns declared contracts into misleading comments and leaves live security and `edit-CAS` integrity defects in `srx-sn`.

### Alternative B: Delete `requires`/`ensures` Syntax Pre-`v0.2.0`

* **Pros:** Removes unused grammar from `frontend.rs` and `LLGUIDANCE_EBNF` (`guide.rs`).
* **Cons:** Churns `specs/sn.md`, `guide.rs`, `pkg.rs`, and `T-12` in `crates/srx-sn/bench/llm/tasks.yaml`, while leaving `edit-CAS` lease validation and `@fn:k` handle bugs open.
* **Reason for Rejection:** `Phase 0` hygiene closes the security, parser, and `edit-CAS` defects while preserving `T-12` and avoiding grammar churn.

### Alternative C: Mandatory `Z3` Checking Inside `srx-sn check` (Fire Model)

* **Pros:** Discharges scalar arithmetic and bounds contracts before C11 emission.
* **Cons:** Violates `G1` (`p99 <= 100 ms` latency ceiling, zero SMT in `Check Tier 0`), `SN-P01` (zero external core crates), `SN-AF-012` (`z3-sys` ban), `SN-P04` (cross-OS determinism), and `512 MiB` `SBC` RAM limits (`G4`).
* **Reason for Rejection:** Incompatible with Shulni's `Check Tier 0` `100 ms` latency ceiling, zero-dependency core compiler posture, and constrained-hardware targets.

### Alternative D: Create Excluded `crates/sn-verify` + `50 MiB` `target/sn-verify-cache/` Now

* **Pros:** Gives future `V1`/`V2` provers a pre-allocated crate and cache module in `v0.1.0`.
* **Cons:** Adds a new crate, excluded manifest maintenance, and a dual LRU cache solely for ephemeral one-shot differential checks that have near-zero reuse and lack `V1`/`V2` prerequisites (`SN-DEF-005` and typed SSA CFG).
* **Reason for Rejection:** Premature complexity under YAGNI; stateless `cargo xtask sn-diff` delivers standalone differential testing now with zero extra crates or cache subsystems.

### Alternative E: Keep C11 Differential Equivalence Strictly Inside `Tantrh/sharbh` (`srx-agent`)

* **Pros:** Zero diff-driver code inside `Tantrh/shulni`.
* **Cons:** Blocks standalone `Tantrh/shulni` contributors and CI from running contract-locked equivalence tests without checking out `Tantrh/sharbh`.
* **Reason for Rejection:** `cargo xtask sn-diff` serves both standalone `shulni` CI and `srx-agent` while keeping iterative loop control in `Tantrh/sharbh` ([ADR-0005](../adr/0005-trinity-authority.md)).

### Alternative F: Proof-Guided Elision of `Backend Tier 1` C11 Safety Traps

* **Pros:** Deletes division, shift, or array bounds guards when a prover marks them redundant, reducing `RP2350` flash size.
* **Cons:** Turns any prover or encoding bug into silent undefined behavior (`G9`) and enlarges the `Backend Tier 1` Trusted Computing Base.
* **Reason for Rejection:** `Backend Tier 1` C11 safety traps stay intact regardless of static verification verdicts.

---

## Risks and Mitigations

| Risk / Failure Mode | Impact | Mitigation |
| :--- | :--- | :--- |
| Bounded PRNG misses rare corner cases or starves on narrow `requires` clauses | False confidence or vacuous passes in `cargo xtask sn-diff` | Pair boundary vectors (`0, 1, MIN, MAX, MAX-1`) with `10^4` seeded PRNG inputs; emit `equiv_sampled` (never `verified`) and return `inconclusive` when valid inputs fall below `100`. |
| Candidate C11 body enters an infinite loop or triggers UB during `sn-diff` | Hangs CI or `srx-agent` optimization turns | Compile with `-fsanitize=undefined,address` (or MSVC equivalent) and enforce a pure-`std` wall-clock timeout returning `inconclusive`. |
| Early `return`, `?`, or `Yield` state-machine paths bypass `ensures` traps | Silent missed postcondition checks under `--contracts=trap` | Hook `ensures` checks into `c11.rs`'s unified `sn_ret` epilogue path and skip return binding on `IrTy::Unit`. |
| Future `Verify Lane V1`/`V2` (`QF_BV`) diverges from `Backend Tier 1` C11 math | Unsound static verdicts (`SN-P04`) | Gate future `V2` promotion on `10,000`-program differential fuzzing (`0` disagreements against C11) and forbid proof-guided trap elision. |
| Cross-RFC drift with `design/rfc-blood-matrix.md` on shared `Phase 0` files | Merge conflicts or incompatible `edit-CAS` sidecars | Assign shared `leases/` layout, `CompileConfig`, recursive taint, and `inspect::scrub_secret_text` solely to `rfc-blood-matrix.md`; explicitly record the Q1 lowering override here. |

---

## Non-Functional Requirements

* **Security & Privacy (`SN-P02`, `G17.2`, `G17.6`, `K-INV-12`):** `Check Tier 0` rejects contracts on `@crypto_leaf` functions and any `Secret<T>` reference via recursive taint (`FixKind::PqcUnsafe`). Every JSONL diagnostic and `sn-diff` counterexample passes `inspect::scrub_secret_text` (`K-INV-12`) and omits raw 64-character hex hashes.
* **Performance, Memory & Token Budgets (`G1`, `G4`, `G5`, `G15`):**
  * `Check Tier 0` stays `O(AST)` with zero SMT calls (`p99 <= 100 ms` on `10k LOC`), verified in `--release` alongside `v_sn_03_ten_thousand_loc_check_runs_without_smt`.
  * Default `emit-c11 --contracts=erase` adds `0 B` SRAM and `0 B` flash on `RP2350` (`<= 256 KiB` static SRAM) and `0 B` `VmRSS` on `512 MiB` `SBC` hosts.
  * `STDLIB_INDEX_YAML` stays within `<= 1,500` tokens (`conformance.rs` guard under `G15`'s `2,000`-token cap) and `LLGUIDANCE_EBNF` masking stays within `p95 <= 50 ms` (`OQ-4`).
* **Rollout & Rollback Safety:** Three opt-in layers support rollback without repository migration:
  1. Contract-free modules emit byte-identical C11 and `abi/*.h` headers (`G3`, `G16`).
  2. `cas-patch` enforces contract locks only under `--lock-contracts`; `emit-c11` defaults to `--contracts=erase`.
  3. `cas-index` deterministically rebuilds `schema_version: 2` leases under `target/sn-cache/leases/`; `cas-patch` fails closed with exit `2` on stale `v1` leases.

---

## Additional Resources

* [design/rfc-blood-matrix.md](./rfc-blood-matrix.md) — Shared `Phase 0` `edit-CAS` (`leases/`), `CompileConfig`, recursive `Secret<T>` taint, and `inspect::scrub_secret_text` spec.
* [dossiers/fire/README.md](../dossiers/fire/README.md) — `Fire v0.0.3.12` peer-language audit motivating this design.
* [principles/soundness.md](../principles/soundness.md) — `SN-P05` zero-SMT `Check Tier 0`, optional async `cvc5`, and `PL-Bench` ([arXiv:2612.24169v1](https://arxiv.org/abs/2612.24169v1)).
* [specs/sn.md](../specs/sn.md) and [specs/memory.md](../specs/memory.md) — Normative `.sn` grammar, exit codes, and 3-Stratum memory model.
* [adr/0005-trinity-authority.md](../adr/0005-trinity-authority.md) — Repo authority split (`shulni` vs. `sharbh` vs. `prangri`) and protected manifest rules.
* [DEFERRED.md](../DEFERRED.md) and [features/freeze.md](../features/freeze.md) — Shrink-only enforcement register and locked `v1.0.0` feature freeze.

## Future Improvements

* **Isolated `crates/sn-verify` (`Verify Lane V1`, Post-`v0.2.0`):** Once `t-v02-sn-stdlib` (`SN-DEF-005`) lands `.sn`-native `sn-base` `ArenaSlice` and `ir.rs` lowers a complete typed SSA CFG, author a dedicated RFC for an excluded pure-Rust interval/difference-bound checker and bounded falsifier with its own `target/sn-verify-cache/` and full multi-input provenance keys.
* **Optional `cvc5` Proof Replay (`Verify Lane V2`, Post-`v0.4.0`):** After `G8` (`Stage 2a == Stage 2b`) closes, add optional out-of-process `SMT-LIB 2.6` (`QF_BV`) checking with deterministic `--rlimit` caps, `10,000`-program C11 differential fuzzing (`0` disagreements), and sync `principles/soundness.md` §2 from `Tier 2` to `Verify Lane V2`.

---

## Detailed Implementation Plan

All changes keep zero external dependencies in `crates/srx-sn` and `crates/sn-xtask`. Protected manifests stay untouched (`.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, `crates/srx-sn/bench/llm/tasks.yaml`, [features/freeze.md](../features/freeze.md), [DEFERRED.md](../DEFERRED.md), and `brand/themes/shulni.toml`). Shared `Phase 0` sidecar layout, `CompileConfig`, recursive taint, and `inspect::scrub_secret_text` coordinate with [design/rfc-blood-matrix.md](./rfc-blood-matrix.md).

### Phase A: `Phase 0` Contract Hygiene and Contract-Locked `edit-CAS` (`crates/srx-sn`)

#### 1. `crates/srx-sn/src/frontend.rs` (Modify)

* **Type / Scope:** Compiler Lexer, AST, Parser, and Formatter (`Phase 0`).
* **Proposed Changes:**
  * Add `pub span: Span` to `Contract` and capture each `requires`/`ensures` keyword span in `parse_fn`.
  * Set `self.allow_struct_lit = false` while parsing contracts in `parse_fn`, then restore `prev_allow`.
  * Reject `if`, `match`, `loop`, blocks, borrows, `?`, and user calls inside `parse_contract_expr` to match `guide.rs`.
  * Add `FixKind::ContractChange` (`"contract_change"`, `auto_fixable: false`, `requires_human_approval: true`).
  * Update all `Contract { ... }` struct literal constructors in `frontend.rs` and unit tests (`fmt_fn_decl` ignores spans).

#### 2. `crates/srx-sn/src/pkg.rs` (Modify)

* **Type / Scope:** Multi-File Package Loader and AST Rewriter (`Phase 0`).
* **Proposed Changes:**
  * Push `"result"` into `local_scopes` in `AstRewriter` only for `ct.is_ensures == true` clauses.
  * Extend `collect_module_refs` and `impl`-method rewriting (`m.contracts`) to cover contracts on `impl` methods alongside free functions.

#### 3. `crates/srx-sn/src/mono.rs` (Modify)

* **Type / Scope:** Generic Monomorphizer (`Phase 0`).
* **Proposed Changes:**
  * Insert `"result": f.ret_ty` into `param_scope` before rewriting `ensures` clauses on generic functions and `impl` methods.

#### 4. `crates/srx-sn/src/ir.rs` (Modify)

* **Type / Scope:** `Check Tier 0` IR Lowering, Purity, `SN-INV-01`, and Hashing (`Phase 0`).
* **Proposed Changes:**
  * Add `pub contracts: Vec<Contract>` and `pub contract_hash: String` to `FnIr`.
  * Run an explicit contract name-resolution pass (no `U64` fallback on unknown identifiers or `result` in `requires`).
  * Bind `result` to `(f.ret_ty, f.ret_is_secret)` in `ensures` only; reject `result` on `IrTy::Unit`, reject parameters named `result` (`CONTRACT_SHADOW_RESULT`), and reject `const result` collisions.
  * Require `IrTy::Bool` (`CONTRACT_NOT_BOOL`) and reject `If`, `Match`, `Loop`, `Borrow`, `?`, `Call` to user/`extern` functions, `F32`/`F64`, and `ct_eq` (`CONTRACT_IMPURE`, `CONTRACT_UNSUPPORTED_EXPR`, `FixKind::Mechanical`).
  * Reject mutation of any parameter referenced in `ensures` (`CONTRACT_MUTATED_PARAM`, `FixKind::Mechanical`).
  * Reject contracts on `@crypto_leaf` functions and reject any `Secret<T>` expression via recursive taint (`FixKind::PqcUnsafe`).
  * Compute span-free canonical `contract_hash` (`sha256_hex("")` when empty; ordered `(is_ensures, resolved_canonical_expr)` otherwise) and fold it into `sig_text` before `sig_hash` (keeping `body_hash` contract-free).

#### 5. `crates/srx-sn/src/guide.rs` (Modify)

* **Type / Scope:** `llguidance` EBNF Grammar and `G15` Stdlib Index (`Phase 0`).
* **Proposed Changes:**
  * Add `contract_expr` in `LLGUIDANCE_EBNF` matching `frontend.rs` 1:1 (forbidding `if_expr`, `match_expr`, `loop_expr`, borrows, `?`, calls, and bare struct literals).
  * Update inline line `37` in `STDLIB_INDEX_YAML` to `requires expr ensures expr (result)` within the `<= 1,500`-token conformance guard (`G15`).

#### 6. `crates/srx-sn/src/inspect.rs` and `crates/srx-sn/src/lib.rs` (Modify)

* **Type / Scope:** Fix-Plan Diagnostics and Library Entry Points (`Phase 0`).
* **Proposed Changes:**
  * Add the `FixKind::ContractChange` arm in `inspect::action_for_fix_kind` (fixing exhaustive match compilation).
  * Expose a shared AST-span `@fn:k` resolver helper in `lib.rs` / `inspect.rs` (fallback `"@file"` on parse or module errors) for `cmd_check` and `cmd_pkg_check`.

#### 7. `crates/srx-sn/src/cas.rs` (Modify)

* **Type / Scope:** `edit-CAS` Lock Validation (`Phase 0`, Zero Stage 2 ABI Change).
* **Proposed Changes:**
  * Keep `PatchOp` as the canonical 5-tuple and leave `crates/srx-sn/wave4/stage2/{cas.sn,abi/cas.h,srx_sn_stage2.c}` unchanged.
  * Inherit `parse_sidecar_yaml` and `target/sn-cache/leases/<epoch>_<path_hash16>.yaml` fail-closed `v1` exit-`2` handling from [design/rfc-blood-matrix.md](./rfc-blood-matrix.md).
  * Add `CasError::ContractLocked(String)` and `validate_locked_candidate` to check spliced candidates in memory before disk writes.
  * Verify single-`FnDecl` splice, unchanged `body_hash`/`sig_hash` on all non-leased sibling items, and matching `contract_hash`, `sig_hash`, and `sha256_hex(&new_fn.inferred_effects.0.to_le_bytes()) == old_lease.inferred_effect_hash` on leased handles.
  * Route `contract_hash` drift to `FixKind::ContractChange`, `sig_hash` drift to `FixKind::SignatureWidening`, and `inferred_effect_hash` drift to `FixKind::CapabilityChange`.

#### 8. `crates/srx-sn/src/c11.rs` (Modify)

* **Type / Scope:** `Backend Tier 1` Strict ISO C11 Emitter (`Phase 0`).
* **Proposed Changes:**
  * Add `ContractMode { Erase, Trap }` (default `Erase`) via `emit_c11_with_options`, keeping 2-arg `emit_c11` intact for `fuzz/fuzz_targets/c11_emit.rs` and tests.
  * In `ContractMode::Trap`, reject `TargetProfile::McuStaticVault` (`--profile rp2350`) and `@crypto_leaf` contracts at compile time.
  * Emit `requires` guards at entry and `ensures` guards along unified `sn_ret` epilogues (covering early `Stmt::Return`, `Expr::Try` `?`, and `Yield` state machines; skip return binding on `IrTy::Unit`).
  * Record `.map.yaml` `SourceMapEntry` lines for each `Contract.span.line` and update `lookup_trap_by_c_line` to return the narrowest containing range without altering `lookup_trap_by_c_symbol`.

#### 9. `crates/srx-sn/src/main.rs` (Modify)

* **Type / Scope:** `srx-sn` CLI Entry Point (`Phase 0`).
* **Proposed Changes:**
  * Replace fabricated `@fn:{i}` handles in both `cmd_check --json` and `cmd_pkg_check --json` with the AST-span `@fn:k` helper.
  * Add `--lock-contracts`, `--emit-candidate <path>`, and `--json` flags to `cmd_cas_patch`, handling `CasError::ContractLocked` with exit code `2` and `inspect::scrub_secret_text`.
  * Add `--profile <host|rp2350>` and `--contracts <erase|trap>` (also accepting `--contracts=...`, default `erase`) to `cmd_emit_c11` and `cmd_pkg_emit_c11`.

#### 10. `crates/srx-sn/tests/conformance.rs` and `specs/sn.md` (Modify)

* **Type / Scope:** Conformance Tests and Normative Spec (`Phase 0`).
* **Proposed Changes:**
  * Add `conformance.rs` tests for:
    * Uppercase identifier before `{` (`requires x <= MAX_VAL { ... }`).
    * `ensures result >= x`, `pkg.rs` `const result` non-collision, `CONTRACT_SHADOW_RESULT`, `result` on `Unit`, `result` in `requires`, and unbound identifiers.
    * Generic functions and `impl` methods carrying `ensures result ...`.
    * `CONTRACT_NOT_BOOL`, `CONTRACT_IMPURE`, `CONTRACT_MUTATED_PARAM`, and recursive `Secret<T>` / `@crypto_leaf` / `ct_eq` rejections.
    * Assigned `@fn:k` handles in `check --json` and `pkg-check --json`.
    * `cas-patch --lock-contracts` happy path, contract weakening, clause add/remove, sibling-item tampering, `inferred_effect_hash` drift, and `--emit-candidate`.
    * `emit-c11 --contracts=erase` byte-identical output and `--contracts=trap` on early `return`, `?`, `Unit`, `Yield`, `--profile rp2350` rejection, and `map-trap --line` contract-line resolution.
    * Contract-populated `10k LOC` `Check Tier 0` latency test alongside `v_sn_03_ten_thousand_loc_check_runs_without_smt`.
  * Update [specs/sn.md](../specs/sn.md) with `result` binder rules, pure `contract_expr` syntax, `FixKind::ContractChange`, exit code `2` semantics, `--lock-contracts`, `--contracts=erase|trap`, `Check Tier 0` scope (backticking every `` `ensures` ``), and align `specs/sn.md:174` `file_blake3` to `file_hash`.

* **Phase A Checkpoint:** `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace --release && cargo xtask hook pre-commit` must pass with exit code `0`.

---

### Phase B: Stateless Host Differential Equivalence (`crates/sn-xtask`)

#### 11. `crates/sn-xtask/src/sn_diff.rs` and `crates/sn-xtask/src/main.rs` (Create / Modify)

* **Type / Scope:** Excluded Pure-`std` Host Diff Subcommand (`Near-Term`, `CV-Q2`).
* **Proposed Changes:**
  * Register `sn-diff` in `crates/sn-xtask/src/main.rs` (`cargo xtask sn-diff --baseline <old.sn> --candidate <new.sn> --fn @fn:k [--seed <u64>] [--samples <n>] --json`).
  * Implement `sn_diff.rs` in pure Rust `std` (`#![forbid(unsafe_code)]`, zero external crates, zero cache files).
  * Invoke `srx-sn emit-c11 --contracts=trap` into an ephemeral temp dir, isolate `v0`/`v1` symbols via C preprocessor rename (`-D<fn>=v0_<fn>`) or separate translation units, filter `requires` before calling `v0`/`v1`, compare outputs field-by-field, and compile with the host C11 compiler (`SRX_SN_CC`, GCC/Clang UBSan+ASan, or MSVC).
  * Guard execution with a pure-`std` wall-clock timeout and emit `K-INV-12`-scrubbed, hash-free JSONL (`equiv_sampled | refuted | inconclusive | unsupported`).

#### 12. `crates/sn-xtask/tests/sn_diff.rs` (Create)

* **Type / Scope:** Host Differential Runner Integration Tests (`Near-Term`).
* **Proposed Changes:**
  * Verify `equiv_sampled` on equivalent scalar/fixed-array/struct optimizations.
  * Verify `refuted` with 1-line `K-INV-12`-scrubbed, hash-free counterexample on `return 0` spec gaming and `ensures` traps.
  * Verify out-of-domain boundary vectors skip cleanly under non-trivial `requires` and narrow preconditions below `100` valid samples return `inconclusive`.
  * Verify private, effectful (`! {Io}`), or `Secret<T>` functions return `unsupported`.

* **Phase B Checkpoint:** `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml -- --check && cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings && cargo test --manifest-path crates/sn-xtask/Cargo.toml` must pass with exit code `0`.

---

### Verification Plan

* **Compilation and Formatting (Workspace and Excluded `sn-xtask`):**
  * `cargo fmt --all -- --check`
  * `cargo fmt --manifest-path crates/sn-xtask/Cargo.toml -- --check`
  * `cargo clippy --workspace --all-targets -- -D warnings`
  * `cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings`
* **Unit, Conformance, and Latency Tests (`G1`, `G15`):**
  * `cargo test --workspace -- --skip ten_thousand_loc`
  * `cargo test --workspace --release -- --skip ten_thousand_loc`
  * `cargo test --manifest-path crates/sn-xtask/Cargo.toml`
  * The [advisory timing workflow](../.github/workflows/timing.yml) checks the unchanged `100 ms` release limit without failing CI.
  * Use a quiet machine for the `G1` receipt.
* **C11 Sanitizer and Byte-Identity Verification (`G3`, `G9`, `G16`):**
  * Compile `--contracts=trap` test outputs with the host C11 compiler (`-std=c11 -pedantic-errors -Werror -fsanitize=undefined,address` on GCC/Clang, or MSVC equivalent).
  * Confirm contract-free `.sn` probes produce byte-identical `emit-c11` output and `abi/*.h` headers.
* **Repository Governance and Documentation Checks:**
  * `cargo xtask docs check --strict`
  * `cargo xtask plan check`
  * `cargo xtask agents check`
  * `cargo xtask gates check` (confirms `.srx/gates.yaml` `18 + 7`, `.srx/c11-toolchains.yaml` `6`, and `crates/srx-sn/bench/llm/tasks.yaml` `30` remain unchanged)
  * `cargo xtask site check`
  * `cargo xtask hook pre-commit`
