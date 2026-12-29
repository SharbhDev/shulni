# X07 (`x07lang/x07`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Tier-1 Dossier
* **Standard:** ASD-STE100 Issue 9
* **Category:** Contemporary Agentic & AI-Native Systems Languages
* **Source:** [x07lang/x07](https://github.com/x07lang/x07)
* **License:** `MIT OR Apache-2.0`
* **Shulni Verdict:** **`Supersede`**
* **Verified Snapshot:** `x07lang/x07` | `MIT OR Apache-2.0` | verified `2026-12-22`

## Surface Audit

| Surface | Support | Notes |
| :--- | :--- | :--- |
| **CLI** | Full | Structural JSON AST compiler and RFC 6902 patch toolchain. |
| **TUI / Desktop GUI** | None | JSON AST toolchain only. |
| **IDE** | None | No human-first syntax editing workflow. |
| **Web / Mobile / Tablet / TV** | None | Agent-only pipeline focus. |

## Core Concepts and Technical Mechanisms

* Deletes the human text layer completely: canonical source files are JSON ASTs (`*.x07.json`).
* Agents mutate programs strictly via RFC 6902 JSON Patch operations, eliminating syntax and whitespace errors.
* Dual-licensed `MIT OR Apache-2.0` with active 2026 nightly releases.

```mermaid
flowchart LR
    Agent["Coding Agent"] --> Patch["RFC 6902 JSON Patch"]
    Patch --> AST["Canonical *.x07.json AST"]
    AST --> Check["x07 Compiler / Checker"]
```

## Release Evolution & Empirical Metrics

* Active 2026 nightly releases under dual `MIT OR Apache-2.0`.
* **Head-to-head benchmark vs. Shulni:** `Unmeasured`.

## Toolchain and Agent Workflow Contract

* **Build / Manifest:** Schema-checked compiler operating strictly on canonical `*.x07.json` AST source files.
* **Agent Ergonomics:** Eliminates syntax and whitespace errors via RFC 6902 JSON Patch mutations.
* **Interop Contract:** Designed for autonomous agent pipelines rather than direct human editing or C header review.

## Six Analytical Frameworks

### SWOT Analysis
| Quadrant | Assessment |
| :--- | :--- |
| **Strengths** | Zero syntax/whitespace parse errors; deterministic structural patching; permissive dual license. |
| **Weaknesses** | Destroys human `git diff`, `git blame`, PR review, and 3-way merge usability. |
| **Opportunities** | Pure machine-to-machine generated microservices or sandboxes. |
| **Threats** | High human-audit friction and LLM pretraining unfamiliarity (`MultiPL-E`). |

### STRIDE Threat Model
| Threat | Assessment |
| :--- | :--- |
| **Spoofing / Tampering** | Opaque JSON diffs make malicious edits harder for human reviewers to spot. |
| **Repudiation / Disclosure** | Lacks `SN-INV-01` secret opacity and human-readable security capsules. |
| **DoS / EoP** | Large JSON AST payloads consume extra LLM context tokens compared to terse text. |

### Competitive Positioning and TCO
* Eliminates parser errors at the cost of human maintainability and Git ecosystem interoperability.

### Jobs-to-be-Done, Personas, and Switching Costs
* Targets experimental 100%-autonomous coding pipelines. Rejected by teams requiring human PR review and auditability.

### Failure-Mode and Effects Analysis (FMEA)
| Failure Mode | S | L | RPN | Mitigation |
| :--- | :---: | :---: | :---: | :--- |
| Humans cannot audit JSON AST PRs | 9 | 9 | 81 | Shulni keeps canonical plain-text `.sn` in Git (`SN-P12`). |
| Verbose JSON inflates token cost | 7 | 7 | 49 | Shulni keeps sidecars in `target/sn-cache/` only (`G15`). |

### Go-to-Market (GTM) Strategy
* **Adoption Wedge:** Pitch zero-parse-error reliability directly to fully autonomous agent-pipeline experiments.
* **Distribution and Governance:** Dual `MIT OR Apache-2.0` GitHub nightly releases aimed at early-adopter AI researchers.
* **Shulni Lesson:** Keep structural patch reliability via harness-side `edit-CAS` sidecars, never by replacing plain-text Git sources.

## How Shulni Surpasses or Uses This

1. **What makes it effective today:** Proves structured, patch-oriented mutation avoids whitespace and syntax drift in automated loops.
2. **How Shulni outperforms or replaces it in pure Rust / `.sn`:** Shulni achieves structural safety **without** deleting plain text — canonical `.sn` files stay human-readable in Git while harness-side `edit-CAS` `@fn:k` sidecars live in regenerable `target/sn-cache/` YAML files.
3. **Structural weaknesses Shulni refuses to inherit:** Binary/JSON-only source authority replacing Git text (`SN-AF-011`) and bloated JSON AST token overhead.
