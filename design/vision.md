# Shulni Vision, Strategic Analysis, and SWOT

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Specification
* **Standard:** ASD-STE100 Issue 9
* **References:** [Core Principles](../principles/README.md) | [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [GTM Strategy](./gtm.md) | [Landscape Matrix](./landscape.md) | [Research Index](../research/README.md)

## 1. Overview and Long-Term Thesis

**Shulni (`sn` / `.sn`)** is a Trinity-first systems and UI programming language (`Apache-2.0`, `sn-base`: `Apache-2.0 WITH LLVM-exception`, pure-Rust bootstrap compiler `srx-sn`). Across `v0.1.0` to `v0.4.0`, Shulni evolves to host **all `10` `Prangri` runtime crates** (`pn-core`, `pn-diff`, `pn-layout`, `pn-platform`, `pn-render`, `pn-sbc`, `pn-seam`, `pn-shell`, `pn-web`, `pn-widgets`), constrained SBC/MCU targets, and opt-in Sharbh leaf modules (`srx-lint`, `srx-proto` non-crypto, `srx-sbc`) behind coarse-grained `FoundationBridge` FFI seams (`SRX_ABI_VERSION`). Track A host ADE crates (`srxd`, `srx-kernel`, `srx-sandbox`, `srx-pty`, `srx-mobile`) stay permanently in stable Rust per Sharbh `ADR-0009`. At `v1.0.0`, Shulni freezes its grammar, IR, ABI, and package tooling for public adoption.

## 2. Honest `MultiPL-E` Counter-Strategy

Peer-reviewed evidence ([`10.1109/TSE.2023.3267446`](https://doi.org/10.1109/TSE.2023.3267446)) demonstrates that LLMs drop sharply in code-generation accuracy on low-resource languages compared to Rust, Python, or TypeScript. Shulni confronts this deficit directly:

1. **Zero-surprise syntax transfer:** Borrow familiar Rust-like syntax (`fn`, `struct`, `enum`, `match`, `Result`, `?`) while deleting Rust's four primary LLM traps: `'a` lifetimes, procedural macros, split `async`/`Pin` colors, and multi-page diagnostics.
2. **Permanent KV-cached context:** Keep the complete core stdlib index inside `<= 2,000` tokens (`G15`) so local `7B`–`14B` models read the entire API surface on every turn.
3. **Hash-free repair loops:** Issue `@fn:k` `edit-CAS` handles and 1-line JSONL errors carrying `fix_kind` and minimal deltas.
4. **Falsifiable stop-loss (`G2`):** Measure Shulni honestly against **harness-matched constrained Rust** across `30` tasks (`N >= 3`, 95% CI). If Shulni trails Rust, pause syntax expansion and keep the winning harness on Rust.

## 3. SWOT Analysis

See the [compiler status table](./roadmap.md#1-compiler-status) for live features and planned work.

| Quadrant | Evidence-Backed Assessment |
| :--- | :--- |
| **Strengths** | Co-designed with `Prangri` and opt-in Sharbh leaf seams; `Apache-2.0` zero-dep pure-Rust compiler (`sn-base`: `LLVM-exception`); dual hardware floor (`<= 32 MiB` SBC and `<= 256 KiB` `RP2350` SRAM); compile-time `SN-INV-01` `Secret<T>` opacity; portable strict ISO C11 (`Backend Tier 1`) plus `WASI 0.3` (`Backend Tier 2`). |
| **Weaknesses** | Physical probes (`SN-DEF-007`) and the full self-host fixpoint (`SN-DEF-008`) remain open. Shulni has no pretraining corpus and depends on few maintainers. No public package registry exists before `v1.0.0`. |
| **Opportunities** | Fill the gap between heavy GPU/GC toolchains (`MoonBit`, `Mojo`) and unverified/preview agentic languages (`Rattle`, `Zero`, `Fire`); offer drop-in C11 leaf modules with tracked `abi/*.h` headers; capture local `7B`–`14B` agent coding workflows. |
| **Threats** | Rust + `Verus`/`Kani` improving ergonomics faster than Shulni ships `v0.4.0`; `Zero` or `With` winning mindshare with stronger backing; `G2`/`G14` hardware probes failing thresholds; spec-to-compiler drift stalling adoption. |

## 4. Porter's Five Forces

| Force | Intensity | Assessment |
| :--- | :--- | :--- |
| **Threat of new entrants** | High | Dozens of experimental AI-native languages launched in 2025–2026 (`Rattle`, `Zero`, `Fire`, `With`, `X07`, `LLMLang`). Most lack a real host application or MCU floor. |
| **Rivalry among incumbents** | Very High | Rust dominates safe systems coding; ISO C11/C23 dominates embedded portability; Zig dominates C interop; MoonBit and Mojo command funded ecosystems. |
| **Bargaining power of adopters** | High | Developers demand strong IDE/LSP support, mature debuggers, audited crypto, and low switching costs. |
| **Threat of substitutes** | High | Constrained Rust harnesses (`rustc --message-format=json` + `llguidance` + `Verus`) solve many agent-loop issues without learning a new language. |
| **Supplier / dependency power** | Low–Medium | Shulni avoids `LLVM` and `cbindgen` in `Backend Tier 1`; relies only on standard host/cross ISO C11 compilers (GCC, Clang, MSVC). |

## 5. Competitive Positioning and TCO

| Dimension | Shulni (`sn` / `.sn`) | Rust + `Verus` | ISO C11 | `MoonBit` | `Mojo 1.0` | `Rattle` | `Zero` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **License (Compiler)** | `Apache-2.0` | `MIT`/`Apache-2.0` | Open std | Relaxed SSPL | `Apache-2.0 + LLVM` | `Apache-2.0` (exc.) | `Apache-2.0` |
| **Hardware Floor** | `<= 32 MiB` SBC; `256 KiB` MCU | `#![no_std]` subset | Bare metal | WasmGC / host | CPU/GPU/MLIR | Linux x86-64 only | Tiny native |
| **Memory Model** | 3-Stratum (no GC, no `'a`) | Ownership + `'a` | Manual | Tracing GC | Ownership + value | Polonius + dep. | Capability types |
| **Effect Rows** | Single-shot `! { ... }` | Async/trait split | None | `!` error annot. | None | Dependent types | Effect-visible |
| **PQC Opacity** | `SN-INV-01` + `-fno-lto` `.a` | Library convention | Manual | None | None | None | None |
| **TCO (5-yr Maintenance)** | Medium (small compiler) | Low (ecosystem) | High (CVE/UB) | Medium (license) | Medium (MLIR) | High (unmaintained) | Medium (TS/pre-1.0) |

## 6. Jobs-to-be-Done (JTBD), Personas, and Switching Costs

| Persona | Primary Job-to-be-Done | Key Barrier / Switching Cost | Shulni Mitigation |
| :--- | :--- | :--- | :--- |
| **Prangri GUI Engineer** | Build tear-free `<= 32 MiB` SBC and Desktop/Web UIs without `Rc<RefCell<...>>` cycles. | Rewriting widget trees and losing GPU/IME parity. | `Handle<T>` + `FrameArena` + `StranglerSeam` rollback (`SRX_GUI_BACKEND`). |
| **Sharbh Kernel Engineer** | Write deterministic daemon/parser/agent logic with audited C-ABI seams. | Giving up `crates.io` (`rustls`, `rusqlite`, `cedar`). | Keep audited crates behind coarse `FoundationBridge` seams. |
| **Embedded / MCU Engineer** | Ship static zero-heap `RP2350` firmware with bounded SRAM and PQC verification. | Fear of hidden heap, stack overflow, or compiler UB. | `G5`/`G11` zero-heap static `.su`/`.stack_sizes` + `G17.4` `CryptoArena`. |
| **Local `7B`–`14B` Agent** | Patch one function correctly in minimal tokens without hash hallucinations. | Zero training exposure (`MultiPL-E`). | Rust-transfer syntax + `<= 2,000`-token index + `@fn:k` `edit-CAS`. |

## 7. STRIDE Threat Model

| Category | Threat in Shulni | Primary Mitigation |
| :--- | :--- | :--- |
| **Spoofing** | Stale or forged `@fn:k` patch targets wrong function. | `SIDECAR_SCHEMA_VERSION = 3` lease verification in `cas.rs`; fails closed with exit code `2`. |
| **Tampering** | Compromised C11 compiler or `sn.toml` package alters emitted binary. | Pinned `sha256` digests in `.srx/c11-toolchains.yaml` + `SHA-256` lockfiles. |
| **Repudiation** | Silent agent widening of `! {}` to `! {Io}` or PQC bypass. | `auto_fixable: false` + `requires_human_approval: true` in JSONL diagnostics. |
| **Information Disclosure** | `Secret<T>` leaks into logs, core dumps, or C11 stack frames. | `SN-INV-01` affine opacity + `HostOsSlab`/`McuStaticVault` + `K-INV-12` scrub. |
| **Denial of Service** | Unbounded effect recursion or stuck blocking FFI starves reactor. | `SN-IR-02` (`G11`) bans effect recursion; `BlockFfiPools` partition `Net`/`Fs`/`Db`. |
| **Elevation of Privilege** | Unsafe C11 UB or `FoundationBridge` panic corrupts host daemon. | Strict `-std=c11 -pedantic-errors -Werror`, sanitizers (`G9`), `catch_unwind` (`G16`). |

## 8. Failure-Mode and Effects Analysis (FMEA)

| Failure Mode | Severity (1–10) | Likelihood (1–10) | RPN | Detection & Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| `G2` fails against constrained Rust | 8 | 5 | 40 | Honest 3-arm benchmark; pause syntax work and keep harness on Rust. |
| Self-host gaps delay `v0.4.0` | 8 | 6 | 48 | Track the fixpoint in `DEFERRED.md` (`SN-DEF-008`). |
| Optimizing C11 erases `zeroize` or breaks CT | 10 | 3 | 30 | Ban crypto from `Backend Tier 1` C11; link external `-fno-lto` `.a` (`G17.3`). |
| `FoundationBridge` FFI chatty latency | 6 | 5 | 30 | Mandate handle-batched calls (`BufferHandle`, `PolicyBatch`, `StreamFrame`). |
| `Backend Tier 1` vs `Tier 2` miscompilation | 9 | 3 | 27 | Run `10,000` differential fuzz programs across C11 and `WASI 0.3` (`G10`). |
| Unbounded `Draining` slab exhaustion | 7 | 4 | 28 | Enforce slot caps, `SlabExhausted`, and stuck-FD escalation (`G12`). |

## 9. TRIZ Contradictions and Ideal Final Result (IFR)

| Contradiction | TRIZ Principles | Resolution |
| :--- | :--- | :--- |
| Full `Prangri`/`Sharbh` graphs vs. zero GC, zero `'a`, `<= 256 KiB` SRAM | #1 Segmentation, #3 Local Quality | 3-Stratum Memory Model (arenas + non-storable borrows + `Handle<T>`). |
| Low-resource language vs. beating Rust on `7B`–`14B` models | #10 Prior Action, #24 Intermediary | Rust-transfer syntax + `<= 2,000`-token KV-cached index + `edit-CAS`. |
| Trinity independence vs. cross-repo parity | #5 Merging (Dual Projection) | Authority split (`shulni`/`sharbh`/`prangri`) + tracked `abi/*.h` seams. |

**Ideal Final Result:** One canonical plain-text `.sn` source file compiles deterministically in `p99 <= 100 ms` into strict ISO C11 or `wasm32`/`WASI 0.3` running identically from a `256 KiB` `RP2350` MCU to a `120 Hz` GPU desktop and web tab, with zero GC, zero `'a` lifetimes, compile-time `Secret<T>` opacity, and higher `pass@1` on local `7B`–`14B` agents than constrained Rust.
