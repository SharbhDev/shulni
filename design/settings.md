# Shulni Configuration and Policy Contract

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Defaults](../features/defaults.md) | [Feature Freeze](../features/freeze.md) | [ABI Spec](../specs/abi.md)

This document defines repository manifests, environment variables, CLI flags, and fail-closed precedence rules for **Shulni (`sn` / `.sn`)**.

## 1. Tighten-Only Precedence Ladder

Configuration applies in strict order from lowest to highest. Untrusted repository files cannot weaken security or memory invariants.

```mermaid
flowchart LR
    Def["Built-in Fail-Closed Defaults"] --> Org["User / Host Policy"]
    Org --> Repo["Repository Manifest (sn.toml / .srx/)"]
    Repo --> Cli["Explicit CLI Flags and Env Vars"]
    Cli --> Lock["Hard Invariants (SN-INV-01, -Werror)"]
```

* Project manifests cannot disable `SN-INV-01` secret opacity or `-fno-lto` cryptographic archive isolation.
* Project manifests cannot remove `-std=c11 -pedantic-errors -Werror` from `Backend Tier 1`.
* Unknown config keys fail closed during validation rather than passing silently.

## 2. Repository Control Files (`.srx/`)

| File | Schema / Purpose | Mutation Rule |
| :--- | :--- | :--- |
| `.srx/gates.yaml` | `18` primary + `7` PQC adoption gates (`sn-site` checks exact count). | Update evidence fields only with verified receipts. |
| `.srx/c11-toolchains.yaml` | `6` pinned C11 host/cross toolchains and sanitizer flags. | Pin exact version floors and SHA-256 digests. |
| `.srx/ste-glossary.toml` | Project Technical Names and Technical Verbs (zero ASD text). | Add new project terms here as needed. |
| `.srx/allowed_signers` | Authorized SSH public keys for `SHA256SUMS.sig` verification. | Rotate via SSH-signed maintainer commit. |

## 3. Environment Variables and Flags

| Variable / Flag | Default | Effect |
| :--- | :--- | :--- |
| `SRX_SN_CC` | Auto-detect (`cc`/`clang`/`gcc`) | Selects the C11 compiler for conformance tests (`G9`). |
| `SRX_SN_CACHE_DIR` | `target/sn-cache` | Overrides `edit-CAS` sidecar directory (`50 MiB` cap). |
| `SRX_NO_PREBUILT` | Unset | Forces parent `sharbh` `cargo xtask sn` to rebuild `srx-sn` from source. |
| `SRX_GIT_SHA` | `HEAD` | Stamps `build-manifest.json` during CI portal builds. |
| `NO_COLOR` | Unset | Disables ANSI escape sequences; keeps bracketed labels (`[PASS]`, `[ERR]`). |

## 4. Planned Package Manifest (`sn.toml`, `v0.2.0`)

`sn.toml` uses YAML/TOML flat declarative keys without executable build scripts:

```toml
[package]
name = "example_leaf"
version = "0.1.0"
edition = "2026"
profile = "host" # or "mcu" (zero Alloc) or "crypto_leaf" (-fno-lto .a)

[targets]
c11_std = "c11"
max_frame_bytes = 4096
```

* Declarative-only manifests block arbitrary build-time code execution (`build.rs` equivalent is forbidden).
* Dependency entries pin SHA-256 digests and closed SPDX allowlist licenses (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unlicense`, `CC0-1.0`, `Apache-2.0 WITH LLVM-exception`).
