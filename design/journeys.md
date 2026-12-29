# Shulni User and Agent Journeys

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9
* **References:** [Architecture](./shulni.md) | [Roadmap](./roadmap.md) | [Memory Spec](../specs/memory.md) | [ABI Spec](../specs/abi.md)

This document defines five end-to-end journeys for human developers and local coding agents that build with **Shulni (`sn` / `.sn`)**.

## 1. Prangri GUI Widget Author

A `Prangri` contributor writes a widget layout or diff renderer in `.sn` targeting all `10` runtime crates (`pn-core` through `pn-widgets`).

```mermaid
flowchart LR
    Edit["Edit .sn widget module"] --> Check["srx-sn check (Tier 0, p99 <= 100 ms)"]
    Check --> Arena["Allocate scratch in FrameArena"]
    Arena --> Handle["Store cyclic tree nodes via Handle<T>"]
    Handle --> Emit["Emit strict ISO C11 (Backend Tier 1)"]
    Emit --> Test["Run GCC/Clang UBSan + G13 LUT check"]
```

* Allocate per-frame layout scratch inside `FrameArena` or `PaneEpochArena`.
* Reset the arena once per frame with zero heap fragmentation or GC pauses.
* Represent parent-child widget graphs using generational `Handle<T>` slots in `SlabPool`.
* Pass quantized `RGB565` and `DRM_FORMAT_C8` palettes through `G13` contrast checks.

## 2. Sharbh ADE Kernel Engineer

A `Sharbh` engineer migrates a hot or security-sensitive module (`srxd`, `srx-pty`, `srx-lint`, `srx-vcs`) across a `StranglerSeam`.

* Define a narrow `ModuleSeam` contract in `abi/*.h` stamped with `SRX_ABI_VERSION`.
* Keep audited Rust `Foundation` crates (`rustls`, `rusqlite`, `cedar-policy`, `tree-sitter`, `ropey`, `loro`) behind coarse handle-batched `FoundationBridge` calls.
* Declare explicit `! { Alloc, BlockFfi, Io, Timer }` effects so the compiler blocks lock-held yields (`SN-IR-03`).
* Compile emitted C11 with `-std=c11 -pedantic-errors -Werror` across Linux, macOS, and Windows.

## 3. Bare-Metal `RP2350` MCU Developer

An embedded engineer builds deterministic firmware inside the `256 KiB` static SRAM gate (`McuStaticVault`).

* Depend only on `#![no_std]` `sn-base` and `sn-sys` contracts with zero dynamic heap allocation.
* Reject `Alloc` and unbounded recursion (`SN-IR-02`) at compile time.
* Monitor hardware entropy with NIST SP 800-90B health checks (`RCT` and `APT`) in `sn-sys`.
* Verify static stack and arena ceilings via `srx-sn budget` before flashing hardware.

## 4. External C/C++ Leaf Library Adopter

A C or C++ team adopts one isolated `.sn` module as a drop-in C11 leaf library (`GTM Phase 1` wedge).

```mermaid
flowchart LR
    Sn["Pure .sn leaf module"] --> Build["srx-sn emit (Backend Tier 1)"]
    Build --> Files["leaf.c + leaf.h + source-map.yaml"]
    Files --> Link["Link into CMake / Make / Cargo build"]
    Link --> Trap["Map C traps back to .sn line (G7)"]
```

* Keep the existing host build system, debugger, and runtime untouched.
* Reject GNU extensions, `setjmp`/`longjmp`, and hidden runtime libraries.
* Translate any runtime trap symbol or C line back to its `.sn` span with `source-map.yaml`.

## 5. Local `7B`–`14B` Coding Agent Loop

A local coding agent executes a bounded patch task under the `G2` `LLGuidance` and `G15` `edit-CAS` protocol.

* Load the compact `<= 2,000`-token stdlib index (hard ceiling `4,000` tokens) and Lark EBNF grammar.
* Constrain generation to valid `.sn` syntax before touching disk.
* Read function leases (`@fn:k` handles with 5-tuple hashes) from `target/sn-cache/<hash16>.yaml`.
* Submit atomic `K <= 4` batch patches; stale handles trigger `StaleHandle` without partial writes.
* Read hash-free JSONL diagnostics and auto-apply only `FixKind::Mechanical` edits; route `SignatureWidening`, `CapabilityChange`, and `PqcUnsafe` to human review.
