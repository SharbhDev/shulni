# SN-P07: Dual Misery Floor and Tickless Dormancy

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 3 — Compiler and Runtime
* **Sharbh Mapping:** `P-07`, `P-08`
* **References:** [Principles Index](./README.md) | [Architecture](../design/shulni.md) | [Gates Ledger](../.srx/gates.yaml)

## 1. Normative Rule

Every Shulni language feature and stdlib primitive must fit two constrained hardware floors simultaneously: a `512 MiB` Linux ARM SBC (`<= 32 MiB` idle `VmRSS`) and a no-MMU `RP2350` MCU (`<= 256 KiB` static SRAM, zero heap). Idle loops consume `0 Hz` periodic timers.

## 2. Mechanism and Current Bindings

* `crates/sn-base` and `crates/sn-sys` compile under `#![no_std]` with zero heap allocation.
* `CoreReactor` (`crates/sn-sys/src/reactor.rs`) sets `PERIODIC_IDLE_TIMERS = 0` and `SQPOLL_ENABLED = false`.
* `RP2350` replaces `1 kHz` `SysTick` with tickless `WFI`/`WFE` dormancy and reserves `<= 24 KiB` mutually exclusive `CryptoArena` inside the `256 KiB` SRAM cap.

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| `RP2350` zero-heap static SRAM (`G5`, `G11`) | Harness ready | `crates/srx-sn/probes/rp2350/main.sn` + `spsc.rs` |
| SBC `<= 32 MiB` idle `VmRSS` (`G4`, `G14`) | Planned | `Tantrh/prangri` KMS/DRM probe |
| Tickless `0 Hz` idle (`G12`) | Harness ready | `crates/sn-sys/src/reactor.rs` |

## 4. Refused Anti-Patterns

* Requiring `LLVM`, Mesa `Lavapipe`, or a resident `wasmtime` engine on SBC or MCU targets.
* Polling timers during idle frames or spin-waiting on reactor queues.

## 5. Trade-Offs and Precedence

* Designing for `512 MiB` SBC and `256 KiB` SRAM constrains convenience APIs like unbounded vectors, yet produces low-latency desktop and web artifacts by construction.

## 6. Evidence Base

* **Supporting:** [`10.1006/inco.1996.2613`](https://doi.org/10.1006/inco.1996.2613) (Tofte-Talpin static region sizing removes GC heap overhead); [`10.1145/361598.361623`](https://doi.org/10.1145/361598.361623) (modular isolation keeps MCU cores tiny).
* **Counter-Evidence:** [`10.1145/3453483.3454032`](https://doi.org/10.1145/3453483.3454032) (Perceus reuse RC excels on functional host trees, yet still requires heap free-lists unfit for zero-heap `RP2350`).

## 7. Cross-References

* [SN-P08 Regions](./regions.md) | [SN-P09 Effects](./effects.md) | [Roadmap](../design/roadmap.md)
