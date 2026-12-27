# Shulni Business Model and Commercial Boundary

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Date:** 2026-12-23
* **Version:** `0.0.1`
* **Status:** Proposed (Pre-Revenue)
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision](./vision.md) | [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [GTM Strategy](./gtm.md) | [Landscape](./landscape.md) | [Governance](../GOVERNANCE.md) | [Trademarks](../TRADEMARKS.md) | [Sharbh Business Model](https://github.com/Tantrh/sharbh/blob/main/design/business.md) | [Sharbh Enterprise Architecture](https://github.com/Tantrh/sharbh/blob/main/design/enterprise.md) | [Venture Readiness](https://github.com/Tantrh/sharbh/blob/main/design/venture.md) | [Diligence Guide](https://github.com/Tantrh/sharbh/blob/main/design/diligence.md) | [ADR-0020](https://github.com/Tantrh/sharbh/blob/main/adr/0020-commercial.md)

> [!NOTE]
> All revenue, pricing, margin, and deal-count figures in this document represent a **Target Model — Pre-Revenue Hypothesis**. Shulni claims zero revenue, zero customers, and zero paid SLAs during pre-`v0.1.0` work.

---

## Overview

**Shulni (`sn` / `.sn`, `Tantrh/shulni`)** forms the Act-2 gated R&D wing (`10%` of Sharbh Labs R&D focus and budget under the `90/10` rule) of the Sharbh Trinity. On the target `$200M` ARR `Regime 2` revenue mix in [Sharbh Enterprise Architecture](https://github.com/Tantrh/sharbh/blob/main/design/enterprise.md), Act-2 regulated add-ons (`Shulni` plus `Prangri`) carry `<= 8%` (`$10M–$15M` ARR). Track A **Sharbh** stays permanently in pure Rust with zero Cargo dependency edges into Shulni (`K-INV-15`). Zero commercial commitments, zero paid SLAs, and zero paid marketing spend begin before `M4` (`G0`, `G2`, and `G14`) records a `Measured` pass.

This repository stays `100% Apache-2.0` (`DCO` sign-off on pull requests). The runtime library (`crates/sn-base`) carries `Apache-2.0 WITH LLVM-exception`. User-compiled `.sn` binaries carry zero `NOTICE` redistribution duties, zero runtime royalties, zero per-device fees, and zero compiler DRM.

Post-`M4` commercial offerings live exclusively inside private `Tantrh/sharbh-enterprise`. Enterprises buy reproducible qualified toolchains, security SLAs, signed `DSSE` verification packs, indemnity, and escrow—never closed language features.

---

## Open-Source and Commercial Boundary

```mermaid
flowchart LR
    subgraph Open["Public Apache-2.0 (Tantrh/shulni)"]
        Compiler["srx-sn Compiler + sn-lsp + C11 Emitter"]
        Runtime["crates/sn-base (Apache-2.0 WITH LLVM-exception)"]
    end

    subgraph Commercial["Private Commercial (Tantrh/sharbh-enterprise)"]
        Sign["HSM Signer + Apple/Windows Notarization"]
        Qual["Qualified Toolchain LTS + SBOM + SLSA"]
        Packs["DSSE Contract + Stack-Bound Qualification Packs"]
        Sign --> Qual
        Sign --> Packs
    end

    subgraph Customer["Customer Air-Gap or Embedded CI"]
        CI["Offline Firmware / Systems CI"]
        Bin["User-Compiled .sn / C11 Binaries (Zero Royalties)"]
    end

    Compiler -->|"One-way versioned import"| Qual
    Runtime -->|"One-way versioned import"| Qual
    Qual --> CI
    Packs --> CI
    CI --> Bin
```

* **Zero entitlement code:** Do not add license checks, account gates, or telemetry into `srx-sn`, `sn-lsp`, `sn-sys`, or `sn-base`. CI enforces this boundary automatically via `cargo xtask gates check` (`check_zero_entitlement_boundary`, mirroring [Sharbh ADR-0020](https://github.com/Tantrh/sharbh/blob/main/adr/0020-commercial.md)).
* **First-party patent grant:** Restrict commercial MSA patent grants and IP indemnity strictly to Sharbh first-party code inside `Tantrh/sharbh-enterprise`.
* **Upstream contribution rule:** Funded board-support or target improvements merge upstream under `Apache-2.0`.

---

## Act-2 Commercial Packaging (`Target Model`, Post-`M4`)

| Tier / SKU | Price (`Target Model`) | Gate | Deliverables |
| :--- | :--- | :--- | :--- |
| **Community (`Apache-2.0`)** | `$0` | Open now | Full `srx-sn`, `sn-base` (`LLVM-exception`), `sn-lsp`, `abi/*.h` C11 emitter, zero royalties. |
| **Qualified Toolchain LTS Add-On** | `+$15k–$40k/yr` on Sharbh Enterprise (or `$25k–$60k/yr` standalone, `1–50` engineers) | `M4` `Measured` pass | Reproducible notarized/Authenticode-signed `srx-sn` archives, CycloneDX 1.6 SBOMs, `SLSA` provenance, `CVSS >= 7.0` security SLA (`1` LTS branch pre-`v1.0.0`). |
| **Safety & Air-Gap Qualification Tier** | `$75k–$150k+/yr` | `G2` + `G5` + `G8` | Signed `DSSE` receipts for `requires`/`ensures` contracts, `.su`/`.stack_sizes` static stack bounds, `SN-INV-01` crypto isolation, crosswalks, escrow, indemnity. |
| **Funded BSP / Target Qualification** | `$50k–$150k+` sponsorship | Pilot LOI | Target bring-up and automated regression suite merged upstream under `Apache-2.0`. |

* **Global horizon alignment:** Canonical `H1–H5` SKU codes (`SN-LTS`, `SN-QUAL`), `Regime 2` gating, and custody rules live in [Sharbh Enterprise Architecture](https://github.com/Tantrh/sharbh/blob/main/design/enterprise.md).
* **Embedded LTS and safety open question (`OQ-E2`):** Post-GA embedded toolchains target `3–5+` year frozen `LTS` plus optional extended-support/escrow coverage for `5–15` year hardware lifecycles. Primary `H5` qualification standard selection (`ISO 26262 ASIL-D` vs. `IEC 61508 SIL-4`, target co-funded anchor) remains open as `OQ-E2`.
* **Seat enforcement:** Use annual purchase orders (`POs`) and private download credentials for Customers `#1–#25`. Zero custom license DRM before `$1M` ARR.
* **Paid moat vs. open compiler:** The language, spec, `sn-base`, and `abi/*.h` emitter stay free. Buyers pay for signed toolchain reproducibility, SLA turnaround, audit-ready `DSSE` proof receipts, indemnity, and escrow.

---

## Strategic Analysis

### SWOT Analysis

| Quadrant | Evidence-Backed Assessment |
| :--- | :--- |
| **Strengths** | `Apache-2.0` + `LLVM-exception` runtime (zero binary `NOTICE` burden, zero royalties); deterministic ISO C11 and `WASI 0.3` output; zero GC and zero `'a` lifetime loops; `SN-INV-01` crypto isolation; hash-free `edit-CAS` patching. |
| **Weaknesses** | Pre-`v0.1.0` compiler maturity; small initial ecosystem; `M4` (`G0`, `G2`, `G14`) hardware/model benchmarks not yet fully frozen; solo-maintainer bandwidth shared behind Act-1 `Sharbh`. |
| **Opportunities** | High cost of commercial safety-qualified toolchains (MISRA C11 suites, Ferrocene); rising embedded demand for memory-safe C11 drop-in leaves without runtime VM overhead; local-agent coding friction with complex lifetime rules. |
| **Threats** | Incumbent qualification programs (`Ferrocene`, `AdaCore`, `IAR`); `G2` benchmark risk if constrained Rust matches Shulni on `7B`–`14B` models; long embedded procurement cycles; maintainer overload. |

### Competitive Positioning and TCO

| Toolchain | License | Binary / Device Royalty | Qualification & Compliance Model | Primary Gap Shulni Targets |
| :--- | :--- | :--- | :--- | :--- |
| **Shulni (`sn`)** (`Target`) | `Apache-2.0` (`sn-base`: `LLVM-exception`) | None (`$0`) | Open compiler; optional post-`M4` signed LTS & `DSSE` packs | Zero-lifetime agent ergonomics + zero-GC ISO C11 drop-in leaves. |
| **Rust / Ferrocene** | `MIT`/`Apache-2.0` (Ferrocene commercial) | None (Ferrocene subscription) | Mature ISO 26262 / IEC 61508 qualification | Heavy target footprint and `'a` lifetime friction on small local models. |
| **Commercial C11 / MISRA Suites** | Proprietary | Often per-seat or per-node | Certified C compilers plus static analyzers | Manual memory safety burden and high seat/renewal fees. |
| **Zig** | `MIT` | None | Community compiler; no formal contract tier | No built-in `requires`/`ensures` contracts or `Secret<T>` opacity. |
| **Ada / SPARK** | GPL / Commercial (`AdaCore`) | Contract-dependent | Proven formal safety ecosystem | High syntax/training friction and smaller agent-model support. |
| **MoonBit** | Source-available compiler | Restricted compiler terms | Vendor-managed toolchain | Source-available compiler excluded from permissive self-hosted stacks. |

### Jobs-to-be-Done, Personas, and Switching Costs

| Persona | Primary Job (JTBD) | Friction Today | Switching Cost & Reducer |
| :--- | :--- | :--- | :--- |
| **Embedded Firmware Lead** | Replace one crash-prone C parser or codec with a memory-safe module. | Full Rust rewrites stall schedules; C lacks contract checks. | **Low:** Emit one ISO C11 leaf plus tracked `abi/*.h` header with zero runtime VM. |
| **Defense / Air-Gap CISO** | Reproduce and audit every compiler binary entering disconnected builds. | Unverified community downloads and unclear SBOM provenance. | **Medium:** HSM-signed reproducible archives, CycloneDX 1.6 SBOM, `SLSA` proof, escrow. |
| **Local-Agent Builder** | Keep `7B`–`14B` local models productive on safe systems code. | Borrow-checker `'a` loops waste tokens and retries. | **Low:** `edit-CAS` `@fn:k` patching and EBNF grammar packs (`llguidance`). |

### Go-to-Market (GTM) Strategy

Full phase sequencing and distribution channels live in [GTM Strategy](./gtm.md). Commercial activation follows hard gates:

1. **Before `M4`:** Zero paid Shulni SKUs, zero commercial SLAs, zero paid ads.
2. **At `M4` pass (`G0`, `G2`, `G14`):** Bundle Shulni qualification previews strictly with existing Sharbh Enterprise design partners.
3. **Post-`v0.3.0` (`C11` leaf wedge):** Sell Qualified Toolchain LTS Add-On to embedded teams adopting `.sn` leaf modules.
4. **Post-`v1.0.0`:** Expand Safety & Air-Gap Qualification Tier after repeatable proof-pack demand appears.

### TRIZ Contradictions

| # | Contradiction | Pattern | Resolution | Trade-Off |
| :--- | :--- | :--- | :--- | :--- |
| 1 | Open compiler vs. paid business | Extraction | Keep `srx-sn` and `sn-base` `Apache-2.0`; sell notarization, LTS SLA, `DSSE` proof packs, escrow. | Ongoing release-engineering work. |
| 2 | Ambitious language vs. solo bandwidth | Prior Action | Cap at `10%` Labs budget behind `M4` stop-loss; archive cleanly if `G2` fails. | Slower Act-2 shipping pace. |
| 3 | User binary freedom vs. legal risk | Segmentation | `LLVM-exception` on `sn-base` frees user binaries; isolate MSA indemnity in private repo. | Maintain strict `NOTICE`/SBOM separation. |

---

## Risks and Mitigations

### STRIDE Threat Model

| Category | Commercial Threat | Control | Mitigation |
| :--- | :--- | :--- | :--- |
| **Spoofing** | Modified fork impersonates official `srx-sn`. | `TRADEMARKS.md` | Reserve `Shulni` mark; require distinct names on modified forks. |
| **Tampering** | Poisoned cross-compiler or C11 output archive. | Reproducible builds + HSM | Sign archives offline with `DSSE`/`SLSA` and CycloneDX 1.6 SBOMs. |
| **Repudiation** | Disputed contract or stack-bound proof receipt. | Immutable receipts | Sign `DSSE` proof bundles with pinned org keys and SHA-256 digests. |
| **Information Disclosure** | Commercial support bundle exposes firmware code. | Allowlist diagnostics | Emit only version flags, error codes, and digests by default. |
| **Denial of Service** | Unfunded BSP demand diverts maintainer time. | Gate enforcement | Accept target work only via funded upstream sponsorship or post-`M4` roadmap. |
| **Elevation of Privilege** | Stage 1 C11 compiles cryptographic code. | `SN-INV-01` gate | Block crypto, `subtle`, and `zeroize` compilation in Stage 1 C11 (`CI` enforced). |

### Failure-Mode and Effects Analysis (FMEA)

| Failure Mode | Severity | Likelihood | Detection Gate | Recovery |
| :--- | :--- | :--- | :--- | :--- |
| **`G2` fails vs. constrained Rust** | High | Medium | Quarterly `M4` runner (`N >= 3`, `30–50` tasks) | Archive Shulni publicly per `ADR-0009`; zero customer SLA breakage. |
| **Two missed `M4` cycles** | Medium | Medium | Calendar audit | Freeze Act-2 work and keep `Sharbh` Track A focused on Rust. |
| **Premature SLA commitment** | High | Low | Contract review | Forbid paid Shulni SLAs before `M4` `Measured` pass. |
| **License taint in generated output** | Critical | Low | `cargo deny` + `sn-base` check | Keep `Apache-2.0 WITH LLVM-exception` strictly on `crates/sn-base`. |

---

## Non-Goals

* Shulni does not charge per-device, per-binary, or per-seat runtime royalties.
* Shulni does not lock language features, `sn-lsp`, or contract verification behind closed tiers.
* Shulni does not embed license checks, account gates, or telemetry inside the compiler or runtime.
* Shulni does not sell pre-`M4` commercial SLAs or formal ISO 26262 certification claims.
