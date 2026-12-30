# Shulni Workspace Rules

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

## 1. Product Posture and Authority Boundary

* Build **Shulni (`sn` / `.sn`)** in pure stable Rust (`Edition 2024`, Cargo resolver `3`, MSRV `1.92.0+`) as the explicit-effect systems language of the four-pillar Sharbh Vyuha.
* Shulni is a Trinity-first systems and AI-native language co-designed across `v0.1.0` to `v0.4.0` to host `Prangri` edge/SBC crates and opt-in `Sharbh` leaf seams behind coarse `FoundationBridge` FFI seams (`SRX_ABI_VERSION`), while Track A host security crates stay permanently in stable Rust per Sharbh `ADR-0009`. Version `v1.0.0` opens public adoption.
* **Authority split:** `Tantrh/shulni` owns language grammar, typed SSA IR, compiler (`srx-sn`), stdlib (`sn-base`, `sn-sys`), principles (`SN-P01` to `SN-P12`), dossiers, GTM, and Shulni brand docs. `Tantrh/sharbh` owns Track A/B policy (`ADR-0009`, `ADR-0010`) and cross-repo parity runners. `Tantrh/prangri` owns `StranglerSeam` GUI contracts.
* Keep core code under the `Apache-2.0` license (`LICENSE`), with `crates/sn-base` under `Apache-2.0 WITH LLVM-exception`.
* Allow only permissive Cargo dependencies (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unlicense`, `CC0-1.0`, `Apache-2.0 WITH LLVM-exception`).
* Do not copy copyleft, proprietary, or source-available code, prompts, templates, or verbatim schemas.

## 2. Permanent Language Invariants and Terminology

* **3-Stratum Memory Model:** Zero hidden GC, zero unwinding exceptions, and zero explicit `'a` lifetime annotations. Use (1) values and lexical arenas, (2) non-storable second-class `&`/`&mut` parameters, and (3) generational `Handle<T>` (`SlabPool`).
* **Effects and dispatch:** Use single-shot `! {Io, Timer, Task, Alloc, BlockFfi, PqcKem, PqcSign, Entropy}` rows, zero effect recursion (`G11`), zero locks held across yield (`G12`), zero procedural macros, and affine `Secret<T>` opacity (`SN-INV-01`).
* **Backend naming:** Call the three target backends `Backend Tier 1` (strict ISO C11, `sn-emit-core`), `Backend Tier 2` (`wasm32`/`WASI 0.3`, `sn-emit-wasm` in Shulni `v0.3.0`), and `Backend Tier 3` (direct native emitters, `OQ-5`). Reserve `Stage 1`, `Stage 2a`, and `Stage 2b` strictly for compiler self-hosting bootstrap (`G8`).
* **Disambiguation:** Always write `edit-CAS` for Compare-And-Swap function patching and `content store` for `BLAKE3` blobs. Use `Shulni` for product, repo, CLI, and specs; reserve *Shulini* for Sanskrit etymology and Sharbh filename `adr/0009-shulini.md`.
* **Crypto exclusion:** Never compile `@crypto_leaf`, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` code through `Backend Tier 1` ISO C11.
* **Protected paths:** Do not alter `.srx/gates.yaml` counts (`18 + 7`), `.srx/c11-toolchains.yaml` counts (`6`), `tasks.yaml` counts (`30`), or `brand/themes/shulni.toml` hex values and flat TOML 1.0 schema.

## 3. Writing Standard (ASD-STE100 Issue 9)

* Add `Author`, `Version` (aligned to `VERSION`), `Status`, and `Standard: ASD-STE100 Issue 9` headers to authored Markdown docs.
* Use active voice and simple tenses only. Keep procedural sentences to 20 words and descriptive sentences to 25 words.
* Remove contractions, filler verbs (`utilize`, `leverage`, `ensure`), and promotional adjectives.
* Use clickable `https://arxiv.org/abs/<id>` or `https://doi.org/<doi>` links for citations. Never write bare arXiv IDs or unverified `T0` memory claims.
* Use GitHub-compatible Mermaid diagrams (`flowchart TD` or `flowchart LR`) with quoted labels containing punctuation and no HTML tags.

## 4. Dual-Gate Model and Tooling

* `.srx/gates.yaml` tracks Sharbh adoption gates (`G0` to `G17` and `G17.1` to `G17.7`).
* `plan/` tracks Shulni SemVer milestones (`v0.1.0` to `v1.0.0`) with `satisfies_gates` crosswalks.
* Keep `crates/sn-xtask` pure Rust `std`-only with zero external dependencies.
* **Pure-Rust tooling only:** Do not invoke ad-hoc `python`, `python3`, `ruby`, `perl`, `node`, or `php` one-liners for validation, parsing, or automation. Use `cargo xtask`, Rust tools, or minimal POSIX utilities.
* Run `cargo xtask docs check`, `cargo xtask plan check`, `cargo xtask agents check`, `cargo xtask gates check`, and `cargo xtask site check`.
* Install hooks with `cargo xtask install-hooks` (sets `git config core.hooksPath .githooks`).

## 5. Git and Worktree Rules

* Follow SemVer starting from `0.0.1` in `VERSION`.
* Always land on `origin/main`. Use detached worktrees. Do not create branches.
* Create a dedicated worktree under `~/Knowledge/worktrees/shulni-<slug>` for each task.
* Verify `git config user.name` equals `sarvex` and `git config user.email` equals `sarvex@tantrh.com`.
* Keep SSH commit and tag signing enabled (`gpg.format=ssh`, `commit.gpgsign=true`). Use `git commit -s` to add the required DCO 1.1 `Signed-off-by:` trailer. Do not pass `--no-gpg-sign` or `--no-verify`.
* Write commit messages without agent names or agent trailers.
* Make atomic signed commits after checks pass. Rebase onto `origin/main` and push `HEAD:main` without force-push.
* Group related hardening commits in one push.
* Require all three OS checks, their release checks, and the G8 parity check. If CI fails, coordinate one recovery push and stop unrelated pushes.

* Use `srx-flow start --repo shulni <slug>` to create plain detached worktrees with zero local `target/` directories.
* Run Cargo with `srx-flow cargo -- <args>`, task checks with `srx-flow xtask <args>`, and ghost recovery with `srx-flow restore --repo shulni <slug>`.
