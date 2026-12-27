# Shulni Release Roadmap (`v0.0.1` to `v1.0.0`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Dual-Gate Roadmap
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision](./vision.md) | [Architecture](./shulni.md) | [Plan DAG](../plan/README.md) | [DEFERRED.md](../DEFERRED.md) | [Gates Ledger](../.srx/gates.yaml)

This roadmap separates **Shulni language SemVer releases** (`v0.1.0` to `v1.0.0`, tracked in `plan/`) from **Sharbh Track B adoption gates** (`G0` to `G17` and `G17.1` to `G17.7`, frozen in `.srx/gates.yaml`).

```mermaid
flowchart LR
    V00["v0.0.1 (Canon + Bootstrap Compiler)"] --> V01["v0.1.0 (Real Types, Yield, G0-G2/G5/G9/G15)"]
    V01 --> V02["v0.2.0 (Modules, Generics, 3-Stratum, 10 pn-* Crates)"]
    V02 --> V03["v0.3.0 (Backend Tier 2 WASI 0.3, FoundationBridge, Sharbh Core)"]
    V03 --> V04["v0.4.0 (Full Stage 2a==2b, sn-lsp, DWARF v5, OQ-5)"]
    V04 --> V10["v1.0.0 (Public GA Freeze, Registry, Fuzz, Soak, GTM)"]
```

## 1. Honest `v0.0.1` Compiler Reality Audit

Per `SN-P06`, this table distinguishes working `v0.0.1` code from planned compiler milestones (tracked in [DEFERRED.md](../DEFERRED.md)):

| Area | Live `v0.0.1` Status | Target Version |
| :--- | :--- | :--- |
| `frontend.rs` & `c11.rs` control flow | Supports `if`/`else if`, `loop`, `while`, `continue`, early `return`, bitwise ops, shift traps (`>= 64`). | Live (`v0.0.1`) |
| `ir.rs` generics, arrays, tagged enums | `Option<T>`, `Result<T, E>`, tagged enums, `[T; N]`, user generics, and closed static interfaces monomorphize with zero erasure (`t-v01-real-types`, `t-v02-generics`). | Live (`v0.2.0`-scope prototype, `VERSION = 0.0.1`) |
| `c11.rs` `Yield` state-machine hoisting | Multi-block `while`/`switch` state machine, hoisted pointer-free live slots (`srx_slice_t`), computed topological subframes, and `1023`-case ISO C11 chunking (`t-v01-yield-hoisting`). | Live (`v0.1.0`-scope prototype, `VERSION = 0.0.1`) |
| `guide.rs` `LLGUIDANCE_EBNF` | Synced 1:1 with `frontend.rs` (`t-v01-ebnf-sync` done; `::` paths staged with `t-v01-real-types` / `t-v02-modules`). | Live (`v0.0.1` -> `v0.1.0`) |
| `sn-base` & `sn-sys` | Native `.sn` stdlib packages `stdlib/sn-base` and `stdlib/sn-sys` (`sn.toml`, `sn.lock`, zero `! {Alloc}`) pass `HostOsSlab` and UBSan alongside the `#![no_std]` Rust bootstrap crates; `PQC_PROFILE` rejects `Aes256GcmSivHostOnly` on `McuStaticVault`, while `math`, `slice`, `lease`, `spsc`, and `reactor` pass `McuStaticVault` (`t-v02-sn-stdlib`). | Live (`v0.2.0`-scope prototype, `VERSION = 0.0.1`) |
| `wave4/stage2/*.sn` | Five POD kernel modules linked via C driver `srx_sn_stage2.c`; full compiler self-host arrives in `v0.4.0` (`SN-DEF-008`). | `v0.4.0` |
| `Backend Tier 2` (`sn-emit-wasm`) | Implemented in `crates/srx-sn/src/wasm.rs` ahead of Sharbh `v0.4.0` `srx-wasm` (`t-v03-wasm-backend`). | Live (`v0.3.0`-scope prototype, `VERSION = 0.0.1`) |
| Physical `G0`/`G2`/`G14` & `G17.1`–`G17.2` | Harnesses ready; physical Pi Zero 2 W, `RP2350`, `7B–14B` models, and ACVP/dudect runs pending (`SN-DEF-007`). | `v0.1.0`–`v0.3.0` |

## 2. SemVer Milestones and Exit Gates

| Release | Theme | Key Deliverables | Exit Thresholds | Sharbh Gates |
| :--- | :--- | :--- | :--- | :--- |
| **`v0.0.1`** | Canon & Scaffold | `srx-sn` bootstrap compiler, `sn-base`/`sn-sys` Rust crates, `sn-xtask`, `sn-site`, 12 principles, 15 dossiers, GTM/SWOT. | All CI jobs green; `docs/plan/agents/gates/site check` exit `0`. | `G1`, `G9`, `G15`, `G16` (harnesses) |
| **`v0.1.0`** | Bootstrap Parity | Sync `guide.rs` EBNF; real `Result<T, E>`, `Option<T>`, tagged enums, fixed arrays; real multi-block `Yield` hoisting; run physical `G0`, `G2`, `G5`, `G14`. | Zero erased enums/arrays; zero UBSan/ASan/MSan/TSan hits; `G2` 3-arm CI report published. | `G0`, `G1`, `G2`, `G5`, `G9`, `G11`, `G14`, `G15` |
| **`v0.2.0`** | Modules, Generics & `Prangri` | `sn.toml` module loader; monomorphized generics + static interfaces; non-storable `&`/`&mut` + `Handle<T>`; `.sn`-native `sn-base`/`sn-sys`; host all `10` `pn-*` crates. | `<= 32 MiB` SBC idle `VmRSS`; `0` leaked observers (`50` morphs); `48` theme/`CVD` LUT parity. | `G4`, `G6`, `G13`, `G14`, `G16` |
| **`v0.3.0`** | `Sharbh` Core & `WASI 0.3` | `Backend Tier 2` (`sn-emit-wasm` for `pn-web` & `srx-wasm`); coarse `FoundationBridge` codegen; host dispatch seams; migrate `srxd`, `srx-pty`, `srx-editor`, `srx-kit`, `srx-agent`, `srx-vcs`, `srx-lint`. | `>= 10,000` `Tier 1` vs `Tier 2` fuzz parity; `<= 2.0 MiB` gzip `pn-web`; `10,000` reactor cancels clean; `60 d` `srx-lint` canary. | `G3`, `G7`, `G10`, `G12`, `G16`, `G17.1`–`G17.7` |
| **`v0.4.0`** | Self-Host, LSP & `OQ-5` | Full `srx-sn` rewritten in `.sn`; incremental `sn-lsp`; DWARF v5 source-map debug; evaluate `Backend Tier 3` native emitters (`OQ-5`). | `SHA-256(Stage 2a) == SHA-256(Stage 2b)` on 3 OSes; pre-`G8` external audit complete. | `G8`, `G11` |
| **`v1.0.0`** | Public GA Freeze | Freeze `.sn` `1.0` grammar, IR, ABI; public package registry + `SHA-256` lockfile; GTM public launch kit (`SKILL.md`, interactive drills). | `72 h` soak; `10M` fuzz runs; CycloneDX `1.6` SBOM + `sigstore`/`DSSE` signed releases. | All `G0`–`G17` |

## 3. Dual-Gate Crosswalk Rule

1. Keep `.srx/gates.yaml` frozen at exactly `18` primary + `7` PQC sub-gates (`sn-site` validates this exact count).
2. Track every compiler task inside `plan/tasks/*.md` with `ext.milestone` and `ext.satisfies_gates`.
3. Note timing difference explicitly: **Shulni `v0.3.0`** delivers `Backend Tier 2` (`sn-emit-wasm`) ahead of **Sharbh `v0.4.0`** (`srx-wasm`) so `Prangri v0.3.0` (`pn-web`) consumes it first.
