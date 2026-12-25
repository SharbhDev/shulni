# CleverLang (`cleverlang/cleverlang`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [cleverlang/cleverlang](https://github.com/cleverlang/cleverlang) | [cleverlang.org](https://cleverlang.org/)
* **License:** `Apache-2.0 WITH LLVM-exception`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `cleverlang/cleverlang` | `v0.4.3` | `94` stars | pushed `2026-12-25` | verified `2026-12-26`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Compiles source files and runs `clever prove` checks. |
| **TUI / Desktop GUI** | None | CLI compiler and verifier only. |
| **IDE** | Partial | Structured errors and counterexamples help agent edits. |
| **Web / Mobile / TV** | None | No native UI toolkit or mobile runtime. |

## Core Concepts and Technical Mechanisms

* Forbids ambient authority. Callers pass explicit resources (`io: Io`) from `main` down the call graph.
* Enforces per-dependency capability budgets (`caps`) in `clever.toml`. The compiler rejects dependencies that exceed their declared budget.
* Uses non-storable second-class borrows (`&T`, `&mut T`) with no `'a` lifetime annotations and no garbage collector.
* Tracks `Secret<T>` constant-time typing so secret values cannot drive branches or array indices.
* Checks inline `law` specifications with `clever prove`. It bit-blasts claims to SAT/SMT solvers and checks LRAT certificates in a Lean 4 kernel.
* Strips arithmetic, shift, division, and bounds checks only when range proofs show the fault is unreachable.

```mermaid
flowchart LR
    Src["Source + clever.toml caps + law"] --> Check["Capability, Borrow, and Secret Check"]
    Check --> Prove["clever prove (SAT/SMT + Lean 4 LRAT)"]
    Prove --> Out["Native Binary with Proven Check Elision"]
```

## Release Evolution & Empirical Metrics

* Latest release `v0.4.3` published `2026-12-24` (`94` stars, pushed `2026-12-25`).
* Repository license text grants `Apache-2.0 WITH LLVM-exception` (GitHub SPDX detector returns `NOASSERTION` due to the custom preamble).
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** `clever.toml` declares dependencies and `caps` budgets (for example, `caps = []` or `caps = ["Net"]`).
* **Agent Ergonomics:** `clever prove` emits concrete counterexamples when a `law` fails.
* **Interop Contract:** Toolchain mixes Lean 4, C++, and Node components; lacks Shulni's pure-Rust zero-dependency `srx-sn` core, `edit-CAS` sidecar patches, pinned `abi/*.h` seams, and `WASI 0.3` dual-tier parity tests.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0 WITH LLVM-exception` license; per-dependency `caps` budgets; zero-`'a` second-class borrows; `Secret<T>` constant-time checks; Lean 4 LRAT proof checking. |
| **Weaknesses** | Small beta community (`94` stars); toolchain involves Lean 4, C++, and Node; proof-guided check elision widens trust assumptions. |
| **Opportunities** | Strong formal-security narrative for supply-chain sandboxing and verified systems leaves. |
| **Threats** | High toolchain footprint and proof-maintenance friction slow adoption by small agent teams. |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Dependency `caps` budgets in `clever.toml` block unapproved network, filesystem, and randomness access. |
| **Repudiation / Disclosure** | `Secret<T>` constant-time typing blocks branches and indexing on secret values at compile time. |
| **DoS / EoP** | Heavy Lean 4, C++, and Node tooling increases install and CI attack surface compared to one pure-Rust binary. |

### Competitive Positioning and TCO
* CleverLang optimizes for Lean-checked `law` proofs and compiler-stripped safety checks. Shulni targets full systems, `Prangri` GUI, `RP2350` MCU, and `Sharbh` PQC workflows with zero Lean/C++/Node runtime dependencies and zero trap elision (`G9`).

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets security-minded teams that want capability-bounded dependencies and machine-checked numeric laws without Rust lifetimes. Shulni offers the same zero-`'a` borrow ergonomics plus generational `Handle<T>`, pure-Rust `srx-sn`, strict ISO C11, and `WASI 0.3` emission.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Proof-guided trap elision hides a backend bug | 9 | 4 | 36 | Shulni enforces `G9` zero trap elision in `Backend Tier 1` C11 and `Backend Tier 2` Wasm. |
| Solver and Lean 4 dependencies bloat CI | 6 | 7 | 42 | Shulni keeps `srx-sn` solver-free (`SN-AF-012`) and isolates `sn-verify` outside the compiler TCB. |
| Unbounded dependency authority slips into builds | 8 | 5 | 40 | Shulni adopts opt-in `allowed_effects` and `allow_extern` ceilings plus `EXTERN_CONFLICT` checks. |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Built-in Lean 4 LRAT proof checking paired with simple capability-bounded `clever.toml` dependencies.
* **Distribution and Governance:** Public GitHub repository (`cleverlang/cleverlang`) under `Apache-2.0 WITH LLVM-exception`.
* **Shulni Lesson:** Adopt explicit manifest capability ceilings, strict `extern fn` conflict checks, two-phase quarantine testing, and bounded counterexample shrinking without pulling solvers into the compiler TCB.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Combines `clever.toml` dependency `caps`, zero-`'a` second-class borrows, `Secret<T>` constant-time typing, and Lean 4-checked `law` certificates.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni compiles in one zero-dependency pure-Rust toolchain to strict ISO C11 and `WASI 0.3`, enforces `SN-INV-01` PQC archive isolation (`-fno-lto` `.a`) for `256 KiB` `RP2350` MCUs, and keeps `sn-verify` isolated outside default workspace members. Shulni audited CleverLang in [rfc-zero-churn-hardening.md](../../design/rfc-zero-churn-hardening.md) and shipped opt-in `allowed_effects`/`allow_extern` ceilings, `extern fn` takeover rejection, two-phase `CoreReactor` escalation quarantine, and bounded counterexample shrinking.
3. **Structural weaknesses Shulni refuses to inherit:** Proof-guided trap elision (`G9`), solver or Lean 4 dependencies inside the compiler TCB (`SN-AF-012`), and multi-runtime C++/Node host tooling.
