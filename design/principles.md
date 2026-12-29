# Shulni Design Principles Brainstorm Ledger

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Non-Normative Ledger
* **Standard:** ASD-STE100 Issue 9
* **References:** [Normative Principles](../principles/README.md) | [Vision and SWOT](./vision.md) | [ADR Index](../adr/README.md)

This non-normative ledger captures design tensions, rejected alternatives, and TRIZ resolutions that shaped Shulni's twelve normative principles (`SN-P01` to `SN-P12`).

## 1. Core Tensions Resolved

| Tension | Rejected Alternative | Chosen Resolution | Principle |
| :--- | :--- | :--- | :--- |
| Memory safety without `'a` lifetime friction | Tracing GC (`WasmGC` / stop-the-world) | 3-Stratum Memory Model (arenas, non-storable borrows, `Handle<T>`) | `SN-P03`, `SN-P04` |
| Expressive effects without `async` function color split | Multi-shot CPS handlers / Perceus heap RC | Single-shot `! { ... }` effect bitset with static C11 lowering | `SN-P05` |
| Agent reliability without unreadable syntax | De Bruijn prefix tokens (`LLMLang`) or JSON-only AST (`X07`) | Rust-adjacent plain `.sn` text + `edit-CAS` sidecars + `LLGuidance` EBNF | `SN-P06`, `SN-P12` |
| Fast edit loops without unsound verification | Mandatory SMT/dependent proofs on every save (`Rattle`) | `Tier 0` `p99 <= 100 ms` checks; optional async `Tier 1/2` SMT | `SN-P07` |
| PQC secret safety without relying on programmer discipline | Library-only `zeroize` conventions | Compiler-enforced `Secret<T>` opacity + `-fno-lto` external `.a` (`SN-INV-01`) | `SN-P02` |
| Portable bootstrap without bundled `LLVM` bloat | Mandatory `LLVM` backend on Day 1 (`Blood`, `With`) | `Backend Tier 1` strict ISO C11; `Backend Tier 2` `WASI 0.3` in `v0.3.0` | `SN-P08` |

## 2. Rejected Language Proposals

* **Unwinding exceptions:** Breaks deterministic stack unwinding on `RP2350` and complicates ISO C11 lowering (`setjmp`/`longjmp` banned).
* **Procedural macros:** Hides effect rows, allocation cost, and compile-time trust boundaries from both humans and local `7B`–`14B` models.
* **Implicit heap allocations:** Violates the `McuStaticVault` (`256 KiB` SRAM) ceiling and masks performance regressions.
* **Non-OSI compiler licenses:** `Relaxed SSPL` (`MoonBit`) and `GPL-3.0` (`LLMLang`) violate Shulni's `MIT` clean-room posture (`SN-P01`).

## 3. Precedence Order Reminder

Rank 1 (Hard Boundaries: license, `SN-INV-01`) overrides Rank 2 (Epistemic Integrity: verified checks, zero hidden cost), which overrides Rank 3 (Runtime Architecture), which overrides Rank 4 (Human and Agent Legibility). See [principles/README.md](../principles/README.md) for the authoritative contract.
