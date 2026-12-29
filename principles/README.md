# Shulni Core Principles (`principles/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** All 12 Normative
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision](../design/vision.md) | [Architecture](../design/shulni.md) | [Roadmap](../design/roadmap.md) | [Specs Index](../specs/README.md) | [ADR Index](../adr/README.md) | [Research Index](../research/README.md) | [AGENTS.md](../AGENTS.md)

This directory is the normative constitution of **Shulni (`sn` / `.sn`)**. It defines `12` durable language, compiler, runtime, and agent-ergonomics principles cross-mapped to the Sharbh Trinity constitution (`P-01` to `P-15`).

## 1. Document Role Map

| Path | Normative Role | Contents |
| :--- | :--- | :--- |
| `principles/` | Constitution | Durable invariants (`SN-P01` to `SN-P12`), precedence, and verified literature. |
| [ADR index](../adr/README.md) | Technical choices | Architecture Decision Records (`ADR-0001` to `ADR-0012`). |
| `specs/` | Contracts | Grammar, SSA IR, 3-Stratum memory, `ModuleSeam` ABI, and `Backend Tier 2` WASI contracts. |
| `features/` | Behavior | Feature freeze (`SN-FF-*`), refused anti-features (`SN-AF-*`), and sensible defaults. |
| `plan/` | Backlog | SemVer milestones (`v0.1.0` to `v1.0.0`) synced to Mermaid DAG by `cargo xtask plan sync`. |
| `.srx/gates.yaml` | Adoption gates | Sharbh `ADR-0009` Track B pass/fail gates (`G0` to `G17`, `G17.1` to `G17.7`). |

## 2. Normative Principles Index

| ID | Title | Precedence | Status | Sharbh Map |
| :--- | :--- | :--- | :--- | :--- |
| [SN-P01](./cleanroom.md) | Pure-Rust Clean-Room and Permissive Boundary | Rank 1 — Hard Boundary | Normative | `P-01` |
| [SN-P02](./secrecy.md) | Compile-Time Secret Opacity and Crypto Isolation | Rank 1 — Hard Boundary | Normative | `P-02` |
| [SN-P03](./authority.md) | Explicit Capability Effects and Human Authority | Rank 1 — Hard Boundary | Normative | `P-02`, `P-03` |
| [SN-P04](./determinism.md) | Deterministic Arithmetic and Reproducible Builds | Rank 2 — Epistemic & Soundness | Normative | `P-04`, `P-05` |
| [SN-P05](./soundness.md) | Memory Safety, Non-Recursion, and Bounded Checks | Rank 2 — Epistemic & Soundness | Normative | `P-04` |
| [SN-P06](./empiricism.md) | Evidence-Gated Evolution and Honest Gaps | Rank 2 — Epistemic & Soundness | Normative | `P-06` |
| [SN-P07](./floor.md) | Dual Misery Floor and Tickless Dormancy | Rank 3 — Compiler & Runtime | Normative | `P-07`, `P-08` |
| [SN-P08](./regions.md) | Three-Stratum Zero-Lifetime Memory Model | Rank 3 — Compiler & Runtime | Normative | `P-07`, `P-11` |
| [SN-P09](./effects.md) | Single-Shot Algebraic Effects and Static Dispatch | Rank 3 — Compiler & Runtime | Normative | `P-11`, `P-12` |
| [SN-P10](./seams.md) | Versioned ABI Seams and Backend Ladder | Rank 3 — Compiler & Runtime | Normative | `P-11`, `P-12` |
| [SN-P11](./agentic.md) | Hash-Free Edit-CAS and Token-Bounded Context | Rank 4 — Human & Agent | Normative | `P-10`, `P-13` |
| [SN-P12](./legibility.md) | Canonical Plain Text and Controlled Diagnostics | Rank 4 — Human & Agent | Normative | `P-14`, `P-15` |

## 3. Two-Phase Conflict Precedence (`M-01`)

1. **Runtime phase (fail-closed):** `Rank 1` overrides `Rank 2`, `Rank 2` overrides `Rank 3`, and `Rank 3` overrides `Rank 4`.
2. **Design phase (synthesize first):** Attempt a structural separation before lowering any principle. Record proven physical or legal compromises in `adr/`.
3. **Immutable IDs:** Never renumber `SN-P01` through `SN-P12`. Append new principles sequentially.

```mermaid
flowchart TD
    R1["Rank 1: Hard Boundary (SN-P01, SN-P02, SN-P03)"]
    R2["Rank 2: Epistemic and Soundness (SN-P04, SN-P05, SN-P06)"]
    R3["Rank 3: Compiler and Runtime (SN-P07, SN-P08, SN-P09, SN-P10)"]
    R4["Rank 4: Human and Agent Ergonomics (SN-P11, SN-P12)"]
    R1 -->|"Strict veto"| R2
    R2 -->|"Soundness over speed"| R3
    R3 -->|"Bounded seams"| R4
```

## 4. Cold-Reader Glossary

| Term | Exact Meaning in Shulni |
| :--- | :--- |
| **`Tier 0 Check`** | Fast compiler check phase targeting `p99 <= 100 ms` (`SN-IR-05`, `G1`). |
| **`Backend Tier 1 / 2 / 3`** | Target code generators: ISO C11 (`sn-emit-core`), `wasm32`/`WASI 0.3` (`sn-emit-wasm`), and post-`v0.4` native emitters (`OQ-5`). |
| **`Stage 1 / 2a / 2b`** | Compiler self-hosting bootstrap stages (`Stage 1` Rust builds `Stage 2a`, which builds bit-identical `Stage 2b` for `G8`). |
| **`edit-CAS`** | Harness-side Compare-And-Swap function patching via `@fn:k` leases (not Sharbh's `BLAKE3` content store). |
| **`content store`** | Immutable `BLAKE3`-hashed blob storage (referred to as `CAS` in Sharbh). |
| **`Shulni` vs. *Shulini*** | `Shulni` names the language, repo, CLI, and brand. *Shulini* names the Sanskrit deity etymology and Sharbh file `adr/0009-shulini.md`. |
| **`3-Stratum Memory`** | Values + lexical arenas, non-storable second-class `&`/`&mut` params, and generational `Handle<T>` (`SlabPool`). |
| **`ModuleSeam`** | Tracked `<crate>/abi/<crate>.h` C-ABI header with `SRX_ABI_VERSION` and `_Static_assert` layout parity (`G16`). |
| **`FoundationBridge`** | Coarse-grained handle-batched FFI seam wrapping audited Rust crates (`rustls`, `rusqlite`, `cedar`, `tree-sitter`, `ropey`, `loro`). |
| **`StranglerSeam`** | GUI backend rollback switch controlled by `SRX_GUI_BACKEND`. |
