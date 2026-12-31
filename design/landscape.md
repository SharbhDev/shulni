# Shulni Competitive Language Landscape Matrix

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Landscape
* **Standard:** ASD-STE100 Issue 9
* **References:** [Dossier Catalog](../dossiers/README.md) | [Primary Sources](../dossiers/sources.md) | [Vision & SWOT](./vision.md) | [GTM Strategy](./gtm.md)

This matrix compares **Shulni (`sn` / `.sn`)** against `25` live-verified contemporary agentic languages and systems/effect baselines. All `25/25` dossiers now satisfy all `6/6` analytical frameworks (`SWOT`, `STRIDE`, `TCO`, `JTBD`, `FMEA`, `GTM`) plus `Toolchain and Agent Workflow Contract`, enforced by `cargo xtask docs check` in [dossiers/README.md](../dossiers/README.md).

## 1. Master 26-Language Comparison Matrix

| Language | Hardware Floor | Memory Model | Effects / Caps | Agent Protocol | Proofs / Checks | PQC Opacity | License | Verdict |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Shulni (`sn`)** | `<= 32 MiB` SBC; `256 KiB` MCU | 3-Stratum (no GC, no `'a`) | Single-shot `! { ... }` | `edit-CAS` `@fn:k` + `<= 2k` idx | `Tier 0` + `G9`/`G10` + opt SMT | `SN-INV-01` + `-fno-lto` `.a` | `Apache-2.0` | **First-Party** |
| **Rattle** | Linux `x86-64` only | Polonius borrow | Dependent types | `AGENTS.md` + `SKILL.md` | `AnTT` cubical proofs | None | `Apache-2.0` (exc.) | `Disqualified` |
| **Zero** | Tiny native | Value + cap objects | Effect-visible | `check/fix --plan --json` | Static cap checks | None | `Apache-2.0` | `Supersede` |
| **Blood** | `LLVM` + `wasm32` | Value + lexical own. | `needs`/`fails` caps | Def-addressed + `SKILL.md` | Refinement types | None | `MIT` | `Interop` |
| **MoonBit** | `WasmGC`, JS, native | Tracing GC | `!` error annot. | `SKILL.md` + token sampler | Inline snapshot tests | None | `Apache-2.0` / **SSPL** | `Disqualified` (comp.) |
| **Fire** | Native (`Zig`/sys) + `WASM` | Safe scalars/slices | Contracts | `firecode` (`ACP v2`, distinct from [Agent Client Protocol](https://agentclientprotocol.com)) + `fire pkg` | `Z3` + opt `Lean 4` | None | `MIT` | `Supersede` |
| **Mojo `1.0`** | CPU/GPU (MLIR) | Ownership + value | None | Python-like tokens | Compile-time typing | None | `Apache-2.0 + LLVM` | `Interop` |
| **With** | Native (bundled LLVM) | Ownership | None | Generated agent guide | Ownership check | None | `MIT` | `Supersede` |
| **X07** | Prototype native | Minimal | Explicit AST | RFC 6902 JSON AST patch | Schema check | None | `MIT OR Apache-2.0` | `Supersede` |
| **LLMLang** | Prototype CLI | Linear ownership | Minimal | Prefix-arity / De Bruijn | Linear check | None | `GPL-3.0` (+ exc.) | `Disqualified` |
| **Rust + `Verus`** | All (`#![no_std]` MCU) | Ownership + `'a` | Async/trait split | `rustc` JSON + `MultiPL-E` | `Verus`/`Kani`/`Miri` | Library only | `MIT OR Apache-2.0` | `Foundation` |
| **Zig `0.17.1`** | All bare metal | Manual + alloc arg | None | `zig` CLI | Debug checks | None | `MIT` | `Interop` |
| **ISO C11 / C23** | Universal | Manual (`UB` risk) | None | Universal baseline | Sanitizers | Manual | Open std | `Foundation` (`Tier 1`) |
| **Koka** | Host C | Perceus heap RC | Multi-shot row eff. | Standard CLI | Effect typing | None | `Apache-2.0` | `Supersede` |
| **Austral** | Host C | Linear + 2nd-class | Capabilities | Explicit spec | Linear check | None | `Apache-2.0 + LLVM` | `Supersede` |
| **Vale** | Archived | Gen refs + single | Regions (proto) | Archived | Runtime gen check | None | `Apache-2.0` | `Disqualified` |
| **Semaprax** | C11 + Core Wasm | Ownership/borrow | Graph revs | Versioned semantic graph | Static checks | None | `Apache-2.0` | `Supersede` |
| **NanoLang** | C + NanoVM v2 | Static | Inline `shadow` | Unambiguous grammar | Coq core proof | None | `Apache-2.0` | `Supersede` |
| **Blood (`jkindrix`)** | `LLVM` | Gen mem + affine | Algebraic effects | Content-addressed builds | Static typing | None | `Apache-2.0` | `Supersede` |
| **Mog** | Embedded host | Flat safe runtime | Host-gated caps | Tiny spec + `rqbe` | Static cap checks | None | `MIT` | `Interop` |
| **Hylo** | `LLVM` | MVS (zero `'a`) | None | Projection bundles | Static uniqueness | None | `Apache-2.0` | `Foundation` |
| **Ante** | Experimental | Own. + `&shared mut` | Algebraic effects | CLI | Shape stability | None | `MIT` | `Supersede` |
| **F* / KaRaMeL** | Extracted C11/Wasm | Low* region/mem | Dependent eff. | Proof tool + `Z3` | `Z3` + proof erasure | Manual | `Apache-2.0` | `Foundation` |
| **Effekt** | `LLVM` Machine IR | Value/cap | Lexical handlers | Research CLI | Effect safety | None | `MIT` | `Supersede` |
| **CleverLang `0.4.3`** | Native (Lean 4/C++/Node) | 2nd-class (no `'a`) | Explicit `caps` | `clever prove` cex | SAT/SMT + Lean 4 LRAT | `Secret<T>` CT types | `Apache-2.0 + LLVM` | `Supersede` |
| **Vx `0.0.7`** | Host CPU/GPU/NPU (MLIR); M7 model, no MCU emit | Placement + transfer | None | Coded diagnostics | Capacity vs `fleet/*.vx`; Vx solver; opt `z3` | Host package only; not `SN-INV-01` | `Apache-2.0 + LLVM` | `Supersede` |

## 2. Category SWOT Summary (Contemporary Agentic Languages)

| Quadrant | Industry-Wide Assessment (2026) |
| :--- | :--- |
| **Strengths** | Structured JSON diagnostics (`Zero`, `Shulni`), `SKILL.md` packaging (`Rattle`, `MoonBit`, `Shulni`), contract checking (`Rattle`, `Fire`), and fast incremental checks (`MoonBit`, `Shulni`). |
| **Weaknesses** | Pre-`1.0` churn, `MultiPL-E` pretraining deficit, tiny ecosystems, heavy `LLVM`/Node/MLIR host footprints, and weak bare-metal MCU/GUI stories. |
| **Opportunities** | Combining plain-text Git readability, zero-`'a` 3-Stratum memory, `<= 32 MiB` SBC / `256 KiB` MCU portability, and PQC opacity under `Apache-2.0` (`sn-base`: `Apache-2.0 WITH LLVM-exception`). |
| **Threats** | Mainstream constrained-Rust harnesses and non-OSI compiler licensing (`Relaxed SSPL`, `GPL-3.0`, folder exceptions) fragmenting trust. |

## 3. Cross-Category STRIDE Takeaways

* **Supply-chain & license isolation (`SN-P01`):** Exclude `Relaxed SSPL` (`MoonBit`), `GPL-3.0` (`LLMLang`), and un-audited preview exceptions (`Rattle`) from compiler linkage.
* **Human auditability (`SN-P12`):** Reject JSON-only (`X07`) and De Bruijn (`LLMLang`) syntax that hides malicious patches from PR reviewers.
* **Cryptographic opacity (`SN-P02`):** None of the `25` peers enforces compiler-level `Secret<T>` opacity plus external `-fno-lto` archive isolation by default.

## 4. Peer Group 1 vs. Peer Group 2 GTM and Toolchain Synthesis

| Peer Group | Members | Dominant GTM Wedge | Toolchain Pattern | Shulni Adoption Decision |
| :--- | :--- | :--- | :--- | :--- |
| **Peer Group 1: Contemporary Agentic** (`15`) | `Rattle`, `Zero`, `Blood`, `MoonBit`, `Fire`, `Mojo`, `With`, `X07`, `LLMLang`, `Semaprax`, `NanoLang`, `Blood (jkindrix)`, `Mog`, `CleverLang`, `Vx` | `SKILL.md` packs, semantic graphs, JSON CLIs, or pure-Rust `rqbe` wedges | Often heavy (`LLVM`, Node/TS, MLIR, `Z3`) or non-OSI (`SSPL`, `GPL-3.0`) | Adopt JSON introspection, `SKILL.md`, and `SHA-256` digest hygiene in zero-dep `Apache-2.0` Rust (`sn-base`: `Apache-2.0 WITH LLVM-exception`); reject heavy host runtimes and opaque JSON/De Bruijn source text. |
| **Peer Group 2: Systems, Effect & Linear** (`10`) | `Rust`, `Zig`, `C11/C23`, `Koka`, `Austral`, `Vale`, `Hylo`, `Ante`, `F*/KaRaMeL`, `Effekt` | Incremental C interop (`zig cc`, `KaRaMeL`), peer-reviewed papers, or safety essays | Mature sanitizers, LSPs, or compact C emitters | Reuse `Rust` (`FoundationBridge`) and strict `ISO C11` (`Backend Tier 1`); combine non-storable borrows (`Austral`), zero-`'a` MVS (`Hylo`), generational `Handle<T>` (`Vale`), and single-shot effects (`Koka`). |
