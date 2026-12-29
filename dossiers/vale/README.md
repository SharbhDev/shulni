# Vale (`ValeLang/Vale` / `Valen`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Systems, Effect, Linear & Formal Baselines
* **Source:** [ValeLang/Vale](https://github.com/ValeLang/Vale) (archived; successor [valen-lang/Valen](https://github.com/valen-lang/Valen))
* **License:** `Apache-2.0`
* **Shulni Verdict:** **`Disqualified`** (archived status) — clean-room `Handle<T>` design study
* **Verified Snapshot:** `ValeLang/Vale` (officially archived; evolved into `Valen`) | `Apache-2.0` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Partial | Archived prototype compiler. |
| **TUI / Desktop GUI / IDE** | None | No maintained IDE/LSP ecosystem. |
| **Web / Mobile / Tablet / TV** | None | Discontinued primary target. |

## Core Concepts and Technical Mechanisms

* Pioneered **generational references**: attaching small generation counters to allocations to detect dangling references safely at runtime without GC or borrow-checking.
* Combined single ownership with fearless FFI and experimental region borrow checking.
* Officially archived; spirit continues in successor `Valen`.

```mermaid
flowchart LR
    Own["Single-Owned Allocation (gen = k)"] --> Ref["Generational Reference (ptr, gen = k)"]
    Ref --> Check["Runtime Gen Check on Deref"]
    Check --> Use["Safe Access or Trap on Mismatch"]
```

## Release Evolution & Empirical Metrics

* `ValeLang/Vale` is officially archived.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Archived prototype toolchain; successor work moved to `valen-lang/Valen`.
* **Agent Ergonomics:** No active LSP, package manager, or CI conformance suite on the archived repo.
* **Interop Contract:** Historical reference for single-owner generational references and fearless FFI experiments.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Brilliant generational-reference insight enabling safe cyclic graphs without `'a` lifetimes or GC; `Apache-2.0`. |
| **Weaknesses** | Archived repository; runtime check overhead if applied globally; minimal ecosystem. |
| **Opportunities** | Clean-room pattern directly informing Stratum 3 `Handle<T>` inside `SlabPool`. |
| **Threats** | Dead-end adoption if built on an archived compiler. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Unmaintained compiler stops receiving bug/security patches. |
| **Repudiation / Disclosure** | No PQC secret opacity or capability effect tracking. |
| **DoS / EoP** | Generation counter overflow must fail closed (never wrap silently to active slot). |

### Competitive Positioning and TCO
* Unviable for production due to archive status; its core memory insight lives on inside Shulni's `SlabPool`.

### Jobs-to-be-Done, Personas, and Switching Costs
* Studied by game-engine and GUI designers fighting cyclic reference bugs in Rust.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Archived compiler rots | 10 | 10 | 100 | `Disqualified` for linkage; clean-room pattern only. |
| Generation counter wraps (ABA) | 9 | 3 | 27 | `u32` generation counter in `Handle<T>` retires exhausted slots. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Deep technical blog posts and sponsorship appeals comparing generational references against Rust and GC.
* **Distribution and Governance:** Officially archived under `Apache-2.0`; demonstrates single-maintainer burnout risk without anchor apps.
* **Shulni Lesson:** Fund sustainability through real Trinity anchor workloads (`Prangri` + `Sharbh`) and zero-external-dep `srx-sn` simplicity.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Popularized generational references as a practical, GC-free, lifetime-free way to make cyclic object graphs memory-safe.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni extracts that exact pattern cleanly into **Stratum 3 `Handle<T>` inside `SlabPool`** (`crates/sn-base/src/lease.rs`) while keeping Stratum 1 (arenas) and Stratum 2 (non-storable borrows) zero-overhead, backed by an active `MIT` compiler targeting C11 and `WASI 0.3`.
3. **Structural weaknesses Shulni refuses to inherit:** Archived toolchain status and blanket runtime generation checks on every pointer dereference.
