# Shulni Seam Contracts (`requires ... else`), `@no_trap`, and Fault Telemetry

*   **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
*   **Version:** `0.0.1`
*   **Status:** Implemented
*   **Date:** `2026-12-23`
*   **Standard:** ASD-STE100 Issue 9

--------------------------------------------------------------------------------

## Overview

This document defines the additive `v0.3.0` seam-safety and trap-freedom layer for **Shulni (`sn` / `.sn`)**. It targets exported `abi/*.h` C-ABI seams, `RP2350` bare-metal kernels, and `FoundationBridge` (the C-ABI host runtime bridge) entry points.

### Authority Split with Sibling RFCs

This RFC layers on top of two sibling designs to keep one contract architecture with no duplicate seams:

*   **[design/rfc-contracts-verify.md](./rfc-contracts-verify.md) (Implemented Contract Base):** Owns `Phase 0` (implemented on `main` via `c11::ContractMode`, `c11::C11Options`, `cas::CasError::ContractLocked`, `cas-patch --lock-contracts`, and stateless `cargo xtask sn-diff`). That base covers `contract_expr` grammar, `result` binding, `! {}` purity (empty effect row: no I/O, allocation, or `Yield` suspension), `SN-INV-01` secret opacity, `FixKind::ContractChange`, default `--contracts=erase`, and host-only `--contracts=trap`.
*   **[design/rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) (Implemented `Verify Lane V1`):** Owns the isolated pure-Rust interval and difference-bound prover in `crates/sn-verify` (no proof-guided trap elision).
*   **[design/rfc-blood-matrix.md](./rfc-blood-matrix.md) (`edit-CAS` Base):** Owns `edit-CAS` (Compare-And-Swap function patching backed by per-file `Sidecar` metadata via `cas-index` and `cas-patch`), byte-span patch splicing, and `K-INV-12` secret-span redaction.
*   **This RFC (`v0.3.0` Additive Delta):** Adds three independent seam-safety features:
    1.  **Executable `requires ... else <err>` guards:** Abort-free, typed error returns for untrusted C-ABI and `.sn` callers, separate from declarative `ensures` postconditions.
    2.  **Unified repeatable `@ident` attributes and `O(AST)` `@no_trap` lint:** Compile-time trap-freedom checks for `RP2350` kernels and exported seams. It preserves `@allow_secret`, `@crypto_leaf`, and modular `+`, `-`, `*`.
    3.  **Opt-in multi-TU fault telemetry:** A platform trap sink for translation units (`TU`s) with a 48-bit module/function namespace, watchdog-safe `RP2350` latching (`G7`), and `SnFaultKind` discriminants (`1..=11`).

### Live Baseline Alignment

Live `crates/srx-sn/src/cas.rs` (`SIDECAR_SCHEMA_VERSION = 2`) already implements `Phase 0` `CasError::ContractLocked(Box<Diagnostic>)`, `CasError::CandidateCheckFailed`, and `validate_locked_candidate`. Live `crates/srx-sn/src/c11.rs` already provides `ContractMode { Erase, Trap }`, `C11Options`, and `emit_c11_with_options`. This `v0.3.0` RFC advances `Sidecar` `schema v2` to `schema v3` so `Sidecar` carries `extern_attrs_hash` and `contract_hash` expands to cover unified item attributes and `requires` fallbacks.

Two live bugs remain separate `v0.1.0` prerequisites: width-accurate shift traps (`c11.rs:521, 529` still check `>= 64u`) and `fix-plan` (automated repair-plan JSON output) human-approval delegation (`inspect.rs:485` still hardcodes `!auto_fixable`).

### Cross-RFC Reconciliation Matrix

| Contract Area | Sibling / Live Baseline (`main`) | This RFC (`v0.3.0`) Decision |
| :--- | :--- | :--- |
| `Sidecar` schema & `wave4/stage2/cas.sn` | Live `cas::SIDECAR_SCHEMA_VERSION` is `2` (with `Phase 0` `cas-patch --lock-contracts` landed). | `v0.3.0` advances `schema v2 -> v3` (adding `extern_attrs_hash` and expanding `contract_hash`). Makes no extra `CasLeasePod` layout change. |
| `SnFaultKind` vs. `TrapKind` (`math.rs` & `specs/wasm.md`) | Live `crates/sn-base/src/math.rs::TrapKind` and `specs/wasm.md:40` align on `7` variants (`AddOverflow`..`Bounds`, implicit `0..=6`). | Keeps `TrapKind` (`7` variants) untouched. Defines `u8` `SnFaultKind` (`1..=11`) mapping `1..=7` 1-for-1 to `TrapKind` plus `8..=11` (`RequiresFailed`, `EnsuresFailed`, `InvalidState`, `TryUnwrap`). |
| `Verify Lane V1`/`V2` & `cargo xtask sn-diff` | `Phase 0` and `Verify Lane V1` (`crates/sn-verify`) are implemented; `--contracts=erase` drops declarative `requires`/`ensures`. | `requires ... else <err>` stays active under `--contracts=erase`. `V1`, `V2`, and `cargo xtask sn-diff` model it as an early-return branch returning `<err>`, never an assumed precondition; `ensures` skips on guard failure. |
| Grammar (`specs/sn.md` & `guide.rs`) | [specs/sn.md:62](../specs/sn.md#L62) allows only `@crypto_leaf` on `fn` and `contract := ("requires" \| "ensures") expr`. | Adds repeatable `item_attr*` on `fn`, `impl` methods, and `extern fn`, plus `requires ... else` (`guide.rs` EBNF mirrors `specs/sn.md` for `G2` grammar-constrained decoding). |
| `cas-patch --lock-contracts` output | `specs/sn.md` §6 and `rfc-contracts-verify.md` specify exit code `2` on contract lock failure. | Exits `2` on `CasError::ContractLocked`, writes `cas::format_diagnostic_jsonl` lines (`K-INV-12`-redacted, key `"h"`) to `stdout`, and writes error text to `stderr`. On success, writes no JSONL error lines and exits `0`. |

--------------------------------------------------------------------------------

## The Problem

Three production seam gaps remain for `RP2350` firmware and untrusted `abi/*.h` C-ABI boundaries after `Phase 0` closes contract dropping:

1.  **No abort-free boundary guard syntax:** Declarative `requires` clauses either erase (`--contracts=erase`) or trap (`--contracts=trap`). Neither mode returns a typed `Result` or flat plain-old-data (`POD`) error value to untrusted C callers. Duplicating checks inside the body bypasses `cas-patch --lock-contracts`.
2.  **No compile-time trap-freedom guard for `RP2350` kernels:** Division by zero, unmasked shifts, out-of-bounds indices, or mismatched `?` unwraps enter an unrecoverable halt loop on freestanding `RP2350`. Local `7B`–`14B` parameter models can add trapping code that passes type and effect checks yet halts the microcontroller.
3.  **Opaque trap triage across multi-TU builds and watchdog resets (`G7`):** Zero-argument `sn_trap()` cannot report fault class or expression site. File-scope `.bss` globals also fail: C runtime (`CRT`) startup zeroes `.bss` on watchdog reset, and non-`static` globals collide across linked `TU`s.

Dependent-type proof assistants (such as Rattle/`AnTT` in [dossiers/rattle/README.md](../dossiers/rattle/README.md)) do not fit Shulni constraints. `PL-Bench` ([principles/soundness.md](../principles/soundness.md)) shows local models struggle with proof invention. Adding an SSA CFG prover to `Check Tier 0` before `v0.4.0` also expands `G8` (`Stage 2a == Stage 2b`) self-hosting scope.

--------------------------------------------------------------------------------

## Goals

*   **Abort-free input guards (`requires ... else <err>`):** Let non-`Unit` functions attach executable fallback returns to `requires`. Guards run at entry in top-to-bottom short-circuit order, even under `--contracts=erase`, bypass `ensures`, and lock under `cas-patch --lock-contracts` (`G2` local-agent decoding, `G15` token budget, `G16` ABI stability).
*   **Separation of `requires` and `ensures`:** Restrict `else <err>` to `requires` on non-`Unit` functions. Reject `else <err>` on `ensures` so functions never report internal bugs as input errors.
*   **Deterministic `O(AST)` `@no_trap` lint (`G1`, `G5`, `G8`):** Unify repeatable sorted `@ident` attributes (`@allow_secret`, `@crypto_leaf`, `@no_trap`, `@trusted_extern`). Check `@no_trap` in linear time with `O(1)` annotated-callee lookups. Keep modular `+`, `-`, `*` and `G1` warm `Check Tier 0` `p99 <= 100 ms` on `10k LOC` with zero SMT.
*   **Standalone default and opt-in fault telemetry (`G5`, `G7`, `G9`, `G10`):** Keep inline trapping as the default so emitted C11 compiles without a board shim under `-std=c11 -pedantic-errors -Werror` (MSVC `/std:c11 /W4 /WX /permissive- /fp:strict`). Add an opt-in platform trap sink (default on `--profile rp2350`) with a 48-bit module/function namespace, `16 B` validated `.noinit` latching, dual-core arbitration, `K-INV-12`-redacted `.map.yaml` lookup, `0` `G9` sanitizer hits, and `0` divergences across `10,000` `G10` differential fuzz programs.
*   **Zero protected-ledger churn (`SN-P01` licensing, `SN-P06` empiricism):** Leave `features/freeze.md` (`SN-FF-001`..`SN-FF-032` frozen features), `.srx/gates.yaml` (`18 + 7` gates), `.srx/c11-toolchains.yaml` (`6` toolchains), `tasks.yaml` (`30` LLM benchmark tasks), and `principles/*.md` unchanged.

--------------------------------------------------------------------------------

## Non-Goals

*   Re-specifying `Phase 0` hygiene (`allow_struct_lit`, `result`, purity, `SN-INV-01`, base `contract_hash`, `cas-patch --lock-contracts`) or static verification (`crates/sn-verify`), owned by [design/rfc-contracts-verify.md](./rfc-contracts-verify.md).
*   Emitting unused dual-entry `static sn_inner_<fn>` wrappers or proof-guided trap elision in `Check Tier 0`, `Backend Tier 1`, or `Backend Tier 2`.
*   Allowing `requires ... else <err>` on `Unit` functions, `else <err>` on `ensures`, or unchecked `requires`/`ensures` on `extern fn` in `v0.3.0`.
*   Adding a bypass flag to agent-facing `cas-patch` or storing audit logs inside ephemeral `target/sn-cache/`.
*   Switching default `+`, `-`, `*` from modular wrapping to trapping overflow, or adding dependent types, proof terms, `old(...)`, or quantifiers.
*   Mirroring the full compiler frontend into the five `wave4/stage2/*.sn` `POD` kernel modules before `t-v04-selfhost` (`v0.4.0`), or bundling `v0.1.0` bugfixes into `v0.3.0`.

--------------------------------------------------------------------------------

## Open Questions

None. This RFC resolves all cross-RFC boundaries, attribute rules, `Sidecar` schema sequencing, `@no_trap` rules, `edit-CAS` lock behavior, and fault-telemetry defaults below.

--------------------------------------------------------------------------------

## Critical User Journeys (CUJs)

### CUJ 1: Untrusted External C Caller Invokes a `@no_trap` `abi/*.h` Seam

*   **Given:** A `@no_trap pub fn` exported through `<crate>/abi/<crate>.h` (`SRX_ABI_VERSION 1u`) returns `Result<U32, ProtoErr>` or a flat error `POD`. It declares ordered `requires ... else <err>` guards (parenthesizing flat `POD` literals).
*   **When:** An external C caller passes out-of-range inputs in either `--contracts=erase` or `--contracts=trap` builds.
*   **Then:** Entry guards run top-to-bottom in short-circuit order. The first failing guard returns its typed error before the body runs, before any yielding `Frame_<fn>` state-machine dispatch, and without running the `ensures` epilogue (`sn_ret`). Internal `.sn` callers hit the same entry guards with zero UBSan/ASan hits (`G9`).

### CUJ 2: Local `7B`–`14B` Agent Edits a Contracted `@no_trap` Seam (`edit-CAS`)

*   **Given:** A `@no_trap pub fn` seam carries a `requires ... else <err>` guard and an `ensures` postcondition locked under `cas-patch --lock-contracts`.
*   **When:** A `7B`–`14B` parameter agent submits a patch that (a) edits `@no_trap`, `@allow_secret`, `@trusted_extern`, `requires`, `else <err>`, or `ensures`, or (b) adds a variable division or unmasked shift.
*   **Then:** In case (a), `cas-patch --lock-contracts` inspects the spliced module in memory, aborts with exit code `2`, writes `K-INV-12`-redacted `cas::format_diagnostic_jsonl` output (`fix_kind: "contract_change"`, `requires_human_approval: true`) to `stdout`, and prints error text to `stderr`. In case (b), `Check Tier 0` rejects the body in `<= 100 ms` with a single-span diagnostic pointing to total helpers such as `sn-base::math::trap_div_u64` (returns `Result<U64, TrapKind>` instead of trapping).

### CUJ 3: `RP2350` Firmware Engineer Writes a Trap-Free Ring-Buffer Kernel

*   **Given:** A bare-metal `RP2350` module (`<= 256 KiB` static SRAM, zero `! {Alloc}` heap allocation) marks a ring-buffer step `@no_trap` and attaches a declarative `ensures` postcondition.
*   **When:** The author writes modular arithmetic, a masked shift, and unsigned masked or modulo power-of-two array indexing (or a bounded loop). The author tests on host with `--contracts=trap` and `cargo xtask sn-diff`, then builds for `RP2350` with `--contracts=erase`.
*   **Then:** `Check Tier 0` accepts the function in `<= 100 ms` with zero SMT. Host tests verify `ensures`. `RP2350` output erases `ensures` (`0 B` overhead) and emits strict ISO C11 with zero trap calls in the `@no_trap` body.

### CUJ 4: Oncall Engineer Triages a Multi-TU Host or `RP2350` Watchdog Trap (`G7`)

*   **Given:** A non-`@no_trap` function compiled with `--trap-sink=platform` (default on `--profile rp2350`) hits a runtime bounds, division, shift, or host `--contracts=trap` failure.
*   **When:** The `RP2350` board shim atomically latches a validated `16 B` fault record into `.noinit` RAM before reset (or the host shim records and aborts). The engineer runs `map-trap --map-dir <dir>`.
*   **Then:** `map-trap` resolves `.sn` file, line, column, function path, and fault name with `K-INV-12` redaction. Package emission rejects module-tag collisions without rehashing, so editing one function never shifts trap site IDs in untouched sibling functions (only later sites inside the edited function can shift).

--------------------------------------------------------------------------------

## Technical Plan (Architecture)

### Layered System Architecture and Data Flow

```mermaid
flowchart LR
    Src[".sn Source (Unified @attr, requires ... else err, ensures)"] --> FE["Frontend (Repeatable Sorted @attr, Contract Fallback Grammar)"]
    FE --> MONO["Package & Monomorphization Layers (Preserve Attrs + Fallbacks)"]
    MONO --> T0["Check Tier 0 (Phase 0 Hygiene + O(AST) @no_trap + Entry Facts + contract_hash)"]
    T0 --> CAS["edit-CAS (--lock-contracts on Spliced Module, schema v3)"]
    T0 --> C11["Backend Tier 1 (Single-Entry, Direct requires-else Return, Inline or Platform Sink)"]
    T0 --> WASM["Backend Tier 2 (Matching Fault Codes + requires-else, G10)"]
    C11 --> SHIM["Optional Platform Trap Shim (RP2350 16B .noinit | Host Shim)"]
    C11 --> MAP[".map.yaml + map-trap --map-dir (Unique Tags + K-INV-12)"]
    T0 -.->|"Isolated Verification (rfc-verify-lane-v1.md)"| VERIFY["crates/sn-verify + cargo xtask sn-diff (V1 | V2 cvc5, Zero Elision)"]
```

### Seam Contract Semantics and Unified Attribute Model

1.  **Unified repeatable sorted `@ident` attributes:** Generalize `@crypto_leaf` (`fn`, marks cryptographic code excluded from `Backend Tier 1` C11) and `@allow_secret` (`extern fn`, permits `Secret<T>` affine opaque sensitive values across the foreign boundary) into one sorted set (`@allow_secret`, `@crypto_leaf`, `@no_trap`, `@trusted_extern`).
    *   `fn` and `impl` methods accept `@crypto_leaf` and `@no_trap`. `@crypto_leaf @no_trap` is legal for static `@no_trap` checks only and stays excluded from C11 emission.
    *   `extern fn` accepts `@allow_secret`, `@trusted_extern`, and `@no_trap`. Whenever a foreign symbol carries `@no_trap`, it must also carry `@trusted_extern`. Adding or changing any `@trusted_extern` declaration triggers `FixKind::CapabilityChange` (`requires_human_approval: true`) inside stateful `cas-patch --lock-contracts` (comparing `Sidecar` `extern_attrs_hash`).
    *   The parser rejects duplicate attributes, unknown names, attributes on non-callable items, and `requires`/`ensures` clauses on `extern fn` in `v0.3.0`.
2.  **Separation of `requires ... else <err>` from declarative `ensures`:**
    *   `requires` accepts an optional pure fallback return expression on non-`Unit` functions. `Unit`-returning functions reject `requires ... else <err>` at compile time.
    *   Grammar nonterminal `contract_fallback_expr` is an alias for `contract_expr` without the `result` binder (`allow_struct_lit` off). Enum/constructor calls parse directly; flat `POD` literals and `if ... else` expressions require parentheses.
    *   Multiple `requires ... else <err>` clauses run top-to-bottom in short-circuit order. The first failing guard returns `<err>` immediately. `ensures` never accepts `else <err>`.
    *   Canonical attributes and `requires` fallbacks fold into `contract_hash`. `cas-patch --lock-contracts` blocks unauthorized edits to any attribute, guard, fallback, or postcondition.
    *   Edge cases: `&`/`&mut` borrow parameters are read-only in guards, and `<err>` cannot return a borrow (`SN-MEM-01`). Non-`@no_trap` functions may mix plain `requires` and `requires ... else`, and `else Ok(default)` is valid when matching the return type. `requires` does not auto-validate invalid C enum discriminants passed across `abi/*.h`.

| Function Kind | Clause Form | Default Build (`--contracts=erase`) | Host Test Build (`--contracts=trap`) | Compile-Time Rule |
| :--- | :--- | :--- | :--- | :--- |
| Non-`Unit` `fn` / `pub fn` | `requires cond else <err>` | **Always runs** at entry; returns `<err>` directly, bypassing body and `ensures`. | Same (returns `<err>`, never traps or runs `ensures`). | Pure `! {}`, `Secret<T>`-free; `<err>` matches return type (`@no_trap`-clean if annotated). |
| `Unit` `fn` / `pub fn` | `requires cond else <err>` | Rejected at compile time. | Rejected at compile time. | Compile error: `Unit` functions cannot return an error fallback. |
| Non-`@no_trap` | Plain `requires cond` or `ensures cond` | Erased (`0 B` overhead, per `rfc-contracts-verify.md`). | Traps with `RequiresFailed` or `EnsuresFailed`. | Pure `! {}`, `Secret<T>`-free; `result` allowed in `ensures` only. Trapping expr in `requires ... else` traps with its own fault under `--contracts=erase`. |
| `@no_trap` | Plain `requires cond` (no `else`) | Rejected at compile time. | Rejected at compile time. | Compile error: `@no_trap` preconditions require `else <err>`. |
| `@no_trap` | Plain `ensures cond` | Erased (`0 B` overhead on `RP2350`, zero traps). | Checked on host (`--contracts=trap` is rejected on `--profile rp2350`). | Allowed on scalar and `Result`/`POD` `@no_trap` functions. |
| `extern fn` | `@allow_secret` / `@trusted_extern` / `@no_trap` | Preserves `@allow_secret`; `@trusted_extern @no_trap` marks a trusted trap-free foreign seam. | Same. | `@no_trap` requires `@trusted_extern`; `cas-patch --lock-contracts` rejects new/changed `@trusted_extern` (`FixKind::CapabilityChange`). |

### Deterministic `O(AST)` `@no_trap` Checker (`Check Tier 0`)

The `@no_trap` lint runs in linear `O(AST)` time per annotated function inside `Check Tier 0` (`O(1)` lookup per annotated callee, preserving `G1` `p99 <= 100 ms` on `10k LOC`). It checks every `requires` condition, every `requires ... else` fallback, and the function body. It skips plain `ensures` clauses because `--contracts=erase` omits them on `RP2350`.

A linear pre-scan excludes every variable reassigned or mutably borrowed (`&mut`) anywhere in the function from the fact table (closing loop back-edge mutations). Lexical shadowing invalidates the outer variable inside the inner block and restores it on block exit. The checker seeds the fact table from top-level `requires <param> <op> <lit|const> else <err>` clauses (splitting `&&` conjunctions, folding integer `ConstIr` values of matching signedness, and normalizing flipped `0 != b` / `N > idx` operands) and unmodified local unsigned masked or modulo bindings. It never applies a guard's fact inside that guard's own condition or `else` fallback. Copy propagation (`let y = x`), `||` disjunctions, and struct-field guards are excluded in `v0.3.0`.

| Operation Form | `@no_trap` Acceptance Rule |
| :--- | :--- |
| Arithmetic, bitwise, logical, compare | Modular `+`, `-`, `*`, bitwise, logical, and comparison operators are always allowed. |
| Total checked helpers | Calls to `.sn`-native `sn-base::math::trap_*_u64` (returns `Result<U64, TrapKind>` instead of trapping; distinct from C11's trapping `sn_div_u64`) and `Option`-returning `arr_get`/`slice_get` from `t-v02-sn-stdlib` (`SN-DEF-005`). |
| Callees | `O(1)` lookup accepting `@no_trap` `.sn` functions and `@trusted_extern @no_trap extern fn` declarations. |
| Division / remainder (`/`, `%`) | Non-zero literal divisor (for signed `/`/`%`, exclude `-1` unless numerator is a literal `!= T::MIN`). Or unmodified unsigned param guarded `!= 0`. Or unmodified signed param guarded `> 0` (or divisor guarded `!= 0 && != -1`, or `!= 0` with literal numerator `!= T::MIN`). |
| Shifts (`<<`, `>>`) | Literal shift `< lhs_bit_width`, or unsigned `(e & M)` (`0 <= M < lhs_bit_width`), or unmodified unsigned alias of that mask. |
| Fixed-array `[T; N]` indexing | Literal index `< N`; unmodified `for i in 0..K` (literal/const `K <= N`); unmodified unsigned param guarded `< N` or `<= N - 1` (`N > 0`; `N == 0` unsigned `< 0` unreachable/safe); unmodified signed param guarded `>= 0 && < N` (or `<= N - 1`, `N > 0`); unsigned `(e & M)` (`0 <= M < N`); or unsigned `(e % K)` (`0 < K <= N`), direct or via unmodified unsigned alias. |
| Error propagation (`?`) | Only when enclosing function returns matching `Option<T>` or `Result<T, E>` with exact `E_inner == E_outer` (avoids trapping unwrap on mismatch). |

Rejected operations (unchecked variable division/remainder, unmasked shifts, signed `%`/`&`/single-bound `< N` indices, narrow signed alias bindings, unchecked variable indexing, trapping `?` mismatch, and non-`@no_trap` callees) emit a single-span diagnostic with the total replacement idiom. Note that `Backend Tier 1` lowers non-exhaustive `match` arms to `default: break;`, not `sn_trap()`.

### `edit-CAS` Schema v3 Alignment

Per **Live Baseline Alignment** above, `v0.3.0` advances `Sidecar` schema from `v2` to `v3` to carry `extern_attrs_hash` and include unified attributes and `requires` fallbacks in `contract_hash`.

*   Pre-write locking runs `cas-patch --lock-contracts` on the single **spliced candidate module** in memory before atomic rename. It is fail-closed with no CLI bypass flag.
*   Human contract edits use editor/Git writes (or host `ADE`, agentic development environment, writes) followed by `srx-sn cas-index`.
*   When `cas-patch` rejects a locked patch, it prints one hash-free `cas::format_diagnostic_jsonl` line (`ep`, `h`, `op: "err"`, `code`, `fix_kind: "contract_change"` or `"capability_change"`, `auto_fixable: false`, `requires_human_approval: true`, `delta` redacted via `K-INV-12`, omitting raw hashes per `SN-P11` and `specs/sn.md` §5) to `stdout`, writes error text to `stderr`, and exits `2`. The host application `Sharbh` and SSH-signed Git history own durable audit storage—never ephemeral `target/sn-cache/`.

### Single-Entry Codegen and Opt-In Multi-TU Fault Telemetry

1.  **Single-entry emission with direct early return (`Backend Tier 1` and `Backend Tier 2`):**
    *   Emit one function definition per `.sn` function with zero unused `static sn_inner_<fn>` wrappers. Keep `abi/*.h` byte-identical (omitting `@no_trap` comments) and `SRX_ABI_VERSION 1u` unchanged (`G16`).
    *   Every `requires ... else <err>` guard emits a direct `return <err>;` before body execution, on initial yielding entry (`state == 0`) only (never on coroutine resume), before `Frame_<fn>` dispatch, and bypassing the shared `ensures` (`sn_ret`) epilogue in both backends.
    *   Plain `requires` and all `ensures` clauses erase under `--contracts=erase` and check only under host `--contracts=trap`.
2.  **Canonical `SnFaultKind` superset table:**
    *   Keep Rust `crates/sn-base/src/math.rs::TrapKind` untouched (implicit `0..=6`, 7 variants aligned with `specs/wasm.md:40`). Define `SnFaultKind` as a fixed `u8` superset (`1..=11`, exact names and discriminants in `DetailedRange` Phase B), mapping `1..=7` 1-for-1 to `TrapKind` plus `8=RequiresFailed`, `9=EnsuresFailed`, `10=InvalidState` (unreachable yielding `emit_state_dispatch` arms), and `11=TryUnwrap` (mismatched `Expr::Try` arms). Codes `1..=3` remain reserved for `TrapKind` parity (default `+`, `-`, `*` stay modular wrapping).
3.  **Standalone inline default and opt-in platform trap sink (`G7`):**
    *   Keep inline trapping as the **default** so emitted C11 compiles without a board shim under `-std=c11 -pedantic-errors -Werror` (MSVC `/std:c11 /W4 /WX /permissive- /fp:strict`) with zero unused-symbol warnings.
    *   Provide an **opt-in platform trap sink** (default on `--profile rp2350`) calling one shared platform function per binary (plus an opt-in helper emitter for single-TU tests). Test harnesses (`cargo xtask sn-diff`, `G10`) attach direct structured hooks.
    *   On freestanding `RP2350`, trap handling splits cleanly between **trap time** (`sn_platform_trap` atomically latches a `16 B` `.noinit` SRAM record—magic tag, two `32`-bit payload words, checksum—with Core 0 / Core 1 first-fault-wins arbitration, then halts/triggers watchdog) and **boot time** (startup checks `WATCHDOG_REASON` / `POWMAN` clear-on-read plus magic/checksum to accept or discard the record).
    *   The two `32`-bit payload words pack `(24-bit module tag | 8-bit fault kind)` and `(24-bit function tag | 8-bit local site index)`—a `48`-bit namespace with `255` sites per function under `--trap-sink=platform` only (inline mode has no site cap). Tags truncate `SHA-256` of canonical module/function paths. Package emission hard-fails on collisions (never rehashes). Manual multi-TU links of separate single-TU outputs rely on `map-trap --map-dir`.
    *   Record per-site entries in `.map.yaml`, expose `map-trap --map-dir` (failing closed on duplicate tags or mixed profiles), and redact diagnostic text via `K-INV-12` while keeping fail-closed secret rejection on source maps.
4.  **Inspection telemetry and `wave4/stage2/*.sn` deferral:**
    *   Add `@no_trap`, `requires ... else`, and checked-trap-site counts to `graph --json` and `budget --json` only (`check --json` emits per-error JSONL with empty output on success).
    *   Make no extra `CasLeasePod` layout change in `v0.3.0` beyond `Phase 0`. Defer full compiler mirroring into `wave4/stage2/*.sn` to `t-v04-selfhost` (`v0.4.0`).

--------------------------------------------------------------------------------

## Alternatives Considered

### Alternative A: Rattle-Style Dependent Types and Cubical Proof Assistant (`AnTT`)

*   **Pros:** Proves functional specifications end-to-end and eliminates runtime bounds checks when proofs succeed.
*   **Cons:** High proof-authoring overhead for local `7B`–`14B` models ([principles/soundness.md](../principles/soundness.md)), requires self-hosting a proof kernel (`G8`), and threatens `G1` `p99 <= 100 ms`.
*   **Reason for Rejection:** Incompatible with local-agent `G2` requirements, `G1` latency budget, and `v0.4.0` `G8` self-hosting scope.

### Alternative B: SSA CFG + Relational Prover Inside `Check Tier 0` (and `sn_inner_<fn>` Check Elision)

*   **Pros:** Discharges relational bounds inside `srx-sn check` and elides internal precondition checks on verified call sites.
*   **Cons:** Duplicates `Verify Lane V1` in [design/rfc-contracts-verify.md](./rfc-contracts-verify.md), expands `v0.4.0` `G8` self-hosting scope, emits unused `sn_inner_<fn>` wrappers, and conflicts with zero-elision `G9` rules.
*   **Reason for Rejection:** Keep static proving out-of-process in `crates/sn-verify` with zero codegen elision and single-entry emission.

### Alternative C: Requiring `else <err>` on `ensures` Inside `@no_trap` Functions

*   **Pros:** Makes `requires` and `ensures` syntactically uniform inside `@no_trap`.
*   **Cons:** Reports internal bugs as caller errors and forces scalar `RP2350` helpers to return dummy fallback values.
*   **Reason for Rejection:** Restrict `else <err>` to `requires` on non-`Unit` functions; check plain `ensures` via host `--contracts=trap` and `cargo xtask sn-diff`.

### Alternative D: Switching Default `+`, `-`, `*` from Modular Wrapping to Trap-on-Overflow

*   **Pros:** Rules out silent wrap-around on plain arithmetic operators without checked helpers.
*   **Cons:** Breaks existing `c11.rs` tests and `wave4/stage2/{lexer,checker}.sn` polynomial hashes, requires new wrapping operators, and raises annotation friction (`G2`).
*   **Reason for Rejection:** Keep `+`, `-`, `*` modular wrapping and use `sn-base::math::trap_*_u64` when overflow detection is needed.

### Alternative E: Override Flag on `cas-patch` + `target/sn-cache/audit.jsonl`

*   **Pros:** Allows one-click contract edits through `cas-patch` with a local log file.
*   **Cons:** Breaks fail-closed `cas-patch --lock-contracts`, adds a shell-agent bypass flag, and puts audit logs inside LRU-evicted `target/sn-cache/`.
*   **Reason for Rejection:** Keep `cas-patch --lock-contracts` fail-closed; `Sharbh` and SSH-signed Git history own durable audit trails.

### Alternative F: Per-TU `.bss` Fault Globals or Unconditional `extern` Platform Sink

*   **Pros:** Per-TU `.bss` stays standalone; unconditional `extern` avoids a mode flag.
*   **Cons:** `CRT` zeroes `.bss` on watchdog reset, non-`static` globals collide on link, and unconditional `extern` breaks standalone `-Werror` C11 compilation without a board shim.
*   **Reason for Rejection:** Keep standalone inline trapping as default and enable the platform trap sink via explicit flag (default on `--profile rp2350`).

### Alternative G: Dormant `requires`/`ensures` on `extern fn` in `v0.3.0`

*   **Pros:** Lets `FoundationBridge` declarations carry contract syntax before a static prover exists.
*   **Cons:** Emits zero runtime checks and has no `Check Tier 0` prover, reintroducing unchecked contracts.
*   **Reason for Rejection:** Allow only `@allow_secret`, `@trusted_extern`, and `@no_trap` on `extern fn` in `v0.3.0`.

### Alternative H: Sequential Fault IDs or `8 B` Unvalidated `.noinit` Record

*   **Pros:** Sequential IDs eliminate hash collisions; an `8 B` `.noinit` struct saves `8 B` of SRAM.
*   **Cons:** Sequential IDs shift sibling trap IDs when functions are added/reordered; `8 B` leaves `0` bits for cold-boot magic/checksum validation.
*   **Reason for Rejection:** Truncated `SHA-256` `24 + 24` tags preserve sibling-ID stability, and `16 B` `.noinit` eliminates phantom cold-boot faults.

### Alternative I: Forbidding `@no_trap` on `extern fn` Completely

*   **Pros:** Removes the `@trusted_extern` soundness assumption entirely.
*   **Cons:** Blocks `RP2350` kernels from calling board MMIO or verified C leaf drivers directly without trapping wrappers.
*   **Reason for Rejection:** Keep `@trusted_extern @no_trap` explicit and human-approval gated via `FixKind::CapabilityChange`.

### Alternative J: `Result`-Only `Err(...)` Sugar vs. Full Return-Type `<err>`

*   **Pros:** `Err(...)` sugar makes `requires ... else` slightly shorter on `Result<T, E>` functions.
*   **Cons:** Excludes flat C-ABI error `POD` returns required by `abi/*.h` seams (`CUJ 1`) and `Option<T>` helpers.
*   **Reason for Rejection:** Allow any pure fallback expression matching the enclosing non-`Unit` return type.

--------------------------------------------------------------------------------

## Risks & Mitigations

| Risk / Failure Mode | Impact | Limit / Trigger | Mitigation |
| :--- | :--- | :--- | :--- |
| `@trusted_extern @no_trap` foreign symbol traps at runtime | Breaks `@no_trap` soundness on `RP2350`. | Any unverified C symbol marked `@trusted_extern @no_trap`. | Gate additions/edits in `cas-patch --lock-contracts` via `Sidecar` `extern_attrs_hash` (`FixKind::CapabilityChange`, `requires_human_approval: true`). |
| Cold-boot garbage or dual-core tear in `.noinit` RAM | Phantom or corrupted fault IDs after power-on or Core 0/1 race. | Cold boot (non-watchdog reset) or concurrent traps on `RP2350`. | Trap-time atomic `16 B` `.noinit` latch (magic + checksum, first-fault-wins) plus boot-time `WATCHDOG_REASON` / `POWMAN` clear-on-read validation. |
| `24`-bit tag birthday collision or `255`-site/fn cap | Build failure in large packages or trap-heavy functions. | `~4,096` modules/fns (`24`-bit) or `> 255` sites/fn under `--trap-sink=platform`. | Hard-fail on collision (never rehash); emit split hint at `> 255` sites; use `map-trap --map-dir` for manual multi-TU links. |
| Returning test hook on non-`_Noreturn` `sn_platform_trap` | Inline bounds checks fall through to out-of-bounds access. | Test hook returns normally instead of `longjmp`/`abort`/`_Exit`. | Require non-normal-return hooks in spec and tests; keep `_Noreturn` omitted to avoid ISO C11 §6.7.4 ¶8 UB if a test hook erroneously returns. |
| Shell agent bypasses `cas-patch --lock-contracts` | Unauthorized edit to `@no_trap` or `requires ... else`. | Agent has raw file-write plus `cas-index` shell access. | Enforce `Sharbh`/`Cedar` tool denial for raw writes and `cas-index`; rely on SSH-signed Git review. |
| Early-return `requires ... else` timing oracle or conservative `@no_trap` friction | Timing leak on `@crypto_leaf`-adjacent inputs; extra retries for `7B`–`14B` models. | Secret-derived seam inputs or idiomatic safe patterns outside `O(AST)` rules. | Document timing-oracle rule for `@crypto_leaf @no_trap` (excluded from `Backend Tier 1` C11; no `check --json` warning channel added); ban `Secret<T>` in guards (`SN-INV-01`); emit actionable `SN_NO_TRAP_VIOLATION` hints. |

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Security & Privacy (`SN-P01`, `SN-P02`, `SN-INV-01`, `G17.6` secret/no-leak gate, `K-INV-12`):**
    *   `requires ... else <err>` inherits `Phase 0` purity (`! {}`) and `SN-INV-01` checks, rejecting `Secret<T>` and `@crypto_leaf` C11 contract lowering.
    *   Diagnostics, `cas::format_diagnostic_jsonl` (`delta` field included), and `map-trap` redact secret spans via `K-INV-12`. Source-map checks fail closed on unredacted leaks.
    *   `crates/srx-sn` keeps `#![forbid(unsafe_code)]`, zero external Cargo dependencies, and zero `z3-sys` linkage (`SN-AF-012`).
*   **Performance, Memory & Token Budgets (`G1`, `G2`, `G5`, `G15`):**
    *   `O(AST)` `@no_trap` checks (`O(1)` callee lookup) keep warm `Check Tier 0` `p99 <= 100 ms` on `10k LOC` (`G1`).
    *   `RP2350` static SRAM stays `<= 256 KiB` (`G5`). `ensures` erase to `0 B`. Each `requires ... else <err>` emits one inline branch/return (`0 B` static SRAM). The platform shim owns one `16 B` `.noinit` record.
    *   `STDLIB_INDEX_YAML` stays `<= MAX_STDLIB_INDEX_TOKENS` (`2,000`, `G15`). Measured baseline is `1,810` bytes (`<= 600` estimated subword tokens); expected delta is `< 80` tokens.
*   **Rollout, Backward Compatibility & Determinism (`G8`, `G10`, `G16`):**
    *   Existing `@allow_secret extern fn` declarations and unannotated modules compile unchanged with byte-identical `abi/*.h` layouts (`SRX_ABI_VERSION 1u`, `G16`).
    *   `Sidecar` `schema v3` invalidates `v2` caches and prompts `srx-sn cas-index`.
    *   `Backend Tier 1` (ISO C11) and `Backend Tier 2` (`WASI 0.3`) share identical `SnFaultKind` `u8` discriminants and `requires ... else <err>` order (`0` divergences across `10,000` `G10` fuzz programs).
    *   `v0.3.0` keeps `wave4/stage2/cas.sn` unchanged; `wave4/selfhost` (`G8`) mirrors the full compiler logic for `SHA-256(Stage 2a) == SHA-256(Stage 2b)` across 3 OSes.

--------------------------------------------------------------------------------

## Additional Resources

*   [design/rfc-contracts-verify.md](./rfc-contracts-verify.md) — Implemented `Phase 0` contract hygiene, `cas-patch --lock-contracts`, and `cargo xtask sn-diff`.
*   [design/rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md) — Implemented `Verify Lane V1` pure-Rust interval and difference-bound prover (`crates/sn-verify`).
*   [design/rfc-blood-matrix.md](./rfc-blood-matrix.md) — Landed `Phase 0` `edit-CAS` `schema v2` byte-span leases, `File::lock()`, and `K-INV-12` redaction.
*   [dossiers/rattle/README.md](../dossiers/rattle/README.md) — Peer analysis of `anthropics/rattle` + `AnTT`.
*   [specs/sn.md](../specs/sn.md), [specs/abi.md](../specs/abi.md), [specs/memory.md](../specs/memory.md), [specs/wasm.md](../specs/wasm.md) — Normative compiler, ABI, memory, and `WASI 0.3` contracts.
*   [features/freeze.md](../features/freeze.md), [features/wishlist.md](../features/wishlist.md), [DEFERRED.md](../DEFERRED.md) — Frozen features, wishlist, and gap register.
*   [principles/soundness.md](../principles/soundness.md), [principles/determinism.md](../principles/determinism.md), [principles/agentic.md](../principles/agentic.md) — Constitutional soundness, determinism, and agent-ergonomics principles.

## Future Improvements

*   **Post-`v0.2.0`/`v0.4.0` Static Verification (`crates/sn-verify`):** All relational interval checking (`Verify Lane V1`) and optional out-of-process `cvc5` SMT verification (`Verify Lane V2`, `SN-W-05`) stay inside workspace-excluded `crates/sn-verify` ([design/rfc-contracts-verify.md](./rfc-contracts-verify.md)). Neither lane elides `Backend Tier 1` runtime checks or enters the `G8` self-hosting closure.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Prerequisites (Outside This RFC)

1.  **Landed prerequisites on `main`:**
    *   `Phase 0` ([design/rfc-contracts-verify.md](./rfc-contracts-verify.md), **Implemented**): `c11::ContractMode { Erase, Trap }`, `c11::C11Options`, `c11::emit_c11_with_options`, `cas::CasError::ContractLocked(Box<Diagnostic>)`, `cas::CasError::CandidateCheckFailed`, `cas::validate_locked_candidate`, `cas-patch --lock-contracts`, and stateless `cargo xtask sn-diff`. (`cas::SIDECAR_SCHEMA_VERSION` stayed at `2`.)
    *   `Verify Lane V1` ([design/rfc-verify-lane-v1.md](./rfc-verify-lane-v1.md), **Implemented**): isolated `crates/sn-verify`.
    *   `SN-DEF-005` (**Implemented**): native `.sn` packages in `stdlib/sn-base` and `stdlib/sn-sys`.
    *   `Backend Tier 2` (**Implemented**): `crates/srx-sn/src/wasm.rs` and `specs/wasm.md:40` aligned on 7-variant `TrapKind`.
    *   `wave4/selfhost` (**Implemented**): pure-`.sn` self-hosting compiler baseline (`G8`).
2.  **Still-open standalone `v0.1.0` bug fixes:** Fix width-accurate shift traps (`c11.rs:521, 529` still check `>= 64u`) and `FixKind::requires_human_approval()` delegation (`inspect.rs:485` still hardcodes `!auto_fixable`).

Note: Anchor implementation edits by symbol name (for example `c11::C11Options`, `cas::apply_batch_patch`, `inspect::render_fix_plan_json`); raw line numbers shifted across upstream commits.

Do not modify these protected manifests: `.srx/gates.yaml` (`18 + 7` gates), `.srx/c11-toolchains.yaml` (`6` toolchains), `crates/srx-sn/bench/llm/tasks.yaml` (`30` tasks), `features/freeze.md` (`SN-FF-001`..`SN-FF-032`), `crates/sn-base/src/math.rs::TrapKind` (`7` variants), and `principles/*.md`.

### Phase A — Frontend, Monomorphization, Package Hygiene, and `G2`/`G15` Grammar

#### 1. `crates/srx-sn/src/frontend.rs` (Modify)
*   Add `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct ItemAttrs { pub is_allow_secret: bool, pub is_crypto_leaf: bool, pub is_no_trap: bool, pub is_trusted_extern: bool }`. Replace `FnDecl.is_crypto_leaf` (`frontend.rs:541`) and `ExternDecl.allow_secret` (`frontend.rs:591`) with `attrs: ItemAttrs`.
*   Add `pub origin_module: String` on `FnDecl` (populated from `lm.module_path` in `pkg.rs`; defaults to `module.file` in single-file parsing).
*   Update `parse_fn` (`frontend.rs:1709`, called from `parse_impl` at `1363`) and `parse_extern` (`1782`) to take `ItemAttrs` instead of `bool`. Add `TokKind::At` to `sync_item` (`1585-1607`) so recovery stops on attributes.
*   Update `Parser::parse_module` (`1414`) and `Parser::parse_impl` (`1332`) to parse repeatable `@<ident>` prefixes (`@allow_secret`, `@crypto_leaf`, `@no_trap`, `@trusted_extern`). Reject duplicate and unknown names with `SYN_ATTR` (`FixKind::Mechanical`). Allow `@crypto_leaf` and `@no_trap` on `fn` and `impl` methods. Allow `@allow_secret`, `@trusted_extern`, and `@no_trap` on `extern fn`. Reject attributes on structs, enums, interfaces, impls, consts, and uses.
*   Extend `Contract` (`frontend.rs:213`) with `pub fallback: Option<Expr>`. Parse optional `else <err>` on `requires` clauses only. Reject `else` on `ensures` and reject `requires`/`ensures` on `extern fn` with `SYN_CONTRACT_FALLBACK` (`FixKind::Mechanical`). Keep `self.allow_struct_lit = false`. Require parentheses around flat `POD` literals and `if ... else` expressions.
*   Update `fmt_fn_decl` (`2613-2644`) and `format_module` (`2545-2560`) to emit `@<ident>` attributes in alphabetical order and format `requires <cond> else <err>` with single spaces.

#### 2. `crates/srx-sn/src/mono.rs` and `crates/srx-sn/src/pkg.rs` (Modify)
*   In `mono.rs`, preserve `ItemAttrs` and `origin_module`. Update `needs_monomorphization` (`206`) and `expr_has_generics` to inspect `c.fallback`. Update `subst_expr`, `instantiate_fn` (`520-533`), and the worklist drain loop (`1693-1695`, `for ct in &mut f.contracts`) to substitute and rewrite `ct.fallback` alongside `ct.expr`. Set `attrs: ItemAttrs::default()` in `dispatch_fn_decls.push` (`1584-1599`). Carry `self_subst` (`1419`) from `impl_fn_decls` (`1494`) into `ctx.fn_queue` (`1673-1675`) so `Self` resolves inside `impl` method contracts.
*   In `pkg.rs`, update `collect_module_refs` (`551-557` for `impl` methods, `569-578` for `functions`) and `load_package` (`1064-1100`, not `AstRewriter`) to traverse and rewrite `m.contracts` (`expr` and `fallback`) for both `functions` and `impl` methods. Set `origin_module` from `lm.module_path`. In `seen_externs` (`1054-1063`), fail closed with `SYN_ATTR` when two modules declare conflicting attributes for the same `extern fn`.

#### 3. `crates/srx-sn/src/guide.rs` (Modify)
*   Replace `crypto_attr` (`guide.rs:64`) in `LLGUIDANCE_EBNF` with `fn_attr: "@" ("crypto_leaf" | "no_trap")` (on `fn_def` and the `impl` method rule) and `extern_attr: "@" ("allow_secret" | "trusted_extern" | "no_trap")` (on `extern_fn_def`).
*   Extend `requires` to `requires contract_expr ("else" contract_fallback_expr)?`. Define `contract_fallback_expr` as `contract_expr` without `result`. Keep `ensures` without `else` and `extern_fn_def` without contracts.
*   Update `validate_ebnf_grammar` (`guide.rs:234`; token list at `360-412`, replacing `"\"crypto_leaf\""` at `388`) to assert `"\"allow_secret\""`, `"\"no_trap\""`, `"\"trusted_extern\""`, and `contract_fallback_expr`.
*   Add `@no_trap`, `requires ... else <err>`, `arr_get`, and `slice_get` to `STDLIB_INDEX_YAML` (`trap_*_u64` is already at `guide.rs:45`). Confirm `guide::estimate_token_count` (`guide.rs:176`, `max(subwords, bytes.div_ceil(4))`) remains `<= MAX_STDLIB_INDEX_TOKENS` (`2,000`). Optionally replace stale `"Stage 1 C11"` text at `guide.rs:24, 38, 56`.
*   **Phase A Checkpoint:** `cargo test -p srx-sn` passes frontend, mono, pkg, and guide tests.

### Phase B — Shared Fault Enum and `Check Tier 0` `@no_trap` Lint

#### 4. `crates/srx-sn/src/fault.rs` (Create) and `crates/srx-sn/src/lib.rs` (Modify)
*   Expose `pub mod fault;` in `crates/srx-sn/src/lib.rs:9-17`.
*   Define `#[repr(u8)] pub enum SnFaultKind` (with `as_u8(self) -> u8`, `from_u8(v: u8) -> Option<Self>`, and `as_str(self) -> &'static str`) shared by `Backend Tier 1` and future `sn-emit-wasm`:
    *   `1 = AddOverflow`, `2 = SubUnderflow`, `3 = MulOverflow`, `4 = DivByZero`, `5 = DivOverflow`, `6 = ShiftRange`, `7 = Bounds`, `8 = RequiresFailed`, `9 = EnsuresFailed`, `10 = InvalidState` (unreachable yielding `emit_state_dispatch` at `c11.rs:1605, 1625, 1634`), `11 = TryUnwrap` (mismatched `Expr::Try` at `c11.rs:3147, 3180`).
*   Leave `crates/sn-base/src/math.rs::TrapKind` (`11-19`, implicit `0..=6`, 7 variants) untouched.

#### 5. `crates/srx-sn/src/ir.rs` (Modify)
*   Replace `ExternIr.allow_secret` (`ir.rs:459`) and `FnIr.is_crypto_leaf` (`ir.rs:510`) with `attrs: ItemAttrs`. Add `origin_module: String` on `FnIr` and `fallback: Option<Expr>` on `ContractIr` (`ir.rs:471`).
*   Validate `Contract.fallback` against `fn_ret_ir` (not `IrTy::Bool` at `ir.rs:1408-1417`). Emit `SN_CONTRACT_UNIT_FALLBACK` (`FixKind::Mechanical`) on `IrTy::Unit`, and `SN_CONTRACT_FALLBACK_TYPE` (`FixKind::Mechanical`) on type mismatch. Reuse the pure `! {}` zero-`Yield` and `SN-INV-01` validators; reject borrows in return (`SN-MEM-01`); allow read-only `&`/`&mut` parameters in guards; allow `else Ok(default)` matching `FnIr.ret_ty`.
*   Merge `c_callees` (`ir.rs:1367-1385`) from `c.expr` and `c.fallback` into `callees` and `dep_edges`.
*   Enforce `@trusted_extern` on any `@no_trap extern fn` with `SN_NO_TRAP_EXTERN_TRUST` (`FixKind::CapabilityChange`). Reject plain `requires` on `@no_trap` with `SN_NO_TRAP_REQUIRES_ELSE` (`FixKind::Mechanical`). Allow plain `ensures` on `@no_trap`. (Stateful approval gating for new or changed `@trusted_extern` runs in `cas-patch --lock-contracts`, Phase C.)
*   Implement the linear `O(AST)` `@no_trap` lint over `Contract.expr`, `Contract.fallback`, and function bodies (skip plain `ensures`):
    *   Run a linear pre-scan collecting all root identifiers targeted by `Stmt::Assign`, `Stmt::IndexAssign` (`frontend.rs:365-370`, also walk `index` and `value` for traps), and `Expr::Borrow { is_mut: true, .. }` (peeling nested `Field`/`Index` targets). Exclude those bindings from facts function-wide to block loop back-edge mutations.
    *   Key facts strictly by **`BindingId(u32)`** allocated per lexical binder. Push a scope frame on block entry and pop on exit to restore shadowed outer facts.
    *   Seed facts from top-level `requires <param> <op> <lit|const> else <err>` guards (split `&&` conjunctions, fold integer literals / `UnOp::Neg` / cross-module `ConstIr` in `module.consts` of matching signedness, normalize flipped operands). Never activate a guard inside its own condition or `else` fallback. Also seed unmodified local unsigned `let x = e & M` or `let x = e % K` bindings when **both** `e` and the binding type are unsigned (`U8|U16|U32|U64`). Exclude `||`, copy propagation (`let y = x`), and struct-field guards in `v0.3.0`.
    *   Allow rules (emit `SN_NO_TRAP_VIOLATION`, `FixKind::Mechanical`, on violation):
        *   Modular `+`, `-`, `*`, bitwise, logical, and comparison operators.
        *   Exact post-mangling allowlist matching `origin_module` in `{"sn_base::math", "sn_base"}` for `trap_add_u64`, `trap_sub_u64`, `trap_mul_u64`, `trap_div_u64`, `trap_rem_u64`, `trap_add_i64`, `trap_sub_i64`, `trap_mul_i64`, `trap_div_i64`, `trap_rem_i64`, `wrap_add_u64`, `wrap_sub_u64`, `wrap_mul_u64`, `arr_get`, and `slice_get` (`t-v02-sn-stdlib`).
        *   Callees marked `@no_trap` (`O(1)` lookup).
        *   Division and remainder with non-zero literal divisors (signed `/` and `%` exclude `-1` unless the numerator literal is not `T::MIN`).
        *   Unsigned division and remainder with parameter guarded `!= 0`.
        *   Signed division and remainder guarded `> 0`, divisor `!= 0 && != -1`, or divisor `!= 0` with numerator literal `!= T::MIN`.
        *   Shifts masked or guarded to `< lhs_bit_width`.
        *   Fixed-array `[T; N]` indexing per §3 (including `for i in 0..K` with literal or `ConstIr` `K <= N`; reject unchecked indexing when `N == 0` unless unreachable unsigned `< 0`).
        *   Error propagation `?` when `E_inner == E_outer`.
*   Update `sig_text` (`ir.rs:1857-1873`, replacing `leaf={}` with `attrs={attrs_csv}` using sorted bare names, empty if none), `dep_env_hash` (`2178` for `ex.attrs`), `collect_expr_named_types` (`2186-2188`), and `canonical_contracts` (`4615-4628`) to include sorted `ItemAttrs` and `Contract.fallback`. Compute `ModuleIr.extern_attrs_hash` as `SHA-256` over `externs` sorted by `name` with lines `"{name}|{attrs_csv}|{params_csv}|{ret_ty}|{effects_csv}\n"` (bare sorted attrs, `name:ty.mangle()`, `ret_ty.mangle()`, sorted effect names; empty sentinel: `"externs:empty\n"`). Add `pub no_trap_fns: usize`, `pub requires_guard_fns: usize`, and `pub trap_sites_checked: usize` on `ModuleIr`.
*   **Phase B Checkpoint:** `cargo test -p srx-sn` passes `@no_trap` and `Contract.fallback` IR tests.

### Phase C — `edit-CAS` `schema v3` and CLI Wiring

#### 6. `crates/srx-sn/src/cas.rs` and `crates/srx-sn/src/main.rs` (Modify)
*   Advance `SIDECAR_SCHEMA_VERSION` from `2` (`cas.rs:16`) to **`3`** to invalidate `schema v2` caches. Add `pub extern_attrs_hash: String` to `Sidecar` and update `build_sidecar`, `render_sidecar_yaml`, and `parse_sidecar_yaml`. Add `pub contract_hash: String` on `FunctionLease` if absent alongside `sig_hash`.
*   Define `pub struct ContractLockViolation { pub diag: Diagnostic, pub handle: String }` and evolve `CasError::ContractLocked(Box<Diagnostic>)` (`cas.rs:76`) to `CasError::ContractLocked(Vec<ContractLockViolation>)`. Add `pub fn apply_batch_patch_with_config(cache_dir: &Path, sidecars: &BTreeMap<PathBuf, Sidecar>, ops: &[PatchOp], lock_contracts: bool, config: &CompileConfig) -> Result<(), CasError>` (keep `apply_batch_patch` wrapping `lock_contracts = false` and `&CompileConfig::default()`). Under `lock_contracts == true`, inspect `PreparedFile.merged_content` with `config`, emitting `"CONTRACT_LOCKED"` (`"@fn:k"`, `fix_kind: "contract_change"`) on `contract_hash` mismatch and `"EXTERN_ATTRS_LOCKED"` (`"@file"`, `fix_kind: "capability_change"`) on `extern_attrs_hash` mismatch.
*   In `main.rs`, pass the parsed `--profile` `CompileConfig` into `cas::apply_batch_patch_with_config`. Update **both** call sites (`--batch-manifest` and single-op): on `CasError::ContractLocked(violations)`, sort by `handle`, print one `cas::format_diagnostic_jsonl` line per violation (reusing key `"h"`) to **`stdout`**, print summary text to **`stderr`**, and exit `2`.
*   Add `--trap-sink=inline|platform` (default: `inline`; default for `--profile rp2350`: `platform`; explicit `--trap-sink=inline` overrides for tests) and `--emit-trap-shim` to `emit-c11` and `pkg-emit-c11`, setting the new fields on `c11::C11Options` (`c11.rs:111-114`). Print `c11::emit_c11_with_options` `Vec<Diagnostic>` errors before exiting `1` (do not discard via `.map_err(|_| ...)`).
*   In `main.rs::cmd_map_trap`, add `--map-dir <dir> --fault <hex> --site <hex>`:
    *   Reject combining `--map` with `--map-dir` (exit `3`). Accept optional `0x`/`0X`, case-insensitive, strict `u32` hex.
    *   Scan top-level `*.map.yaml` sorted lexicographically. Run fail-closed `c11::scrub_source_map_for_diagnostics` on raw YAML first, then `c11::redact_secret_spans` on formatted output.
    *   On match, decode `fault_name` from `SnFaultKind::from_u8((fault_word & 0xFF) as u8)` (handles dual-fault `fault_kind: 0` entries) and print `"{file}:{line}:{col} fn={fn_name} fault={fault_name} site=0x{site_id:08X} body_hash={body_hash}"` to `stdout`.
    *   Exit `1` on missing site, scrub error, mixed `profile:` header, duplicate `mod_tag_24` across distinct `module_path`s, or duplicate `(mod_tag_24, fn_tag_24)`. Exit `3` on CLI argument, IO, or hex parse error. Exit `0` on match.
*   **Phase C Checkpoint:** `cargo test -p srx-sn` passes `schema v3` `cas-patch` (`--batch-manifest` + single-op) and `map-trap --map-dir` tests.

### Phase D — `Backend Tier 1`, `Backend Tier 2`, Inspection JSON, and `RP2350` Trap Shim

#### 7. `crates/srx-sn/src/c11.rs`, `crates/srx-sn/src/wasm.rs`, and `crates/srx-sn/src/inspect.rs` (Modify)
*   Add `pub enum TrapSink { Inline, Platform }` and extend existing `c11::C11Options` (`c11.rs:111-114`, which already carries `contract_mode: ContractMode` and `target_profile: TargetProfile`) with `pub trap_sink: TrapSink` and `pub emit_trap_shim: bool`. Reuse existing `c11::emit_c11_with_options` (`c11.rs:231`) and keep `emit_c11` defaulting to `ContractMode::Erase`, `TrapSink::Inline`, `TargetProfile::HOST`, `emit_trap_shim: false`. Add `pub trap_shim_c: Option<String>` on `C11Artifacts`, populated from an inline `HOST_TRAP_SHIM_C` constant in `c11.rs` (calling `abort()`) when `emit_trap_shim` is `true`; `write_artifacts` writes `<out_dir>/sn_trap_runtime.c` when `Some`.
*   In `emit_c11` (`c11.rs:239-243`), scan `c.fallback` alongside `c.expr` via `scan_expr_for_crypto_token` / `scan_stmts_for_crypto_token` (`c11.rs:108-194`).
*   Follow this 5-step sequence in `emit_fn_impl` when `f.has_yield` is `true` (`c11.rs:1068-1122`):
    1.  Bind parameters as `name -> (sn_v_{name}, ty)` in `ctx.scopes`. Call `ctx.ensure_body_ty(&f.ret_ty)` for `requires ... else <err>` literals.
    2.  Emit `requires ... else <err>` (regardless of `--contracts` mode, top-to-bottom short-circuit, direct `return <err>;` bypassing `Frame_<fn>` and `ensures`) and plain `requires` (`--contracts=trap`). `Backend Tier 1` runs Step 2 once before local `Frame_<fn>` setup; future resumable entry points and `Backend Tier 2` run Step 2 only when `state == 0`.
    3.  Zero-initialize `Frame_<fn>` and copy `sn_v_{name}` into `param_slots`.
    4.  Overwrite `ctx.scopes` with `param_slots` (`sn_frame.<slot>`).
    5.  Lower `f.body` and `emit_state_dispatch`.
*   Buffer function bodies first to track `used_helpers` (transitively marking `sn_memcpy` for `sn_u64_to_i64` / `sn_pun_u64`) and `has_trap_site`. Any trapping arithmetic/shift helper or `emit_state_dispatch` sets `has_trap_site = true` transitively. Prepend only referenced helpers and `#include <stdlib.h>` / `<string.h>` under `__STDC_HOSTED__` **before** computing `prefix_lines` (`c11.rs:592`). Remove unconditional `(void)sn_*;` casts (`c11.rs:1055-1066`) and unconditional helpers (`c11.rs:382-497`).
*   Helper signatures and call sites:
    *   `TrapSink::Inline` keeps 2-argument helpers (`sn_div_u64(a, b)`, zero `-Wunused-parameter`).
    *   `TrapSink::Platform` emits `extern void sn_platform_trap(uint32_t fault_kind_word, uint32_t site_id);` without `_Noreturn` (prevents ISO C11 §6.7.4 ¶8 undefined behavior if a test hook returns). Platform hooks must not return normally (call `longjmp`, `abort`, or `_Exit`, or run inside a subprocess).
    *   Pass `(fault_kind_word, site_id)` to `sn_div_u64`, `sn_rem_u64`, `sn_shl_u64`, `sn_shr_u64` (plus `unsigned bit_width` for Prerequisite #3 shift widths) and return `0u` (add missing `return 0u;` to `sn_div_u64` / `sn_rem_u64`).
    *   Pass `(mod_word, site_id)` to `sn_div_i64` / `sn_rem_i64`, split checks at `c11.rs:456, 464`, emit `(mod_word & ~0xFFu) | 4u` (`DivByZero`) or `| 5u` (`DivOverflow`), and return `0`.
    *   Update all trap call sites: `emit_requires_checks`/`emit_ensures_checks` (`1809-1835`), `Stmt::IndexAssign` (`2040, 2059`), `emit_assign_op` (`2225-2285`), `lower_expr_expected` (`2424-2492`), `Expr::Try` (`3147, 3180`, using `TryUnwrap = 11`), `Expr::Index` (`3281, 3305`), and `emit_state_dispatch` (`1605, 1625, 1634`, using `InvalidState = 10`).
*   Compute `SHA-256` digest `d` over UTF-8 `origin_module` (`mod_tag_24`) and `"{origin_module}::{fn_name}"` (`fn_tag_24`). Set each tag to `u32::from_be_bytes([0, d[0], d[1], d[2]])`; replace `0` with `1`. Pack `fault_kind_word = (mod_tag_24 << 8) | (fault_kind & 0xFFu)` and `site_id = (fn_tag_24 << 8) | (local_idx & 0xFFu)` (`local_idx` in `1..=255`). Only `--trap-sink=platform` enforces the 255-site limit per function; reject functions over 255 sites with `C11_TRAP_SITE_LIMIT` (`FixKind::SplitRequired`) requiring a function split. Check `mod_tag_24` uniqueness across `origin_module` values before merging in `pkg-emit-c11`, and `fn_tag_24` uniqueness per translation unit; stop with an error on collision (do not rehash).
*   Advance `.map.yaml` `schema_version` from `1` to `2` (`c11.rs:598-610`), adding required `profile: "host"|"rp2350"` and `trap_sink: "inline"|"platform"`. Under `trap_sites:`, emit `mod_tag_24`, `fn_tag_24`, `local_idx`, `fault_kind`, `line`, `col` (decimal), `fault_kind_word`, `site_id` (`0x`-prefixed 8-hex-digit), and `file`, `fn_name`, `body_hash` (quoted strings). For dual-fault signed division and remainder sites, set `fault_kind: 0` with YAML comment `# runtime fault_kind_word & 0xFFu: 4=DivByZero, 5=DivOverflow`. Add `pub struct TrapSiteEntry { pub mod_tag_24: u32, pub fn_tag_24: u32, pub local_idx: u8, pub fault_kind_word: u32, pub site_id: u32, pub fault_kind: u8, pub file: String, pub line: u32, pub col: u32, pub fn_name: String, pub body_hash: String }`, `pub struct ParsedSourceMap { pub schema_version: u32, pub profile: String, pub trap_sink: String, pub file: String, pub source_hash: String, pub entries: Vec<SourceMapEntry>, pub trap_sites: Vec<TrapSiteEntry> }`, and `pub fn parse_source_map_v2_yaml(yaml: &str) -> Result<ParsedSourceMap, String>` while keeping `parse_source_map_yaml` (`c11.rs:3462-3533`) returning `entries:` only.
*   In `crates/srx-sn/src/wasm.rs` (`Backend Tier 2`), reuse `srx_sn::fault::SnFaultKind` (`1..=11`), emit identical top-to-bottom short-circuit `requires ... else <err>` order, and bypass `ensures` on guard failure (`G10` `0` divergences across `10,000` programs).
*   In `inspect.rs`, keep `"schema_version": 1`. Add `pub no_trap_fns: usize`, `pub requires_guard_fns: usize`, and `pub trap_sites_checked: usize` (counting all checked sites inside `@no_trap` functions including `requires` guards) to `FileBudget` and `CorpusBudget` (summing across `budget.files` in `compute_corpus_budget_with_params`). Emit those three fields at top level in **both** `render_graph_json` and `render_budget_json`, plus per-function `"is_no_trap"` beside `"is_crypto_leaf"`. Keep `check --json` as per-error JSONL only.

#### 8. `crates/srx-sn/probes/rp2350/sn_trap_rp2350.c` (Create)
*   Keep `crates/sn-sys` strictly pure `#![no_std]` `#![forbid(unsafe_code)]` Rust (`crates/sn-sys/src/lib.rs:3-4`).
*   Constants and layout (`16 B`): `SN_TRAP_MAGIC = 0x534E4654u` (`"SNFT"`); `checksum = fnv1a_32` over the 12 little-endian bytes of `(magic, fault_kind_word, site_id)` (seed `0x811C9DC5u`, prime `0x01000193u`). Place record with `#if defined(__GNUC__) || defined(__clang__)` `__attribute__((section(".noinit"), aligned(4)))` (plain `static` fallback on host mock builds).
*   Synchronization (portable across both `thumbv8m.main` and `riscv32imac`): use `<stdatomic.h>` `atomic_compare_exchange_strong` on `volatile _Atomic uint32_t sn_trap_lock` (`0 -> 1`).
*   **Trap time (`sn_platform_trap`):** Acquire lock, write `fault_kind_word`, `site_id`, `checksum`, then `magic` last (release barrier), disable interrupts, and spin in `while (1) {}` (or trigger watchdog reboot if enabled).
*   **Boot time:** Expose `int sn_trap_read_and_clear_boot_record(uint32_t watchdog_reason, uint32_t *out_fault_kind_word, uint32_t *out_site_id);`. The caller reads and clears hardware `WATCHDOG_REASON` / `POWMAN` once. If `watchdog_reason != 0`, `magic == SN_TRAP_MAGIC`, and checksum matches, copy outputs (when pointers are non-null), clear `magic = 0u` and `atomic_store_explicit(&sn_trap_lock, 0u, memory_order_release)`, and return `1`. Otherwise clear `magic = 0u` and `atomic_store_explicit(&sn_trap_lock, 0u, memory_order_release)`, and return `0`.
*   **Phase D Checkpoint:** `cargo test -p srx-sn` passes C11 emission, `.map.yaml` v2 parsing, `inspect.rs` JSON, and host-mock `sn_trap_rp2350.c` tests.

### Stage 2 Parity Note (Outside This File List)
*   **`crates/srx-sn/wave4/stage2/cas.sn` and `wave4/selfhost`:** Do not change `CasLeasePod` layout in `v0.3.0`. Sync `contract_hash` / `extern_attrs_hash` parity with `schema v3` inside `wave4/selfhost` when closing `G8` (`SHA-256(Stage 2a) == SHA-256(Stage 2b)`).

### Phase E — Conformance Tests, Specifications, ADR, and Plan Task

#### 9. `crates/srx-sn/tests/conformance.rs` (Modify)
*   Add parser, formatter, and EBNF tests:
    *   Repeatable sorted `@allow_secret`, `@crypto_leaf`, `@no_trap`, and `@trusted_extern` (including `@allow_secret extern fn` regression and `impl` methods).
    *   `requires ... else Err(...)`, `else Ok(default)`, and parenthesized `else (Pod { ... })`.
    *   Reject `else` on `ensures`, `requires ... else <err>` on `Unit`, `requires`/`ensures` on `extern fn`, and `@no_trap` on `extern fn` without `@trusted_extern`.
*   Add passing `@no_trap` tests: modular `+`, `-`, `*`; masked shifts; unsigned `(e & M)` and `(e % K)`; unmodified local unsigned masked or modulo bindings (`let idx: U8 = u & 255; buf[idx]` on `[T; 256]`); unsigned and signed entry facts (`&&` splitting, flipped operands, `ConstIr` bounds, `[T; 0]`); `for i in 0..K`; `arr_get`; `trap_div_u64`; plain `ensures`; and `@crypto_leaf @no_trap` (IR-legal, C11-rejected).
*   Add failing `@no_trap` tests: trapping `requires` conditions; self-referencing `requires b != 0 else Err(1 / b)`; `let idx: I8 = u & 255; buf[idx]` (wraps negative on `128..=255`); `let idx: U16 = u & 300; buf[idx]` on `[T; 256]`; `&mut` loop back-edge invalidation; shadowed bindings (`Stmt::Let`, `Stmt::ForRange`, `MatchArm`); signed `requires b != 0` division or remainder; signed single-bound `requires idx < N`; signed `%` and `&`; plain `requires` (missing `else`); unmasked shifts; unchecked indexing; non-`@no_trap` callees; `?` error mismatch; and `Secret<T>` in fallbacks (`SN-INV-01`).
*   Add C11, `edit-CAS`, and latency tests (test-only C harnesses may use `setjmp`/`longjmp` or subprocess `_Exit`; those calls remain banned in emitted C11):
    *   `requires ... else <err>` skipping `ensures` in both yielding (`state == 0` only) and non-yielding functions.
    *   Zero-trap-site module omitting `sn_trap`, `sn_platform_trap`, `<stdlib.h>`, and `<string.h>` under `-Werror`.
    *   Opt-in `--trap-sink=platform` and `--emit-trap-shim`; `sn_div_i64` / `sn_rem_i64` emitting `DivByZero` (`4u`) vs. `DivOverflow` (`5u`).
    *   `pkg-emit-c11` collision failure; `> 255` sites per function rejection in platform mode only (`C11_TRAP_SITE_LIMIT`).
    *   `map-trap --map-dir` duplicate-tag / mixed-profile failure and `K-INV-12` redaction (`G7`).
    *   `cas-patch --lock-contracts` `schema v3` rejection (both single-op and `--batch-manifest`) emitting `cas::format_diagnostic_jsonl` to `stdout` (`"h"`, `"contract_change"` / `"capability_change"`) and exit `2`.
    *   Extend `v_sn_03_ten_thousand_loc_check_runs_without_smt` with `@no_trap` and `requires ... else <err>` fixtures (`p99 <= 100 ms`, `G1`).

#### 10. Specifications, ADR, and Plan Task (Modify / Create)
*   `specs/sn.md` (Modify): Update §2 grammar (`fn_attr*`, `extern_attr*`, `contract_fallback_expr`, `requires ... else <err>`), §3 `@no_trap` rules and `SnFaultKind` (`1..=11`), and §5 `Sidecar` `schema v3`.
*   `specs/abi.md` (Modify): Document abort-free `requires ... else <err>`, inline and platform trap sinks, and `SRX_ABI_VERSION 1u` invariance (`G16`).
*   `specs/wasm.md` (Modify): Add `SnFaultKind` `u8` codes (`1..=11`, mapping `1..=7` to existing 7-variant `TrapKind`) and `requires ... else <err>` order (`G10`).
*   `adr/0007-seam-contracts.md` (Create) and `adr/README.md` (Modify): Record `v0.3.0` seam-contracts and `@no_trap` ADR with `ASD-STE100 Issue 9` headers (`schema v2 to schema v3` and `SnFaultKind` `1..=11` mapping over `TrapKind`; `ADR-0006` is `adr/0006-airgap-proximity.md`).
*   `plan/tasks/t-v03-seam-contracts.md` (Create) and run `cargo xtask plan sync`: Add `v0.3.0` task dependent on landed `Phase 0` and `SN-DEF-005` (verify frontmatter passes `cargo xtask plan check` and maps `G1`, `G2`, `G5`, `G7`, `G8`, `G9`, `G10`, `G15`, `G16`, `G17.6`).

### Verification Plan

*   **Compilation and Build:**
    *   `cargo fmt --all -- --check`
    *   `cargo clippy --workspace --all-targets -- -D warnings`
    *   `cargo build --workspace`
*   **Unit and Conformance Tests:**
    *   `cargo test --workspace` (covers all Phase A–E tests including host-mock `sn_trap_rp2350.c`).
    *   Extend `cargo test -p srx-sn v_sn_03_ten_thousand_loc_check_runs_without_smt` and run it with `@no_trap` and `requires ... else <err>` fixtures (`p99 <= 100 ms`, `G1`).
    *   Compile `crates/srx-sn/probes/rp2350/sn_trap_rp2350.c` as host mock with `cc -std=c11 -pedantic-errors -Wall -Werror` (and with `arm-none-eabi-gcc` / `riscv32-unknown-elf-gcc` when installed; skip bare-metal target compile when absent).
*   **Static Analysis, Docs, and Workspace Gates:**
    *   `cargo xtask docs check`
    *   `cargo xtask plan check`
    *   `cargo xtask agents check`
    *   `cargo xtask gates check`
    *   `cargo xtask site check`
    *   Verify protected files remain unchanged: `.srx/gates.yaml` (`18 + 7`), `.srx/c11-toolchains.yaml` (`6`), `crates/srx-sn/bench/llm/tasks.yaml` (`30`), `features/freeze.md` (`SN-FF-001`..`SN-FF-032`), `crates/sn-base/src/math.rs::TrapKind` (`7` variants), `principles/*.md`, and `guide::STDLIB_INDEX_YAML <= 2,000` tokens (`G15`).
*   **Sanitizers, Differential Fuzzing, MCU Budget, and Self-Hosting (`G5`, `G8`, `G9`, `G10`, `G16`):**
    *   Compile standalone (`--trap-sink=inline`) and multi-TU (`--trap-sink=platform`) C11 fixtures with `-std=c11 -pedantic-errors -Werror` on GCC and Clang, and with `/std:c11 /W4 /WX /permissive- /fp:strict` on MSVC. Run UBSan, ASan, and TSan on GCC and Clang, MSan on Clang, and ASan on MSVC (`G9`).
    *   Verify `RP2350` static SRAM `<= 256 KiB` (`G5`), `16 B` `.noinit` `SN_TRAP_MAGIC` / FNV-1a checksum / dual-core locking, and byte-identical `abi/*.h` layouts (`G16`).
    *   Run the `10,000`-program `Backend Tier 1` (C11) and `Backend Tier 2` (`WASI 0.3`) differential suite with `requires ... else <err>` and trap cases (`0` divergences, `G10`).
    *   **Deferred to `v0.4.0` (`t-v04-selfhost`, non-blocking for `v0.3.0`):** Verify `SHA-256(Stage 2a) == SHA-256(Stage 2b)` across macOS, Linux, and Windows once `t-v04-selfhost` mirrors the full compiler modules (`G8`).

## Implementation Verification Receipt

This section records the delivered commits and verification results for the Seam Contracts arc on `main`. See [CHANGELOG.d/20261224-seam-contracts.md](../CHANGELOG.d/20261224-seam-contracts.md) for release notes.

| Workstream | Commits | Verified Scope |
| :--- | :--- | :--- |
| Core RFC Phases A–E | `18c235f`, `e4c3c40`, `37569a0`, `30bd277`, `482e805` | Repeatable attributes, `requires ... else`, `O(AST)` `@no_trap`, `Sidecar` `schema v3`, `--trap-sink=platform`, `.map.yaml` `v2`, `sn_trap_rp2350.c`, specs, [ADR-0007](../adr/0007-seam-contracts.md), and [t-v03-seam-contracts.md](../plan/tasks/t-v03-seam-contracts.md). |
| Tooling, parity, and probes | `3f72ca2`, `49bb4c3`, `9644f57`, `3b79bea`, `54b5286`, `820dbb4` | `sn-lsp` integration, `G10` 10,000-program parity, fuzz-smoke coverage, `RP2350` and Blood probes with `sn_trap_rp2350.c` UBSan linkage, `wave1`/`wave3`/`wave4/stage2` modules, and 16 `@no_trap` helpers in `wave4/selfhost`. |
| Studio, site, and dossier | `d51b2bd`, `825fe99` | `sn-island` telemetry (`no_trap_fns`, `requires_guard_fns`) and presets (`safe_div`, `raw_div`), `/waves/invariants/` `SN_NO_TRAP_VIOLATION` proof, `/learn/contracts/` drill, and refreshed [dossiers/rattle/README.md](../dossiers/rattle/README.md). |
| Stdlib 100% proof | `b153183`, `5ac138b`, `32769b9`, `f2c4683`, `45d3e35`, `9bf233b` | `sn-base`, `sn-sys`, `prangri-core`, and `sharbh-core` reach 100% `@no_trap` and 100% `Proved` status with zero `unknown` and zero `refuted` obligations. |

### Verification Evidence

*   `cargo xtask verify stdlib --strict-no-trap` passes with 100% `Proved` obligations across all four stdlib packages.
*   `sn-verify` test suites pass for `V1` (`23/23`), `V2` SMT-LIB2 (`4/4`), `SARIF` (`3/3`), and 180-program soundness (`1/1`).
*   `cargo test --workspace` passes, including `G10` 10,000-program differential parity and `prangri-core` WASM size limits (`<= 64 KiB`).
*   `wave4/selfhost` checks 16 annotated pure `@no_trap` helpers with refreshed `sn.lock` manifests.
*   `cargo xtask hook pre-commit` passes docs, plan, agents, gates, and changelog checks.

--------------------------------------------------------------------------------

<!-- Provenance: Indicates initial structural drafting via EGM. -->

*Drafted with EGM*
