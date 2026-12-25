# Shulni Pre-v0.3.0 Zero-Churn Hardening: Capability Ceilings, Two-Phase Reactor Escalation, and Verifier Soundness

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Implemented
* **Date:** `2026-12-25`
* **Standard:** ASD-STE100 Issue 9
* **References:** [features/freeze.md](../features/freeze.md) | [DEFERRED.md](../DEFERRED.md) | [design/roadmap.md](./roadmap.md) | [specs/memory.md](../specs/memory.md) | [specs/sn.md](../specs/sn.md) | [.srx/gates.yaml](../.srx/gates.yaml) | [principles/secrecy.md](../principles/secrecy.md)

---

## Overview

This design specifies a pre-`v0.3.0` hardening batch for **Shulni (`.sn`)**, the systems and UI language of the Sharbh Trinity (`Sharbh` host platform, `Shulni` compiler, and `Prangri` UI runtime). The batch closes active supply-chain, concurrency-safety, and verifier-soundness defects across three existing subsystems:

1. Package merging and manifest verification (`srx-sn` and `sn-reg`).
2. The per-core tickless `G12` I/O reactor (`crates/sn-sys`, where `G12` enforces zero periodic idle timers and bounded cancel-drain quarantine).
3. The excluded pure-Rust formal verifier (`crates/sn-verify`, excluded from default workspace members and the compiler TCB).

Every change preserves Shulni's frozen boundaries (`G9` zero trap elision, `SN-AF-002` zero implicit RC/CoW, `SN-AF-009` zero Backend Tier 1 ISO C11 crypto, `SN-AF-012` zero solvers in `srx-sn`) and zero `stdlib/` churn.

## The Problem

A comparative audit of Shulni against [CleverLang](https://cleverlang.org/) (`v0.4`) surfaced three active defect classes inside existing Shulni crates:

1. **Unchecked dependency authority and `extern fn` takeover (`srx-sn`, `sn-reg`):**
   * `sn.toml` parses only `name`, `version`, `entry`, and `path`. No manifest ceiling restricts dependency `! { ... }` effects or `extern fn` declarations.
   * Package merging deduplicates `extern fn` declarations by checking only attributes (`attrs`) and ignores parameter types, return types, and effect rows. Because dependencies merge before importers, a transitive dependency can pre-declare a host `extern fn` with `! {}`, stripping the root package's `! {Io}` effect and bypassing `EFF_LEAK` (effect-leak checking).
   * Unmangled global `extern fn` names allow a dependency to call another package's `extern fn` without declaring it.
   * Dependency path resolution lacks canonical containment checks, and `sn-reg` skips `schema_version:` validation when parsing `index.yaml`.
2. **Premature slab reclamation and `t = 0` deadlock in `CoreReactor` (`crates/sn-sys`):**
   * `CoreReactor::sweep_stuck_drains` frees expired slab slots immediately before callers close `fd_id` or stop kernel/DMA writes. When `escalated_fds_out` truncates, `sweep_stuck_drains` still frees overflowed slots and drops their `fd_id` values.
   * `CoreReactor` overloads `cancel_deadline_ns == 0` as "not draining". Calling `cancel_io(lease, 0, 0)` at virtual clock `t = 0` disables escalation permanently.
   * No seeded adversarial simulation test checks truncated escalation buffers, `t = 0` deadlines, or late completions against an independent shadow ownership model.
3. **Unshrunk counterexamples, silent vacuity, and missing trust reporting (`crates/sn-verify`):**
   * The bounded concrete falsifier returns raw unshrunk PRNG counterexamples truncated at `160` bytes (without UTF-8 boundary guards).
   * The abstract interpreter reports `Proved` vacuously when contradictory plain `requires` clauses make a function body unreachable, and exports unproved postconditions into interprocedural summaries.
   * Secret-opacity checks (`SN-INV-01`, which keeps `Secret<T>` handles opaque outside external `-fno-lto` archives) miss `PqcKem`/`PqcSign`/`Entropy` effects, nested `SecretHandle` types, and secret callees across all verifier lanes.
   * `VerifySummary` omits trust-boundary counts (`@trusted_extern`, `@crypto_leaf`, and unverified plain `requires` assumptions).

The proposed design fixes all three defect classes in place with zero grammar changes, zero Backend Tier 1 ISO C11 codegen changes, and zero `stdlib/` lockfile churn.

## Goals

* **Close `extern fn` takeover and path-escape defects:** Reject cross-module `extern fn` conflicts across parameter types, return types, normalized `EffectSet`, and attributes (`EXTERN_CONFLICT`). Block bare cross-package calls to undeclared `extern fn` symbols. Enforce canonical workspace and depot path containment during dependency loading.
* **Enforce opt-in package capability ceilings (`allowed_effects` and `allow_extern`):** Parse optional `allowed_effects` (using Shulni's 8 Wave-0 effect names from `SN-FF-005`) and `allow_extern` in `sn.toml`. Default omitted keys to unrestricted for backward compatibility. Enforce fail-closed ceilings when declared or when the caller passes `--strict-caps`. Validate `schema_version == 1` in `sn-reg`.
* **Eliminate premature `CoreReactor` reclamation and `t = 0` deadlock:** Replace immediate slot freeing in `sweep_stuck_drains` with a 4-state drain lifecycle (`Idle`, `Draining`, `EscalatedPending`, `EscalatedReported`) and `complete_escalated_fd(fd_id: u32) -> usize`. Deduplicate emitted `fd_id` values and replay truncated FDs on later sweeps. Verify simulated slot-reuse safety with a seeded shadow-buffer test in `crates/sn-sys/tests/reactor_sim.rs`.
* **Harden excluded `crates/sn-verify`:** Add bounded deterministic counterexample shrinking (`SHRINK_ATTEMPT_BUDGET = 128`) on the fixed PRNG seed with UTF-8 safe truncation. Centralize `SN-INV-01` secret exclusion in one shared predicate across all lanes. Reject vacuous contradictory `requires` (`SN_VERIFY_VACUOUS_REQUIRES`), exclude them from summaries and `V2` refinement, bump cache versions (`sn-verify-v1.15`, `sn-verify-v2.12`) with persisted `vacuous` state, and add module-level trust-boundary counts to `VerifySummary`.
* **Preserve strict zero-churn limits:** Add `0` tokens to the `G15` `stdlib-index` (`<= 2,000`-token budget for local `7B`–`14B` models), `0` new external Cargo dependencies, `0` Backend Tier 1 ISO C11 codegen changes, `0` `v1` wire-schema changes (`sn.lock`, `SN-BUNDLE-V1`, `index.yaml`, `sn.depot.yaml`), `0` `stdlib/` file edits, `0` new `DEFERRED.md` entries, and `0` changes to protected file counts (`.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, `tasks.yaml`).

## Non-Goals

* Changing `.sn` grammar (`@law`, `+%`/`-%`/`*%`, `par`, `select()`, or `declassify()`) or constrained-decoding grammars (`LLGUIDANCE_EBNF`, `LLAMA_GBNF`).
* Changing integer expression arithmetic or shift semantics in `falsify.rs`, `c11.rs`, `wasm.rs`, or `smt2.rs` (both backends promote `+`/`-`/`*` to 64-bit and use unsigned 64-bit logical shifts).
* Adding `cvc5` SMT array (`QF_ABV`) model reconstruction in `smt2.rs`/`cvc5.rs`/`falsify.rs` (staged for `v0.3.0`).
* Adding user-selectable `--seed <u64>` CLI, JSONL, SARIF, or `sn-xtask` plumbing (`falsify.rs` is already deterministic under its fixed seed).
* Modifying `stdlib/sn-sys/src/reactor.sn` or any `stdlib/*/sn.toml` and `stdlib/*/sn.lock` files (deferred to `v0.3.0` atomic `stdlib/` migration).
* Bumping `sn.lock`, `SN-BUNDLE-V1`, `index.yaml`, or `sn.depot.yaml` to `v2` before unifying duplicated encoders (`v0.3.0`).
* Creating a standalone `crates/sn-sim` crate before closing `SN-DEF-007` (physical hardware and `G2` `7B`–`14B` LLM benchmark runs).
* Adding polyglot FFI emitters to `crates/sn-bridge` (`v1.0.0+` `WASI 0.3` WIT), adding a 16th CleverLang dossier, or relaxing `G9`, `SN-AF-002`, `SN-AF-009`, or `SN-AF-012`.

## Open Questions

None open. Earlier questions resolved during design review:

1. **Diamond-dependency ceiling precedence:** Section 1.2 separates `[package]` self-ceilings from importer `[dependencies.<dep>]` ceilings so pure dependencies never poison shared libraries imported by trusted siblings.
2. **`stdlib/sn-sys/src/reactor.sn` parity:** Deferred to `v0.3.0` so zero `stdlib/` lockfiles (`stdlib/sn-sys/sn.lock`, `stdlib/sharbh-core/sn.lock`) change in this batch.

## Critical User Journeys (CUJs)

### CUJ 1: Blocking Unauthorized Effects and `extern fn` Takeover in a Dependency

* **Given:** A root Shulni package declares a dependency `parser` in `sn.toml` with `allowed_effects = []` and `allow_extern = false`. The `parser` dependency calls an `! {Io}` function, declares an `extern fn`, or calls an unimported host `extern fn`.
* **When:** A developer or local `7B`–`14B` agent runs `srx-sn pkg-check sn.toml` or `sn-reg verify-depot --dir <dir> --strict-caps`.
* **Then:** Checking fails closed inside `Check Tier 0` (Shulni's `p99 <= 100 ms` static check pass) with exit code `1`. Structured JSONL diagnostics (`EFF_CEILING_EXCEEDED`, `EXTERN_FORBIDDEN`, or `EXTERN_CONFLICT`) report the offending module, `@fn:k` function lease handle (or `@file` for externs), forbidden effect or symbol, enforcing `sn.toml` path, and `FixKind::CapabilityChange` (`requires_human_approval: true`). Existing manifests omitting `allowed_effects` compile unchanged unless the caller passes `--strict-caps`.

### CUJ 2: Preventing Premature Buffer Reuse and `t = 0` Escalation Stalls in `CoreReactor`

* **Given:** A caller cancels an in-flight I/O lease with `cancel_io` (including at virtual clock `t = 0` with `drain_timeout_ns = 0`). A simulated kernel holds a shadow slot reference while `escalated_fds_out` has fewer entries than expired leases.
* **When:** The seeded shadow-buffer test in `crates/sn-sys/tests/reactor_sim.rs` runs `sweep_stuck_drains`, injects late `complete_io` calls, closes reported FDs, and calls `complete_escalated_fd(fd_id)`.
* **Then:** `sweep_stuck_drains` moves expired leases to `EscalatedPending`, writes deduplicated `fd_id` values up to buffer capacity, marks written entries `EscalatedReported`, and frees zero slab slots. Subsequent sweeps emit remaining pending FDs. `submit_io` never reuses a slot before `complete_escalated_fd(fd_id)` runs after FD close, keeping `shadow_post_free_writes == 0`.

### CUJ 3: Minimal Counterexample Shrinking, Vacuity Detection, and Trust Auditing in `sn-verify`

* **Given:** A developer edits a pure `.sn` package containing a failing contract, a contradictory plain `requires` clause, `@trusted_extern` bindings, or `@crypto_leaf` functions.
* **When:** The developer runs `cargo xtask verify pkg-check sn.toml --json --summary`.
* **Then:** `sn-verify` shrinks any refuted counterexample within `128` bounded attempts to minimal `K-INV-12`-scrubbed values (where `K-INV-12` forbids secrets, host paths, and 64-char hashes in logs). It reports vacuous `requires` as `Unknown` with `SN_VERIFY_VACUOUS_REQUIRES` (persisted across cache hits and never upgraded by `V2`), excludes all `SN-INV-01` secret functions uniformly as `Unsupported`, and prints module-level trust counts in `--summary`.

## Technical Plan (Architecture)

All changes remain inside existing workspace and excluded crates with zero new grammar rules and zero `v1` wire-schema changes.

```mermaid
flowchart LR
    subgraph W1["Workstream 1: Supply Chain (srx-sn, sn-reg)"]
        REG["sn-reg store.rs (index schema_version == 1)"] --> TOML["sn.toml (opt-in allowed_effects, allow_extern)"]
        TOML --> PKG["pkg.rs (safe containment, pre-dedup extern checks)"]
        PKG --> IR["ir.rs (lower + transitive inferred_effects)"]
        IR --> CEIL["pkg.rs (post-IR ceiling check)"]
    end

    subgraph W2["Workstream 2: Tickless G12 Reactor (crates/sn-sys)"]
        SUB["submit_io -> Live"] --> CAN["cancel_io -> Draining (explicit state)"]
        CAN --> SWP["sweep_stuck_drains -> EscalatedPending / EscalatedReported"]
        SWP --> FIN["complete_escalated_fd(fd_id) -> Free (after FD close)"]
        SIM["tests/reactor_sim.rs (shadow-buffer harness)"] -.-> SWP
    end

    subgraph W3["Workstream 3: Excluded Verifier (crates/sn-verify)"]
        AN["analyzer.rs (shared SN-INV-01 + vacuity check)"] --> FA["falsify.rs (bounded shrink <= 128, UTF-8 safe cex)"]
        FA --> V2["cvc5.rs (skip vacuous V1)"]
        V2 --> CA["cache.rs (v1.11 / v2.8 + vacuous)"]
        CA --> RP["report.rs (SN_VERIFY_VACUOUS_REQUIRES + trust summary)"]
    end
```

### Workstream 1: `extern fn` Security and Opt-In Capability Ceilings (`srx-sn`, `sn-reg`)

#### 1.1 Pre-Deduplication `extern fn` Enforcement and Safe Path Containment
* Keep `ExternDecl` and `ExternIr` structs unchanged. Track `(origin_module, ExternDecl)` locally inside package merging (`pkg.rs`).
* Check `allow_extern` and `allowed_effects` against every module's `ExternDecl` **before** deduplicating into `seen_externs`. That prevents an earlier trusted dependency (`allow_extern = true`) from masking a later untrusted dependency (`allow_extern = false`).
* On duplicate `extern fn` names across modules, compare rewritten parameter types, rewritten return type, normalized `EffectSet` bitmasks, and attributes. Reject any mismatch with `EXTERN_CONFLICT` (`FixKind::CapabilityChange`, `requires_human_approval: true`) naming both declaring modules and the mismatched field.
* Reject bare calls in any module to an `extern fn` not declared in (or explicitly imported by) that module.
* Keep `parse_manifest` focused on syntax hygiene: reject empty paths, absolute paths, backslashes, drive prefixes, control characters, and duplicate TOML keys (reusing one shared path-hygiene helper with `depot.rs`). Enforce canonical path containment during dependency loading (`load_dep_package`): require materialized packages in depot mode to stay inside `depot_dir`, and require local workspace dependencies (including sibling paths like `../sn-base` inside `stdlib/`) to stay inside `CompileConfig::workspace_root` (or the common ancestor of the root manifest's direct dependencies when `workspace_root` is unset), blocking symlink escapes.

#### 1.2 Segmented Capability Ceilings and Root-Anchored `verify_depot`
* Extend `PackageManifest` and `DepSpec` with optional `allowed_effects: Option<EffectSet>` (parsed via `frontend::Effect::parse` over the 8 Wave-0 effects in `SN-FF-005`) and `allow_extern: Option<bool>`. Support single-line arrays (`[]`, optional trailing comma) and arbitrary key order inside inline dependency tables (`path` required), while keeping bare string dependencies (`dep = "../dep"`) valid.
* **Additive default and `--strict-caps`:** Add `pub strict_caps: bool` (default `false`) to `CompileConfig`. Omitted keys default to unrestricted (`None`). When `strict_caps == true`, omitted `[dependencies.<dep>]` ceilings default to `allowed_effects = []` and `allow_extern = false`; an omitted root `[package]` manifest stays unrestricted.
* **Segmented ceiling semantics (diamond-safe):** Walk all `(importer, dep, DepSpec)` edges across the full loaded package graph (never skipping a second incoming edge in a diamond):
  1. Enforce `[package].allowed_effects` and `[package].allow_extern` against every function and `extern fn` owned by that package.
  2. Enforce `[dependencies.<dep>].allowed_effects` against every function owned by `dep` using `declared_effects | inferred_effects` (which `ir.rs` already computes transitively across callees). If untrusted `parser` calls `common::read_file ! {Io}`, `parser` fails `EFF_CEILING_EXCEEDED` without poisoning `common` for trusted siblings.
  3. Enforce `[dependencies.<dep>].allow_extern = false` against every `ExternDecl` declared in `dep` and every `ExternIr` reachable from `dep`'s call graph.
* Target cost in `Check Tier 0`: estimated `< 0.1 ms` (`O(functions + externs)` bitmask checks). Set `Diagnostic.file` to the offending `.sn` module path (naming the enforcing `sn.toml` in `Diagnostic.message`) and `Diagnostic.fn_name` to the offending function name so `sn-lsp` and `@fn:k` handles resolve cleanly.
* **Frozen `v1` wire schemas and `sn-reg` validation:** Keep `sn.lock`, `SN-BUNDLE-V1`, `index.yaml`, and `sn.depot.yaml` at `v1`. In `sn-reg/src/store.rs`, require a single top-level `schema_version: 1` line and reject non-boolean `mcu_ready`/`yanked` values. In `sn-reg/src/resolver.rs`, keep `verify_depot(depot_dir: &Path)` unchanged for backward compatibility and add `verify_depot_with_strict_caps(depot_dir: &Path, strict_caps: bool)` that runs per-package SHA-256 checks followed by one root-anchored `pkg::check_package_with_config` pass on `depot.root_name` with `depot_dir: Some(depot_dir)` and `strict_caps`.

### Workstream 2: Two-Phase `CoreReactor` Escalation (`crates/sn-sys`)

#### 2.1 Four-State Drain Lifecycle and `complete_escalated_fd`
* Replace `cancel_deadline_ns == 0` with a single private 4-state `SlotDrainState` enum (`Idle`, `Draining`, `EscalatedPending`, `EscalatedReported`), making invalid flag combinations unrepresentable.
* `cancel_io(lease, now_ns, drain_timeout_ns)` checks `pool.state_of(lease)` first (returning `LeaseError::NotLive` on duplicate cancel of an already-`Draining`/`Escalated` slot rather than misleading `SlabExhausted`), transitions to `SlotDrainState::Draining`, and stores `cancel_deadline_ns = now_ns.saturating_add(drain_timeout_ns)`. This works identically at `now_ns = 0` and `drain_timeout_ns = 0`.
* `sweep_stuck_drains(&mut self, now_ns: u64, escalated_fds_out: &mut [u32]) -> usize`:
  1. Transitions every `Draining` slot with `now_ns >= cancel_deadline_ns` to `EscalatedPending` and increments `stuck_fd_escalations` once per slot, without freeing any `SlabPool` slot.
  2. Writes unique `fd_id` values from `EscalatedPending` slots into `escalated_fds_out` up to slice capacity (deduplicating when multiple escalated slots share one `fd_id` to prevent OS double-close). Marks all `EscalatedPending` slots matching a written `fd_id` as `EscalatedReported`.
  3. Returns the exact count `written <= escalated_fds_out.len()` written to the slice (returning `0` on `&mut []` while still transitioning expired slots to `EscalatedPending`).
* Add `pub fn complete_escalated_fd(&mut self, fd_id: u32) -> usize` (reclaiming all `EscalatedPending` and `EscalatedReported` slots bound to `fd_id` after the caller closes the FD, calling `pool.complete_drain(lease)` and resetting metadata) plus `pub const fn escalated_count(&self) -> usize` and `pub fn has_unreported_escalations(&self) -> bool`.
* `complete_io(lease)` checks `pool.state_of(lease)?` first (preserving `StaleGeneration` errors), then rejects any `EscalatedPending`/`EscalatedReported` slot with `Err(ReactorError::Lease(LeaseError::NotLive))` until FD teardown completes via `complete_escalated_fd`.
* `CoreReactor::post_free_writes()` remains `0` on valid reactor API calls (removed from the active defect list; simulated buffer-reuse safety is verified independently by `shadow_post_free_writes == 0` in `reactor_sim.rs`).

#### 2.2 Seeded Shadow-Buffer Simulation Test (`crates/sn-sys/tests/reactor_sim.rs`)
* Drive `CoreReactor<16>` with a deterministic xorshift64 PRNG and an independent `SlotOwner[16]` shadow map (`Free`, `OwnedByKernel(fd_id)`, `ClosingFd(fd_id)`).
* Run `1,000` seeded traces by default during `cargo test --workspace` (configurable to `10,000+` via `SN_SIM_TRACES`), plus dedicated edge tests for `(now_ns = 0, drain_timeout_ns = 0)`, `now_ns = u64::MAX`, shared `fd_id` across multiple leases, `&mut []` sweeps, and `escalated_fds_out.len() == 1` with `8` expired slots.
* Assert after every step: `shadow_post_free_writes == 0`, each unique escalated `fd_id` is emitted at most once per teardown cycle, `live_count + draining_count <= 16`, and `draining_count <= draining_cap`. Panic with the failing seed and compact trace on mismatch.

### Workstream 3: Excluded Verifier Hardening (`crates/sn-verify`)

#### 3.1 Shared `SN-INV-01` Exclusion and Bounded Deterministic Shrinking
* Keep existing 64-bit arithmetic and unsigned logical shift semantics in `falsify.rs` untouched (matching `c11.rs`, `wasm.rs`, and `smt2.rs`).
* Expand `analyzer::is_opaque_secret_fn(module: &ModuleIr, func: &FnIr) -> bool` as the single shared `SN-INV-01` gate covering `@crypto_leaf`, `PqcKem`/`PqcSign`/`Entropy` effects, recursive `IrTy::SecretHandle` inspection (across `Option`, `Result`, references, arrays, structs), body local types, and direct/transitive secret callees. Invoke this single helper across `analyzer.rs`, `smt2.rs`, `cvc5.rs`, and `falsify.rs`.
* Add deterministic bounded shrinking (`SHRINK_ATTEMPT_BUDGET = 128`) in `falsify.rs` on the fixed `PRNG_SEED = 0x5EED_CAFE_0001` whenever `try_falsify` or `replay_smt_model` hits a refutation:
  1. First run a `0`-attempt pass across all parameters and fixed-array elements/struct fields so large arrays (`[U64; 64]`) do not starve later parameters.
  2. Then binary-search remaining integer parameters toward `0` using overflow-safe `lo + (hi - lo) / 2`, clamping every candidate to `Interval::from_ir_ty(param_ty)` (never trying `-1` on unsigned types).
  3. Accept a candidate only when `run_one_input` reproduces the exact `(hit.kind, hit.line, hit.col)` within existing `STEP_BUDGET` and `VALUE_BUDGET`. Never print intermediate shrink inputs; scrub the final counterexample with `scrub_secret_text` and truncate at a valid UTF-8 `floor_char_boundary`.

#### 3.2 Vacuity Detection, Cache Isolation, and Module-Level Trust Summary
* Guard both `build_summaries_pass` (skipping summary export when `init_env.unreachable == true`) and `analyze_function_with_summaries` (short-circuiting to `VerifyVerdict::Unknown`, `vacuous = true`, `proved = 0`, `unknown = 1`, and one `ObligationKind::VacuousRequires` obligation at the conflicting `requires` span).
* Guard `cvc5::refine_function_with_v2` to return early on `v1.vacuous == true` (preventing `cvc5` from proving contradictory `requires` as `unsat`), and preserve `vacuous == true` as `Unknown` when `cvc5` is absent (never overwriting to `Unavailable`).
* Bump `VERIFIER_VERSION` to `"sn-verify-v1.15"` and `VERIFIER_VERSION_V2` to `"sn-verify-v2.12"`. Persist `vacuous=<bool>` inside `CachedVerdict` so cached runs retain exact `vacuous_fns` counts.
* Register SARIF rule `SN_VERIFY_VACUOUS_REQUIRES` (matching `SN_VERIFY_UNAVAILABLE`) and emit `"vacuous":<bool>` identically in `V1` and `V2` JSONL lines.
* Store static module-level trust counts directly on `ModuleVerifyReport` (computed from `ModuleIr` outside the per-function cache):
  * `trusted_extern_fns`: count of `module.externs` with `@trusted_extern`.
  * `crypto_leaf_fns`: count of `module.functions` matching `is_opaque_secret_fn`.
  * `assumed_requires_fns`: count of `module.functions` carrying at least one unverified plain `requires` clause (`fallback.is_none()`), distinct from runtime-checked `requires ... else` guards.
  * `vacuous_fns`: count of `FnVerifyReport` entries with `vacuous == true`.

## Risks and Limits

| Risk / Limit | Impact | Mitigation |
| :--- | :--- | :--- |
| **Permissive default for omitted `allowed_effects` until `v0.4.0`** | Dependencies without explicit ceilings remain unrestricted unless `--strict-caps` is enabled. | Enable `--strict-caps` in security-sensitive CI and `sn-reg verify-depot`; migrate `stdlib/` in `v0.3.0` and flip default to fail-closed in `v0.4.0`. |
| **Caller forgets `complete_escalated_fd(fd_id)` after FD close** | Escalated slots remain pinned against `draining_cap`, eventually triggering `SlabExhausted` backpressure. | Expose `escalated_count()` and `has_unreported_escalations()` for monitoring and assert zero leaked slots in `reactor_sim.rs`. |
| **Shared `fd_id` with mixed `Live` and `Escalated` slots** | Closing the OS FD aborts sibling `Live` operations on that descriptor. | Document single-owner teardown discipline; `complete_escalated_fd` reclaims only `Escalated*` slots and leaves `Live` slots untouched until canceled or completed. |
| **Best-effort `RelEnv` vacuity detection** | Interval and difference-bound domains do not detect arbitrary nonlinear `requires` contradictions. | Document vacuity detection as sound-when-flagged, not complete for arbitrary SMT formulas. |
| **Shrinker attempt cap (`SHRINK_ATTEMPT_BUDGET = 128`)** | Large nested structs or arrays may stop before reaching a globally minimal input. | Run a `0`-first pass across all parameters and elements before spending remaining budget on round-robin binary search. |
| **Single-line TOML array parser limit** | Multi-line `allowed_effects = [\n ... \n]` formatting fails to parse in `sn.toml`. | Document single-line array syntax in manifest errors; full TOML multi-line support can land in `v0.3.0`. |

## Non-Functional Requirements

* **Security and Privacy:** Pre-deduplication `extern fn` checks and bare-call rejection close transitive FFI smuggling. Shared `is_opaque_secret_fn` blocks concrete evaluation, SMT export, and log emission on all secret-touching functions (`SN-INV-01`, `K-INV-12`).
* **Performance and Latency:** Capability ceiling validation targets `< 0.1 ms` in `Check Tier 0` (`O(functions + externs)` bitmask ops). `SHRINK_ATTEMPT_BUDGET = 128` caps shrinking to at most `0.5x` of the existing `256`-sample PRNG scan on refuted functions only (`0 ms` on proved functions).
* **Rollout and Rollback:** Omitted `allowed_effects`/`allow_extern` keys default to unrestricted, preserving clean rollback on existing `stdlib/` manifests. Cache version increments (`v1.11`/`v2.8`) trigger a single clean cache miss without corrupting older cache files. `CoreReactor` keeps `#![no_std]` zero-alloc compatibility.

## Alternatives Considered

### Alternative A: Name the Manifest Key `caps = [...]` Instead of `allowed_effects = [...]`
* **Pros:** Matches CleverLang's `clever.toml` terminology directly.
* **Cons:** Creates a second name for Shulni's existing `! { ... }` effect vocabulary (`SN-FF-005` in `features/freeze.md` and `specs/sn.md`), increasing confusion for developers and local `7B`–`14B` models.
* **Reason for Rejection:** Reusing `allowed_effects` matches the 8 existing Wave-0 effect names and adds zero new vocabulary or `G15` tokens.

### Alternative B: Bump `sn.lock`, `SN-BUNDLE-V1`, `index.yaml`, and `sn.depot.yaml` to `v2` Now
* **Pros:** Embeds pre-computed effect bitsets inside bundle and depot headers.
* **Cons:** `crates/sn-reg` and `crates/srx-sn` currently duplicate `SN-BUNDLE-V1` serialization and `sn.depot.yaml` parsing with fail-closed unknown-key checks. Changing wire headers before deduplicating encoders causes `DEPOT_TAMPER` SHA-256 mismatches and breaks rollback.
* **Reason for Rejection:** The bundler already hashes raw `sn.toml` into `manifest_sha256` and packs it verbatim in `SN-BUNDLE-V1`. Freeze `v1` schemas now; unify encoders and add dual-read (`v1 | v2`) in `v0.3.0`.

### Alternative C: Immediate Fail-Closed or Lockfile-Ratcheting Defaults for Omitted `allowed_effects`
* **Pros:** Blocks unauthorized effects even when manifests omit `allowed_effects`.
* **Cons:** Breaks existing `stdlib/`, `Prangri`, and `Sharbh` manifests and mutates `manifest_sha256` in `sn.lock`, blocking rollback.
* **Reason for Rejection:** Opt-in defaults plus `--strict-caps` protect new and audited builds without breaking existing workspace packages. Migrate `stdlib/` in `v0.3.0` and flip to fail-closed in `v0.4.0`.

### Alternative D: Require `complete_escalated_drain(lease: BufLease)` Instead of `complete_escalated_fd(fd_id: u32)`
* **Pros:** Reclaims a single lease in `O(1)` by slot index.
* **Cons:** `sweep_stuck_drains` emits `fd_id: u32`, not `BufLease`. Callers in `#![no_std]` cannot map `fd_id` back to `BufLease` without maintaining a duplicate reverse lookup table, risking permanent `draining_cap` leaks.
* **Reason for Rejection:** `complete_escalated_fd(fd_id: u32) -> usize` consumes the exact key returned by `sweep_stuck_drains` and matches OS FD teardown with zero external tables.

### Alternative E: Create a Standalone `crates/sn-sim` Crate Now
* **Pros:** Provides a dedicated CLI binary matching `clever sim`.
* **Cons:** Adds workspace crate overhead before `SN-DEF-007` (`G2` and physical hardware runs) closes, even though `CoreReactor<SLOTS>` is already a pure `#![no_std]` state machine with explicit `now_ns: u64`.
* **Reason for Rejection:** `crates/sn-sys/tests/reactor_sim.rs` tests `CoreReactor` invariants immediately with zero new crate overhead. Revisit a host-only `crates/sn-sim` crate in `v0.3.0`–`v0.4.0`.

### Alternative F: Adopt Magic `sn_law_*` Functions or Immediate `@law` Syntax
* **Pros:** Expresses cross-function round-trip properties in a dedicated form.
* **Cons:** Magic prefixes silently skip typos, and new `@law` syntax touches `frontend.rs`, `LLGUIDANCE_EBNF`, and `wave4/selfhost/` before `G2` closes while `falsify.rs` still aborts on `Expr::Call`/`Match`/`&Struct`.
* **Reason for Rejection:** Add bounded `Expr::Call`/`Match`/`&Struct` evaluation in excluded `crates/sn-verify` during `v0.3.0` first, then evaluate an explicit `@law` attribute in `v0.4.0`.

### Alternative G: Flip `+`/`-`/`*` to Default-Trapping with `+%`/`-%`/`*%` Now
* **Pros:** Eliminates silent integer wraparound on default arithmetic.
* **Cons:** Violates frozen `SN-FF-004`, hits the `u8` 255-trap-site/function ceiling in `c11.rs`, pressures the `64 KiB` per-ISA Flash cap (`G17.4`), and adds six operators across three prompt/grammar surfaces (`guide.rs`).
* **Reason for Rejection:** Collect empirical overflow rates via opt-in `sn-verify --check-overflow` and host UBSan in `v0.3.0` before considering operator syntax changes.

### Alternative H: Add Multi-Language FFI Emitters (Python, Go, Swift, JS) to `crates/sn-bridge`
* **Pros:** Broadens external ecosystem consumption beyond C and Rust callers.
* **Cons:** Adds four foreign GC/ARC marshaling boundaries and non-Rust CI toolchains during Trinity-first `v0.2.0`–`v0.4.0` without closing active defects.
* **Reason for Rejection:** Keep `crates/sn-bridge` scoped to `.sn`, ISO C11 `abi/*.h`, and Rust host stubs; serve polyglot consumers at `v1.0.0+` through `WASI 0.3` WIT.

### Alternative I: Overturn Frozen Boundaries (`G9`, `SN-AF-002`, `SN-AF-009`, `SN-AF-012`)
* **Pros:** Mirrors CleverLang's `--use-proofs` trap elision, deterministic RC+CoW, pure-language `Secret<T>` PQC, and built-in SAT+LRAT/Lean 4 proving.
* **Cons:** `--use-proofs` puts a frequently changing verifier into the memory-safety TCB and breaks `G8` 3-OS determinism; RC+CoW breaks `RP2350` zero-heap (`G5`) and leaks cyclic `Prangri` UI graphs (`G6`); value-level `select()`/`declassify()` compiled through Backend Tier 1 ISO C11 loses constant-time guarantees and weakens `SN-INV-01`; in-compiler solvers break `G1` (`<= 100 ms`), `G8` self-hosting, and local LLM workflows ([PL-Bench](https://arxiv.org/abs/2612.24169v1)).
* **Reason for Rejection:** Keep all four invariants intact. Re-evaluate only on concrete evidence: `G9` only if hardware probes prove traps breach CPU/Flash gates after `V2` passes its `10,000`-program differential gate; `SN-AF-002` only via explicit `! {Alloc}` library containers; `SN-AF-009` only on a future direct native Backend Tier 3 (`OQ-5`) passing `G17.1` and `G17.2`; `SN-AF-012` never inside `Check Tier 0`.

## Additional Resources

* [CleverLang v0.4](https://cleverlang.org/) — external reference language evaluated for this design.
* [PL-Bench (`2612.24169v1`)](https://arxiv.org/abs/2612.24169v1) — empirical counter-evidence on LLM proof brittleness (tracked in `research/catalog.yaml`).
* [rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) — `Verify Lane V1` pure-Rust verifier design.
* [rfc-verify-lane-v2.md](./rfc-verify-lane-v2.md) — `Verify Lane V2` optional out-of-process `cvc5` design.

## Future Improvements

* **`v0.3.0` rollout:** Deduplicate `SN-BUNDLE` hashing and `sn.depot.yaml` parsing between `srx-sn` and `sn-reg`. Retain `ModuleIr` in `bundle.rs`. Port two-phase `complete_escalated_fd` to `stdlib/sn-sys/src/reactor.sn` and `stdlib/sn-sys/src/lib.sn` with atomic `sn.lock` updates. Add `SN-INV-01` taint checks (`BranchNo`, `IndexNo`, `DivideNo`, `TrapNo`) in `ir.rs`, opt-in `sn-verify --check-overflow`, bounded `Expr::Call`/`Match`/`&Struct` in `falsify.rs`, and `QF_ABV` array model replay in `smt2.rs`/`cvc5.rs`. Rename `Result`-returning `trap_*` helpers in `stdlib/sn-base/src/math.sn` to `checked_*`, sync `guide.rs` prompt/grammar parity, and stop `sn-bridge` from unconditionally emitting `@no_trap @trusted_extern`.
* **`v0.4.0` (pre-`G8` and `OQ-5`):** Flip omitted dependency `allowed_effects` and `allow_extern` to fail-closed (`[]` and `false`). Evaluate `@law` attribute and unified CLI / Tier-0 sidecar cache read. Evaluate Backend Tier 3 pure-`.sn` constant-time crypto after `G8` closes.
* **`v1.0.0+`:** Polyglot FFI binding generators via `WASI 0.3` WIT and optional Lean 4 proof export.

---

## Detailed Implementation Plan

Work partitions into three independent incremental phases across `23` files (`22` modified, `1` created). Each phase leaves the repository buildable and testable with zero grammar, Backend Tier 1 ISO C11, `stdlib/`, or `v1` wire-schema changes.

### Phase 1 — Supply Chain, `extern fn` Hardening, and Capability Ceilings (`srx-sn`, `sn-reg`)

1. **`crates/srx-sn/src/lib.rs`** (Modify)
   * **Type and Scope:** Shared compiler configuration (`CompileConfig`).
   * **Proposed Changes:** Add `pub strict_caps: bool` (default `false`) and `pub workspace_root: Option<PathBuf>` (default `None`) to `CompileConfig`. Existing callers using `..CompileConfig::default()` compile unchanged.
2. **`crates/srx-sn/src/depot.rs`** (Modify)
   * **Type and Scope:** Shared path-hygiene utility (`validate_safe_rel_path`).
   * **Proposed Changes:** Expose a reusable path-hygiene helper rejecting empty strings, absolute paths, backslashes, Windows drive prefixes, and NUL/control characters so `pkg.rs` shares one validation implementation with `depot.rs`.
3. **`crates/srx-sn/src/pkg.rs`** (Modify)
   * **Type and Scope:** Manifest parser, package loader, hygienic merger, and post-IR ceiling checker.
   * **Proposed Changes:**
     * Extend `PackageManifest` and `DepSpec` with `allowed_effects: Option<EffectSet>` and `allow_extern: Option<bool>`.
     * Update `parse_manifest` to parse single-line `allowed_effects = [...]` via `frontend::Effect::parse` (rejecting unknown or duplicate effects) and `allow_extern = true|false`. Support arbitrary key order inside inline dependency tables (`path` required, optional trailing comma in arrays), keep bare string deps valid, reject unknown or duplicate TOML keys, and apply shared path-hygiene validation.
     * Enforce canonical path containment inside `load_dep_package` (not `parse_manifest`): in depot mode require paths inside `depot_dir`; in local workspace mode require canonicalized `dep_root` inside `config.workspace_root` (defaulting to the common ancestor of the root manifest and its direct path dependencies so `stdlib/` siblings like `../sn-base` pass while symlink and traversal escapes fail).
     * Record every `(importer_pkg, dep_pkg, DepSpec)` edge across the full loaded package graph without short-circuiting diamond dependencies on `packages.contains_key`.
     * Store `(origin_module, ExternDecl)` locally in `seen_externs` during merging (requiring zero changes to `frontend.rs` or `ir.rs`). Validate `allow_extern` and `allowed_effects` on every module's `ExternDecl` before deduplication. On duplicate `ex.name`, compare rewritten `params` types, rewritten `ret_ty`, normalized `EffectSet` bitmasks, and `attrs`; reject mismatches with `EXTERN_CONFLICT` (`FixKind::CapabilityChange`). Reject bare calls to `extern fn` symbols not declared in or imported by the calling module.
     * In `check_package_with_config` (post-IR lowering), enforce `[package]` ceilings on all items owned by each package, `[dependencies.<dep>].allowed_effects` on `dep`'s `declared_effects | inferred_effects`, and `[dependencies.<dep>].allow_extern = false` on `dep`'s own and transitively reachable externs. When `config.strict_caps` is `true`, treat omitted non-root dependency ceilings as `EffectSet(0)` and `allow_extern = false` (leaving omitted root `[package]` unrestricted). Emit `EFF_CEILING_EXCEEDED` and `EXTERN_FORBIDDEN` (`FixKind::CapabilityChange`) with `Diagnostic.file` set to the offending `.sn` module path, `Diagnostic.fn_name` set for function diagnostics, and the enforcing `sn.toml` path named in `Diagnostic.message`.
4. **`crates/srx-sn/src/main.rs`** (Modify)
   * **Type and Scope:** Compiler CLI (`cmd_pkg_check`).
   * **Proposed Changes:** Parse `--strict-caps` in `cmd_pkg_check` and set `config.strict_caps = true`. Keep existing exit code `1` for all `check_package_with_config` failures (`0` pass, `1` check/policy error, `3` CLI/IO error). Do not add `--strict-caps` to `pkg-emit-c11` or `pkg-emit-wasm` in this batch.
5. **`crates/sn-reg/src/store.rs`** (Modify)
   * **Type and Scope:** Registry index parser (`parse_index_yaml`).
   * **Proposed Changes:** Accept `schema_version:` only at top level (`cur.is_none()`). Fail closed with an error naming the expected version `1` and observed value when `schema_version:` is missing, duplicated, malformed, or not `1`. Reject non-boolean strings on `mcu_ready` and `yanked`.
6. **`crates/sn-reg/src/resolver.rs`** (Modify)
   * **Type and Scope:** Depot verification (`verify_depot`).
   * **Proposed Changes:** Keep `pub fn verify_depot(depot_dir: &Path) -> Result<DepotManifest, String>` unchanged (calling `verify_depot_with_strict_caps(depot_dir, false)`). Add `pub fn verify_depot_with_strict_caps(depot_dir: &Path, strict_caps: bool) -> Result<DepotManifest, String>` that keeps per-entry SHA-256 checks unchanged and then runs one root-anchored `srx_sn::pkg::check_package_with_config` pass on `depot.root_name`'s materialized `sn.toml` with `depot_dir: Some(depot_dir.to_path_buf())` and `strict_caps`.
7. **`crates/sn-reg/src/lib.rs`** (Modify)
   * **Type and Scope:** Registry crate re-exports.
   * **Proposed Changes:** Re-export `verify_depot_with_strict_caps` alongside `verify_depot`.
8. **`crates/sn-reg/src/main.rs`** (Modify)
   * **Type and Scope:** Registry CLI (`verify-depot` and `print_usage`).
   * **Proposed Changes:** Parse optional `--strict-caps` on `verify-depot`, call `resolver::verify_depot_with_strict_caps(&dir, strict_caps)`, and update `print_usage()`. Leave `publish` and `audit` unchanged.
9. **`crates/srx-sn/tests/conformance.rs`** (Modify)
   * **Type and Scope:** Compiler conformance and negative security tests.
   * **Proposed Changes:** Add tests covering:
     * transitive `extern fn` effect-stripping takeover (`EXTERN_CONFLICT`),
     * `extern fn` parameter, return, and attribute mismatches,
     * pre-dedup `allow_extern = false` enforcement and bare cross-package `extern fn` call rejection,
     * duplicate TOML key rejection and canonical path/symlink escape rejection,
     * opt-in `allowed_effects` enforcement (`EFF_CEILING_EXCEEDED`) and diamond shared-library safety,
     * legacy omitted-key compatibility without `--strict-caps` and fail-closed enforcement with `--strict-caps`.
10. **`crates/sn-reg/tests/registry_contract.rs`** (Modify)
    * **Type and Scope:** Registry and depot contract tests.
    * **Proposed Changes:** Add tests verifying `parse_index_yaml` rejects missing, duplicate, or `schema_version: 2` headers and non-boolean flags, and verifying `verify_depot_with_strict_caps` rejects depot bundles violating root ceilings while preserving `SN-BUNDLE-V1` hashes.

**Phase 1 Checkpoint:**
* `cargo test -p srx-sn -p sn-reg`
* `cargo clippy -p srx-sn -p sn-reg --all-targets -- -D warnings`

### Phase 2 — Two-Phase `CoreReactor` Escalation and Shadow-Buffer Simulation (`crates/sn-sys`)

11. **`crates/sn-sys/src/reactor.rs`** (Modify)
    * **Type and Scope:** `#![no_std]` zero-alloc per-core tickless `G12` reactor.
    * **Proposed Changes:**
      * Add private 4-state `SlotDrainState` enum (`Idle`, `Draining`, `EscalatedPending`, `EscalatedReported`) inside `ReactorSlotMeta`, replacing the `cancel_deadline_ns == 0` sentinel.
      * Update `cancel_io` to check `self.pool.state_of(lease)?` before calling `begin_drain` (returning `LeaseError::NotLive` on duplicate cancel of an already-draining or escalated lease), then set `SlotDrainState::Draining` and `cancel_deadline_ns = now_ns.saturating_add(drain_timeout_ns)`.
      * Update `sweep_stuck_drains` to transition expired `Draining` slots to `EscalatedPending` (incrementing `stuck_fd_escalations` once per slot) without calling `pool.complete_drain`. Emit unique `fd_id` values up to `escalated_fds_out.len()`, mark matching `EscalatedPending` slots `EscalatedReported`, and return `written <= escalated_fds_out.len()`.
      * Add `pub fn complete_escalated_fd(&mut self, fd_id: u32) -> usize` (reclaiming all `EscalatedPending`/`EscalatedReported` slots matching `fd_id` via `pool.complete_drain` and resetting metadata), `pub const fn escalated_count(&self) -> usize`, and `pub fn has_unreported_escalations(&self) -> bool`.
      * Update `complete_io` to check `self.pool.state_of(lease)?` first (preserving `StaleGeneration`), then reject `EscalatedPending`/`EscalatedReported` slots with `Err(ReactorError::Lease(LeaseError::NotLive))`. Keep `post_free_writes()` at `0` on valid API traces.
12. **`crates/sn-sys/tests/sys_contract.rs`** (Modify)
    * **Type and Scope:** Reactor contract unit tests.
    * **Proposed Changes:** Update `sweep_stuck_drains` assertions for the two-phase `Escalated` to `complete_escalated_fd(fd_id)` lifecycle. Add unit tests for `(now_ns = 0, drain_timeout_ns = 0)`, `now_ns = u64::MAX`, `&mut []` sweeps, truncated `escalated_fds_out` replay, deduplicated shared `fd_id`, duplicate `cancel_io` returning `NotLive`, and rejected `complete_io` on escalated slots.
13. **`crates/sn-sys/tests/reactor_sim.rs`** (Create)
    * **Type and Scope:** Zero-dependency seeded adversarial shadow-buffer simulation test.
    * **Proposed Changes:** Drive `CoreReactor<16>` with a deterministic xorshift64 PRNG and an independent `SlotOwner[16]` shadow map (`Free`, `OwnedByKernel(fd_id)`, `ClosingFd(fd_id)`). Default to `1,000` traces (overridable via `SN_SIM_TRACES`). Interleave `submit_io`, `cancel_io`, clock jumps (`0` and `u64::MAX`), short `escalated_fds_out` slices, simulated FD closes, `complete_escalated_fd`, and late `complete_io`. Assert after every step: `shadow_post_free_writes == 0`, deduplicated unique FD emission across sweeps, `live_count + draining_count <= 16`, and `draining_count <= draining_cap`. Panic with the failing seed and trace on violation.

**Phase 2 Checkpoint:**
* `cargo test -p sn-sys`
* `SN_SIM_TRACES=10000 cargo test -p sn-sys --test reactor_sim -- --nocapture`
* `cargo clippy -p sn-sys --all-targets -- -D warnings`

### Phase 3 — Excluded Verifier Soundness, Shrinking, Vacuity, and Trust Summary (`crates/sn-verify`)

14. **`crates/sn-verify/src/analyzer.rs`** (Modify)
    * **Type and Scope:** Interval and difference-bound abstract interpreter plus shared `SN-INV-01` gate.
    * **Proposed Changes:**
      * Expand `pub(crate) fn is_opaque_secret_fn(module: &ModuleIr, func: &FnIr) -> bool` to cover `@crypto_leaf`, `PqcKem`/`PqcSign`/`Entropy` effects, recursive `IrTy::SecretHandle` inspection, body local types, and direct or transitive secret callees.
      * Add `ObligationKind::VacuousRequires` with `as_str() => "SN_VERIFY_VACUOUS_REQUIRES"`.
      * Skip summary export inside `build_summaries_pass` when `init_env.unreachable == true`.
      * In `analyze_function_with_summaries`, short-circuit when `init_env.unreachable == true` to return `verdict: VerifyVerdict::Unknown`, `vacuous: true`, `proved: 0`, `refuted: 0`, `unknown: 1`, and one `VacuousRequires` obligation at the conflicting `requires` span.
15. **`crates/sn-verify/src/smt2.rs`** (Modify)
    * **Type and Scope:** `SMT-LIB 2.6` exporter.
    * **Proposed Changes:** Update `analyzer::is_opaque_secret_fn` call sites to pass `(&module, func)` so `smt2.rs` shares the exact same `SN-INV-01` exclusion predicate.
16. **`crates/sn-verify/src/falsify.rs`** (Modify)
    * **Type and Scope:** Deterministic bounded concrete falsifier and SMT model replayer.
    * **Proposed Changes:**
      * Keep existing 64-bit promotion and unsigned shift semantics aligned with `c11.rs`, `wasm.rs`, and `smt2.rs`.
      * Invoke `analyzer::is_opaque_secret_fn(module, func)` at the entry of `try_falsify` and `replay_smt_model` as defense-in-depth.
      * Add `SHRINK_ATTEMPT_BUDGET: usize = 128` and deterministic `shrink_hit()` on fixed `PRNG_SEED`: run a `0`-first pass across parameters and elements/fields, then binary-search remaining integer parameters toward `0` using `lo + (hi - lo) / 2` clamped to `Interval::from_ir_ty(param_ty)`, accepting candidates that reproduce the exact `(hit.kind, hit.line, hit.col)` within `STEP_BUDGET` and `VALUE_BUDGET`. Do not log intermediate candidates.
      * Truncate formatted `cex` strings on a valid UTF-8 `floor_char_boundary` after `scrub_secret_text`.
17. **`crates/sn-verify/src/cvc5.rs`** (Modify)
    * **Type and Scope:** Optional `Verify Lane V2` runner.
    * **Proposed Changes:** Return early in `refine_function_with_v2` when `v1.vacuous == true` so `cvc5` never proves contradictory `requires` as `unsat`. Pass `replay_smt_model` hits through `shrink_hit()`.
18. **`crates/sn-verify/src/cache.rs`** (Modify)
    * **Type and Scope:** Content-addressed SHA-256 provenance cache.
    * **Proposed Changes:** Update `VERIFIER_VERSION` to `"sn-verify-v1.15"` and `VERIFIER_VERSION_V2` to `"sn-verify-v2.12"`. Add `pub vacuous: bool` to `CachedVerdict` and serialize/parse `vacuous=true|false` (defaulting `false` only if omitted).
19. **`crates/sn-verify/src/lib.rs`** (Modify)
    * **Type and Scope:** Verifier orchestrator and JSONL output types.
    * **Proposed Changes:** Add `pub vacuous: bool` to `FnVerifyReport` and emit `"vacuous":<bool>` identically in both `V1` and `V2` JSONL lines. Preserve `vacuous == true` as `Unknown` when `cvc5` is unavailable (never overwriting to `Unavailable`). Add static module-level counts `pub trusted_extern_fns: usize`, `pub crypto_leaf_fns: usize`, and `pub assumed_requires_fns: usize` to `ModuleVerifyReport`, computed directly from `ModuleIr` outside the cache.
20. **`crates/sn-verify/src/report.rs`** (Modify)
    * **Type and Scope:** Zero-dependency SARIF 2.1.0 and summary formatter.
    * **Proposed Changes:** Register SARIF rule `SN_VERIFY_VACUOUS_REQUIRES` (level `"warning"`). Add `vacuous_fns`, `trusted_extern_fns`, `crypto_leaf_fns`, and `assumed_requires_fns` to `VerifySummary` in both `to_text` and `to_json`.
21. **`crates/sn-verify/tests/verify_lane_v1.rs`** (Modify)
    * **Type and Scope:** Verifier V1 unit and integration tests.
    * **Proposed Changes:** Test deterministic shrinking under `SHRINK_ATTEMPT_BUDGET = 128` (including unsigned clamping and multi-element arrays), recursive `SN-INV-01` `Unsupported` skipping, vacuous contradictory `requires` returning `Unknown` + `vacuous = true` without poisoning callers' summaries, and cache hit retention of `vacuous = true` under `v1.11`.
22. **`crates/sn-verify/tests/verify_lane_v2_cvc5.rs`** (Modify)
    * **Type and Scope:** Verifier V2 mock-solver and optional `cvc5` replay tests.
    * **Proposed Changes:** Test that `v1.vacuous == true` skips `cvc5` refinement (staying `Unknown`, never `Proved` or `Unavailable`) and that replayed `V2` counterexamples shrink deterministically.
23. **`crates/sn-verify/tests/verify_report_sarif.rs`** (Modify)
    * **Type and Scope:** SARIF and summary formatter tests.
    * **Proposed Changes:** Assert `SN_VERIFY_VACUOUS_REQUIRES` SARIF rule emission and assert `vacuous_fns`, `trusted_extern_fns`, `crypto_leaf_fns`, and `assumed_requires_fns` match expected fixture counts in `to_text` and `to_json`.

**Phase 3 Checkpoint:**
* `cargo test --manifest-path crates/sn-verify/Cargo.toml`
* `cargo clippy --manifest-path crates/sn-verify/Cargo.toml --all-targets -- -D warnings`
* `cargo xtask verify stdlib --summary` (exit code `0`, `0` refuted functions, summary prints `vacuous_fns`, `trusted_extern_fns`, `crypto_leaf_fns`, and `assumed_requires_fns`)

### Final Workspace Verification Plan

* **Formatting and Static Analysis:**
  * `cargo fmt --all -- --check`
  * `cargo clippy --workspace --all-targets -- -D warnings`
  * `cargo clippy --manifest-path crates/sn-verify/Cargo.toml --all-targets -- -D warnings`
  * `cargo clippy --manifest-path crates/sn-xtask/Cargo.toml --all-targets -- -D warnings`
* **Full Test Suite:**
  * `cargo test --workspace`
  * `cargo test --manifest-path crates/sn-verify/Cargo.toml`
  * `cargo xtask verify stdlib --summary`
* **Governance, `G15` Token Cap, and Protected-Path Gates:**
  * `cargo xtask docs check`
  * `cargo xtask plan check`
  * `cargo xtask agents check`
  * `cargo xtask gates check`
  * `cargo xtask site check`
  * Confirm `srx-sn stdlib-index` token count delta is `0` (`<= 2,000`), zero new external dependencies appear in `Cargo.lock`, zero `stdlib/` files change, and zero entries are added to `DEFERRED.md`.

---

*Drafted with EGM*
