# Shulni Release Roadmap (`v0.0.1` to `v1.0.0`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Dual-Gate Roadmap
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision](./vision.md) | [Architecture](./shulni.md) | [Oracle Retirement Design](./rfc-oracle-retirement.md) | [ADR-0009](../adr/0009-oracle-retirement.md) | [Plan DAG](../plan/README.md) | [DEFERRED.md](../DEFERRED.md) | [Gates Ledger](../.srx/gates.yaml)

This roadmap separates **Shulni language SemVer releases** (`v0.1.0` to `v1.0.0`, tracked in `plan/`) from **Sharbh Track B adoption gates** (`G0` to `G17` and `G17.1` to `G17.7`, frozen in `.srx/gates.yaml`).

```mermaid
flowchart LR
    V00["v0.0.1 (Canon + Bootstrap Compiler)"] --> V01["v0.1.0 (Real Types, Yield, Agent Loop, G0-G2/G5/G9/G15)"]
    V01 --> V02["v0.2.0 (Modules, Generics, 3-Stratum, 10 pn-* Crates, one .sn CLI)"]
    V02 --> V03["v0.3.0 (Backend Tier 2 WASI 0.3, FoundationBridge, Sharbh Core)"]
    V03 --> V04["v0.4.0 (Full Stage 2a==2b, sn-lsp, DWARF v5, OQ-5)"]
    V04 --> V10["v1.0.0 (Public GA Freeze, Registry, Fuzz, Soak, GTM)"]
```

## 1. Compiler Status

This table records live features in the current tree and planned milestones. See [DEFERRED.md](../DEFERRED.md) for open work.

| Area | Current Support | Status or Target |
| :--- | :--- | :--- |
| `frontend.rs` & `c11.rs` control flow | Supports `if`/`else if`, `loop`, `while`, `continue`, early `return`, bitwise ops, shift traps (`>= 64`). | Live (`v0.0.1`) |
| `ir.rs` generics, arrays, tagged enums | `Option<T>`, `Result<T, E>`, tagged enums, `[T; N]`, user generics, and closed static interfaces monomorphize with zero erasure (`t-v01-real-types`, `t-v02-generics`). | Live (`v0.2.0` done) |
| `c11.rs` `Yield` state-machine hoisting | Multi-block `while`/`switch` state machine, hoisted pointer-free live slots (`srx_slice_t`), computed topological subframes, and `1023`-case ISO C11 chunking (`t-v01-yield-hoisting`). | Live (`v0.1.0` done) |
| `guide.rs` `LLGUIDANCE_EBNF` | The grammar and parser support `::` paths in imports and enum variants, and `::<...>` type arguments. Import stdlib items before use. | Live (`v0.1.0` done) |
| `sn-base` & `sn-sys` | Native `.sn` stdlib packages `stdlib/sn-base` and `stdlib/sn-sys` (`sn.toml`, `sn.lock`, zero `! {Alloc}`) pass `HostOsSlab` and UBSan alongside the `#![no_std]` Rust bootstrap crates; `PQC_PROFILE` rejects `Aes256GcmSivHostOnly` on `McuStaticVault`, while `math`, `slice`, `lease`, `spsc`, and `reactor` pass `McuStaticVault` (`t-v02-sn-stdlib`). | Live (`v0.2.0` done) |
| `wave4/stage2/*.sn` | Five POD kernel modules linked via C driver `srx_sn_stage2.c`; full compiler self-host arrives in `v0.4.0` (`SN-DEF-008`). | `v0.4.0` |
| `Backend Tier 2` (`sn-emit-wasm`) | Implemented in `crates/srx-sn/src/wasm.rs` ahead of Sharbh `v0.4.0` `srx-wasm` (`t-v03-wasm-backend`). | Live (`v0.3.0` done) |
| `G0`, `G2`, `G5` measurements | Updated `G0` and `G2` evidence remains open (`SN-DEF-007`). Gate `G5` passed. | `v0.1.0` |
| `G11` device clause and `G14` | The RP2350 and Pi Zero 2 W harnesses are ready. Physical receipts remain open (`SN-DEF-010`). | `v0.2.0` |
| `G17.1`–`G17.2` | NIST ACVP and quiet-host timing runs remain open (`SN-DEF-009`). | `v0.3.0` |
| Agent edit loop | MCP defaults writes to preview-and-copy. `llms.txt` is an operator procedure. The 60-second blood repair demo is live. | `v0.1.0` |

## 2. SemVer Milestones and Exit Gates

| Release | Theme | Key Deliverables | Exit Thresholds | Sharbh Gates |
| :--- | :--- | :--- | :--- | :--- |
| **`v0.0.1`** | Canon & Scaffold | `srx-sn` bootstrap compiler, `sn-base`/`sn-sys` Rust crates, `sn-xtask`, `sn-site`, 12 principles, 15 dossiers, GTM/SWOT. | All required CI jobs green; `docs/plan/agents/gates/site check` exit `0`. | `G1`, `G9`, `G15`, `G16` (harnesses) |
| **`v0.1.0`** | Bootstrap Parity | Sync `guide.rs` EBNF; real `Result<T, E>`, `Option<T>`, tagged enums, fixed arrays; real multi-block `Yield` hoisting; complete `G0`, `G2`, and `G5` measurements; ship the agent edit loop. | Zero erased enums/arrays; zero UBSan/ASan/MSan/TSan hits; `G2` 3-arm CI report published; one previewed `edit-CAS` repair on `probes/blood/main.sn`. | `G0`, `G1`, `G2`, `G5`, `G9`, `G11` (compiler clause only), `G15` |
| **`v0.2.0`** | Modules, Generics & `Prangri` | `sn.toml` module loader; monomorphized generics + static interfaces; non-storable `&`/`&mut` + `Handle<T>`; `.sn`-native `sn-base`/`sn-sys`; host all `10` `pn-*` crates; ship one `.sn` CLI program; run the deferred device probes. | `<= 32 MiB` SBC idle `VmRSS`; `0` leaked observers (`50` morphs); `44` theme/`CVD` LUT parity; one `.sn` CLI program checks and runs; commit `G11` and `G14` device receipts. | `G4`, `G6`, `G11` (device clause), `G13`, `G14`, `G16` |
| **`v0.3.0`** | `Sharbh` Core & `WASI 0.3` | `Backend Tier 2` (`sn-emit-wasm` for `pn-web` & `srx-wasm`); coarse `FoundationBridge` codegen; host dispatch seams; migrate `srxd`, `srx-pty`, `srx-editor`, `srx-kit`, `srx-agent`, `srx-vcs`, `srx-lint`. | `>= 10,000` `Tier 1` vs `Tier 2` fuzz parity; `<= 2.0 MiB` gzip `pn-web`; `10,000` reactor cancels clean; `60 d` `srx-lint` canary. | `G3`, `G7`, `G10`, `G12`, `G16`, `G17.1`–`G17.7` |
| **`v0.4.0`** | Self-Host, LSP & `OQ-5` | Full `srx-sn` rewritten in `.sn`; incremental `sn-lsp`; DWARF v5 source-map debug; evaluate `Backend Tier 3` native emitters (`OQ-5`). Publish the self-host fixpoint only after the 3-OS match. | `SHA-256(Stage 2a) == SHA-256(Stage 2b)` on 3 OSes; pre-`G8` external audit complete. | `G8`, `G11` (self-hosted compiler clause) |
| **`v1.0.0`** | Public GA Freeze | Freeze `.sn` `1.0` grammar, IR, ABI; public package registry + `SHA-256` lockfile; GTM public launch kit (`SKILL.md`, interactive drills). The `v0.1.0` agent procedure stays the first-edit kit. | `72 h` soak; `10M` fuzz runs; CycloneDX `1.6` SBOM + `sigstore`/`DSSE` signed releases. | All `G0`–`G17` |

`v0.1.0` ships without the RP2350 `G11` device receipt and the Pi Zero 2 W `G14` receipt.
Neither gate passes until its receipt meets all thresholds.

## 3. Dual-Gate Crosswalk Rule

1. Keep `.srx/gates.yaml` frozen at exactly `18` primary + `7` PQC sub-gates (`sn-site` validates this exact count).
2. Track every compiler task inside `plan/tasks/*.md` with `ext.milestone` and `ext.satisfies_gates`.
3. Note timing difference explicitly: **Shulni `v0.3.0`** delivers `Backend Tier 2` (`sn-emit-wasm`) ahead of **Sharbh `v0.4.0`** (`srx-wasm`) so `Prangri v0.3.0` (`pn-web`) consumes it first.

## 4. Crate-by-Crate Oracle Retirement and Rollback Matrix

Per [ADR-0009](../adr/0009-oracle-retirement.md) and [rfc-oracle-retirement.md](./rfc-oracle-retirement.md), Rust bootstrap crates follow a three-step lifecycle: (1) shadow parity (`1` minor release, or `>= 30` days and `50` green 3-OS commits, with Rust non-crypto feature freeze and `stderr` deprecation warnings on `=rust` overrides), (2) default flip, and (3) duplicate Rust retirement. Post-retirement `=rust` requests fail closed with `exit 4` (`SRX_ERR_ORACLE_RETIRED`), keeping `exit 3` for I/O errors. Physical hardware probes (`SN-DEF-007`) stay unblocked.

| Crate / Surface | Disposition | Canonical `.sn` Target | Surviving Rust Leaf | Switch Boundary | Phase |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`sn-base`** | Retire after parity | `stdlib/sn-base` (`Apache-2.0 WITH LLVM-exception`) | Move `src/crypto.rs` (`PqcEngine`, `Secret<T>`, `ct_eq_bytes`) to `crates/sn-sys` | Compile-time manifest / Git revert | P0–P3 |
| **`sn-sys`** | Shrink in place | `stdlib/sn-sys` (`reactor`, `spsc`, non-crypto `dtn`, `McuVault8` policy) | `-fno-lto` crypto, `wipe.rs`, `entropy.rs`, `McuStaticVault`, `HostOsSlab`, moved `crypto.rs` | Compile-time manifest / Git revert | P0–P3 |
| **`sn-bridge`** | Shrink in place | `stdlib/sn-bridge` (`schema`, `codegen`, `pqc_mtu`, lint, routes) | `catch_unwind`, `size_of`/`offset_of!`, inline lease/status/`SRX_ABI_VERSION`, host router | `BridgeCrate` runtime env vars | P0–P3 |
| **`sn-verify`** | Shrink in place | `tools/sn-verify` (pure `V1`, `smt2`, shrinking, `SARIF 2.1.0`) | Thin CLI runner (`cvc5.rs`, `cache.rs`, `soundness.rs`, zero `srx-sn` dep) | `SRX_BACKEND_SN_VERIFY=rust\|sn` | P1–P2 |
| **`srx-sn`** | Migrate and retire | `compiler/srx-sn` + `bootstrap/stage0/stage0_min.c` | None post-soak (signed tag `v0.4.0-rust-oracle-eol`) | `SRX_SN_BACKEND=rust\|sn` (`exit 4` post-EOL) | P0–P3 |
| **`sn-island`** | Retire lib; keep `sn-island-boot` | `compiler/srx-sn/src/studio_wasm.sn` (`Backend Tier 2` `sn-emit-wasm`) | `sn-island-boot` binary only (zero `srx-sn` dep); retire `crates/sn-island-sys` | `SRX_SN_BACKEND=rust\|sn` at site build | P1 |
| **`sn-lsp`** | Defer `.sn` post-`v0.4.0` | Future `tools/sn-lsp` (`v1.x`) | Pure Rust via 3-op `srx-sn worker --stdio` | `SRX_SN_BACKEND=rust\|sn` | P1 |
| **`sn-reg`** | Defer `.sn` post-`v0.4.0` | Future `tools/sn-reg` (`v1.x`) | Pure Rust with local manifest/`TargetProfile` parser | N/A | P1 |
| **`sn-xtask`, `sn-site`, `sn-arcade*`, `sn-flagship*`** | Permanent Rust/WASM | N/A | Permanent pure Rust (`*-sys` WASM `cdylib` leaves) | N/A (`sn-site` honors `SRX_SN_BACKEND`) | P0–P3 |

## 5. Agent Edit Loop

`v0.1.0` adds a bounded agent edit loop. An agent finds a lease, previews one `edit-CAS` patch, and commits only after the reviewed digest matches.

* Rewrite `llms.txt` as an operator procedure. The file tells a client how to check one probe, preview one patch, and verify the result.
* Ship a minimal `SKILL.md` for that first edit. The public `v1.0.0` launch kit stays later.
* Default MCP writes to preview and copy. Keep the original `.sn` file intact until the reviewed digest matches.
* Add a thin `search` and `execute` MCP facade over the six live tools. Keep the CLI surface.
* Publish a 60-second demo on `probes/blood/main.sn`. The demo checks, fails, repairs `@fn:k`, and checks again.
* Place live `G0`, `G2`, and `G5` receipts on the first screen. Keep remaining gaps in `DEFERRED.md`.
* Keep canonical `.sn` source as the authority. Refuse binary-byte editing of emitted C11.

`v0.2.0` ships one `.sn` CLI program after the native stdlib lands. Track this work in [`t-v01-agent-loop`](../plan/tasks/t-v01-agent-loop.md) and [`t-v02-sn-cli`](../plan/tasks/t-v02-sn-cli.md).
