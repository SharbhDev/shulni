# Shulni Language and Compiler Architecture (`sn` / `.sn`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Architecture
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision & SWOT](./vision.md) | [Roadmap](./roadmap.md) | [Core Principles](../principles/README.md) | [Compiler Spec](../specs/sn.md) | [Memory Spec](../specs/memory.md) | [ABI Spec](../specs/abi.md) | [WASM Spec](../specs/wasm.md) | [ADR Index](../adr/README.md)

This document defines the standalone architecture of **Shulni (`sn` / `.sn`)**, the Right Wing (*Dakshinacara*) programming language of the Sharbh Trinity. Cross-repo Track A/B migration policy lives in [Sharbh ADR-0009](https://github.com/SharbhDev/sharbh/blob/main/adr/0009-shulini.md) and Track A PQC runtime changes live in [Sharbh ADR-0010](https://github.com/SharbhDev/sharbh/blob/main/adr/0010-pqc.md).

## 1. Compiler Pipeline and Backend Ladder

One typed SSA IR drives static checks, sidecar `edit-CAS` patching, and three target backend tiers:

```mermaid
flowchart LR
    Src["Canonical .sn Source"] --> FE["frontend.rs (Lex, Parse, Fmt)"]
    FE --> HIR["HIR + Monomorph (v0.2)"]
    HIR --> IR["ir.rs (Typed SSA, Effects, 3-Stratum Check)"]
    IR --> CAS["cas.rs (edit-CAS @fn:k + JSONL)"]
    IR --> T1["Backend Tier 1: sn-emit-core (ISO C11)"]
    IR --> T2["Backend Tier 2: sn-emit-wasm (WASI 0.3, v0.3)"]
    IR --> T3["Backend Tier 3: Native Emitters (OQ-5, post-v0.4)"]
    T1 --> ABI["Tracked abi/*.h (SRX_ABI_VERSION)"]
    T1 --> PQC["External -fno-lto PQC Archive (SN-INV-01)"]
```

* **`Backend Tier 1` (`sn-emit-core`, `v0.1`–`v0.4`):** Strict ISO C11 (`-std=c11 -pedantic-errors -Werror -ffp-contract=off`; MSVC `/std:c11 /W4 /WX /permissive- /fp:strict /Brepro`) serving Desktop, `512 MiB` ARM SBC, and `RP2350` MCU (`<= 256 KiB` static SRAM).
* **`Backend Tier 2` (`sn-emit-wasm`, Shulni `v0.3.0`):** Direct `wasm32`/`WASI 0.3` emitter serving `Prangri v0.3.0` (`pn-web`, `<= 2.0 MiB` gzip) and `Sharbh v0.4.0` (`srx-wasm`). Verified by `10,000` differential fuzz programs against `Backend Tier 1` (`G10`).
* **`Backend Tier 3` (post-`v0.4`, `OQ-5`):** Optional direct `ARM64`, `x86-64`, `Thumb-2`, and `RV32IMAC` code generators evaluated strictly after `Stage 2a == Stage 2b` (`G8`).

**Terminology rule:** `Stage 0` (`stage0_min.c`), `Stage 1` (Rust bootstrap compiler), `Stage 2a`, `Stage 2b_src`, and `Stage 2c_src` (self-hosted `.sn` compiler) refer strictly to bootstrap self-hosting (`G8`, [ADR-0009](../adr/0009-oracle-retirement.md)), never to the backend ladder. Planned backend dialect updates (`ADR-0010`) live in draft `design/c23-backend.md`.

## 2. Three-Stratum Zero-Lifetime Memory Model (`ADR-0002`, `specs/memory.md`)

Shulni permanently rejects tracing GC, implicit RC, and explicit `'a` lifetime syntax while supporting cyclic UI and ADE object graphs:

| Stratum | Construct | Lifespan & Rules | Primary Use Cases |
| :--- | :--- | :--- | :--- |
| **1. Arenas** | Values, `FrameArena`, `PaneEpochArena`, `CallerArena` | Reset in O(1) at frame or epoch boundary. Optional bounded `! {Alloc}` pool on hosts; zero heap on `RP2350`. | Transient text runs, layout passes, parser buffers, CLI formatting. |
| **2. Second-Class Borrows** | `&T` / `&mut T` function parameters | Non-storable: cannot enter struct fields, closures, or return values. Zero `'a` annotations required. | Read/mutate helpers, slices, iterators, visitor callbacks. |
| **3. Generational Handles** | `Handle<T>` inside `SlabPool<SLOTS>` | ABA-safe `(index, generation)` `u64` keys with explicit `Draining` quarantine (`G12`). | `pn-layout` `SignalGraph` observers, `srxd` sessions, `srx-editor` views, `SecretLease`. |

## 3. Hosting `Prangri` (All `10` Runtime Crates)

`SharbhDev/prangri` currently contains **`10` runtime `pn-*` crates** (`pn-core`, `pn-diff`, `pn-layout`, `pn-platform`, `pn-render`, `pn-sbc`, `pn-seam`, `pn-shell`, `pn-web`, `pn-widgets`) plus excluded `pn-site`. Shulni hosts them across `v0.2.0`–`v0.3.0`:

* **`pn-seam` & `pn-core`:** Expose `StranglerSeam` (`ViewModel` / `UiIntent`), `SrxDisplayList`, overlays, TV focus grid, and `AccessKit` descriptors via queued command buffers (`0` recursive UI reentrancy across effect boundaries, `G11`).
* **`pn-layout` & `pn-diff`:** Map reactive `SignalGraph` nodes onto Stratum 3 `Handle<T>` slots with cycle breakers and `FrameArena` layout sweeps (`0` leaked observers across `50` morphs, `G6`).
* **`pn-sbc`, `pn-render`, `pn-widgets`, `pn-platform`, `pn-shell`:** Compile via `Backend Tier 1` C11 with quantized `RGB565` / `DRM_FORMAT_C8` LUTs (`G13`, `<= 32 MiB` idle `VmRSS`, `0 Hz` dormant, `G14`) and clipboard quarantine.
* **`pn-web`:** Compiles via `Backend Tier 2` (`sn-emit-wasm`) into `<= 2.0 MiB` gzip with zero `wgpu` link, DOM IME/ARIA bridge, and `WebGPU`-to-`Canvas2D` failover.

## 4. Hosting `Sharbh` Core & Coarse `FoundationBridge` Seams

Track A host security crates (`srxd`, `srx-kernel`, `srx-sandbox`, `srx-pty`, and `srx-mobile`) stay permanently in stable Rust per [Sharbh ADR-0009](https://github.com/SharbhDev/sharbh/blob/main/adr/0009-shulini.md) and Sharbh `P-11`. Shulni targets edge, single-board computer, microcontroller, and opt-in leaf modules (`srx-lint`, `srx-proto` non-crypto, `srx-sbc`) behind versioned tracked headers (`abi/*.h`, `SRX_ABI_VERSION = 1u`, zero `cbindgen`, `G16`).

Audited Rust `Foundation` crates remain behind **coarse-grained handle-batched `FoundationBridge` seams**:

* `ropey` & `tree-sitter` -> batched `BufferHandle` range edits and incremental highlight spans (never per-character FFI).
* `cedar-policy` -> batched `PolicyBatch` evaluation with fail-closed `Deny` on error or version mismatch.
* `rusqlite`, `loro`, `rustls`, `iroh`, `alacritty_terminal` -> `StreamFrame` / transaction-scoped FFI boundaries with `catch_unwind` guards.

## 5. Single-Shot Algebraic Effects, Concurrency, and Dispatch (`ADR-0003`)

* **Eight wave-0 effect identifiers:** `Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, `Entropy`.
* **Suspension safety (`G12`):** The compiler forbids holding locks or mutable borrows across yielding calls. Canceled leases enter bounded `Draining` quarantine until terminal `CQE`, `kqueue`, or `CancelIoEx`.
* **Partitioned blocking pools:** `BlockFfi` isolates `fsync`, DNS, and SQLite steps across separate `Net`, `Fs`, and `Db` pools.
* **Tickless idle:** `CoreReactor` runs zero `SQPOLL` threads, zero periodic idle timers, and `WFI`/`WFE` dormancy on `RP2350`.
* **Dispatch tiers:** MCU profiles mandate closed-enum / monomorphized static dispatch (`G11`). Host and `WASI` profiles (`v0.3.0+`) add explicit capability-bounded dispatch tables for plugins and `srx-agent` tool registries.

## 6. Post-Quantum Secret Opacity (`SN-INV-01`, `G17`)

* `sn-base::crypto` defines affine `Secret<T>` handles (`(index, generation)`) and 9 verbs (`kem_encap`, `kem_decap`, `sign`, `verify`, `seal`, `open`, `keygen`, `wrap`, `unwrap`) with zero caller-supplied nonces.
* Hybrid Category 3 suite: `X25519MLKEM768` (`RFC 10024`), `MLDSA65-Ed25519`, `XChaCha20-Poly1305` (sole AEAD on `RP2350`), `SHA-384` / `SHAKE256` / 48-byte `BLAKE3` XOF, and verify-only `SLH-DSA` on `RP2350`.
* `HostOsSlab` (Linux/macOS/Windows) pins non-LTO memory (`mlock`/`VirtualLock`); `McuStaticVault` (`RP2350`) allocates compile-time slots inside `<= 24 KiB` `CryptoArena` (part of `<= 256 KiB` SRAM cap).
* `sn-sys::entropy` supervises `RCT`/`APT` health checks and fails closed with `Err(EntropyFault)`.

## 7. Harness-Side `edit-CAS` Protocol (`G15`)

* Canonical plain-text `.sn` files in Git remain authoritative.
* Sidecar YAML files live under gitignored `target/sn-cache/<hash16>.yaml` (`<= 50 MiB` LRU cap, atomic rename).
* Local `7B`–`14B` models receive `(ep, "@fn:k")`, inferred callee effects, and the `<= 2,000`-token stdlib index — never raw hashes.
* Coupled refactors (`K <= 4`) apply atomically or roll back completely; `K > 4` rejects with exit code `2`.
* Unsafe `fix_kind` values (`signature_widening`, `capability_change`, `pqc_unsafe`) set `auto_fixable: false` and `requires_human_approval: true`.

## 8. Workspace Crates (`v0.0.1`)

| Crate | Workspace | Environment | Role |
| :--- | :--- | :--- | :--- |
| `crates/sn-base` | Member | `#![no_std]`, zero-alloc | Core stdlib (`ArenaSlice`, `FrameArena`, `BufLease`, `SlabPool`, checked math, `SN-INV-01`). |
| `crates/sn-sys` | Member | `#![no_std]`, zero-alloc | `RCT`/`APT` entropy monitor, tickless `CoreReactor`, `BlockFfiPools`, `SpscRing`. |
| `crates/srx-sn` | Member | Pure Rust `std` | `Stage 1` bootstrap compiler (`fmt`, `check`, `emit-c11`, `cas-*`, `map-trap`, `graph`, `budget`, `fix-plan`). |
| `crates/sn-xtask` | Excluded | Pure Rust `std`, zero deps | `docs/plan/agents/gates/site check`, `plan sync`, `agents render`, `install-hooks`. |
| `crates/sn-site` | Excluded | Pure Rust | Static generator for `shulni.dev` and `gh-pages` mirror. |
| `crates/sn-arcade` & `sn-arcade-sys` | Excluded | Rust / `wasm32` | Procedural 3D WebGL2 arcade (`EFFECT: BREAKER`) per [arcade.md](./arcade.md). |

Rust bootstrap crates follow the [ADR-0009](../adr/0009-oracle-retirement.md) shrink-in-place and retirement lifecycle. `crates/sn-sys`, `crates/sn-bridge`, and `crates/sn-verify` shrink to permanent crypto, host-guard, and solver-runner leaves. `crates/sn-base` and `crates/srx-sn` retire after `G8` soak.

## 9. Critical User Journeys (CUJs)

1. **CUJ 1 — Track A Isolation:** `Sharbh` ships releases on stable Rust with zero Track B build or runtime dependency.
2. **CUJ 2 — Misery Floor Verification:** `RP2350` compiles static zero-heap C11 (`<= 256 KiB` SRAM); `512 MiB` SBC hits `<= 32 MiB` idle `VmRSS` (`G5`, `G14`).
3. **CUJ 3 — Local `7B`–`14B` `edit-CAS` Patch:** Agent patches `@fn:3` within `<= 4,000` prompt tokens; `Tier 0` checks return in `p99 <= 100 ms` (`G1`, `G15`).
4. **CUJ 4 — `Prangri` Client Toggle:** Users run `srx-sbc` on SBC or toggle `SRX_GUI_BACKEND=gpui|srx-sbc` on desktop with `<= 1` restart rollback (`G13`, `G16`).
5. **CUJ 5 — Drop-In C11 Leaf:** External C/Rust repos adopt one `.sn` module via tracked `abi/*.h` with zero GC or runtime VM.

## 10. Resolved Open Questions (`OQ-1`–`OQ-7`)

* **`OQ-1` (Closed):** `.srx/c11-toolchains.yaml` defines 6 pinned target entries (`sha256` digests verified by CI).
* **`OQ-2` (Closed):** `srx-sbc` probes `DRM_FORMAT_C8` + `GAMMA_LUT` at startup and falls back to double-buffered `RGB565`.
* **`OQ-3` (Closed):** Language/brand standardized as `Shulni`; *Shulini* reserved for Sanskrit etymology and Sharbh `adr/0009-shulini.md`.
* **`OQ-4` (Closed):** `llguidance` `v1.11.0` (`MIT`) stays strictly optional and feature-gated (`p95 <= 50 ms`).
* **`OQ-5` (Open — Post-`v0.4`):** Evaluate `Backend Tier 3` direct native emitters (`ARM64`, `x86-64`, `Thumb-2`, `RV32IMAC`) against permanent ISO C11.
* **`OQ-6` / `OQ-7` (Closed in Sharbh `ADR-0010`):** Hybrid `X25519MLKEM768`, `MLDSA65-Ed25519` OID `1.3.6.1.5.5.7.6.48`, `X-Wing` label, and `RV32IMAC` verify-only waiver.
