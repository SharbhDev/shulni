# Security Policy

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

## Supported Versions

Shulni is at version `0.0.1`. Security reports apply to `main` and active specifications.

| Version | Supported |
| :--- | :--- |
| `main` (`0.0.1`) | Yes |

## Report a Vulnerability

Do not open a public issue for a security vulnerability. Send details privately to `sarvex.jatasra@gmail.com` with subject `[SECURITY] Shulni`.

## Security Scope

* Memory safety, parser bounds, and fail-closed defaults for the lexer, parser, type checker, effect system, proof bridge, and formatter.
* Supply-chain or license violations against [AGENTS.md](./AGENTS.md).

## Signing Fingerprints and Provenance Notes

* **Maintainer SSH signing key fingerprints:** `SHA256:WwQ2rJYJd1x9u6KG1Fe/2yxGG1XXIxbY4cH+xewWaSQ` and `SHA256:WJJJhe2BpwfB08UfMJWYwkeg7WxATwK17Uess1e0F8A` (`.srx/allowed_signers`, ED25519).
* **Org CI file-signing key fingerprint:** `SHA256:vvuveqj20Vy/qoFvVnAXWcQRAJhBMaN4GwdG2GHWD3k` (`.srx/allowed_signers`, ED25519, `file` namespace only).
* **IP/License contamination reports:** Email `sarvex.jatasra@gmail.com` with subject `[PROVENANCE] Shulni`.
* **Historical identity note (`OQ-S3`):** Commit `8abe6a2` (2026-12-21, 1 line in `README.md`) carries `sarvex@ethara.ai` and is preserved intact to avoid history spoliation while waiver review proceeds offline.
