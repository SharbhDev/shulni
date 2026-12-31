# Shulni Peer Language Dossier Catalog (`25` Tier-1 Dossiers)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Catalog
* **Standard:** ASD-STE100 Issue 9
* **References:** [Landscape Matrix](../design/landscape.md) | [Primary Sources](./sources.md) | [Vision & SWOT](../design/vision.md) | [GTM Strategy](../design/gtm.md)

This catalog indexes `25` live-verified Tier-1 dossiers covering contemporary performance-targeting agentic languages (`15`) and systems/effect/linear baselines (`10`). Every dossier contains all six analytical frameworks (`SWOT`, `STRIDE`, `TCO`, `JTBD`, `FMEA`, `GTM`), `Toolchain and Agent Workflow Contract`, and `## How Shulni Surpasses or Uses This` (enforced by `cargo xtask docs check`).

## Group 1 — Contemporary Agentic & AI-Native Performance Languages (`15`)

| Dossier | Upstream | License | Verdict | Key Takeaway for Shulni |
| :--- | :--- | :--- | :--- | :--- |
| [rattle](./rattle/README.md) | `anthropics/rattle` | `Apache-2.0` (exc.) | `Disqualified` | Proof-carrying `SKILL.md` concept; preview unmaintained, Linux x86-64 only. |
| [zerolang](./zerolang/README.md) | `vercel-labs/zerolang` | `Apache-2.0` | `Supersede` | Structured JSON `fix --plan` output; Shulni drops Node/TS and adds MCU + PQC. |
| [blood](./blood/README.md) | `anomalyco/blood` | `MIT` | `Interop` | `G0` wave study; Shulni drops `LLVM` & `@derive`, adds `RP2350` C11 + PQC. |
| [moonbit](./moonbit/README.md) | `moonbitlang/*` | `Apache-2.0` / **Relaxed SSPL** | `Disqualified` (compiler) | Strong Wasm DX; Shulni stays `Apache-2.0` (`sn-base`: `Apache-2.0 WITH LLVM-exception`), zero-GC, and `WasmGC`-free. |
| [fire](./fire/README.md) | `justrach/firelang` | `MIT` | `Supersede` | `SHA-256` pkgs, `Z3`/`Lean 4` contracts & `firecode`; Shulni drops multi-runtime deps. |
| [mojo](./mojo/README.md) | `modular/modular` | `Apache-2.0 + LLVM` | `Interop` | GPU/MLIR kernels (`1.0`); opposite hardware floor from SBC/MCU/ADE. |
| [with](./with/README.md) | `withlang-dev/with` | `MIT` | `Supersede` | Self-hosted `MIT` + `c_import`; Shulni drops bundled LLVM & adds effects/PQC. |
| [x07](./x07/README.md) | `x07lang/x07` | `MIT OR Apache-2.0` | `Supersede` | Structural patches; Shulni keeps plain-text `.sn` in Git via sidecar `edit-CAS`. |
| [llmlang](./llmlang/README.md) | `paulprogrammer/llmlang` | `GPL-3.0` (+ exc.) | `Disqualified` | Alien De Bruijn syntax collapses `MultiPL-E`; `GPL-3.0` barred. |
| [semaprax](./semaprax/README.md) | `wavect/semaprax` | `Apache-2.0` | `Supersede` | Plain-text `.spx` + semantic graph lowering to C11 and Core Wasm. |
| [nanolang](./nanolang/README.md) | `jordanhubbard/nanolang` | `Apache-2.0` | `Supersede` | Mandatory `shadow` tests + Coq core proof; Shulni skips VM runtime. |
| [blood-jkindrix](./blood-jkindrix/README.md) | `jkindrix/blood` | `Apache-2.0` | `Supersede` | Algebraic effects + gen memory + LLVM (distinct from `anomalyco/blood`). |
| [mog](./mog/README.md) | `voltropy/mog` | `MIT` | `Interop` | Pure-Rust `rqbe` backend + ~`6k` LOC cap-gated embedded runtime. |
| [cleverlang](./cleverlang/README.md) | `cleverlang/cleverlang` | `Apache-2.0 + LLVM` | `Supersede` | `clever.toml` `caps`, 2nd-class borrows, Lean 4 `law` proofs; Shulni keeps `G9` & pure Rust. |
| [vx](./vx/README.md) | `vx-lang/Vx` | `Apache-2.0 + LLVM` | `Supersede` | Capacity admission before codegen; Shulni authors MCU/SBC/ADE in `.sn`. GPU/NPU kernels stay host-only. Mojo owns GPU/MLIR `Interop`. |

## Group 2 — Systems, Effect, Linear & Formal Baselines (`10`)

| Dossier | Upstream | License | Verdict | Key Takeaway for Shulni |
| :--- | :--- | :--- | :--- | :--- |
| [rust](./rust/README.md) | `rust-lang/rust` + `verus` | `MIT OR Apache-2.0` | `Foundation` | Bootstrap & `FoundationBridge` host; Shulni removes `'a`, macros, `async` split. |
| [zig](./zig/README.md) | `codeberg.org/ziglang/zig` | `MIT` | `Interop` | Clean explicit allocators & `zig cc`; Shulni adds compile-time safety & effects. |
| [c11](./c11/README.md) | `ISO/IEC 9899:2011` (`C23`) | Open std | `Foundation` | `Backend Tier 1` portable target; superseded as authoring language. |
| [koka](./koka/README.md) | `koka-lang/koka` | `Apache-2.0` | `Supersede` | Row effects pioneer; Shulni drops Perceus heap RC & multi-shot handlers. |
| [austral](./austral/README.md) | `austral/austral` | `Apache-2.0 + LLVM` | `Supersede` | Non-storable borrow pioneer; Shulni adds `Handle<T>` & Rust-transfer syntax. |
| [vale](./vale/README.md) | `ValeLang/Vale` (archived) | `Apache-2.0` | `Disqualified` | Archived; clean-room generational `Handle<T>` inspiration for `SlabPool`. |
| [hylo](./hylo/README.md) | `hylo-lang/hylo-new` | `Apache-2.0` | `Foundation` | Zero-`'a` Mutable Value Semantics + projection bundles; drops LLVM in Shulni. |
| [ante](./ante/README.md) | `jfecher/ante` | `MIT` | `Supersede` | Shape-stable `&shared mut` + effects; Shulni keeps simpler 2nd-class borrows. |
| [fstar-karamel](./fstar-karamel/README.md) | `FStarLang/FStar` + `karamel` | `Apache-2.0` | `Foundation` | Proof-erased C11/Wasm extraction blueprint; SMT kept out of `Tier 0`. |
| [effekt-lang](./effekt-lang/README.md) | `effekt-lang` | `MIT` | `Supersede` | Lexical effect handlers; Shulni keeps explicit sorted `! { ... }` diff visibility. |

## Post-`G2` Routing Policy

Per [design-refresh/SKILL.md](../.agents/skills/design-refresh/SKILL.md), `dossiers/` holds verified peer programming languages only (`1 row = 1 repo`, strict `4`-value `Shulni Verdict`, `<name>-<org>` slug disambiguation for collisions). Route papers to `research/`, protocols to `features/` or `specs/`, and dependencies or backends to `adr/`. Keep the first post-`G2` batch capped at `8` verified `MIT`/`Apache-2.0` peers (`semaprax`, `nanolang`, `blood-jkindrix`, `hylo`, `ante`, `mog`, `fstar-karamel`, `effekt-lang`).
