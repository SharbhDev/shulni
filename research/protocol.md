# Shulni Literature Research Protocol

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

This document defines the evidence standards for all Shulni specifications, principles, design briefs, and language dossiers.

## 1. Admitted Trust Tiers

| Tier | Source Class | Admitted Use |
| :--- | :--- | :--- |
| **`T1`** | Peer-reviewed papers (ACM, IEEE, Springer, EPTCS), NIST FIPS, IETF RFCs, ISO standards | Primary normative and counter-evidence backing in `principles/` and `research/`. |
| **`T2`** | Preprints on arXiv with verified IDs and public code or artifacts | Active frontier research with explicit maturity disclaimers. |
| **`T3`** | Live upstream source repositories, official release tags, and SPDX license files | Dossier snapshots, toolchain checks, and API audits. |
| **`T4`** | Reproducible benchmark harnesses run inside this repository | Gate thresholds (`G0` to `G17`) and performance claims. |
| **`T5`** | Independent technical reports (such as `MSR-TR`) with stable publisher URLs | Architectural context when no DOI exists. |
| **`T0`** | Unverified LLM memory or unsourced blog assertions | **Banned.** Mark missing data as `Unmeasured`. |

## 2. Citation and Hygiene Rules

* Format every arXiv citation as a clickable Markdown link to `https://arxiv.org/abs/<id>`.
* Format every DOI citation as a clickable Markdown link to `https://doi.org/<doi>`.
* Record both supporting papers and counter-evidence or threat papers in every principle (`SN-P01` to `SN-P12`).
* Do not commit copyrighted third-party PDF files.
* Re-verify upstream repository metadata before changing any dossier verdict tier.
