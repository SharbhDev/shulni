# Agentic Compiler Ergonomics Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Shulni Spec](../specs/sn.md) | [Agents Research](../research/agents.md) | [Journeys](../design/journeys.md)

Shulni treats local `7B`–`14B` coding models as first-class compiler clients without sacrificing plain-text Git readability for humans.

```mermaid
flowchart LR
    Idx["G15 Stdlib Index (<= 2,000 tok)"] --> Gen["LLGuidance EBNF Decoding (G2)"]
    Gen --> Patch["edit-CAS Atomic Patch (K <= 4)"]
    Patch --> Check["Tier 0 Check (p99 <= 100 ms)"]
    Check --> Jsonl["Hash-Free JSONL Diagnostics (FixKind)"]
```

## 1. Compact Context (`G15`) and Constrained Decoding (`G2`)

* `srx-sn` exports a validated YAML stdlib index capped at `2,000` target tokens (`4,000` hard ceiling).
* `srx-sn` exports a Lark EBNF grammar matching `frontend.rs` directly for `LLGuidance` constrained decoding, plus `srx-sn grammar-ebnf --gbnf` for `llama.cpp` and `9` pull-only `400`-token `srx-sn guide <topic>` cards.
* Both artifacts publish live via `sn-site` at `/spec/stdlib-index.yaml` and `/spec/grammar.lark`.

## 2. `edit-CAS` Sidecar Protocol

* Plain-text `.sn` files stay clean in Git; metadata lives in regenerable `target/sn-cache/leases/<epoch>_<path16>.yaml` (`SIDECAR_SCHEMA_VERSION = 3`, `50 MiB` cap).
* Module-level `Sidecar` tracks `file_hash` and `extern_attrs_hash`; each `@fn:k` `FunctionLease` tracks `body_hash`, `sig_hash`, `contract_hash`, `dep_env_hash`, `inferred_effect_hash`, and `inferred_frame_bytes`.
* `apply_batch_patch` limits atomic multi-function edits to `K <= 4` and rejects stale leases cleanly (`CasError::StaleHandle`) with zero partial writes.

## 3. Diagnostic Remediation Classes (`FixKind`)

| `FixKind` | `auto_fixable` | `requires_human_approval` |
| :--- | :---: | :---: |
| `Mechanical` | `true` | `false` |
| `StaleHandle` | `false` | `false` (re-read lease) |
| `SplitRequired` | `false` | `false` (split patch `K <= 4`) |
| `SignatureWidening` | `false` | `true` |
| `CapabilityChange` | `false` | `true` |
| `ContractChange` | `false` | `true` |
| `PqcUnsafe` | `false` | `true` |

## 4. Mechanical Auto-Fixes and Diagnostic Capping

* `srx-sn fix-plan --json <file>` attaches byte-span `edits` (`start_byte`, `end_byte`, `replacement`, `applicability`) to `RepairItem` entries.
* `srx-sn fix [--dry-run] [--json] <files...>` applies only `FixKind::Mechanical` edits marked `machine_applicable` with atomic sibling-temp writes.
* Never auto-apply `SignatureWidening`, `CapabilityChange`, `ContractChange`, or `PqcUnsafe` diagnostics.
* `check`, `pkg-check`, and `cas-patch` cap structured JSONL streams (`8` diagnostics and `4096` bytes by default) while always emitting the first entry.
* Pass `--max-diagnostics <N>` (`0` for unlimited) or `--no-diag-cap` to override capping; omitted entries append one `{"op":"truncated",...}` sentinel line.

## 5. Deterministic Project Repo-Map (`repo-map`)

* `srx-sn repo-map [--seed <file>]... [--max-tokens <N>] [--json] <path...>` maps `.sn` files, directories, or `sn.toml` manifests.
* Symbol ranking uses pure integer `u64`/`u128` Personalized-PageRank iterations (`SN-P04`) for bit-for-bit cross-platform determinism.
* `--max-tokens` defaults to `2000` and packs ranked symbols via binary search; omitted symbols emit `# omitted_symbols: <N>` or `omitted_symbols`.
* Static `G15` `stdlib-index` remains unchanged and separate from project `repo-map`.

## 6. Pure-Rust `stdio` MCP Server (`mcp`)

* `srx-sn mcp [--cache-dir <dir>]` runs a zero-dependency JSON-RPC 2.0 `stdio` server supporting newline and `Content-Length` framing.
* Tools exposed: `shulni_stdlib_index`, `shulni_repo_map`, `shulni_cas_index`, `shulni_cas_patch`, `shulni_check`, and `shulni_fix`.
* Authority-widening diagnostics (`requires_human_approval: true`) emit plain-English approval summaries alongside capped JSONL payloads.
* Every MCP response passes through `inspect::scrub_secret_text` (`K-INV-12` redaction).
