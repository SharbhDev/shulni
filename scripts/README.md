# Pure-Rust Automation and Packaging (`scripts/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Shulni runs all repository automation, documentation checks, gate checks, and static portal builds in pure Rust via `crates/sn-xtask` (`cargo xtask`). Shell and PowerShell scripts (`.sh`, `.bash`, `.ps1`) are forbidden under `scripts/` and `benches/`.

```mermaid
flowchart LR
    Src["Repository Sources and VERSION"] --> Xtask["crates/sn-xtask (cargo xtask)"]
    Xtask --> Docs["docs, plan, agents, gates, changelog checks"]
    Xtask --> Site["sn-site dual-target portal builds"]
    Src --> Rel["GitHub Release workflow (.github/workflows/release.yml)"]
    Rel --> Bins["srx-sn, sn-lsp, sn-bridge, sn-reg, and stdlib"]
    Rel --> Sig["SHA256SUMS + SHA256SUMS.sig (.srx/allowed_signers)"]
```

## Policy Rules

* Do not commit `.sh`, `.bash`, or `.ps1` files inside `scripts/` or `benches/`.
* Keep `.githooks/*` as minimal POSIX trampolines that call `cargo xtask hook`.
* Verify release checksums with `ssh-keygen -Y verify -f .srx/allowed_signers -I sarvex@shulni -n file -s SHA256SUMS.sig < SHA256SUMS`.
* Use `crates/sn-xtask` (zero external dependencies) for all local and CI verification steps.

## Release Artifacts

| Artifact | Channel | Contents |
| :--- | :--- | :--- |
| Platform archives | Stable and prerelease | `srx-sn`, `sn-lsp`, `sn-bridge`, `sn-reg`, and the native `.sn` standard library with ABI headers. |
| Release and channel metadata | Stable and prerelease | Release manifest and channel feed. The feed names the `stable`, `alpha`, `beta`, or `rc` channel. |
| `SHA256SUMS` and `SHA256SUMS.sig` | Stable and prerelease | SHA-256 inventory and SSH signature. Verify the signature with `.srx/allowed_signers`. |

The [stable `v0.0.1` release](https://github.com/Tantrh/shulni/releases/tag/v0.0.1) contains Linux, macOS, and Windows archives.
