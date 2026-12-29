# Shulni Procedural 3D Developer Arcade (`sn-arcade`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Date:** 2026-12-23
* **Version:** `0.0.1`
* **Status:** Implemented
* **Standard:** ASD-STE100 Issue 9
* **References:** [Shulni Architecture](./shulni.md) | [Stage 1 C11 ADR](../adr/0001-stage1-c11.md) | [Workspace Rules](../AGENTS.md) | [Sharbh Arcade](https://github.com/Tantrh/sharbh/blob/main/design/arcade.md)

---

## Overview

`sn-arcade` adds six procedural 3D WebGL2 developer games (`effects`, `arena`, `secrets`, `cas`, `ffi`, `pqc`) to `shulni.dev/learn/{effects,arena,secrets,cas,ffi,pqc}/`. A declarative `TitleSpec` table drives each title through one `boot.js` (`data-game-id="1|2|3|4|5|6"`). Each run lasts 2 to 4 minutes inside pure-Rust WebAssembly crates (`crates/sn-arcade` and `crates/sn-arcade-sys`). Both crates stay outside the root `[workspace].members` runtime partition alongside `crates/sn-site` and hold zero cross-repository dependencies on `sharbh`.

The arcade targets two outcomes:

1. **Tactile language pedagogy:** Teach Shulni effect rows, lexical arenas, affine `Secret<T>`, `edit-CAS`, strict ISO C11, and X-Wing PQC rules.
2. **Organic developer growth:** Turn systems engineers and Rust builders into visitors and contributors of [Tantrh/shulni](https://github.com/Tantrh/shulni), [Tantrh/sharbh](https://github.com/Tantrh/sharbh), and [Tantrh/prangri](https://github.com/Tantrh/prangri).

JavaScript and WebAssembly ship only on `shulni.dev/learn/{effects,arena,secrets,cas,ffi,pqc}/` when `--arcade-dir` is active (`301` redirects from `/play/*`). Every other route on `shulni.dev` and all of `tantrh.github.io/shulni` remain `0 B` JS and `0 B` WASM with `script-src 'none'`. Sibling hubs run at `sharbh.dev/learn/play/` (`srx-arcade`) and `prangri.dev/play/` (`pn-arcade`) for 18 Trinity games total.

M3 to M14 add these visual and gameplay upgrades:

* Dual-light Cook-Torrance GGX shading, a dynamic gate point light, iridescent specular highlights, clearcoat sheen, and ACES tone mapping.
* HiDPI Retina viewport resize, dual-voice harmonic WebAudio, perfect-hit chimes, and optional DualSense `dual-rumble` haptics.
* Live `streak`, `mult`, `grade`, `sram_kib`, and `rule` HUD fields, tactile action buttons, a `CVD-Safe` toggle, and a 6-game switcher.
* Per-title `TitleSpec` tuning, Wave-4 multi-hit Boss encounters (`3` HP with halo, armor pips, and crimson spire), and Overdrive conduits.
* Wet-obsidian floor reflections, horizon plasma glow, dual-ring shockwaves, contact ambient occlusion, and a visual gate precision band.
* Sculpted vault arches, framed shield emitters, diegetic 3D integrity and focus gauges, mutation alert rings, and ambient corridor motes.
* 3D target lock-on halos, lane sightlines, intercept beams, touch-swipe input, pure-CSS tactical callouts, and reactive stage bezels.

### Key Terms

* **Effect Row (`! { ... }`):** Explicit single-shot capability declaration on a `.sn` function (`Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, `Entropy`).
* **Pure Function (`! {}`):** A `.sn` function with an empty effect row and zero side effects.
* **Lexical Arena (`FrameArena`, `ArenaSlice`):** Deterministic region memory model in `crates/sn-base` with zero garbage collector.
* **Misery Floor (`RP2350`):** Constrained target (`520 KiB` total SRAM, `<= 256 KiB` budget) that forbids heap allocation.
* **`SN-INV-01`:** Post-quantum secret opacity invariant. Enforces affine `Secret<T>` handles and static PQC effect checks.
* **`RCT` and `APT`:** Repetition Count Test and Adaptive Proportion Test entropy monitors in `crates/sn-sys`.
* **`edit-CAS` (`@fn:k`):** Hash-free sidecar function lease handle that lets small local models patch one function safely.
* **Safety Capsule:** High-contrast sealed alert frame (`#070A0F` background, `#FDE68A` border, `2 px` `#FFFFFF` halo).
* **Machado `ΔE_OK`:** Perceptual color-vision-deficiency distance metric (`>= 0.12`).

---

## The Problem

1. **Static language snippets hide effect discipline:** Visitors read `.sn` syntax in `README.md` without active triage of undeclared side effects or heap leaks.
2. **Low discovery for Track B tooling:** Developers rarely inspect `crates/sn-base`, `crates/sn-sys`, or `crates/srx-sn` without an interactive showcase.
3. **Heavy game engines break static portal gates:** `Bevy`, `wgpu`, and `wasm-bindgen` emit multi-megabyte bundles and tracked `.js` files that fail `sn-site` verification.

`sn-arcade` solves these gaps with one pure-Rust WebGL2 engine, zero external crates, zero tracked `.js` files, and route-scoped SHA-256 Subresource Integrity (SRI).

---

## Goals and Hard CI Gates

| Metric | Target | Hard CI Gate |
| :--- | :--- | :--- |
| Root workspace isolation | `sn-base`, `sn-sys`, `srx-sn` unchanged | `crates/sn-arcade` and `crates/sn-arcade-sys` sit in root `[workspace].exclude` |
| Cross-repo coupling | Zero `../../` Cargo deps | `cargo deny` passes root `deny.toml` with zero external crates |
| Memory safety boundary | Safe engine (`0` `unsafe` blocks) | `sn-arcade` uses `unsafe_code = "forbid"`; `sn-arcade-sys` caps at `<= 200` SLOC under `unsafe_code = "deny"` |
| Tracked JavaScript files | `0` `.js` files in Git | `git ls-files '*.js'` stays empty in CI |
| Non-arcade static purity | `0 B` JS and `0 B` WASM | `sn-site` enforces zero non-arcade JS/WASM on `website` and zero total on `gh-pages` |
| Payload budget (M1 and M2) | `<= 163_840 B` gzip `.wasm` | Hard cap `512_000 B` gzip `.wasm` and `4_096 B` gzip `boot.js` |
| Code size cap (M1 and M2) | Engine plus Title 1 (`effects`) | `<= 2_500` non-test SLOC combined |
| Shader budget | Combined `VS_SRC` and `FS_SRC` | `GLSL ES 3.00` source `<= 5_120 B` |
| Accessibility | Target 60 to 120 fps | `max_flash_hz <= 3`, contrast `>= 4.5:1`, Machado `ΔE_OK >= 0.12` |

Note: SLOC counts non-blank, non-comment Rust lines outside `#[cfg(test)]` modules.

---

## Non-Goals

* Third-party game engines, bundlers, or JS toolchains (`Bevy`, `wgpu`, `naga`, `wasm-bindgen`, `web-sys`, Node/npm, TypeScript).
* External 3D models, texture files, recorded audio, or font files (`.ttf`, `.woff2`).
* WebGPU/WGSL backend, Canvas2D fallback renderer, bloom, GPU bitmap HUD, PCM/reverb/HRTF audio, `COOP`/`COEP`, or `SharedArrayBuffer` in M1 and M2.
* Cookies, Web Storage, `ServiceWorker`, accounts, analytics trackers, or backend leaderboards.
* Shipping JS or WASM onto `tantrh.github.io/shulni` or any non-arcade route on `shulni.dev`.

---

## Title 1: `EFFECT: BREAKER` (`shulni.dev/learn/effects/`)

`EFFECT: BREAKER` runs on 3 lanes inside an emerald-obsidian conduit derived from `brand/themes/shulni.toml` (`#08241A` canvas, `#10B981` accent, `#5EEAD4` info, `#6EE7B7` focus ring, CVD-safe `#38BDF8` pass and `#C4B5FD` info). Players start with `100` Core Integrity HP and a `0` to `100` Focus meter (`2.5 s` slow-motion at `0.35x` speed, `+25` per correct action).

### Payload Classes and Actions

| Payload Class | 3D Silhouette | Action | Damage if Missed | Points |
| :--- | :--- | :--- | :---: | :---: |
| Pure `! {}` function call | Smooth hexagonal prism | `ALLOW` (`P`/`2`) | `0` (`-100` penalty if blocked) | `+100` |
| Undeclared `! {Io, Task, BlockFfi}` leak | Spiked octahedron | `DENY` (`F`/`1`) | `-25` HP | `+200` |
| `RP2350` heap `! {Alloc}` violation | Jagged prism spike | `DENY` (`F`/`1`) | `-30` HP | `+300` |
| Affine `Secret<T>` double-use (`SN-INV-01`) | Crimson double-ring torus | `DENY` (`F`/`1`) | `-25` HP | `+300` |
| Validated `! {PqcKem, PqcSign}` request | Amber-ringed double torus | `CAP` (`E`/`3`) | `-20` HP | `+250` |
| `RCT`/`APT` entropy health drift | Pulsing octahedron | `CAP` (`E`/`3`) | `-25` HP | `+250` |

### Four-Wave Progression

1. **Wave 1 — Effect Row Triage:** Introduces one slow undeclared `! {Io}` call in Focus Mode, then mixes pure `! {}` calls with explicit `Io`, `Timer`, `Task`, and `BlockFfi` rows.
2. **Wave 2 — Lexical Arena and `RP2350` Floor:** Tracks simulated SRAM headroom (`<= 256 KiB`). Players route `FrameArena` and `ArenaSlice` values safely and block `! {Alloc}` leaks.
3. **Wave 3 — Secret Opacity and Entropy (`SN-INV-01`):** Introduces affine `Secret<T>` double-use traps, explicit `! {PqcKem, PqcSign, Entropy}` checks, and `RCT`/`APT` drift alerts.
4. **Wave 4 — `edit-CAS` `@fn:k` Lease Patch:** Presents a 3-choice verified `.sn` effect-row preset selector (`DenyUnboundedAlloc`, `EnforceAffineSecret`, `GatePqcEntropy`) that updates live Rust gate rules and auto-blocks its exploit class.

### Scoring, Grades, and Daily Seed

* **Formula:** `score = base_points * min(streak_mult, 4) + focus_bonus + hp_remaining * 10`.
* **Grades:** `S+` (`>= 9_500`), `S` (`>= 7_500`), `A` (`>= 5_500`), `B` (`>= 3_500`), `C` (`>= 1_500`), `D` (`< 1_500`).
* **Daily Seed:** `SplitMix64` seeded from `utc_day: u32`. Every player on one UTC date faces the exact same sequence.
* **Share Summary:** Clipboard plain text with UTC date, game ID, grade, score, streak, fastest intercept ms, and `https://shulni.dev/learn/effects/`.

---

## Technical Architecture

```mermaid
flowchart TD
    subgraph ShulniRepo["Tantrh/shulni (Excluded Tooling)"]
        Engine["crates/sn-arcade (unsafe_code forbid, 0 deps)"]
        SysAbi["crates/sn-arcade-sys (unsafe_code deny, max 200 SLOC)"]
        Stage["target/arcade (sn_arcade.wasm and boot.js)"]
        Site["crates/sn-site (optional --arcade-dir)"]
    end

    subgraph Surfaces["Published Outputs"]
        MainSite["shulni.dev non-arcade (0 B JS, 0 B WASM)"]
        PlayRoute["shulni.dev/learn/effects/ (CSP Airlock and SRI)"]
        GhPages["tantrh.github.io/shulni (0 B JS, 0 B WASM)"]
    end

    Engine --> SysAbi
    SysAbi -->|"wasm32-unknown-unknown max 163840 B gz"| Stage
    Stage -->|"SHA-256 SRI"| Site
    Site --> MainSite
    Site --> PlayRoute
    Site --> GhPages
```

### Crate Split and 6-Export WASM ABI

* **`crates/sn-arcade` (`unsafe_code = "forbid"`, 0 external crates):** Holds `Vec3`/`Mat4`, fixed 60 Hz clock, `SplitMix64` PRNG, procedural meshes with `gl.LINES` edge indices, `GLSL ES 3.00` GGX PBR shaders (`<= 5_120 B`), `boot.rs` JS emitter using `core::mem::offset_of!`, and `effects.rs` game logic.
* **`crates/sn-arcade-sys` (`unsafe_code = "deny"`, `<= 200` SLOC, 0 external crates):** `crate-type = ["cdylib", "rlib"]`, path dependency `sn-arcade = { path = "../sn-arcade" }`, `[profile.release]` (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`), state inside `std::sync::Mutex<Option<ArcadeEngine>>`, and `// SAFETY:` comments above every export.
* **Exports:** `arcade_init(game_id, utc_day, width, height, flags)`, `arcade_resize(width, height)`, `arcade_tick(dt_us)`, `arcade_render()`, `arcade_cmd_ptr()`, `arcade_input_ptr()`.
* **Return Codes:** `0` OK, `1` invalid game, `2` uninitialized, `3` buffer overflow.
* **One-Shot Input Guard:** Clear `OPT_RESTART`, `lane_click`, and `preset_choice` after the first fixed step inside `tick`, and honor `OPT_RESTART` on sub-tick frames (`dt < TICK_US`).

### Controls, Audio, and Progressive Enhancement

* **Controls:** `A`/`D`, Arrow keys, or `H`/`L` move lanes; `P`/`2` Allow; `F`/`1` Deny; `E`/`3` Cap; `Space` Focus; `X` or backtick `` ` `` toggles `gl.LINES` X-Ray Blueprint wireframe mode; `Esc` closes drawer or releases focus (WCAG 2.1.2). Standard Gamepad API is optional.
* **Audio:** `boot.js` triggers `OscillatorNode`, `GainNode`, and `BiquadFilterNode` synth cues from 1-byte IDs. Create `AudioContext` only after a user gesture (`Ignite Forge`).
* **Classic Fallback:** Render the pure-HTML/CSS effect-row drill normally in DOM (no `<noscript>`). Add class `arcade-active` only after WebGL2 starts; clicking `Classic Pure-CSS Drill` removes it and stops `requestAnimationFrame`, and toggling back resumes `requestAnimationFrame`.
* **Honest Labels:** Label Phase-1 inspection panels `"Shulni .sn Policy Mirror (Wave-0 Static Rules)"` until live `sn-host` WASM compilation lands.

### Route-Scoped Security Airlock (`crates/sn-site`)

Add optional `--arcade-dir <dir>` to `crates/sn-site`. When omitted, `sn-site` emits `0 B` JS and `0 B` WASM. When supplied on `website`, `sn-site` stages `sn_arcade.wasm` and `boot.js` into `assets/arcade/`, computes dual `sha256-...` SRI digests, and injects one empty-body `<script type="module">` strictly on `/learn/effects/index.html`.

```text
/*
  Content-Security-Policy: default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; connect-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'
  X-Frame-Options: DENY
  X-Content-Type-Options: nosniff
  Referrer-Policy: strict-origin-when-cross-origin
  Permissions-Policy: camera=(), microphone=(), geolocation=()

/learn/effects/*
  ! Content-Security-Policy
  Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'; object-src 'none'

/assets/*
  Cache-Control: public, max-age=300, must-revalidate
```

Split `deploy-website` in `.github/workflows/ci.yml` into a secretless `build` job and an artifact-only `deploy` job holding Cloudflare secrets. Run post-deploy `curl` checks after the `build-manifest.json` `git_sha` propagation retry loop.

---

## Alternatives Considered

### Alternative A: Import `sharbh/crates/srx-arcade` via Relative Path (`../../`)

* **Pros:** Shares engine files directly across repositories.
* **Cons:** Breaks standalone builds and violates `shulni`'s zero cross-repo Cargo dependency boundary.
* **Decision Trade-Off:** Keep `crates/sn-arcade` self-contained inside `Tantrh/shulni`.

### Alternative B: Block Launch on Live In-Browser `sn-host` Compilation

* **Pros:** Executes player-edited `.sn` programs inside the browser immediately.
* **Cons:** Delays launch until `v0.4.0` `sn-host` WASM codegen lands.
* **Decision Trade-Off:** Use verified Wave-0 `.sn` presets in Phase 1 and add live compilation later.

### Alternative C: Ship WebGL2 WASM on `tantrh.github.io/shulni`

* **Pros:** Identical game UI on both hosts.
* **Cons:** Violates the `0 B` JS and `0 B` WASM engineering docs mirror policy.
* **Decision Trade-Off:** Ship WebGL2 strictly on `shulni.dev/learn/effects/` and link to it from GitHub Pages.

---

## Risks and Mitigations

| Risk | Impact | Likelihood | Mitigation |
| :--- | :--- | :---: | :--- |
| Cloudflare `_headers` CSP append | Blocks WASM load on `/learn/effects/*`. | Medium | Use `! Content-Security-Policy` detach, assert section-scoped parsing in `sn-site`, and verify live headers in CI. |
| `memory.grow` detachment | Stale `TypedArray` throws or reads zeros. | Medium | Re-acquire `new DataView(ex.memory.buffer)` on every frame and use `.slice()` for `Float32Array` uploads. |
| Pre-GA scope creep | Delays `G0`-`G2` compiler gates. | Medium | Cap M1 and M2 at `<= 2_500` non-test SLOC and gate Title 2 on referral conversion. |
| CI secret exposure | Build step sees Cloudflare credentials. | Low | Split `build` (no secrets) from artifact-only `deploy` in `.github/workflows/ci.yml`. |

---

## Future Improvements

* **Title 2 — `ARENA: FLOOR`:** Dedicated `520 KiB` `RP2350` SRAM packing and zero-heap survival puzzle after Title 1 proves conversion.
* **Live `.sn` Compilation (`v0.4.0` `sn-host`):** Compile player-edited Wave-4 `.sn` rules directly in WebAssembly.
* **Cross-Portal Discovery Link:** Add an optional outbound card on `sharbh.dev/learn/play/` pointing to `https://shulni.dev/learn/effects/`.

---

## Detailed Implementation Plan

### M0: Workspace Exclusion, Stub Crates, Airlock, and CI Split

1. **`Cargo.toml` (Modify):** Add `"crates/sn-arcade"` and `"crates/sn-arcade-sys"` to `[workspace].exclude`.
2. **`crates/sn-arcade` and `crates/sn-arcade-sys` (Create):** Create compiling stub crates with zero external dependencies, matching Edition `2024` lints and 6 ABI exports.
3. **`crates/sn-site` (Modify):** Add `--arcade-dir <dir>`, pure-Rust SHA-256 SRI pinning, scoped `_headers` detach for `/learn/effects/*`, normal-DOM classic fallback drill, and 6 negative security verifier tests.
4. **`.github/workflows/ci.yml` (Modify):** Add `cargo-deny` entries for `sn-arcade` and `sn-arcade-sys`, `wasm32-unknown-unknown` clippy, and secretless `build` / artifact-only `deploy` split for `deploy-website`.

### M1 and M2: Shared WebGL2 Engine and `EFFECT: BREAKER`

5. **`crates/sn-arcade/src/{math,mesh,shaders,protocol,boot,effects}.rs` (Create):** Implement math, `SplitMix64`, procedural meshes with `gl.LINES` edges, `GLSL ES 3.00` GGX PBR (`<= 5_120 B`), `boot.rs` (`<= 4_096 B` gzip), and all 4 waves of `EFFECT: BREAKER` (`<= 2_500` total non-test SLOC).

### Verification Plan

* Run `cargo build --manifest-path crates/sn-arcade-sys/Cargo.toml --target wasm32-unknown-unknown --release`.
* Run `cargo fmt --check`, host and `wasm32` `cargo clippy -- -D warnings`, and `cargo test` on `sn-arcade`, `sn-arcade-sys`, and `sn-site`.
* Run `cargo deny --config deny.toml --manifest-path crates/sn-arcade/Cargo.toml check` and repeat for `sn-arcade-sys`.
* Run `cargo run --release --manifest-path crates/sn-site/Cargo.toml -- check --repo . --verify-target website --verify-target gh-pages` with and without `--arcade-dir`.
* Verify `shulni.dev/learn/effects/` in Chrome, Firefox, and Safari: WebGL2 render, `Ignite Forge` gesture and retry-after-breach, `X`/`Esc` X-Ray drawer, `Classic Pure-CSS Drill` toggle, JS-disabled fallback, and `0 B` JS on `/play/` and non-arcade routes.
