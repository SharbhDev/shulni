<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./brand/assets/lockup-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./brand/assets/lockup-light.svg" />
    <img src="./brand/assets/lockup-dark.svg" width="460" alt="Shulni horizontal wordmark lockup: geometric crest with SHOOL-nee language wordmark" />
  </picture>
</p>

<p align="center"><sub>Author: Sarvex ☠ Jatasra (`sarvex@tantrh.com`) · Version: `0.0.1` · Status: Active Canon · Standard: ASD-STE100 Issue 9</sub></p>

<!-- srx:sync:start:one_liner -->
<p align="center">
  <strong>Explicit systems code with zero hidden state.</strong><br />
  Lexical arenas and explicit effects compile to strict ISO C11 and WASI 0.3 with opaque secrets and verified contracts.
</p>
<!-- srx:sync:end:one_liner -->

<p align="center"><sub>Pronounced <strong><code>SHOOL-nee</code></strong> (<code>/ˈʃuːlniː/</code>) · <a href="./brand/VOICE.md">Verbal Identity Kit</a></sub></p>

<!-- srx:sync:start:badges -->
<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-059669?style=flat-square" alt="License: Apache-2.0" /></a>
  <a href="./specs/wasm.md"><img src="https://img.shields.io/badge/Backends-ISO_C11_%C2%B7_WASI_0.3-120A16?style=flat-square" alt="Backends: ISO C11 · WASI 0.3" /></a>
  <a href="./design/roadmap.md"><img src="https://img.shields.io/badge/Status-v0.0.1_%C2%B7_Language_Preview-065F46?style=flat-square" alt="Status: v0.0.1 Language Preview" /></a>
  <a href="./Cargo.toml"><img src="https://img.shields.io/badge/Safety-forbid(unsafe__code)_%C2%B7_SN--INV--01-0F766E?style=flat-square" alt="Safety: forbid unsafe_code and SN-INV-01" /></a>
  <a href="https://github.com/Tantrh/shulni/actions/workflows/ci.yml"><img src="https://github.com/Tantrh/shulni/actions/workflows/ci.yml/badge.svg" alt="CI status" /></a>
</p>
<!-- srx:sync:end:badges -->

<p align="center">
  <a href="https://shulni.dev/"><strong>Website</strong></a> &nbsp;·&nbsp;
  <a href="https://shulni.dev/learn/studio/"><strong>Live Studio</strong></a> &nbsp;·&nbsp;
  <a href="https://shulni.dev/showcase/">Morph Showcase</a> &nbsp;·&nbsp;
  <a href="#why-shulni">Why Shulni</a> &nbsp;·&nbsp;
  <a href="#pipeline">Pipeline</a> &nbsp;·&nbsp;
  <a href="#language-preview">Language</a> &nbsp;·&nbsp;
  <a href="#quick-start">Quick Start</a> &nbsp;·&nbsp;
  <a href="#workspace-crates">Crates</a> &nbsp;·&nbsp;
  <a href="#sharbh-trika">Trika</a> &nbsp;·&nbsp;
  <a href="#documentation">Docs</a>
</p>

<p align="center">
  <img src="./brand/assets/demo.gif" alt="Animated srx-sn compiler demo checking probes/rp2350/main.sn, verifying the 112-byte RP2350 SRAM budget, and emitting strict ISO C11" width="100%" />
</p>
<p align="center"><sub>Live <code>srx-sn</code> session on <code>probes/rp2350/main.sn</code> — static check, RP2350 SRAM budget, and strict ISO C11 output.</sub></p>

> [!NOTE]
> **0.0.1 Trust Strip (`VERSION 0.0.1`):**
> * **License:** `Apache-2.0` (`sn-base`: `Apache-2.0 WITH LLVM-exception`; does not imply an LLVM backend).
> * **Privacy:** Zero cookies, zero trackers, zero accounts. Core routes on [shulni.dev](https://shulni.dev/) and all routes on [tantrh.github.io/shulni](https://tantrh.github.io/shulni) ship `0 B` JS and `0 B` WASM under `script-src 'none'`. The sandboxed [Compiler Studio](https://shulni.dev/learn/studio/), six compiler arcade labs, and sixteen 3D flagship labs under `/learn/` load SRI-pinned WASM on `shulni.dev`.
> * **Inspect today (`<60s`, no install):** Open [shulni.dev/waves/](https://shulni.dev/waves/) or [shulni.dev/gates/](https://shulni.dev/gates/) to read built C11 and gate outputs.
> * **Build from source (minutes, Rust `1.92.0+`):** Run `cargo run -p srx-sn -- emit-c11 --out-dir target/sn/blood --abi-dir target/sn/blood/abi probes/blood/main.sn`.

## Start Here (5 Minutes)

| Door | What You Do | Link |
| :--- | :--- | :--- |
| **1. First Run** | Check `probes/blood/main.sn` with zero external tools. | [learn/quickstart.md](./learn/quickstart.md) |
| **2. Learn Hub** | Role guides, key terms, interactive drills, and Vyuha links (Sharbh, Shulni, Prangri, Mandrh). | [learn/README.md](./learn/README.md) · [shulni.dev/learn/](https://shulni.dev/learn/) |
| **3. Contribute** | Detached worktree, hooks, DCO 1.1, and landing on `origin/main`. | [CONTRIBUTING.md](./CONTRIBUTING.md) · [.agents/doors/start.md](./.agents/doors/start.md) |

## Install

A successful `v*` tag build publishes signed archives to GitHub Releases.
On public repositories, it also publishes a multi-arch image to GitHub Container Registry.
It updates Homebrew and Scoop if their repository credentials are available.
The tag workflow does not publish to other registries.

| Channel | Command |
| :--- | :--- |
| **[GitHub Releases](https://github.com/Tantrh/shulni/releases)** | Download the archive for your platform. Extract it and run `bin/srx-sn --help` on POSIX. |
| **[Homebrew](https://github.com/Tantrh/homebrew-tap)** | `brew tap Tantrh/homebrew-tap && brew install tantrh/tap/shulni` |
| **Scoop (Windows)** | `scoop bucket add sharbh https://github.com/Tantrh/scoop-bucket && scoop install sharbh/shulni` |
| **Verified POSIX Installer** | `curl -fsSL https://sharbh.dev/install.sh \| sh -s -- --tool shulni` |
| **Verified PowerShell Installer** | `iwr -useb https://sharbh.dev/install.ps1 \| iex` (pass `-Tool shulni`) |
| **Nix Flake** | `nix run --no-write-lock-file github:Tantrh/shulni -- --help` (or `github:Tantrh/packages#shulni`) |
| **WinGet, AUR, Chocolatey** | Manifests live at [Tantrh/packages](https://github.com/Tantrh/packages) |
| **`cargo-binstall`** | `[package.metadata.binstall]` in `crates/{srx-sn,sn-lsp,sn-bridge,sn-reg}/Cargo.toml` |
| **OCI Container (`linux/amd64`, `arm64`)** | `docker run --rm ghcr.io/tantrh/shulni:latest --help` |

Verify `SHA256SUMS.sig` with OpenSSH and `.srx/allowed_signers` (principal `sarvex@shulni`), or verify SLSA v1 provenance:

```sh
ssh-keygen -Y verify -f .srx/allowed_signers -I sarvex@shulni -n file -s SHA256SUMS.sig < SHA256SUMS
gh attestation verify <archive-file> --repo Tantrh/shulni
gh attestation verify oci://ghcr.io/tantrh/shulni:latest --owner Tantrh
```

## Live Receipts

| Gate | Receipt | Status |
| :--- | :--- | :--- |
| `G0` | Host ARM64 Shulni lowered `p50 +0.00%` vs C11 `switch`. Check `p99 = 55.478 ms`. | **PASS** |
| `G2` | Run 26 `14B` default `pass@repair = 68.89%` (`62/90`). Local `7B` remeasure stays open. | **MEASURED** |
| `G5` | RP2350 SRAM `36,972 / 262,144 B`. Zero heap symbols. | **PASS** |
| `G14` | Physical Pi Zero 2 W (`512 MiB` RAM) probe. Host is absent. | **UNMEASURED** |

Keep remaining gaps in [DEFERRED.md](./DEFERRED.md). Run the 60-second repair demo with `cargo xtask demo agent-edit`.

---

## Why Shulni

Zero hidden state makes `.sn` code statically bounded for small hardware and predictable for small local models:

1. **Arenas, Explicit Effects, and `@no_trap` Proofs:** Lexical arenas, `Handle<T>` slots, and `4/4` `@no_trap` and `requires-else` stdlib seam guards (`sn-base`, `sn-sys`, `sharbh-core`, `prangri-core`). Test rules and Preset 6 (`requires` + `ensures`) directly in the browser [Compiler Studio](https://shulni.dev/learn/studio/).
2. **ISO C11, WASI 0.3, and 10/10 Self-Host Parity:** The compiler emits strict ISO C11 (`uint32` loop/switch lowering, tracked `abi/*.h`, `G2 Run 4` Blood `-O3` receipts) and `WASI 0.3` with differential soundness checks (`sn_diff` `[T1:SHULNI]` reproducers and OS-gated ASAN). Wave 4 self-compiles `lex.sn`, `math.sn`, `cas.sn`, `wave4/stage2/{parser,emitter,checker}.sn`, and `10/10` `prangri-core` stdlib kernels (`Stage 2a == Stage 2b` across 3 OS targets stays `v0.4.0`). Stage 2 adds generic monomorphization (`1f18619`), `256` functions with `ensures` and `Secret<T>` (`10c6387`), tagged enum destructure match (`4dbac724`), `211/219` interface helper proofs (`de5962f`), bounded generic interfaces with `SN-MEM-02` yield-borrow checks (`5eedb2b`), `SN-MEM-01/03/04` checks, `Str` slices, and `F32`/`F64` (`2d819a4`), static `interface`/`impl` dispatch (`ed5a300c`), WASM local pooling (`2aa5f6f4`), `Yield` state-machine lowering with `put_bytes_u64` compaction (`0ce6ddd`), and GBNF `let-mut` fusion blocking, surface-format IR types, and contract hints (`663894b`).
3. **74-Case SMT Verifier, `G15` Auto-Fixes, and `SARIF 2.1.0`:** Pure-Rust verifier (`cargo xtask verify stdlib --summary`) and optional `cvc5` Lane V2 cover `90` soundness case kinds (`sn-verify-v1.23/v2.20`, `672270a7`: `ForRange` mut/shadow, match handle isolation, refute attribution, `Expr::Try` SMT sort), enforce `ensures` at `?` `Err` exits, fail closed on non-`Proved` `@no_trap` verdicts, and enforce the 4-commit `sn-verify` hardening wave (`64fcf29`–`1809298`: `cvc5` timeout clamping, symlink-ancestor guards, SARIF/JSONL stripping, strict CLI validation). `srx-sn fix` applies positive `G15` rules (`Run 12 14B` receipt).
4. **Air-Gapped Depots, PQC Zeroization, and `sn-lsp`:** Offline `--depot sn.depot.yaml`, `SN-BUNDLE-V1`, `DTN` pools, `BLE GATT`, `SN-INV-01` `PQC_ENVELOPE_V2` opacity, and `sn-sys` RFC 8439 ChaCha20/Poly1305 zeroization with Ed25519 torsion-key rejection pair with `@fn:k` edit-CAS leases, `sn-lsp`, and `Apache-2.0` `srx-icons` IR. Recent hardening covers `sn-lsp` (`d660b1be`, `3e3d93ce`, `de0c97d7`), `sn-reg` (`d8f4b6b`–`1eb7d3e`), the 6-commit `sn-bridge` and `sn-lsp` hardening wave (`a3e3d9d`–`b74b899`: invisible/BiDi classifier, symlink/Windows-reserved codegen guards, RFC 8446 ClientHello checks, canary scrubbing, control guards, fail-closed `didChange`/URI checks), `sn-xtask` release/verify/DCO/plan guards (`2fea8e0`, `cbfd709`, `94a3064`, `f374fcf`), `refcheck_core` (`9a5ce633`), pure-Rust `rustls` deploy (`8e7cd333`), katas 04–05 + C11 cookbook (`f0768d5`), Phase 3 visual craft (`27c63c0`), 48-state Vyuha parity (`81bcf24`), `Sharbh Nerd Font` primary sans (`8fc51e0`), Phase 0 CSS parity (`b939928`), 3D `Forge Cue` billiards (`a7f7921`), and Vyuha Quartet 3D labs (`92f336d`: [`ALLOY CITADEL`](https://shulni.dev/learn/citadel/), [`FORGE PISTON`](https://shulni.dev/learn/piston/), [`FORGE TURBO`](https://shulni.dev/learn/turbo/), [`FORGE NOVA`](https://shulni.dev/learn/starforge/)). Wave S adds context-aware `sn-lsp` completion, declaration, and `workspaceFolders` (`a34dd5d`), `Forge Bowl` 3D bowling and 40-game Vyuha directory (`b0f0add`), `/investors` 301 redirect to `tantrh.com` (`7a606ab`), and icon-only header utility controls (`1aefa0c`). Wave T adds `10` katas and `4` cookbooks with 1:1 game links (`44106db71`), `sn-lsp` `semanticTokens/full/delta`, `completionItem/resolve`, and multi-root `workspaceFolders` (`f5d1f0171`), `srx-sn` module exports/variants listing and `effect`/`no_trap`/`try`/`interface` hints (`be9b5ecbf`), `sn-sys` all-zero X-Wing and `X25519MLKEM768` key/share rejection (`feaf9a7ce`), flagship PBR v2 shaders, sculpted meshes, volumetric VFX, and `bowl.rs` `ParticleDraw::streak` (`475bc219b`, `899013562`), `250 KiB` island WASM cap (`b88936362`), and `TOKEN_DIFF_WASHOUT` diff tokens (`4faf3eceb`). Wave U adds `Forge Rink` 3D air hockey and 44-game Vyuha directory (`91020939f`) and unified `#morph-popover` density, 44 px mobile targets, `mark.svg`/icons, neutral light theme, and mobile tabs (`b39a1b89a`, `95dbdb69d`). Wave V adds `Forge Stack` (48-game Vyuha directory), bowl PBR v2, and katas 11–12 (`8dcf80c29`), expanded blueprint grid and ambient backdrop (`a4d0a7fdb`), and neutral `shulni-light` palette aligned to G13-passing canonical tokens (`d2d9b2937`). Wave W hardens `srx-sn` MCP ancestor symlinks, JSON-RPC validation, escaping, and typed args (`835bc9594`), rejects all-zero vault secrets, combiner inputs, and DTN open seeds in `sn-sys` (`1749941ad`), adds `learn/cookbook-pr.md` and flagship core SLOC cleanup (`7fd774f8c`), restores standalone `#density-popover` with unified pill spacing (`dd1acbdba`), and promotes `.page-backdrop` with body stacking context (`e58503abb`). Wave X adds `Forge Maze` 3D neon maze (52-game, 13-genre Vyuha directory, `23b4e9f87`), applies the unified canonical navbar spec (`f4dc83a99`), and runs `sn-reg` CLI on a 64 MiB worker stack with sanitized terminal and secret stderr (`b4bbad55b`). Wave Y wipes entropy state on fault and hardens DTN tombstone/epoch checks in `sn-sys` (`cde977485`), blocks const capture and wrap-unsafe return summaries in `sn-verify` (`b3a9470ea`), blocks GBNF `Unit`/`Handle` imports and `letmut` value expressions (`50ae9d995`), records Run 17 G2 14B/7B receipts (`908b41157`), hardens `sn-xtask` and air-gap `depot` symlinks/manifest parsing (`2082707ef`, `6e0c234d2`), adds `sn-lsp` `organizeImports`, `onTypeFormatting`, and `executeCommand` (`b66f9f0d5`), and ships unified PBR v3 core plus Kata 13 (52 Vyuha katas, `18e056296`). Wave Z adds Stage 2 self-host contract validation parity, trap-mode `requires` lowering, and secret mutation checks (`7885fb562`) and ships `Forge Cycle` 3D neon light-cycles (56-game, 14-genre Vyuha directory, `5c3fb6440`). Wave AA hardens DWARF v5 bounds, backend ancestor symlinks, and trap scrubbing (`a5902edce`), records the `ADR-0009` Rust-oracle-to-Shulni retirement contract (`0f6408a3c`), fixes the GBNF mod-path `Handle` trap and identifier bounds in `srx-sn` (`5450be0af`), and hardens CAS ancestor symlinks, YAML escaping, and strict sidecar parsing (`63039e82c`). Wave AB hardens `sn-flagship` bounds, input mailbox, nofollow, and `0600` temp files (`24bec2354`–`7013d706c`), adds `sn-lsp` resolve, `fileOperations`, `willRenameFiles`, and moniker (`f0018359e`, `3870d19b7`), adds multi-record TLS 1.3 ClientHello framing in `sn-bridge` (`b616822ba`), fixes GBNF `use`/`extern` statement separators (`cc3639cda`), shrinks `sn-sys`/`sn-bridge` leaves (`3c4151c21`), hardens `repomap` symlinks/JSON (`72f42020f`), polishes PBR v3.1 (`7579fcfd9`), and ships `Forge Cross` 3D neon lane-hopper with Kata 16 (`d4c4acc63`, 64-game, 16-kata Vyuha suite). Wave AC enforces C11/C23 keyword escaping and consolidates `CcDriver` (`ac11af84e`), adds the non-blocking Linux C23 CI job and `ADR-0010` (`2cda9695e`), hardens `sn-bridge` CLI arg bounds, non-UTF-8 handling, and stderr sanitization (`57a5105cf`), records Run 18 `G2` 14B, 7B, and `edit-xyz` receipt (`ef93e12fb`), aligns pill CTA buttons and un-dims dark foundry backdrop (`8944e4789`), adds the `#![no_std]` zero-alloc DTN envelope padding codec in `sn-sys` (`70d098e21`), and adds the matching zero-dep proximity envelope padding codec in `srx-sn` (`b91d8ca31`). Wave 11 adds `Forge Tank` 3D neon tank arena with `Slag Mortar` and Kata 17 (68-game, 17-kata Vyuha suite). Wave AD hardens vault allocation, error-path wiping, and SLH-DSA checks in `sn-sys` (`535af3e66`), relocates canonical assets out of `srx-sn` with a CLI gate harness (`t-v04-oracle-assets`, `3b61795c6`), hardens `sn-verify` coercion, bare-return, contract-mutation, V2 vacuity, and CLI bounds checks (`4809eeb96`, `d25e562d0`), adds `srx-sn` CLI, inspect JSON, source-map YAML, and secret-scrubbing hardening plus stdlib, `SN_MEM_02`, effect-ident, and `::new` hints (`e6c45702d`, `370584e09`, `c10c5573a`, `555f373cc`), adds `sn-lsp` `willSaveWaitUntil` (`02af68b90`), records Run 19 `G2` 14B, 7B, and `edit-xyz` receipt (`078f1c3fc`), decouples `sn-site`, `sn-reg`, and `sn-lsp` via `srx-sn` `guide`/`inspect-wave`, `pkg-check`, and 3-op `worker --stdio` circuit-breaker CLIs (`t-v04-oracle-decouple`, `0be7ad4e7`, `a4b31bcf5`, `1c9a4a50b`, `465d85853`), tracks `Forge Tank` and Kata 17 (`c96be8fdf`), aligns `ADR-0009` with `ADR-0010` 3-CC DDC and Stage 2 C23 driver sharing (`cbfdc5e47`, `e80e79f89`), hardens `sn-site` CLI bounds and navbar sync (`3be216b0e`, `546730f10`), and adds zero-dep DTN telemetry and `HaveSummary` binary wire codecs (`09bc4a902`). Wave AE adds zero-dep `33`-byte beacon and `137`-byte tombstone binary wire codecs in `srx-sn` (`f5876bd5e`) and shows the foundry backdrop with centered popovers in system light mode (`d4d8e15bf`). Wave AF adds PBR v4 hero realism, grounded shadows, and shockwave FX for 6 genres (`43b4b079d`), enriches `base`, `slice`, and `crypto` guide cards with a `Bool` literal hint in `srx-sn` (`ca4625298`), and hardens `sn-reg` against escape-split secret reassembly, C1 escapes, arg overflow, and non-UTF-8 panics (`d1c3a0187`). Wave 12 adds `Forge Hop` 3D neon iso-pyramid with `Slag Stamp` and Kata 18 (72-game, 18-kata Vyuha suite). Wave AG tracks `Forge Hop` and Kata 18 (`ac22df377`, 72-game, 72-kata suite), adds `SN-INV-01`, `SN-MEM-01`, and typo hints in `srx-sn` (`494d24fad`), hardens the `sn-site` compiler bridge, RFC 8259 JSON parsing, and Pages deploy validation (`56f1b5c49`), projects native Grok files and trunk worktree rules (`3b890f67b`, `067289c14`), adds the out-of-band FTLC Track 1 `c11-devloop` benchmark (`15691d3c8`), and hardens `sn-xtask` CLI bounds, non-UTF-8 handling, and stderr sanitization (`b2c3ec732`). Wave 13 adds `Forge Invade` 3D neon formation invaders with `Slag Barrage` and Kata 19 (76-game, 19-kata Vyuha suite). Wave AH adds the pure-CSS 12-theme picker (`3b8a7a0d3`), aligns optical QR V40-L 2850-byte chunking with zero-dep `SyncFrontierWaterline` and zero-alloc `#![no_std]` optical QR slicer (`4a7ef6673`, `b740daea6`, `1104a3706`), decouples `sn-verify` (`925dd6108`), enables PBR v4.1 refractive gems (`befc247b9`), defaults MCP writes to preview-and-copy reviewed digest with search/execute facade (`e76261828`), and tracks `Forge Invade` with Kata 19 (`aa19e9c12`, 76-game, 76-kata suite). Wave AI adds `ADR-0011` C11/C23/C++23 polyglot headers, TUs, ABI guards, and `cc-driver` routing (`b4a8a1a05`, `de6167d85`, `99d0f8286`), decouples canonical `compiler/srx-sn` from `sn-island-boot` with IR DCE export-roots and `SRX_BACKEND_SN_VERIFY=sn` (`41164c19f`, `b2f39f642`, `73a56a7de`), ships v0.1.0 agent edit-loop Run 23 receipts (`df22898f6`), and upgrades Tank/Hop/Invade to PBR v5 hero rigs (`dc0680921`). Wave AJ adds `Forge Bomber` 3D grid arena and Kata 20 (`fce51ce3d`, 80-game, 80-kata suite), ships 6 strict ISO C11/C23 compiler `libFuzzer` and UBSan smoke harnesses (`t-v04-oracle-retire`, `62f9d4bfc`), delegates `sn-lsp` `references`, `signatureHelp`, `completion`, and `codeAction` to the worker with bounded response/depot hardening (`t-v04-oracle-decouple`, `afb4bc977`, `1a3690fa5`, `76784809e`), and hardens `sn-verify` post-mut `requires` and shadowed handle `try` guards (`3644ffcc5`). Wave AK adds `sn-sys` spool wire emitters and waterline summary line (`77a046797`) and ships the light-mode hero-mark emblem variant (`06ab86570`). Wave AL ships `Forge Meteor` 3D vector field and Kata 21 (`3d27d66d0`, 84-game, 84-kata quartet parity), gates `srx-sn` in `sn-lsp` behind optional `in-process-oracle` (`8510a0c3d`), hardens `sn-sys` QR headers, Base45 bounds, and spool clocks (`839113498`), hardens `sn-verify` const-shadow and fallthrough scopes (`93cd54237`), and retries live font header checks (`e70f0155b`). Wave 14 adds `Forge Bomber` 3D neon grid bomber with `Slag Chain` and Kata 20 (80-game, 20-kata Vyuha suite). Wave 15 adds `Forge Meteor` 3D toroidal meteor field with `Slag Nova` and Kata 21 (84-game, 21-kata Vyuha suite). Wave 16 adds `Forge Missile` 3D sky shield with `Slag Flak` and Kata 22 (88-game, 22-kata Vyuha suite, `f99a2456f`). Wave AM upgrades runner, match3, breaker, and drift to PBR v7 (`428819c1b`), delegates `documentHighlight`, `foldingRange`, `linkedEditingRange`, `rename`, and `willSaveWaitUntil` to the worker (`t-v04-oracle-decouple`, `0dfa1c5db`), removes redundant AST clones and preallocates lexer tokens (`a28105fd6`), hardens IR DCE and MCP frontier parity (`198adf341`, `22bb95d0e`), rejects symlinked ancestors in `sn-bridge` codegen (`52b955a67`), and hardens `sn-reg` `pkg_local` escapes and YAML caps (`4bc338d34`). Wave 17 adds `Forge Lander` 3D lunar descent with `Slag Burn` and Kata 23 (92-game, 23-kata Vyuha suite, `0f2d05686`). Wave AN upgrades tower, pinball, and star to PBR v8 (`527efeb6c`), delegates `semanticTokens`, `inlayHint`, `codeLens`, `moniker`, and `typeHierarchy` to the worker (`cd49aa21d`), computes `code_lens` function references in a single `O(N)` pass (`6767fa34e`), adds `#![no_std]` rotating beacon wire helpers (`ce1f4c248`), adds multi-CC DDC harness and PR seed guard (`90652c3e2`), publishes preventive compiler and verifier assurance `SN-ASSURE-01..06` (`9b4ea29c6`), and hardens `sn-verify` `cvc5` soundness, conditional mut-borrow forwarding, and C11 const evaluation (`d97217150`, `137185929`). Wave 18 adds `Forge Viper` 3D centipede shooter with `Slag Pierce` and Kata 24 (96-game, 24-kata Vyuha suite, `e810a2d6a`). Wave AO delegates the remaining `sn-lsp` workspace, document-link, formatting, command, and resolve handlers to the worker (`t-v04-oracle-decouple`, `8cf014db2`). Wave AP adds zero-alloc `#![no_std]` DTN telemetry summary badge writer (`2b672e0df`), hardens `srx-sn` `K-INV-12` control scrubbing and stdio frame caps (`b36d5f9c0`), and hardens the `ADR-0009` seed-poisoning guard and multi-CC DDC harness (`e5d266b7d`). Wave 19 adds `Forge Vortex` 3D tube shooter with `Slag Beam` and Kata 25 (100-game, 25-kata Vyuha suite). Wave AQ adds `SN-ASSURE-01` and `SN-ASSURE-03` ingress Unicode guard and strict depot caps (`80f5d3d83`), upgrades flagship rendering to PBR v10 linear HDR/FXAA/2048px shadows (`4d04e67ab`) and PBR v11 skyline horizon/AgX rolloff/swept wings (`7e7adb59c`), emits 8 flat `studio-wasm` exports via `--strip-export-prefix` (`4dcdb522a`, `e6f613bc3`), upgrades bootstrap receipts to v2 with 3-CC parity and C23 DDC (`71c47a30c`), adds `flake.nix` and multi-arch OCI (`b7a425506`), enforces `1 MiB` L2CAP CoC cap in `SnDtnSpoolRing` (`03c39df3f`), hardens `sn-verify` v1.32/v2.29 match-handle and mutating-requires checks (`d453653e7`), and publishes the `sn-asset-gen` RFC Goldfish review (`633979946`). Wave AR adds `Forge Vortex` 3D tube shooter and Kata 25 (100-game, 100-kata quartet parity), closes symmetric `mut`/`imm` borrow aliases and emits `ref let` SMT sorts in `sn-verify` v1.33/v2.30 (`943aa5fec`), repairs `T-24`/`E-10` guide cards and records `G2` Run 24 (`de170fff1`), hardens `sn-lsp` transport headers, worker symlinks, and depot/manifest parsing (`9ec57d7bb`), aligns MCP `shulni_frontier_decode` with CLI (`842483c6b`), adds `cargo-binstall` metadata (`af20e51c7`), updates `115`-diagnostic manifest parity (`4f4e1c361`), and derives 3D Foundry favicons, `icon.jpg` marks, and unified `foundry-hero` backdrop (`8ea556aed`). Wave 20 adds `Forge Dig` 3D subterranean tunneler with `Slag Drill` and Kata 26 (104-game, 26-kata Vyuha suite). Wave AS adds `Forge Dig` 3D subterranean tunneler and Kata 26 (`fa32f5505`, 104-game, 104-kata quartet parity) and rejects TOML leading-zero integers in `SnSyncFrontierWaterline` (`e1e267e40`). Wave 21 adds `Forge Defend` 3D wrap-around planet defender with `Slag Beam` and Kata 27 (108-game, 108-kata quartet parity). Wave 22 adds `Forge Joust` 3D aerial lance dueler with `Slag Thermal` and Kata 28 (112-game, 112-kata quartet parity). Wave AT records `Forge Defend` (`d46e51af6`), PBR v11.1 grounded nocturnal skyline, Nyquist 3D AA, brushed titanium, and spinning drift tires (`6935dfddb`), Shulni S3 attested SARIF and verifier liveness (`SN-ASSURE-04`/`06`, `f26cc7430`) plus `SN-ASSURE-01` Variation Selector parity (`6ecf81dba`), zero-oracle `solve-smt2`, pure-Shulni `studio_wasm` gate, C23 fuzz harnesses, and decoupled leaf fuzz targets (`c60678dd4`, `003347b49`, `e9424aacf`), `sn-verify` v1.34/v2.31 shadowed-outer havoc and match/result SMT sorts (`7ea53ff9f`), `M1` minifier, immutable SHA-256 CSS, dynamic scan, and manifest v2 (`6e8fa7e16`), and `sn-sys`/`sn-xtask`/`sn-site` hardening (`60576e1a4`, `3aa03469f`, `4f8140688`, `0f5280892`, `a8fe77b86`, `17b85fa63`, `34ae4c23e`, `e4d599730`, `30f5cc1c8`). Wave AU adds `sn-verify` v1.35/v2.32 ref-alias and non-path field fixes (`612132cad`) plus v1.36/v2.33 contract-fallback alias scan (`6903c8209`), deduplicated `solve-smt2` model keys (`0ef78cf7e`), `OQ-5` Phase 0 `T_link` floor receipt (`76b38db5e`), `pn-web` zero-JS website components (`269508695`), `SN-ASSURE-06` liveness gate (`cfeaa7ca9`), post-retirement `srx-sn` lookup (`72e07a263`), and atomic I/O, interlinear format, Bearer scrubbing, CSS stem, and SVG cleanup (`01e453143`, `944af9b12`, `db61f1227`, `2b721c151`, `42dc56175`). Wave AV adds `Forge Joust` and Kata 28 (`28-egg-pickup-streak`, `6f6eacb2d`), `ADR-0009` zero-oracle soak checks, OCI binary smoke tests, and repo-aware SBOM (`8e5796291`), `OQ-5` Phase 0 decomposition and `macos-aarch64` receipt (`6ddec6715`), Sharbh `in-toto v1` attested SARIF (`c87ec2e09`), `sn-verify` exit-0 trailing-error, cache verdict, `no_trap`, SARIF URI, and ECMA-48 nF hardening (`fa5797079`, `b0636d957`, `45eba74c2`, `ecbb7db68`, `d5e121996`), unified Unicode `Cf` and malformed CSI/nF/ST escape parser parity across `srx-sn`, `sn-lsp`, `sn-reg`, and `sn-verify` (`9e7bbae09`, `abba61393`, `c5ba8050a`, `0adaf652c`, `e01a74ce6`), embedded `sn.toml`/`sn.lock` resolver binding (`99f347f27`, `f02c4e44b`), and `sn-site` favicon and `ensure_real_dir` hardening (`b5c5e63bf`). Wave AW adds `G2` `T-23`/`E-10` (`0d1817966`), `G10` WASM export cap (`d43a858f7`), `M3` `0 B` JS `script-src 'none'` (`c2ead12c1`, `288b8c508`), `stage0_min.c` and 4-module dual-CC seed DDC (`166fc1825`, `c15db1495`), 7-crate CSI/ESC/Bearer/`Cf` escape-parser hardening (`e3743aa84`–`a2e2da1c1`, `5d7bc5d`), Tier 1 crypto wall (`538d3a769`), `60/60` self-compile (`46d62717d`), frontier waterline (`aa7177341`), `PBR v14` crimson-forge optics (`207bb6084`), `sn-verify` v1.37/v2.34 (`802319691`), `M4` hero fold (`914a0715e`), `emit-c11` and `linux-aarch64` `OQ-5` bench (`35fffc56f`), and `@allow_secret` inline externs (`6115dc080`). Wave 23 adds `Forge Climb` 3D neon girder climber with `Slag Shield` and Kata 29 (`29-barrel-jump-bonus`, 116-game, 116-kata quartet parity). Wave 24 adds `Forge Blitz` 3D neon arena survivor with `Slag Sweep` and Kata 30 (`30-hulk-knockback-clamp`, 120-game, 120-kata quartet parity). Wave 25 adds `Forge Slice` 3D neon territory slicer with `Slag Shield` and Kata 31 (`31-perimeter-walk-step`, 124-game, 124-kata quartet parity). Wave 26 adds `Forge Burst` 3D neon odd-r hex orb cannon with `Slag Bomb` and Kata 32 (`32-wall-bounce-x`, 128-game, 128-kata quartet parity). Wave 27 adds `Forge Dash` 3D neon subterranean cavern digger with `Slag Blast` and Kata 33 (`33-push-boulder-rule`, 132-game, 132-kata quartet parity). Wave 28 adds `Forge Slide` 3D neon ice-block slider arena with `Slag Melt` and Kata 34 (`34-diamond-line-check`, 136-game, 136-kata quartet parity). Wave 29 adds `Forge Vial` 3D neon capsule-and-virus purge chamber with `Slag Sterilize` and Kata 35 (`35-capsule-rotate-fit`, 140-game, 140-kata quartet parity). Wave 30 adds `Forge Raid` 3D vertical-scrolling canyon jet raid with `Slag Napalm` and Kata 36 (`36-fuel-burn-step`, 144-game, 144-kata quartet parity). Wave 31 adds `Forge Lode` 3D neon dig-and-escape vault platformer with `Slag Cavity` and Kata 37 (`37-pit-refill-timer`, 148-game, 148-kata quartet parity). Wave 32 adds `Forge Rover` 3D side-scrolling lunar patrol buggy with `Slag Turbo` and Kata 38 (`38-crater-span-check`, 152-game, 152-kata quartet parity). Wave 33 adds `Forge Heli` 3D side-view rescue helicopter with `Slag Rotor` and Kata 39 (`39-landing-speed-check`, 156-game, 156-kata quartet parity). Wave 34 adds `Forge Lift` 3D multi-floor skyscraper spy heist with `Slag Drop` and Kata 40 (`40-intel-door-quota`, 160-game, 160-kata quartet parity). Wave 35 adds `Forge Dive` 3D deep-sea submarine rescue with `Slag Torpedo` and Kata 41 (`41-crew-manifest-cap`, 164-game, 164-kata quartet parity). Wave AX tracks `Forge Climb` (`6d7c23c44`), `PBR v15` TRON Ares look-dev (`bf19c2e4e`), `100%` (`67/67`) `.sn` self-host kata completeness guard (`bfc017b25`), `sn-verify` v1.38/v2.35 (`f45936cd3`), `G2` Run 26 (`68.89%` pass@repair, `a58461ad3`, `8254b4833`), bundled `compiler/srx-sn` DDC verification (`4dcb4a244`), Tantrh naming sync and canonical `400/500/700` CSS font weights (`95b84f150`, `258f04e0c`), and 7-commit Bearer, pkg, IPv6, HTML, `AtomicSpscRing`, depot, and C11 crypto-wall hardening (`cce732675`, `d587288b5`, `67063e8f4`, `99532cf90`, `1bc6d3078`, `89fb8b0a9`, `3c3398af5`). Wave AY tracks `Forge Blitz` (`e998a648c`, 120-game, 120-kata quartet parity), `PBR v17` Wave 3 TRON cinema optics (`bb23c56af`), self-hosted `Stage 2b==2c` seed and zero-Cargo `sn-verify`/`sn-bridge` bootstrap (`b1f09c412`, `17bf5223e`, `1d2b71fee`), `SN-SEM-01` checked div/rem/shift and integer-overflow traps with normative integer semantics (`aaa7337d9`, `90d04ac53`, `6b554b990`), zero-oracle stdio JSON `sn-verify` worker and `v1.40/v2.37` (`2585ab35c`, `cd0977782`), `G2` Run 27 14B/7B/`edit-xyz` receipt (`71f884488`), `sn-asset-gen` CI and hardening (`5c85ce25e`, `855ee9e83`), Tantrh UI headings (`f16e664e8`), and 7-crate chained Bearer/PEM and `sn-lsp` nofollow hardening (`5e1fc61bd`, `6767c773b`, `f9042a894`, `65a8e4730`, `7067180f6`, `2eead0d04`, `42a1e2505`). Wave AZ tracks `Forge Slice` (`ba0d54f7d`, 124-game, 124-kata quartet parity), `PBR v18` Wave 4 TRON table and arena cinema optics (`a32289de5`), UB-free `wrap_*` and 18 integer conversion builtins (`28d4fdb10`), `LockGuard`/`staticmut`/`IR_INT_NARROW` hints and `guide:math` in 400 BPE (`4ee11278b`), `shulni` flow manifest and `srx-flow` delegator (`b86a44211`), `Rust 1.101` clippy and MSVC/GCC parity (`6cdb4fe3e`), and 12-commit `sn-bridge`/`sn-asset-gen`/`sn-verify`/`srx-sn`/`sn-reg` hardening (`6fbdc3044`, `f6b62f4b4`, `064b204fc`, `8afba742c`, `276e855ef`, `da191ee20`, `cf0c1052a`, `9799477b3`, `a0dcad09b`, `ebe149b79`, `8d2abeb5f`, `878b260c7`, `658f0bda7`, `698c17f58`). Wave BA tracks `Forge Burst` Kata 32 (`429f61f11`, 128-game, 128-kata quartet parity), prebuilt `tools-target` hook and build routing (`560df4ff3`), and fail-closed `pkg-check` CLI flag and path guards (`921b48432`). Wave BB tracks `Forge Dash` Kata 33 (`315ec3cd8`, 132-game, 132-kata quartet parity). Wave BC tracks Architectural Editorial redesign and `nx.css` v2 (`d0e2f5ec0`), Wave 28 `Forge Slide` Kata 34 (`49c4b3e04`, 136-game, 136-kata quartet parity), Wave 29 `Forge Vial` Kata 35 (`e0388ac9c`), Pi Zero 2 W and RP2350 probes (`f1e8e14ed`, `61c49b734`), frozen `G2` split metrics and Phase 1.5 `sn-asset-gen` receipts (`9ed23931f`, `121635917`), compiler arithmetic-shift, narrowing, and arm-scope fixes (`4f97a207d`–`3921ac9e0`), and workspace `sn-reg`/`sn-site`/`sn-xtask`/`srx-sn` symlink, PEM, and CLI path hardening (`49ec9bac1`–`058b20e8a`). Wave BD tracks Wave 30 `Forge Raid` Kata 36 (`913ef4c48`), `sn-verify` `v1.44/v2.41` trap-on-overflow semantics and anti-vacuous proofs (`ddbd633f2`), self-host `srx_sn_` helper prefix, arithmetic `>>`, and `platform_trap` (`0e56f226e`), `G2` Run 29 tuning receipt (`5aed3fa56`), 3-commit `sn-lsp` formatting, imports, and workspace lifecycle hardening (`b4a27e4d0`, `c240d41c5`, `7e2ec69fb`), and `sn-xtask`/`sn-reg`/`srx-sn` argv, path, and `sram_receipt` hardening (`e24532153`–`1a4ecfb0f`). Wave BE tracks canonical pure-`.sn` `sn-verify` stdio JSON worker (`ADR-0009`, `f178d53b2`), self-host trapping integer `+`, `-`, `*`, and unary `-` helpers (`af892dc84`), `guide:base` `FnMut`/return/primitive hints (`59ba858f0`), post-G8 Phase 2A `sn-asset-gen` RFC (`606da067a`), Trinity `emit_sparks` and runtime-option sync (`d36b29054`), and 5-commit `sn-xtask`/`sn-lsp` nofollow, symlink, argv, and `g2` temp-I/O hardening (`481a6294c`–`9e6746d82`). Wave BF tracks Wave 31 `Forge Lode` Kata 37 (`bf41a0892`, 148-game, 148-kata quartet parity), Wave 32 `Forge Rover` Kata 38 (`45f341b53`), hardware-adaptive morphing `nx.css` v3 (`c9091e982`), pure-`.sn` `studio_wasm` site island cutover (`df1c97306`, `fa54d4c8f`), `sn-verify` `v1.46/v2.43` and `v1.47/v2.44` div/rem/shift traps and split requires (`86409ce57`, `b2f66c1e8`), `strict_caps` defaults (`33415444c`), UB-free signed `<<` and checked array indexing (`aae207f2e`), 3-OS `sn-asset-gen` Phase 1.5 receipts (`d614bb368`), and workspace Windows reparse-point and `K-INV-12` escape-swallow hardening (`b672c87a2`, `3c30d784e`, `6068dd864`, `b07d0f919`–`b79f23e30`). Wave BG tracks 152-game, 152-kata Wave 32 `Rover` quartet parity (`Forge Rover` Kata 38), native `pkg-lock` and cryptographic `--locked` SHA-256 verification (`ff2893471`), shared checked array-index helpers saving 33.6 KiB in `stage2_core.wasm` (`a595c6308`), 10k LOC check AST-clone speedup (`09300c346`), `sn-verify` `v1.49/v2.46` (`41a5e4119`), `&mut Self` interface in-place borrow (`781b4ac2e`), topological C11 composite typedefs (`23963e4dc`), v2 brand assets (`faad7eedf`), Vx dossier (`2bb136fb9`), and multi-crate `K-INV-12` and Windows reparse-point hardening (`21e9f5392`–`7ebaafba5`). Wave BH tracks Wave 33 `Forge Heli` Kata 39 (`8278dbcb8`, 156-game, 156-kata quartet parity), native `--depot` `SN-BUNDLE-V1` verification and `--strict-caps` (`d9cf24946`), `nx.css` v3.2 (`06de2cb6a`), self-hosted topological C11 typedefs, integer narrowing, large match arms, aggregate types, and `srx-sn` repair hints (`abc4236a2`, `763e1ffaa`, `5eb3974de`, `6c7edc6db`, `a7fa7e6f9`, `087b06253`), Run 31 `G2` 14B receipt (`1adcb1338`–`fa232faa9`), and multi-crate `K-INV-12` scrub hardening (`a212361de`, `9da4e81ed`, `a045ee694`). Wave BI tracks Wave 34 `Forge Lift` Kata 40 (`e765d98da`, 160-game, 160-kata quartet parity), brand v3 emblem cutouts and bold lockups (`044356fe7`), three-OS bootstrap receipts (`47bb4774b`), 1 MiB host buffers and `G17.4` `PQC_PROFILE` (`cc3e0fe61`), `sn-verify` `v1.51/v2.48` (`2b67e55d0`), shared WASM `MemZero`/`MemCpy`/`MemFillI32`/`Shift` helpers saving 12.0 KiB in `stage2` (`bbed280c0`), self-hosted indexed struct, enum, and interface array fields (`910d3dab4`), contract-heavy compiler speedup (`787b3fc3b`), and multi-crate `K-INV-12`, CLI, and `sn-asset-gen` hardening (`71ea43b40`–`8c4950475`). Wave 36 adds `Forge Dome` 3D orbital ring siege with `Slag Nova` and Kata 42 (`42-ring-regen-check`, 168-game, 168-kata quartet parity). Wave 37 adds `Forge Fort` 3D isometric fortress trench assault with `Slag Salvo` and Kata 43 (`43-silo-fuel-refill`, 172-game, 172-kata quartet parity). Wave 38 adds `Forge Disc` 3D dual-court light-disc duel with `Slag Split` and Kata 44 (`44-parry-window-boost`, 176-game, 176-kata quartet parity). Wave 39 adds `Forge Chef` 3D multi-floor girder kitchen slab-cascade platformer with `Slag Drop` and Kata 45 (`45-pepper-charge-use`, 180-game, 180-kata quartet parity). Wave BJ tracks Wave 35 `Forge Dive` Kata 41 (`ecbf85e1b`, 164-game, 164-kata quartet parity), `nx.css` v3.3 (`f0b2e932b`), brand v4 Trio shields (`ab3727a3e`), 47 grounded game narratives (`bce332740`), `sn-shader` Phase 1 bounded WGSL verifier and offline `naga --stdio` filter (`48d5367bc`, `3dc1b7384`, `f5332a9c6`), WASM -22.9 KiB `stage2` helper specialization (`d968f2701`), native self-hosted `guide`/`stdlib-index`/`grammar-ebnf` CLI parity (`f37114c0c`), 65535 sentinels and 4-deep nested struct and match support (`adea876c6`, `21cf2339f`, `5b432f38d`), `sn-verify` `v1.52/v2.49` (`197b2495c`), and `K-INV-12` nF-escape and CLI path hardening (`d58220b9a`–`604077e22`). Wave BK tracks Wave 36 `Forge Dome` Kata 42 (`8ed73ed09`, 168-game, 168-kata quartet parity), self-hosted `inspect-wave --json` and ABI header parity (`a042bb518`), `sn-shader` invisible checks and `emit_naga` file labels (`36f8a92a8`), `cfg(miri)` 8 MiB MCP bounds (`d70c23a3a`), and `sn-site`, `sn-verify`, and `sn-xtask` CLI path hardening (`5daa1b1a6`, `92e15c81b`). Wave BL tracks Wave 37 `Forge Fort` Kata 43 (`f2685b9b5`, 172-game, 172-kata quartet parity), accepted `ADR-0013` `RFC-H4` semantic graph, `ProofCertificateV1` depot receipts, and WASI 0.3 `SN-INV-01` hardening (`73c329c11`–`66a7b83a7`), `sn-shader` `SRXSPK01` multi-target pack with `ADR-0014` and `SN-FF-033` (`063853eea`, `c55552810`), self-hosted `map-trap` and 4-deep nested match expressions (`f35bd4081`, `24ad68508`), and depot/CLI error scrubbing (`52ead25e4`, `b756bb5a9`, `b2e6a1fec`). Wave BM tracks Wave 38 `Forge Disc` Kata 44 (`ccd744212`, 176-game, 176-kata quartet parity), `nx.css` v3.4 borderless tables and diptychs (`cc32bbec1`), Backend Tier 1 compiler identities CI (`d9f4d07a6`), Proposed `ADR-0015` gated desktop launcher seam (`fc9b70be3`), `HudSnapshot` 4 KiB prealloc cap (`d892741fc`), and native self-hosted `cas-index` and `cas-patch` CLI parity (`1c9cc00aa`). Wave BN tracks Wave 39 `Forge Chef` Kata 45 (`41b0c0fac`, 180-game quartet parity), native self-hosted `budget` CLI parity and Tarjan stack closure (`e3b318e07`), `srx-sn` graph shard and bundle metadata hardening (`8ace04218`, `1a280a167`), and `sn-shader` `--out` `O_NOFOLLOW` atomic write TOCTOU and `SRXSPK01` SPIR-V framing guards (`2612aa844`, `01c502023`). Wave BO tracks Wave 40 `Forge Serve` Kata 46 (`832ac6742`, 184-game quartet parity, `46-mug-catch-window`) and Wave 41 `Forge Rally` Kata 47 (`a7b7e9e`, 188 games, `47-flag-combo-bonus`), detached Ed25519 pack attestation and Phase-2 `.sn` frontend in `sn-shader` (`509b583d4`), Run 33 G2 receipt at `1f8224e1` (`2f0f23388`), `O_NOFOLLOW`/fd-`chmod`/mixed-separator hardening across `srx-sn`, `sn-shader`, `sn-xtask/release`, and `sn-reg` (`d1554b0ad`, `afcd3e383`..`1f8224e19`, `f8cb93879`), `Handle`/`Ref`/`IR_INT_NARROW` repair hints (`998e181ce`), `sn-site` narratives split (`c35a038e1`), v4 vector marks (`c10bc683a`), sovereignty `.srx/ratchet.toml` (`892df659f`), and Sharbh workflow doors with `/recast` (`c81ee1a9f`, `79a798687`). Wave BP tracks `sn-lsp` `graphSummary` payload validation, error scrubbing, and relative path normalization (`f02b4f9b4`), and bounded excess graph-node decode tests under `cfg(miri)` (`c34379cdb`). Wave BQ tracks extended native worker `lsp_query` parity for zero-oracle `sn-lsp` (`ADR-0009`, `265521291`), and widened worker detail buffer for GCC C23 with bounded Miri cap tests (`fdda3c467`). Wave BR tracks Wave 42 `Forge Pipe` Kata 48 (`2b63dc75e`, 192-game quartet parity, `48-conduit-step-grid`), native `frontier-encode`/`frontier-decode` and `fmt`/`fix`/`fix-plan`/`repo-map` CLI parity (`ADR-0009`, `92e3a223d`, `89cdeb195`), G5 live records synced to the passed RP2350 SRAM receipt (`3693536f6`), Run 33 G2 receipt at `e386ccae` (`74f4c8837`), `sn-verify` `v1.54`/`v2.51` parity (`9933d72cb`), blocking `surface-ratchet` provenance CI (`3c136c13a`), diversified Wave 36–42 narratives and root-symlink hardening in `sn-site` (`641788bea`, `3e981783f`), and `sn-shader`/`sn-bridge`/`sn-xtask`/`srx-sn` soundness and metadata guards (`fb5fe8908`, `effe18ffa`, `93d1197de`, `e386ccae4`, `c45353fe0`). Wave 43 adds `Forge Sweep` (196 games, 49 flagship) and Kata 49 (`49-safe-cell-quota`). Wave BS tracks Wave 43 `Forge Sweep` Kata 49 (`59e6ba6`, 196-game quartet parity), native `mcp` stdio server CLI parity (`ADR-0009`, `fa668ac88`), `sn-verify` `v1.55`/`v2.52` trapping module const initializer guards (`4ad23c2c0`), `interactive.css` widgets converted to Rex elevation levels (`8c9943d00`), and macOS root-symlink, Windows manifest join, and nofollow/stderr hardening across `sn-xtask`/`sn-reg`/`srx-sn`/`sn-lsp`/`sn-verify` (`41d1a8163`–`b04fa070d`). Wave 44 adds `Forge Push` (200 games, 50 flagship) and Kata 50 (`50-dock-lock-count`). Wave 45 adds `Forge Flip` (204 games, 51 flagship) and Kata 51 (`51-relay-lit-count`). Wave 46 adds `Forge Lock` (208 games, 52 flagship) and Kata 52 (`52-tumbler-aligned-count`). Wave 47 adds `Forge Beam` (212 games, 53 flagship) and Kata 53 (`53-beam-bounce-budget`). Wave BT tracks Wave 44 `Forge Push` Kata 50 (`52b14c691`, 200-game quartet parity), native `emit-wasm`/`pkg-emit-wasm` and BLAKE3 `graph` store CLI parity (`ADR-0009`, `2b81ced9a`, `ce7465909`), `sn-verify` `v1.56`/`v2.53` 64-bit operand and trapping const guards (`5c2f679e6`), PR #369 keyboard `actionKey` parity (`a6d461545`), `sn-xtask` hook/docs/MCP/worker JSON framing and CAS nofollow hardening (`04ffa4ddb`–`0176332f4`), and Wave 45 `Forge Flip` Kata 51 (`a81595a`, 204 games). Wave BU tracks dark-default `nx.css` sync, studio layout fix, and softened SVG elevation (`49969282b`) and `sn-shader` SPIR-V 1.3 header enforcement with all-zero BLAKE3 digest rejection (`5ae97f49b`). Wave BV tracks zero-cargo bootstrap expanded to 24 native CLIs with core `check`/`emit-c11`/`pkg-lock` parity (`ADR-0009`, `f6d624196`, `b1ddad6ed`), Wave 46 `Forge Lock` Kata 52 (`911be3c6e`, 208-game quartet parity), Wave 47 `Forge Beam` Kata 53 (`ad556150d`, 212 games), `sn-verify` `v1.57`/`v2.54` unary neg `i64` wrap and Lane V1 bitmask refinement (`e10ea9392`, `4e5f67934`), diversified Wave 45–46 narratives (`5230e00dd`), `sn-shader` zero-sig rejection (`b6b85ed31`), and `sn-xtask`/`srx-sn` JSON framing, atomic rename, formatter, and depot YAML hardening (`5fcf1f8e5`, `877912349`–`5bb2c1424`).

---

## Pipeline

See the [bootstrap receipt archive](./bootstrap/receipts/) for verified G8 parity evidence.

One typed SSA IR (`ir.rs`) drives static checks, `edit-CAS` sidecars, ISO C11 output (`sn-emit-core`), and `WASI 0.3` output (`sn-emit-wasm`). Cryptographic primitives link as external `-fno-lto` archives and never pass through ISO C11:

```mermaid
flowchart LR
    Src["Canonical .sn Source"] --> FE["frontend.rs (Lex, Parse, Fmt)"]
    FE --> IR["ir.rs (Typed SSA IR, Arenas, Effects)"]
    IR --> C11["Backend Tier 1: Strict ISO C11 + abi/*.h"]
    IR --> WASM["Backend Tier 2: wasm32 / WASI 0.3"]
    IR --> CAS["cas.rs (edit-CAS @fn:k + JSONL)"]
    C11 --> Tgt["Prangri UI, 512 MiB SBC, RP2350 MCU"]
    WASM --> Web["Web and WASI Sandboxes"]
    CAS --> Agent["Local 7B-14B Code Models"]
    PQC["External Non-LTO PQC Archive (SN-INV-01)"] --> Tgt
```

---

## Language Preview

Shulni omits lifetime annotations, macros, and implicit coercions. Public functions declare parameter types, return types, and explicit `! { ... }` effect rows:

```text
pub fn format_badge(label: Str, width: U16) -> Result<Badge, FitErr> ! {} {
    let clipped = slice_fit(label, width)?
    Ok(Badge { text: clipped, tone: Token::SafetyWarn })
}
```

Wave 0 defines eight explicit effect identifiers: `Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, and `Entropy`.

---

## Quick Start

Run the workspace checks, compiler CLI, and static site generator with stable Rust (no Node or npm):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Check, emit strict ISO C11, or apply G15 mechanical auto-fixes (Built Today · Zero External Tools)
cargo run -p srx-sn -- check probes/blood/main.sn
cargo run -p srx-sn -- emit-c11 --out-dir target/sn/blood --abi-dir target/sn/blood/abi probes/blood/main.sn
cargo run -p srx-sn -- fix --json probes/blood/main.sn

# Run formal verification on all 4 stdlib/ packages (Built Today · Zero External Tools)
cargo xtask verify stdlib --summary
# Optional interop (requires cvc5 on PATH):
# cargo xtask verify stdlib --lane=v2 --cvc5 cvc5 --sarif

# Verify docs, plan DAG, .agents projections, gates, and static site
cargo xtask docs check
cargo xtask plan check
cargo xtask agents check
cargo xtask gates check
cargo xtask site check
```

---

## Workspace Crates

<!-- srx:sync:start:workspace_crates -->
| Crate | Environment | License | Purpose |
| :--- | :--- | :--- | :--- |
| [`sn-base`](./crates/sn-base) | `#![no_std]`, zero-alloc | `Apache-2.0 WITH LLVM-exception` | Pure no_std zero-alloc core stdlib for Shulni (slices, arenas, leases, checked math, and SN-INV-01 PQC surface). |
| [`sn-sys`](./crates/sn-sys) | `#![no_std]`, zero-alloc | `Apache-2.0` | Pure no_std zero-alloc Shulni system runtime primitives: SP 800-90B entropy monitor, tickless G12 reactor, BlockFfi pools, and bounded SPSC ring. |
| [`srx-sn`](./crates/srx-sn) | Pure Rust `std` | `Apache-2.0` | Bootstrap compiler for Shulni (.sn), strict ISO C11 emitter, and edit-CAS harness. |
| [`sn-lsp`](./crates/sn-lsp) | Pure Rust `std` | `Apache-2.0` | Zero-dependency pure-Rust Language Server Protocol (LSP) server for Shulni (.sn). |
| [`sn-bridge`](./crates/sn-bridge) | Pure Rust `std` | `Apache-2.0` | Coarse-grained FoundationBridge codegen, ModuleSeam ABI checks, and host dispatch seams for Shulni. |
| [`sn-reg`](./crates/sn-reg) | Pure Rust `std` | `Apache-2.0` | Zero-dependency pure-Rust SHA-256 content-addressed package registry for Shulni (.sn). |
<!-- srx:sync:end:workspace_crates -->

Excluded tooling crates live outside the default workspace: `crates/sn-xtask`, `crates/sn-site`, `crates/sn-verify`, `crates/sn-arcade`, `crates/sn-arcade-sys`, `crates/sn-island`, and `crates/sn-island-sys`.

---

## Sharbh Trika

<!-- srx:sync:start:trinity_matrix -->
| Pillar | Prefix | Role |
| :--- | :--- | :--- |
| [**Sharbh**](https://sharbh.dev/) | `sr` / `srx` | Sharbh runs local code agents across six native surfaces in five monotonic Rust layers with CoW worktrees, secret-injecting srx-proxy, Cedar policies, and instant /undo rollback. |
| [**Shulni**](https://shulni.dev) | `sn` / `.sn` | Shulni compiles explicit effects, lexical arenas, opaque secrets, and contracts to strict ISO C11 and WASI 0.3 for constrained boards, MCUs, Prangri UIs, and local AI. |
| [**Prangri**](https://prangri.dev/) | `pn` | Prangri builds security-hardened Apache-2.0 UI in Shulni with F0-F5 Optical adaptive fidelity, 48-state contrast audits, and Safety Capsules behind StranglerSeam. |
| [**Mandrh**](https://mandrh.dev/) | `mn` | Mandrh isolates autonomous agents in hardware-verified compartments with a 12-op capability ABI, sealed Tier A/B fork_world(), zero-SSH hardened Linux UKI, and channel-bound attestation (ADR-0033). |
<!-- srx:sync:end:trinity_matrix -->

<p align="center">
  <img src="./brand/assets/foundry-hero.jpg" alt="Shulni Hybrid Wave 5 + Cobra 3D foundry render in emerald obsidian titanium, frosted glass wings, Trishula on top, crescent moon, crystal cobra, and zero base" width="100%" />
</p>

<p align="center">
  <img src="./brand/assets/hero.jpg" alt="Shulni: Eight-armed luminous fair-emerald winged guardian rising upward with emerald eagle wings, viewer-left silver crescent moon, hooded cobra, short ivory bead garland, and four uniform crowned companions" width="100%" />
</p>

<p align="center">
  <img src="./brand/assets/trinity-banner.jpg" alt="Sharbh Trika banner showing luminous fair-emerald Shulni rising inward from the left, harmonized Sharbh atop Mount Mandara (Mandar Parvat) with bipedal winged lion-minotaurs at the center apex, and cosmic sapphire-blue Prangri descending inward from the right" width="100%" />
</p>

<p align="center">
  <img src="./brand/assets/social-preview.png" alt="Shulni social preview card: Explicit systems code with zero hidden state. Hybrid Wave 5 + Cobra 3D foundry emblem and matching squircle icon on deep emerald grid canvas." width="100%" />
</p>

**Shulni** (`SHOOL-nee`) applies focused discipline to systems code: explicit effects, bounded arenas, and static checks before execution. See [brand/ICONOGRAPHY.md](./brand/ICONOGRAPHY.md) for artwork and token rules.

---

## Documentation

| Doc | Contents |
| :--- | :--- |
| [specs/README.md](./specs/README.md) | Normative `.sn`, memory, ABI, and `WASI 0.3` specifications. |
| [design/README.md](./design/README.md) | Architecture, vision, GTM, landscape, portal, and roadmap index. |
| [plan/README.md](./plan/README.md) | Git-native SemVer backlog, epics, tasks, and Mermaid DAG. |
| [.srx/gates.yaml](./.srx/gates.yaml) | Canonical `G0`-`G17` adoption gates and PQC sub-gates (`shulni.dev/gates/`). |
| [DEFERRED.md](./DEFERRED.md) | Shrink-only register of open `v0.0.1` spec-to-compiler gaps. |
| [CONTRIBUTING.md](./CONTRIBUTING.md) | Worktree workflow, DCO 1.1 sign-off, commit signatures, and review rules. |

---

## License and Author

<!-- srx:sync:start:license_footer -->
`Apache-2.0` (`sn-base`: `Apache-2.0 WITH LLVM-exception`) (the `LLVM-exception` on `sn-base` does not imply an LLVM backend) — Copyright 2026 Sarvex Jatasra (`sarvex.jatasra@gmail.com`). Zero CLA required. Permissive Cargo dependencies only ([LICENSE](./LICENSE)).
<!-- srx:sync:end:license_footer -->

* **Community:** [SECURITY.md](./SECURITY.md) · [CONDUCT.md](./CONDUCT.md) · [SUPPORT.md](./SUPPORT.md) · [GOVERNANCE.md](./GOVERNANCE.md) · [MAINTAINERS.md](./MAINTAINERS.md) · [CHANGELOG.md](./CHANGELOG.md).
* **Brand and rules:** [AGENTS.md](./AGENTS.md) · [principles/README.md](./principles/README.md) · [adr/README.md](./adr/README.md) · [brand/DESIGN.md](./brand/DESIGN.md) · [brand/VOICE.md](./brand/VOICE.md).
* **Sharbh Vyuha (four repositories):** [Sharbh](https://sharbh.dev/) (`sr`/`srx` ADE) · [Shulni](https://shulni.dev/) (`sn`/`.sn` language) · [Prangri](https://prangri.dev/) (`pn` GUI toolkit) · [Mandrh](https://mandrh.dev/) ([GitHub](https://github.com/Tantrh/mandrh), `mn` OS substrate, `ADR-0033`).
* **Sharbh Trika thesis deck (informational only):** Pre-revenue and pre-incorporation at `0.0.1`. Read the deck on [sharbh.dev/investors/#labs](https://sharbh.dev/investors/#labs) or download signed release [`pitch-v0.0.1-r5`](https://github.com/Tantrh/sharbh/releases/tag/pitch-v0.0.1-r5).
