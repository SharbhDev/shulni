# Shulni Go-To-Market (GTM) Strategy

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Strategy
* **Standard:** ASD-STE100 Issue 9
* **References:** [Vision & SWOT](./vision.md) | [Roadmap](./roadmap.md) | [Landscape Matrix](./landscape.md) | [Dossier Catalog](../dossiers/README.md)

## 1. Strategic Positioning Statement

> For systems engineers, embedded builders, and local-agent teams hitting lifetime friction (`'a` loops in local `7B`–`14B` models) or unverified C11 footguns, **Shulni (`sn` / `.sn`)** replaces lifetimes and macros with lexical arenas and explicit effects. The compiler emits strict ISO C11 and `WASI 0.3` with opaque `Secret<T>` values, contracts, and atomic `@fn:k` `edit-CAS` patches.

<!-- srx:sync:start:trinity_matrix -->
| Pillar | Prefix | Role |
| :--- | :--- | :--- |
| [**Sharbh**](https://sharbh.dev/) | `sr` / `srx` | Sharbh runs local code agents across six native surfaces in five monotonic Rust layers with CoW worktrees, secret-injecting srx-proxy, Cedar policies, and instant /undo rollback. |
| [**Shulni**](https://shulni.dev) | `sn` / `.sn` | Shulni compiles explicit effects, lexical arenas, opaque secrets, and contracts to strict ISO C11 and WASI 0.3 for constrained boards, MCUs, Prangri UIs, and local AI. |
| [**Prangri**](https://prangri.dev/) | `pn` | Prangri builds security-hardened Apache-2.0 UI in Shulni (.sn) with F0-F5 Optical adaptive fidelity, 44-state contrast audits, and Safety Capsules behind StranglerSeam. |
| [**Mandrh**](https://mandrh.dev/) | `mn` | Mandrh isolates autonomous agents in hardware-verified compartments with a 12-op capability ABI, sealed Tier A/B fork_world(), zero-SSH hardened Linux UKI, and channel-bound attestation (ADR-0033). |
<!-- srx:sync:end:trinity_matrix -->

**Anti-hype rule:** Do not market Shulni as a "Rust killer" or cite unmeasured speed claims. Lead with reproducible benchmarks, tracked `abi/*.h` drop-in C11 compatibility, and real production dogfooding in `Prangri` and `Sharbh`.

## 2. Four-Phase GTM Ladder (Avoiding the Cold-Start Death Valley)

```mermaid
flowchart LR
    P0["Phase 0 (v0.1): Open Proof Benchmarks (G2, G5, G14)"] --> P1["Phase 1 (v0.2-v0.3): Trinity Dogfood (Prangri + Sharbh)"]
    P1 --> P2["Phase 2 (v0.3-v0.4): C11 Leaf Drop-In Wedge (abi/*.h)"]
    P2 --> P3["Phase 3 (v1.0): Public Ecosystem & Agent Kit Launch"]
```

### Phase 0 — Proof-by-Benchmark (`v0.1.0`)
* **Objective:** Win credibility among skeptical systems engineers before asking anyone to write `.sn`.
* **Artifacts:** Open reproducible `G2` 3-arm benchmark (raw Rust vs. harness-matched constrained Rust vs. Shulni on `7B`–`14B` models), Pi Zero 2 W `<= 32 MiB` demo (`G14`), and `RP2350` `<= 256 KiB` SRAM binary (`G5`).
* **Gate:** Publish raw logs, confidence intervals, and negative results openly.

### Phase 1 — Trinity Dogfooding (`v0.2.0`–`v0.3.0`)
* **Objective:** Prove Shulni can build real software, not toy Fibonacci demos.
* **Artifacts:** All `10` `Prangri` GUI crates (`srx-sbc`, Desktop, `pn-web` `<= 2.0 MiB` gzip) and opt-in Sharbh leaf modules (`srx-lint`, `srx-proto` non-crypto, `srx-sbc`). Per Sharbh `ADR-0009`, Sharbh Track A host crates (`srxd`, `srx-kernel`, `srx-sandbox`, `srx-pty`, `srx-mobile`) stay permanently in stable Rust.
* **Story:** Every bug discovered in `Prangri` or opt-in leaf seams hardens the compiler before external adopters arrive.

### Phase 2 — C11 Leaf Drop-In Wedge (`v0.3.0`–`v0.4.0`)
* **Objective:** Lower adoption friction from "rewrite your app" to "add one `.sn` leaf module."
* **Target Wedge:** Safety-critical parsers, state machines, protocol codecs, and `RP2350` drivers inside existing C, C++, and Rust repositories.
* **Mechanism:** `srx-sn emit-c11` outputs zero-dependency ISO C11 plus a tracked `abi/*.h` header (`SRX_ABI_VERSION`, `_Static_assert`). Zero runtime VM, zero GC, zero build-system lock-in.

### Phase 3 — Public `v1.0.0` Ecosystem Launch
* **Objective:** Open external package publishing, IDE ergonomics, and community adoption.
* **Launch Assets:**
  * Zero-JS interactive site (`shulni.dev`) with live compiler-backed drills and six WebGL2 arcade labs (`0 B` JS on docs and core routes).
  * Machine-readable agent kits: `/llms.txt`, `/llms-full.txt`, `/spec/stdlib-index.yaml` (`<= 2,000` tokens), `/spec/grammar.lark`, and portable `SKILL.md` packs.
  * Incremental `sn-lsp` with VS Code, Zed, Neovim, and Sharbh extensions.
  * `SHA-256`-verified package manifest (`sn.toml`) and minimal registry.

## 3. Distribution Channels

| Channel | Audience | Primary Asset |
| :--- | :--- | :--- |
| **GitHub (`SharbhDev/shulni`)** | Rust, C, and embedded contributors | Reproducible `G2`/`G5`/`G14` harnesses, `plan/` backlog, clean `Apache-2.0` source. |
| **Website (`shulni.dev`)** | Evaluators and AI coding agents | Zero-JS docs, compile-fail tests, `stdlib-index.yaml`, `grammar.lark`. |
| **HN / r/rust / r/programming / Systems Blogs** | Senior systems engineers | Post-mortems on 3-Stratum memory, `G2` 3-arm results, `RP2350` SRAM breakdown. |
| **Agent Ecosystems (`agentlanguages.dev`, `SKILL.md`)** | Agent-harness builders | `edit-CAS` JSONL protocol spec + `llguidance` EBNF pack. |
| **Embedded Communities (`RP2350`, Pi Zero 2 W)** | Firmware and SBC builders | Zero-heap static `.su`/`.stack_sizes` demos and `DRM_FORMAT_C8` blitter. |

## 4. Adoption KPIs and Stop-Loss / Pivot Triggers

| Stage | Leading KPI | Target | Pivot / Stop-Loss Trigger |
| :--- | :--- | :--- | :--- |
| **Phase 0 (`v0.1.0`)** | `G2` `pass@1` & token cost vs. constrained Rust | Match or beat (95% CI) | Pause syntax work; ship `edit-CAS` harness for Rust only. |
| **Phase 0 (`v0.1.0`)** | Pi Zero 2 W idle `VmRSS` (`G14`) | `<= 32 MiB` | Archive `srx-sbc`; keep `srx-tui` on SBC. |
| **Phase 1 (`v0.2.0`)** | `Prangri` crates compiled cleanly in `.sn` | `10 / 10` | Audit memory-model gaps via ADR before Sharbh core migration. |
| **Phase 2 (`v0.3.0`)** | External C/Rust repos testing 1 leaf module | `>= 5` pilot repos | Simplify C11 `abi/*.h` drop-in templates before `v1.0.0`. |
| **Phase 3 (`v1.0.0`)** | Public `Stage 2a == 2b` reproducible builds | `3 / 3` OSes | Block `v1.0.0` GA tag until SHA-256 parity holds. |
| **Phase 3 (`v1.0.0`)** | Non-core external contributors | `>= 10` merged PRs | Improve `sn-lsp` diagnostics and contributor guides. |

## 5. Competitive Moat

1. **Co-designed Trinity Proof:** Unlike standalone toy languages, Shulni ships anchored by a real ADE (`Sharbh`) and GPU/SBC GUI toolkit (`Prangri`).
2. **Permissive `Apache-2.0` Clean-Room Core:** No `Relaxed SSPL` compiler lock-in (`MoonBit`), no unmaintained preview license exceptions (`Rattle`), and no heavy `LLVM`/Node host requirement (`With`, `Zero`). `crates/sn-base` adds `Apache-2.0 WITH LLVM-exception`.
3. **First-Class PQC Opacity:** `SN-INV-01` + external `-fno-lto` archives differentiate Shulni on security-critical firmware and ADE trust planes.
4. **Honest Benchmark Culture:** Publishing constrained-Rust baselines and `DEFERRED.md` gaps builds long-term engineering trust.
