---
name: research
description: Maintain live-verified T1-T5 literature records, BibTeX entries, PRISMA-S receipts, and domain briefs in research/.
---

# Shulni Literature Research Workflow

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Use this skill when adding or auditing academic citations, standards, or benchmark evidence inside `research/`.

## Rules

* Accept only verified `T1`–`T5` sources (DOI, arXiv, ISO/IEC, NIST, or primary repositories).
* Reject `T0` unverified model memory.
* Format every arXiv reference as a clickable Markdown link to `https://arxiv.org/abs/<id>`.
* Format every DOI reference as a clickable Markdown link to `https://doi.org/<doi>`.
* Never commit copyrighted third-party PDF files.

## Procedure

1. Verify each source URL, identifier, venue, year, and title from a primary index.
2. Add the structured record to `research/catalog.yaml`.
3. Add the matching BibTeX entry to `research/references.bib`.
4. Append a PRISMA-S search receipt line to `research/receipts.jsonl`.
5. Update the relevant domain brief (`memory.md`, `effects.md`, `verification.md`, `agents.md`, or `security.md`).
6. Run `cargo xtask docs check` to verify links, headers, and ASD-STE100 rules.
