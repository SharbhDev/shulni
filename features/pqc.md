# Post-Quantum Cryptography and `SN-INV-01` Specification

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [ADR-0001](../adr/0001-stage1-c11.md) | [Security Research](../research/security.md) | [Gates](../.srx/gates.yaml)

Shulni isolates cryptographic secrets and post-quantum primitives at the compiler boundary rather than relying on library conventions alone.

## 1. `SN-INV-01` Secret Opacity Rules

* `Secret<T>` and `SecretLease` remain opaque across ordinary `.sn` functions and cannot be formatted, logged, or returned in diagnostics.
* Functions annotated `@crypto_leaf` are **rejected** by the Stage 1 ISO C11 emitter (`sn-emit-core`).
* Cryptographic leaves compile inside external `-fno-lto` static `.a` archives to prevent optimizer dead-store elimination or secret-dependent branch synthesis.
* `CryptoArena` zeroes key buffers with explicit compiler barriers before reuse or release.

## 2. Diagnostic Secret Scrubbing (`K-INV-12`)

`srx-sn/src/c11.rs` checks emitted source maps and diagnostic text against known secret prefixes (`SRX-PQC-SK1:`, `SRX-PQC-WRAP1:`, `AKIA`, `ghp_`, `sk-ant-`, `sk-proj-`, `-----BEGIN `) and fails closed on matches.

## 3. Entropy Health and PQC Sub-Gates (`PQC-1` to `PQC-7`)

* `sn-sys` implements NIST SP 800-90B Repetition Count Test (`RCT`) and Adaptive Proportion Test (`APT`) with power-loss recovery and forward-secrecy checks.
* `sn-base` validates suite metadata, OID labels, and `M'` framing for hybrid `ML-KEM-1024` / `ML-DSA-87` contracts.
* All `7` PQC sub-gates live in `.srx/gates.yaml` and are enforced by `cargo xtask gates check`.
