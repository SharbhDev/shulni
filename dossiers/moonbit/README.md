# MoonBit (`moonbitlang/*`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [moonbitlang/moonbit-docs](https://github.com/moonbitlang/moonbit-docs)
* **License:** Mixed — `Apache-2.0` stdlib; **Relaxed SSPL** (non-OSI) compiler binary
* **Shulni Verdict:** **`Disqualified`** (compiler linkage) / **`Interop`** (compiled `.wasm` guests only)
* **Verified Snapshot:** `moonbitlang/moonbit-docs` | `v1.0.0-rc2` | `2,610` stars | pushed `2026-12-18` | verified `2026-12-21`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Unified `moon` CLI (`build`, `check`, `test`, `fmt`, `publish`). |
| **TUI / Desktop GUI** | None | Terminal diagnostics only. |
| **IDE** | Partial | Official VS Code extension with LSP and code actions. |
| **Web** | Partial | Browser playground (`try.moonbitlang.com`) and `mooncakes.io`. |
| **Mobile / Tablet / TV** | None | Browser playground only. |

## Core Concepts and Technical Mechanisms

* Rust-style ADTs, generics, traits, and mandatory `!` error annotations paired with automatic GC (no borrow checker).
* Compact `WasmGC` outputs (~27 KB minimal HTTP handlers cited in docs), JS, and native backends.
* Publishes `moonbitlang/skills` (`SKILL.md` packs), inline snapshot tests (`inspect`), and semantics-aware token sampling concepts.

```mermaid
flowchart LR
    Src["MoonBit Source (moon.mod.json)"] --> CLI["moon CLI (Relaxed SSPL, external)"]
    CLI --> Wasm["WasmGC / WASI Guest (~27 KB cited)"]
    CLI --> Native["Native / JS Targets"]
```

## Release Evolution & Empirical Metrics

* Reached `v1.0.0-rc2` (`2,610` stars) with `mooncakes.io` registry and fast incremental `moon check`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Unified `moon` CLI with `moon.mod.json` manifests and `mooncakes.io` registry.
* **Agent Ergonomics:** Official VS Code LSP, inline `inspect` snapshot tests, and published `moonbitlang/skills` packs.
* **Interop Contract:** Compact `WasmGC`, JS, and native outputs; requires `WasmGC` host support for smallest guests.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Mature `v1.0.0-rc2` UX; tiny `WasmGC` outputs; fast incremental compiles; real `SKILL.md` ecosystem. |
| **Weaknesses** | Non-OSI Relaxed SSPL compiler; tracing GC blocks zero-heap `RP2350`; requires `WasmGC` host support. |
| **Opportunities** | Strong edge/cloud `WasmGC` developer adoption. |
| **Threats** | License friction deterring open-source `MIT` projects from bundling or forking the compiler. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | External `mooncakes.io` dependencies sit outside `Cargo.lock` / `cargo-deny`. |
| **Repudiation / Disclosure** | No compiler-enforced `Secret<T>` opacity or `-fno-lto` archive isolation. |
| **DoS / EoP** | GC pauses and `WasmGC` host requirements widen runtime attack surface. |

### Competitive Positioning and TCO
* Fast DX for cloud Wasm services; incompatible compiler license and GC memory model block Shulni's `MIT` Misery-Floor target.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets cloud/edge engineers writing small `WasmGC` handlers. Poor fit for zero-heap firmware or `MIT`-pure toolchains.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Relaxed SSPL contaminates `MIT` core | 10 | 5 | 50 | Never bundle or link `moon`; allow external `.wasm` guests only. |
| GC breaks `RP2350` SRAM ceiling | 9 | 9 | 81 | Shulni enforces zero GC (`SN-AF-001`, `SN-P08`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** All-in-one cloud `WasmGC` DX (`try.moonbitlang.com` playground, instant IDE extension, `SKILL.md` packs).
* **Distribution and Governance:** Open `Apache-2.0` stdlib paired with non-OSI Relaxed SSPL compiler binary and commercial tooling moat.
* **Shulni Lesson:** Match the cohesive single-binary DX and playground feel (`sn-site`), but stay strictly `MIT` and zero-GC.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Delivers polished all-in-one CLI tooling, tiny `WasmGC` outputs, inline tests, and LLM-friendly flat top-level functions.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni provides a clean-room `MIT` compiler (`srx-sn`), zero-GC deterministic 3-Stratum memory fitting `RP2350` `<= 256 KiB` SRAM, linear-memory `WASI 0.3` (no `WasmGC` host requirement), and `SN-INV-01` PQC opacity.
3. **Structural weaknesses Shulni refuses to inherit:** Non-OSI Relaxed SSPL compiler terms, tracing GC, and `WasmGC`-only runtime assumptions.
