# Phase 1 Live `G2` Evaluation Receipt (`cargo xtask g2`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9
* **References:** [Harness README](./README.md) | [G0/G1 Receipt](./RESULTS.md) | [Eval Manifest](./eval.yaml) | [RFC Blood Matrix](../../design/rfc-blood-matrix.md)

This receipt records the live `G2` evaluation run by the pure-Rust `cargo xtask g2` harness (`crates/sn-xtask/src/g2.rs`).

## 1. Environment Metadata

| Field | Value |
| :--- | :--- |
| CPU / GPU | `Apple M5 Max` (`arm64`, `100% GPU` via `llamacpp`) |
| OS | `macOS 27.3` (`arm64`) |
| Ollama version | `0.40.23` (client `0.40.25`) |
| Model | `qwen2.5-coder:7b` (`dae161e27b0e`, `7.6B`, `Q4_K_M`, `Apache-2.0`) |
| Context / Wall time | `32768` context, `2,748,978 ms` (`45.8 min`), `360` trials |
| Base Shulni commit | `6dc3f71` |
| Pinned `anomalyco/blood` commit | `5b22354522fbf5e11ea254f064f26bdf06eeab5a` (`MIT`) |

## 2. Exact `Qwen2.5-Coder` BPE Token Budgets

Measured with Ollama `POST /api/generate` (`"raw": true`, `"num_predict": 1`) against live `srx-sn` outputs.

| Artifact | Exact BPE Tokens | Budget | Status |
| :--- | :---: | :---: | :---: |
| `stdlib-index` | `829` | `<= 2,000` | **PASS** (`41.5%`) |
| `crypto-index-slice` | `174` | `<= 260` | **PASS** (`66.9%`) |
| `guide:base` | `147` | `<= 400` | **PASS** |
| `guide:slice` | `143` | `<= 400` | **PASS** |
| `guide:lease` | `147` | `<= 400` | **PASS** |
| `guide:math` | `170` | `<= 400` | **PASS** |
| `guide:crypto` | `268` | `<= 400` | **PASS** |
| `guide:sys` | `118` | `<= 400` | **PASS** |
| `guide:entropy` | `159` | `<= 400` | **PASS** |
| `guide:reactor` | `174` | `<= 400` | **PASS** |
| `guide:spsc` | `174` | `<= 400` | **PASS** |
| `blood-guide-card` | `217` | `<= 400` | **PASS** |

All `12` artifacts fit inside their `G15` BPE token ceilings. Zero evaluation turns exceeded `4,000` prompt tokens.

## 3. Aggregate Results (`30` Tasks, `3` Seeds, `1` Repair Turn)

| Arm | Trials | Verifier `pass@1` | Compiler `pass@1` (`srx-sn check`) | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | Avg Turn-1 Tokens | Max Tokens |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `constrained_rust` | `90` | `61.11%` | `N/A` | `61.11%` `[44.44%, 76.67%]` | `77.78%` `[63.33%, 91.11%]` | `84.8` | `98` |
| `blood_with_guide` | `90` | `55.56%` | `N/A` | `55.56%` `[37.78%, 72.22%]` | `66.67%` `[50.00%, 82.22%]` | `290.3` | `304` |
| `shulni_minimal` | `90` | `77.78%` | `2.56%` | `8.89%` `[0.00%, 18.89%]` | `8.89%` `[0.00%, 18.89%]` | `928.9` | `1,260` |
| `shulni_with_guide_pull` | `90` | `80.00%` | `20.51%` | `23.33%` `[10.00%, 37.78%]` | `26.67%` `[13.33%, 41.11%]` | `1,103.7` | `1,435` |

Confidence intervals use `2,000` deterministic task-clustered bootstrap resamples over `30` tasks.

## 4. `pqc_opacity` Slice (`T-21` to `T-25`, Reported Separately)

| Arm | Trials | Combined `pass@1` | Combined `pass@repair` |
| :--- | :---: | :---: | :---: |
| `constrained_rust` | `15` | `46.67%` | `80.00%` |
| `blood_with_guide` | `15` | `20.00%` | `33.33%` |
| `shulni_minimal` | `15` | `13.33%` | `13.33%` |
| `shulni_with_guide_pull` | `15` | `40.00%` | `60.00%` |

Pull-only `guide:crypto` increased Shulni `pqc_opacity` `pass@repair` from `13.33%` to `60.00%` (`4.5x`).

## 5. Analysis and Revision-Trigger Caveat

* **Apples-to-apples verifier comparison:** On `verifier_pass_1`, `shulni_with_guide_pull` (`80.00%`) beats `blood_with_guide` (`55.56%`) by `+24.44 pp` and `constrained_rust` (`61.11%`) by `+18.89 pp`.
* **Pull-card compiler lift:** Adding one `<= 400`-token pull card lifted Shulni `compiler_pass_1` from `2.56%` to `20.51%` (`8.0x`).
* **Revision trigger caveat (`+40.00 pp` raw delta):** The raw harness flag fired because `srx-sn check` graded Shulni arms while `rustc` and `blood` compilers did not run on the other arms. Do not treat this asymmetric delta as a Blood compiler win.
* **Top Shulni `7B` compile failures (unconstrained, no `llguidance` mask):** `64` `[SYN_EFFECT]`, `38` `[SYN_IDENT]`, `29` `[SYN_EXPECTED]`, `2` `[CONTRACT_IMPURE]`, `1` `[SYN_FORBIDDEN_KW]`, `1` `[SN_IR_01]`, and `1` `[CONTRACT_UNSUPPORTED_EXPR]`.

## 6. Run 2: Symmetric `rustc` + `srx-sn` Grading and `guide.rs` Syntax Fix

Replacing the single `syntax:` line in `STDLIB_INDEX_PREFIX` with explicit `pure_fn`, `effect_fn`, `effect_rule`, and `types_rule` lines resolved the main ambiguity. `cargo xtask g2` also added symmetric `rustc --edition 2024 --crate-type lib -F unsafe_code` grading on `constrained_rust` and symmetric revision-trigger gating.

* **Updated exact BPE budget:** `stdlib-index = 954 / 2,000` (`47.7%`); zero turns exceeded `4,000` prompt tokens (`max = 1,505`).
* **Wall time:** `2,128,176 ms` (`35.5 min`) across `270` trials (`30` tasks, `3` seeds, `1` repair turn, base commit `e318727`).

| Arm (Compiler) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `constrained_rust` (`rustc`) | `90` | `61.11%` | `64.10%` / `56.41%` | `43.33%` `[26.67%, 60.00%]` | `51.11%` `[34.44%, 66.67%]` | `20.00%` / `26.67%` |
| `shulni_minimal` (`srx-sn`) | `90` | `80.00%` | `25.64%` / `35.90%` | `25.56%` `[12.22%, 40.00%]` | `37.78%` `[22.22%, 54.44%]` | `26.67%` / `40.00%` |
| `shulni_with_guide_pull` (`srx-sn`) | `90` | `80.00%` | `24.36%` / `34.62%` | `24.44%` `[10.00%, 40.00%]` | `36.67%` `[21.11%, 53.33%]` | `6.67%` / `33.33%` |

* **`[SYN_EFFECT]` drop:** `[SYN_EFFECT]` fell from `64` in Run 1 to `12` in Run 2 (`-81.3%`).
* **Shulni `compiler_pass_1` lift:** `shulni_minimal` rose from `2.56%` to `25.64%` (`10.0x`), and `pass@repair` rose from `8.89%` to `37.78%` (`4.2x`).
* **Symmetric `pqc_opacity` result:** Both Shulni arms (`40.00%` and `33.33%` `pass@repair`) beat `constrained_rust` (`26.67%`) under real compiler checks.
* **Run 2 top diagnostic codes:** Shulni: `36` `[SYN_EXPECTED]`, `34` `[SYN_IDENT]`, `24` `[SYN_ITEM]`, `12` `[SYN_EFFECT]`, `11` `[IR_UNKNOWN_TYPE]`, `7` `[CONTRACT_IMPURE]`. Rust (`rustc`): `8` `[E0433]`, `4` `[E0425]`, `4` `[E0277]`, `3` `[E0432]`, `3` `[E0384]`.

## 7. Run 3: Live `qwen2.5-coder:14b` Symmetric Evaluation

This run evaluated `qwen2.5-coder:14b` (`9ec8897f747e`, `14.8B`, `Q4_K_M`, `9.0 GB`, `Apache-2.0`) on `Apple M5 Max` (`12 GB`, `100% GPU`, `32768` context).

* **Base commit:** `f532b30` (`cargo xtask g2` with symmetric `rustc` and `srx-sn` grading, `revision_trigger: null`).
* **Exact `14B` BPE budget:** `stdlib-index = 971 / 2,000` (`48.6%`), `crypto-index-slice = 174 / 260`, guide cards `118` to `268 / 400`.
* **Turn prompt tokens:** Zero turns exceeded `4,000` prompt tokens (`max = 1,608` on `shulni_with_guide_pull`).
* **Wall time:** `7,209,655 ms` (`120.2 min`) across `270` trials (`30` tasks, `3` seeds, `1` repair turn).

| Arm (Compiler) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `constrained_rust` (`rustc`) | `90` | `62.22%` | `67.95%` / `74.36%` | `44.44%` `[27.78%, 63.33%]` | `54.44%` `[36.67%, 72.22%]` | `20.00%` / `20.00%` |
| `shulni_minimal` (`srx-sn`) | `90` | `84.44%` | `21.79%` / `37.18%` | `26.67%` `[13.33%, 42.22%]` | `38.89%` `[23.33%, 54.44%]` | `20.00%` / `40.00%` |
| `shulni_with_guide_pull` (`srx-sn`) | `90` | `80.00%` | `19.23%` / `32.05%` | `23.33%` `[10.00%, 40.00%]` | `34.44%` `[18.89%, 51.11%]` | `60.00%` / `93.33%` |

* **`pqc_opacity` lift (`T-21` to `T-25`):** `shulni_with_guide_pull` reached `60.00%` `pass@1` and `93.33%` `pass@repair` (`+73.33 pp` vs `constrained_rust` `20.00%`).
* **`7B` to `14B` delta (`shulni_with_guide_pull`):** `pqc_opacity` rose from `6.67% / 33.33%` to `60.00% / 93.33%` (`+53.33 pp / +60.00 pp`).
* **`7B` to `14B` delta (`constrained_rust`):** `compiler_pass_repair` rose from `56.41%` to `74.36%` (`+17.95 pp`), and combined `pass@repair` rose `+3.33 pp`.
* **`7B` to `14B` delta (`shulni_minimal`):** `verifier_pass_1` rose from `80.00%` to `84.44%` (`+4.44 pp`), and combined `pass@repair` rose `+1.11 pp`.
* **`[SYN_EFFECT]` elimination:** `[SYN_EFFECT]` fell from `64` (Run 1) to `12` (Run 2) to `0` (Run 3).
* **Run 3 top diagnostic codes:** Shulni: `55` `[SYN_IDENT]`, `44` `[SYN_EXPECTED]`, `15` `[IR_UNKNOWN_TYPE]`, `12` `[IR_BAD_METHOD]`, `6` `[SYN_EXPR]`, `6` `[SN_INV_01]`, `4` `[IR_MATCH_EXHAUSTIVE]`. Rust (`rustc`): `6` `[E0599]`, `4` `[E0433]`, `3` `[E0277]`, `2` `[E0425]`, `1` `[E0793]`, `1` `[E0594]`, `1` `[E0384]`.

## 8. Run 4: Post-Fix `guide.rs` and Symmetric Pinned `anomalyco/blood` Evaluation

This run adds explicit `bindings_rule`, `imports_rule`, and clean `else 0` syntax rules in `guide.rs`, plus package-scoped `blood check main.blood` grading using pinned `anomalyco/blood` `5b223545` (`MIT`).

* **Updated exact BPE budgets (`7B` and `14B`):** `stdlib-index = 1,048 / 2,000` (`52.4%`), `crypto-index-slice = 174 / 260`, guide cards `118` to `268 / 400`, `blood-guide-card = 208 / 400`. Zero turns exceeded `4,000` prompt tokens.
* **Wall times:** `7B` Shulni `630,915 ms` (`10.5 min`), `7B` Blood `437,782 ms` (`7.3 min`), `14B` Shulni `1,424,212 ms` (`23.7 min`), `14B` Blood `578,299 ms` (`9.6 min`).

### 8.1 `qwen2.5-coder:7b` (`30` Tasks, `3` Seeds, `1` Repair Turn)

| Arm (Compiler) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `shulni_minimal` (`srx-sn`) | `90` | `82.22%` | `33.33%` / `34.62%` | `32.22%` `[17.78%, 47.78%]` | `36.67%` `[22.22%, 52.22%]` | `40.00%` / `40.00%` |
| `shulni_with_guide_pull` (`srx-sn`) | `90` | `81.11%` | `25.64%` / `28.21%` | `26.67%` `[12.22%, 42.22%]` | `31.11%` `[16.67%, 47.78%]` | `13.33%` / `40.00%` |
| `blood_with_guide` (`blood check`) | `90` | `56.67%` | `7.69%` / `14.10%` | `13.33%` `[3.33%, 26.67%]` | `13.33%` `[3.33%, 26.67%]` | `20.00%` / `20.00%` |

### 8.2 `qwen2.5-coder:14b` (`30` Tasks, `3` Seeds, `1` Repair Turn)

| Arm (Compiler) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `shulni_minimal` (`srx-sn`) | `90` | `84.44%` | `25.64%` / `46.15%` | `30.00%` `[15.56%, 45.56%]` | `47.78%` `[32.22%, 63.33%]` | `20.00%` / `60.00%` |
| `shulni_with_guide_pull` (`srx-sn`) | `90` | `78.89%` | `20.51%` / `33.33%` | `24.44%` `[11.11%, 38.89%]` | `35.56%` `[20.00%, 52.22%]` | `80.00%` / `100.00%` |
| `blood_with_guide` (`blood check`) | `90` | `56.67%` | `7.69%` / `14.10%` | `13.33%` `[3.33%, 26.67%]` | `14.44%` `[3.33%, 26.67%]` | `20.00%` / `20.00%` |

### 8.3 Symmetric Revision-Trigger Verdict

* **`7B` delta (`shulni_with_guide_pull` vs `blood_with_guide`):** Shulni leads by `+13.34 pp` `pass@1` and `+17.78 pp` `pass@repair`. `shulni_minimal` leads by `+18.89 pp` `pass@1` and `+23.34 pp` `pass@repair`.
* **`14B` delta (`shulni_with_guide_pull` vs `blood_with_guide`):** Shulni leads by `+11.11 pp` `pass@1` and `+21.12 pp` `pass@repair`. `shulni_minimal` leads by `+16.67 pp` `pass@1` and `+33.34 pp` `pass@repair`.
* **`14B` `pqc_opacity` (`T-21` to `T-25`):** `shulni_with_guide_pull` reached `80.00%` `pass@1` and **`100.00%` `pass@repair`** (`15 / 15` trials), vs `20.00%` for `blood_with_guide` and `20.00%` for `constrained_rust` (Run 3).
* **`revision_trigger`:** `null` on both `7B` and `14B`. Blood does not exceed Shulni under symmetric compiler grading.
* **`14B` `[SYN_EXPECTED]` drop:** `[SYN_EXPECTED]` fell from `44` (Run 3) to `28` (Run 4, `-36.4%`). `[SYN_EFFECT]` stayed near zero (`1` on `14B`, `14` on `7B`).
* **Top Run 4 diagnostics:** Shulni `14B`: `55` `[SYN_IDENT]`, `28` `[SYN_EXPECTED]`, `18` `[SYN_ITEM]`, `12` `[IR_UNKNOWN_TYPE]`, `10` `[IR_BAD_METHOD]`. Blood `14B`: `49` `syntax_error`, `10` `unbound_name`, `5` `old_syntax`, `3` `type_mismatch`. Blood `7B`: `60` `syntax_error`, `5` `unbound_name`, `1` `type_mismatch`, `1` `old_syntax`.

## 9. Run 5: Complete 5-Arm Baseline (`raw_rust`) and GBNF Grammar-Constrained Shulni

This run measures `raw_rust` via Ollama (`rustc` graded) to complete all `5` `eval.yaml` arms and all `3` protected `tasks.yaml` arms on `7B` and `14B`. It also evaluates `shulni_with_guide_pull` under `srx-sn grammar-ebnf --gbnf` with `llama-server 1.2.0` (`build 13368`) on the local `qwen2.5-coder:7b` and `14b` GGUF blobs.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `raw_rust` (`rustc`, Ollama) | `90` | `57.78%` | `57.69%` / `57.69%` | `40.00%` `[23.33%, 56.67%]` | `44.44%` `[27.78%, 61.11%]` | `6.67%` / `6.67%` | `255.6 s` |
| `14B` `raw_rust` (`rustc`, Ollama) | `90` | `56.67%` | `55.13%` / `70.51%` | `38.89%` `[22.22%, 54.44%]` | `56.67%` `[38.89%, 73.33%]` | `13.33%` / `13.33%` | `518.0 s` |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF) | `90` | `80.00%` | `39.74%` / `41.03%` | `37.78%` `[21.11%, 55.56%]` | `40.00%` `[23.33%, 57.78%]` | `73.33%` / `73.33%` | `317.2 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF) | `90` | `83.33%` | `37.18%` / `57.69%` | `37.78%` `[23.33%, 53.33%]` | `51.11%` `[35.56%, 67.78%]` | `73.33%` / `100.00%` | `732.8 s` |

* **GBNF syntax elimination (`7B` and `14B`):** `[SYN_IDENT]` dropped from `43` to `0` on `7B` and from `55` to `0` on `14B`. `[SYN_EFFECT]` dropped to `0` on both tiers.
* **GBNF `pass@repair` lift:** On `7B`, `shulni_with_guide_pull` rose from `31.11%` to `40.00%` (`+8.89 pp`). On `14B`, it rose from `35.56%` to `51.11%` (`+15.55 pp`), with `compiler_pass_repair` rising from `33.33%` to `57.69%`.
* **GBNF vs other arms (`14B`):** Grammar-constrained `shulni_with_guide_pull` (`51.11%`) beats `blood_with_guide` (`14.44%`) by `+36.67 pp`, trails `constrained_rust` (`54.44%`) by `3.33 pp`, and trails `raw_rust` (`56.67%`) by `5.56 pp`.
* **`pqc_opacity` (`T-21` to `T-25`):** `14B` GBNF `shulni_with_guide_pull` hit `73.33%` `pass@1` and `100.00%` `pass@repair` (`15 / 15`), vs `raw_rust` `13.33%` and `blood_with_guide` `20.00%`.
* **Run 5 top diagnostics:** `14B` GBNF: `18` `[SYN_EXPECTED]`, `10` `[IR_BAD_METHOD]`, `9` `[IR_UNKNOWN_TYPE]`, `5` `[GEN_UNRESOLVED_TYPE]`. `7B` GBNF: `55` `[SYN_ATTR]`, `20` `[SYN_EXPECTED]`, `14` `[IR_BAD_METHOD]`, `13` `[IR_UNKNOWN_TYPE]`. `raw_rust` `14B`: `12` `[E0432]`, `9` `[E0433]`, `6` `[E0658]`, `6` `[E0599]`. `raw_rust` `7B`: `9` `[E0432]`, `8` `[E0425]`, `3` `[E0599]`, `3` `[E0384]`.

## 10. Run 6: Tightened GBNF v2 (`stmt-sep` and Single-Use `fn-attrs`)

Run 6 adds explicit newline/semicolon statement separators (`stmt-sep`), single-use `fn-attrs` and `extern-attrs`, and `let-name` excluding exact `"mut"` in `crates/srx-sn/src/guide.rs`.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF v2) | `90` | `82.22%` | `43.59%` / `46.15%` | `42.22%` `[25.56%, 58.89%]` | `44.44%` `[28.89%, 60.00%]` | `53.33%` / `60.00%` | `392.5 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v2) | `90` | `84.44%` | `43.59%` / `64.10%` | `45.56%` `[30.00%, 62.22%]` | `58.89%` `[43.33%, 74.44%]` | `66.67%` / `93.33%` | `1,151.2 s` |

* **Syntax-error collapse (`7B` and `14B`):** On `7B`, `[SYN_ATTR]` dropped from `55` to `0` and `[SYN_EXPECTED]` dropped from `20` to `6`. On `14B`, `[SYN_EXPECTED]` dropped from `18` to `1` (down from `44` in Run 3, `-97.7%`). `[SYN_IDENT]` and `[SYN_EFFECT]` stayed `0` on both tiers.
* **Best overall `G2` score (`14B`):** `shulni_with_guide_pull` GBNF v2 reached **`45.56%` `pass@1` and `58.89%` `pass@repair`**, beating `raw_rust` (`38.89% / 56.67%`), `constrained_rust` (`44.44% / 54.44%`), and `blood_with_guide` (`13.33% / 14.44%`).
* **Best `7B` Shulni score:** `shulni_with_guide_pull` GBNF v2 reached **`42.22%` `pass@1` and `44.44%` `pass@repair`**, beating `raw_rust` `pass@1` (`40.00%`), matching `raw_rust` `pass@repair` (`44.44%`), and beating `blood_with_guide` (`13.33%`) by `+31.11 pp`.
* **`pqc_opacity` (`T-21` to `T-25`):** `14B` GBNF v2 scored `66.67%` `pass@1` and `93.33%` `pass@repair` (`14 / 15`), vs `raw_rust` `13.33%` and `blood_with_guide` `20.00%`.
* **Run 6 top diagnostics:** `14B`: `19` `[IR_UNKNOWN_TYPE]`, `8` `[IR_BAD_METHOD]`, `6` `[SN_INV_01]`, `6` `[IR_BAD_TRY]`, `5` `[GEN_UNRESOLVED_TYPE]`, `2` `[SYN_IMPL_FOR]`, `1` `[SYN_EXPECTED]`. `7B`: `30` `[SN_NO_TRAP_VIOLATION]`, `19` `[IR_UNKNOWN_TYPE]`, `13` `[IR_BAD_METHOD]`, `10` `[GEN_UNRESOLVED_TYPE]`, `6` `[SYN_EXPECTED]`.

## 11. Run 7: Fixed Guide Cards, GBNF v3, and Linked `sn-base`/`sn-sys` `pkg-check`

Run 7 fixes `7` grouped-import examples in `crates/srx-sn/src/guide.rs`. All `9` guide cards now pass `pkg::check_package` or `lower_and_check`. Run 7 also adds uppercase `type-ident`/`type-path` rules to `LLAMA_GBNF` v3, `methods_rule`/`no_trap_rule` entries, and `sn-base`/`sn-sys` `pkg-check` linking in `crates/sn-xtask/src/g2.rs`.

* **Updated exact BPE budgets (`7B` and `14B`):** `stdlib-index = 1,146 / 2,000` (`57.3%`), `crypto-index-slice = 174 / 260`, guide cards `126` to `268 / 400`, `blood-guide-card = 208 / 400`. Zero turns exceeded `4,000` prompt tokens.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `shulni_minimal` (`srx-sn`, GBNF v3) | `90` | `76.67%` | `44.87%` / `44.87%` | `42.22%` `[26.67%, 57.78%]` | `45.56%` `[30.00%, 62.22%]` | `26.67%` / `26.67%` | `675.6 s` |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF v3) | `90` | `76.67%` | `41.03%` / `56.41%` | `38.89%` `[22.22%, 54.44%]` | `48.89%` `[32.22%, 65.56%]` | `53.33%` / `53.33%` | `531.6 s` |
| `14B` `shulni_minimal` (`srx-sn`, GBNF v3) | `90` | `86.67%` | `16.67%` / `26.92%` | `22.22%` `[10.00%, 36.67%]` | `30.00%` `[15.56%, 45.56%]` | `0.00%` / `0.00%` | `1,199.2 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v3) | `90` | `84.44%` | `30.77%` / `52.56%` | `32.22%` `[17.78%, 47.78%]` | `44.44%` `[28.89%, 60.00%]` | `73.33%` / `80.00%` | `1,395.1 s` |

* **New `7B` best score:** `shulni_with_guide_pull` reached `48.89%` `pass@repair` (`+4.45 pp` vs Run 6 `44.44%`, `+4.45 pp` vs `7B` `raw_rust` `44.44%`). `compiler_pass_repair` rose `+10.26 pp` (`46.15%` to `56.41%`). `[IR_UNKNOWN_TYPE]` fell `19` to `2` (`-89.5%`), and `[SN_NO_TRAP_VIOLATION]` fell `30` to `6` (`-80.0%`).
* **Symmetric pull-card lift under GBNF v3:** `shulni_with_guide_pull` beat `shulni_minimal` by `+3.33 pp` on `7B` (`+26.66 pp` on `pqc_opacity`). On `14B`, it beat `shulni_minimal` by `+14.44 pp` (`+80.00 pp` on `pqc_opacity`).
* **`14B` regression analysis:** `shulni_with_guide_pull` dropped from `58.89%` (Run 6 standalone) to `44.44%` (Run 7 `pkg-check`). Explicit import prompts caused `14B` to import missing modules or items (`14` `[MOD_UNRESOLVED]`, `12` `[MOD_NOT_FOUND]`). Guide cards list API names without signatures, causing `15` `[IR_CALL_ARITY]` errors.
* **Run 7 top diagnostics:** `7B` pull: `33` `[IR_CALL_ARITY]`, `12` `[IR_BAD_METHOD]`, `8` `[SYN_EXPECTED]`, `6` `[SN_NO_TRAP_VIOLATION]`, `5` `[GEN_UNRESOLVED_TYPE]`, `2` `[IR_UNKNOWN_TYPE]`. `14B` pull: `15` `[IR_CALL_ARITY]`, `14` `[MOD_UNRESOLVED]`, `12` `[MOD_NOT_FOUND]`, `7` `[SYN_ITEM]`/`7` `[SYN_IDENT]` (from truncated trial `T-12`), `6` `[IR_UNKNOWN_TYPE]`, `4` `[SN_NO_TRAP_VIOLATION]`.

## 12. Run 8: Arity-Annotated Guide Cards, Standalone-First Imports, and GBNF v4

Run 8 adds compact function signatures and `Enum(...)` variant lists to pull-only guide cards in `crates/srx-sn/src/guide.rs`. It restores standalone-first `imports_rule` text, replaces placeholder generic names with real exported stdlib names, and tightens `LLAMA_GBNF` v4 to `type-path ::= type-ident`.

* **Updated exact BPE budgets (`7B` and `14B`):** `stdlib-index = 1,346 / 2,000` (`67.3%`), `crypto-index-slice = 174 / 260`, `guide:base = 157`, `slice = 277`, `lease = 331`, `math = 282`, `crypto = 283`, `sys = 126`, `entropy = 269`, `reactor = 351`, `spsc = 261`, `blood-guide-card = 208` (all `<= 400`). Zero turns exceeded `4,000` prompt tokens.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF v4) | `90` | `85.56%` | `39.74%` / `55.13%` | `41.11%` `[24.44%, 56.67%]` | `51.11%` `[34.44%, 66.67%]` | `53.33%` / `53.33%` | `525.4 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v4) | `90` | `84.44%` | `37.18%` / `70.51%` | `37.78%` `[22.22%, 53.33%]` | `55.56%` `[40.00%, 71.11%]` | `66.67%` / `86.67%` | `1,434.8 s` |

* **Complete `[IR_CALL_ARITY]` elimination:** `[IR_CALL_ARITY]` fell from `33` to `0` on `7B` (`-100.0%`) and from `15` to `0` on `14B` (`-100.0%`).
* **Zero `14B` syntax errors:** `14B` GBNF v4 produced `0` `[SYN_*]` diagnostics across all `90` trials. `[MOD_UNRESOLVED]` fell `14` to `3` (`-78.6%`), and `[MOD_NOT_FOUND]` fell `12` to `3` (`-75.0%`).
* **New `7B` best score:** `7B` `shulni_with_guide_pull` reached `51.11%` `pass@repair` (`+2.22 pp` vs Run 7, `+6.67 pp` vs Run 6 and `raw_rust` `44.44%`). It tied `constrained_rust` (`51.11%`).
* **`14B` recovery and compiler parity:** `14B` `pass@repair` rose `+11.12 pp` vs Run 7 (`44.44%` to `55.56%`), beating `constrained_rust` (`54.44%`) and `blood_with_guide` (`14.44%`). `compiler_pass_repair` reached `70.51%`, matching `14B` `raw_rust` (`70.51%`). It trailed Run 6 standalone (`58.89%`) by `3.33 pp` because `pkg-check` still catches real stdlib import errors.
* **Run 8 top diagnostics:** `7B`: `16` `[SYN_EXPECTED]`, `15` `[MOD_NOT_FOUND]`, `6` `[SN_NO_TRAP_VIOLATION]`, `6` `[IR_UNKNOWN_TYPE]`, `6` `[IR_BAD_METHOD]`, `5` `[MOD_UNRESOLVED]`. `14B`: `15` `[IR_BAD_METHOD]`, `9` `[IR_UNKNOWN_TYPE]`, `3` `[MOD_UNRESOLVED]`, `3` `[MOD_NOT_FOUND]`, `2` `[SN_NO_TRAP_VIOLATION]`, `1` `[IR_BAD_TRY]`.

## 13. Run 9: GBNF v5 Method Whitelist and Builtin Import Hygiene

Run 9 restricts `method-suffix` in `LLAMA_GBNF` v5 to `.index()`, `.generation()`, `.is_valid()`, and `.clone()` (for the `SN-INV-01` rejection fixture). It also adds explicit warnings against `sn_sys::drm`, `ArenaSlice::new`, `Bytes::new`, and importing builtins (`Secret`, `Handle`, `Bytes`). `crates/sn-xtask/src/g2.rs` stayed unchanged for an apples-to-apples comparison.

* **Updated exact BPE budgets (`7B` and `14B`):** `stdlib-index = 1,357 / 2,000` (`67.9%`), `guide:slice = 285 / 400`, all other guide cards `126` to `351 / 400`, `crypto-index-slice = 174 / 260`, `blood-guide-card = 208 / 400`. Zero turns exceeded `4,000` prompt tokens.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF v5) | `90` | `84.44%` | `44.87%` / `56.41%` | `44.44%` `[27.78%, 60.00%]` | `53.33%` `[37.78%, 68.89%]` | `53.33%` / `53.33%` | `498.9 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v5) | `90` | `84.44%` | `41.03%` / `65.38%` | `41.11%` `[24.44%, 57.78%]` | `53.33%` `[36.67%, 68.89%]` | `80.00%` / `80.00%` | `1,330.0 s` |

* **Complete `[IR_BAD_METHOD]` elimination:** `[IR_BAD_METHOD]` fell from `6` to `0` on `7B` (`-100.0%`) and from `15` to `0` on `14B` (`-100.0%`).
* **Builtin import and constructor cleanup:** On `7B`, `[MOD_NOT_FOUND]` fell `15` to `1` (`-93.3%`). On `14B`, `[MOD_UNRESOLVED]` fell `3` to `1` (`-66.7%`).
* **`7B` reaches #1 overall:** `7B` `shulni_with_guide_pull` reached **`44.44%` `pass@1` and `53.33%` `pass@repair`**, beating `constrained_rust` (`43.33% / 51.11%`), `raw_rust` (`40.00% / 44.44%`), and `blood_with_guide` (`13.33% / 13.33%`). It doubled `constrained_rust` on `pqc_opacity` (`53.33%` vs `26.67%`).
* **`14B` comparison:** `pass@1` rose `+3.33 pp` vs Run 8 (`37.78%` to `41.11%`), beating `raw_rust` (`38.89%`). `pqc_opacity` `pass@1` reached `80.00%` (`+13.33 pp` vs Run 8). `pass@repair` settled at `53.33%` (`-2.23 pp` vs Run 8 `55.56%`, within `3`-seed noise; beats `blood_with_guide` `14.44%` by `+38.89 pp`).
* **Run 9 top diagnostics:** `7B`: `11` `[SYN_EXPECTED]`, `9` `[SN_NO_TRAP_VIOLATION]`, `8` `[IR_UNKNOWN_TYPE]`, `5` `[SN_MEM_02]`, `5` `[IR_CALL_ARITY]`, `4` `[MOD_UNRESOLVED]`, `1` `[MOD_NOT_FOUND]`. `14B`: `12` `[IR_CALL_ARITY]`, `11` `[IR_UNKNOWN_TYPE]`, `9` `[MOD_NOT_FOUND]`, `3` `[SN_NO_TRAP_VIOLATION]`, `1` `[SYN_EXPR]`, `1` `[SYN_EXPECTED]`, `1` `[MOD_UNRESOLVED]`.

## 14. Run 10: Stateful Repair Context (Symmetric `constrained_rust` vs GBNF v5 Shulni)

Run 10 fixes two Turn-2 harness bugs in `crates/sn-xtask/src/g2.rs` (`build_repair_prompt` and `repair_fence_lang`). Turn 2 now embeds up to `1,200` chars of the previous attempt and uses the task fence language (`c`, `yaml`, or arm default). All `4` arms ran with `over_budget_turns = 0` (`<= 4,000` prompt tokens).

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `7B` `constrained_rust` (`rustc`, Ollama) | `90` | `61.11%` / `61.11%` | `64.10%` / `75.64%` | `43.33%` `[26.67%, 60.00%]` | `50.00%` `[33.33%, 65.56%]` | `20.00%` / `20.00%` | `628` | `307.1 s` |
| `7B` `shulni_with_guide_pull` (`srx-sn`, GBNF v5) | `90` | `84.44%` / `84.44%` | `44.87%` / `46.15%` | `44.44%` `[27.78%, 60.00%]` | `45.56%` `[28.89%, 61.11%]` | `53.33%` / `60.00%` | `2,277` | `370.6 s` |
| `14B` `constrained_rust` (`rustc`, Ollama) | `90` | `62.22%` / `62.22%` | `67.95%` / `82.05%` | `44.44%` `[27.78%, 63.33%]` | `51.11%` `[33.33%, 68.89%]` | `20.00%` / `20.00%` | `812` | `997.8 s` |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v5) | `90` | `84.44%` / `84.44%` | `41.03%` / `58.97%` | `41.11%` `[24.44%, 57.78%]` | `52.22%` `[35.56%, 67.78%]` | `80.00%` / `80.00%` | `2,412` | `1,182.6 s` |

* **Zero verifier regression on Turn 2:** All `4` arms kept `0.00 pp` drop from `verifier_pass_1` to `verifier_pass_repair`. Shulni `verifier_pass_repair` rose from `74.44%` (`7B`) and `76.67%` (`14B`) in Run 9 to `84.44%` on both tiers.
* **Symmetric `14B` result:** `shulni_with_guide_pull` (`52.22%`) beats `constrained_rust` (`51.11%`) by `+1.11 pp` on `pass@repair` and `4x` on `pqc_opacity` (`80.00%` vs `20.00%`).
* **Diagnostic cleanliness:** Shulni produced `0` `[IR_CALL_ARITY]` on both tiers, `0` `[MOD_UNRESOLVED]` and `0` `[MOD_NOT_FOUND]` on `7B`, and `0` `[IR_BAD_METHOD]` on `14B`.
* **Turn-1 anchoring tradeoff (`7B`):** Echoing Turn-1 code kept `7B` `verifier_pass_repair` at `84.44%` and lifted `pqc_opacity` to `60.00%` (`3x` `constrained_rust`), while anchoring `7B` `pass@repair` at `45.56%` vs `53.33%` with fresh rewrites in Run 9.
* **Run 10 top diagnostics:** `7B` Shulni: `38` `[IR_UNKNOWN_TYPE]`, `16` `[IR_BAD_TRY]`, `13` `[SN_MEM_02]`, `1` `[SYN_EXPECTED]`. `14B` Shulni: `16` `[MOD_NOT_FOUND]`, `13` `[IR_UNKNOWN_TYPE]`, `11` `[MOD_UNRESOLVED]`, `4` `[SYN_EXPECTED]`. `7B` Rust: `6` `[E0599]`, `6` `[E0425]`, `3` `[E0384]`. `14B` Rust: `7` `[E0433]`, `6` `[E0425]`, `3` `[E0594]`, `3` `[E0277]`.

## 15. Run 11: Post-Hardening G15 Semantic Rules (`14B` GBNF v5)

Run 11 measured commits `438a328` and `4fda9ac` on `shulni` `f619a4d` with `llama-server 1.2.0` (`build 13368`). `crates/sn-xtask/src/g2.rs` and `LLAMA_GBNF` v5 stayed unchanged from Run 10. All `90` trials ran with `over_budget_turns = 0` (`<= 4,000` prompt tokens).

* **Updated exact `14B` BPE budgets:** `stdlib-index = 1,594 / 2,000` (`79.7%`), `crypto-index-slice = 174 / 260`, `guide:base = 157`, `slice = 285`, `lease = 331`, `math = 282`, `crypto = 307`, `sys = 126`, `entropy = 269`, `reactor = 351`, `spsc = 261`, `blood-guide-card = 208` (all `<= 400`).

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v5) | `90` | `82.22%` / `82.22%` | `37.18%` / `39.74%` | `38.89%` `[21.11%, 55.56%]` | `41.11%` `[24.44%, 57.78%]` | `60.00%` / `60.00%` | `2,647` | `1,717.0 s` |

* **Import-error drop:** `[MOD_NOT_FOUND]` fell from `16` (Run 10) to `4` (`-75.0%`). `[MOD_UNRESOLVED]` fell from `11` to `7` (`-36.4%`). `[IR_BAD_METHOD]` stayed `0`.
* **Regression vs Run 10 and Run 9:** Combined `pass@repair` fell from `52.22%` (Run 10) to `41.11%` (`-11.11 pp`, trailing `constrained_rust` `51.11%` by `10.00 pp`). `compiler_pass_repair` fell from `58.97%` to `39.74%` (`-19.23 pp`), and `pqc_opacity` fell from `80.00%` to `60.00%`.
* **Root cause (negative-prompt priming):** Adding forbidden names to `STDLIB_INDEX_PREFIX` pushed `stdlib-index` from `1,357` to `1,594` tokens and primed the model to emit them. Top `IR_UNKNOWN_*` errors included `13` `Unit` values, `6` `unimplemented`, `3` `Entropy::fill`, and `2` `Bytes::new`. Unimported stdlib types added `9` `FrameArena256`, `4` `CryptoError`, and `2` `CryptoSuite`.
* **Run 11 exact diagnostic counts:** `48` `[IR_UNKNOWN_IDENT]`, `20` `[IR_UNKNOWN_FN]`, `18` `[IR_UNKNOWN_TYPE]`, `7` `[MOD_UNRESOLVED]`, `6` `[SYN_EXPECTED]`, `4` `[MOD_NOT_FOUND]`, `3` `[SN_INV_01]`, `2` `[SYN_IDENT]`, and `1` each of `[SYN_EXPR]`, `[SN_MEM_02]`, `[LEX_INT_RANGE]`, `[IR_CALL_ARITY]`, `[IR_BOOL_TO_INT]`, `[GEN_UNRESOLVED_TYPE]`.
* **Recommended fix before Run 12:** Remove explicit forbidden identifiers (`Unit`, `unimplemented`, `Entropy::fill`, `Bytes::new`) from negative `NEVER` lists in `guide.rs`. Use short positive examples only.

## 16. Run 12: Positive-Only `G15` Rules and Aligned `GBNF` v6 (`14B`)

Run 12 replaced `NEVER` lists in `STDLIB_INDEX_PREFIX` with positive-only rules and used `7396872` `GBNF` (`ns-expr`, `struct-path`, and Handle-only `method-suffix`). It also compacted `guide:reactor` to fit the `400`-token ceiling after `b03c799`. All `90` trials ran on `llama-server 1.2.0` (`build 13368`) with `over_budget_turns = 0`.

* **Updated exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,493 / 2,000` (`74.7%`, `-101` vs Run 11), `guide:reactor = 384 / 400` (`379` during Run 12; `+5` after restoring full `reactor_submit_io` signature for conformance, down from `452 / 400`), `crypto-index-slice = 174 / 260`, other guide cards `126` to `331 / 400`, `blood-guide-card = 208 / 400`.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v6) | `90` | `83.33%` / `84.44%` | `34.62%` / `35.90%` | `35.56%` `[18.89%, 52.22%]` | `37.78%` `[21.11%, 54.44%]` | `20.00%` / `20.00%` | `2,556` | `2,221.2 s` |

* **Priming hallucinations eliminated:** Removing `NEVER` literal lists cut total `IR_UNKNOWN_*` errors from `86` (Run 11) to `29` (`-66.3%`). `[IR_UNKNOWN_IDENT]` fell `48` to `12` (`-75.0%`), `[IR_UNKNOWN_FN]` fell `20` to `6` (`-70.0%`), and `[IR_UNKNOWN_TYPE]` fell `18` to `11` (`-38.9%`). `unimplemented` (`6`), `Entropy::fill` (`3`), `Bytes::new` (`2`), `[SN_INV_01]` (`3`), `[SN_MEM_02]` (`1`), and `[IR_BAD_METHOD]` all hit `0`. Verifier `pass@repair` recovered to `84.44%` (`+2.22 pp` vs Run 11).
* **Import regression root cause:** Dropping `"Standalone .sn files need no use"` pushed `14B` to emit `use` paths on `pqc_opacity` (`80.00%` -> `20.00%`). `[MOD_NOT_FOUND]` rose `4` to `21` (`12` `CryptoSuite::*` variants), and `[MOD_UNRESOLVED]` rose `7` to `15` (`ct_eq`, `PqcKem`, `Entropy`, `Handle`). Combined `pass@repair` settled at `37.78%` (`-3.33 pp` vs Run 11 `41.11%`, `-14.44 pp` vs Run 10 `52.22%`).
* **Run 12 exact diagnostic counts:** `21` `[MOD_NOT_FOUND]`, `15` `[MOD_UNRESOLVED]`, `12` `[IR_UNKNOWN_IDENT]`, `11` `[IR_UNKNOWN_TYPE]`, `9` `[SYN_EXPECTED]`, `6` `[IR_UNKNOWN_FN]`, `2` `[SN_CONTRACT_FALLBACK_TYPE]`, and `1` each of `[SYN_IDENT]`, `[SYN_EXPR]`, `[IR_CALL_ARITY]`, `[CONTRACT_UNBOUND_IDENT]`, `[CONTRACT_NOT_BOOL]`.
* **Next step (Run 13):** Keep the positive-only `guide.rs` rules (`-66.3%` `IR_UNKNOWN_*`) and restore `"Standalone .sn files need no use"` at the front of `imports_rule`.

## 17. Run 13: Standalone-First Positive `imports_rule` (`14B` GBNF v6)

Run 13 tested one change on top of Run 12 (`9fc9336`): it restored `"Standalone .sn files need no use"` and listed all `8` effects as no-use inside `imports_rule`. All other Run 12 positive rules, `LLAMA_GBNF` v6, and `crates/sn-xtask/src/g2.rs` stayed unchanged. All `90` trials ran on `llama-server 1.2.0` (`build 13368`) with `over_budget_turns = 0`.

* **Updated exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,533 / 2,000` (`76.7%`), `guide:reactor = 384 / 400`, `crypto-index-slice = 174 / 260`, other guide cards `126` to `331 / 400`, `blood-guide-card = 208 / 400`.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v6) | `90` | `81.11%` / `81.11%` | `34.62%` / `53.85%` | `35.56%` `[20.00%, 51.11%]` | `52.22%` `[35.56%, 68.89%]` | `40.00%` / `40.00%` | `2,780` | `1,793.0 s` |

* **`+14.44 pp` rebound over Run 12:** Combined `pass@repair` rose from `37.78%` (Run 12) to **`52.22%`**, beating `14B` `constrained_rust` (`51.11%`) and matching Run 10 (`52.22%`). `compiler_pass_repair` jumped from `35.90%` to `53.85%` (`+17.95 pp`). `pqc_opacity` doubled from `20.00%` to `40.00%`.
* **Best combined diagnostic profile on `pkg-check`:** `[MOD_NOT_FOUND]` fell `21` to `5` (`-76.2%` vs Run 12, `-68.8%` vs Run 10 `16`). `[MOD_UNRESOLVED]` fell `15` to `6` (`-60.0%` vs Run 12, `-45.5%` vs Run 10 `11`). `[IR_UNKNOWN_TYPE]` fell `18` (Run 11) and `11` (Run 12) to **`3`** (`-83.3%` vs Run 11). `Unit` value errors fell `13` to `7` to **`3`**. `[IR_CALL_ARITY]`, `[SN_INV_01]`, `[SN_MEM_02]`, `unimplemented`, `Entropy::fill`, and `Bytes::new` all hit `0`.
* **Run 13 exact diagnostic counts:** `31` `[IR_UNKNOWN_IDENT]` (top: `10` `reactor`, `3` `ring`, `3` `arena`, `3` `Unit`), `6` `[MOD_UNRESOLVED]`, `6` `[IR_UNKNOWN_FN]`, `5` `[SYN_IDENT]`, `5` `[SYN_EXPECTED]`, `5` `[MOD_NOT_FOUND]`, `3` `[IR_UNKNOWN_TYPE]`, `3` `[GEN_UNRESOLVED_TYPE]`, `1` `[IR_BAD_METHOD]`.

## 18. Run 14: Linear Bounded Whitespace `GBNF` v7, Effect Hints, and `state_rule` (`14B`)

Run 14 added linear bounded whitespace (`[ \t\r\n]{0,32}`, `[ \t\r\n]{1,32}`, `[ \t]{0,16}`, `[ \t]{1,16}`), `is_effect_symbol` hints in `guide.rs` and `pkg.rs`, `Bytes::from`/`returnErr` hints, and `state_rule`. All `90` trials ran on `llama-server 1.2.0` (`build 13368`) with `over_budget_turns = 0`. An initial nested whitespace regex timed out at `180 s` (`os error 35`) and was replaced before this run.

* **Updated exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,608 / 2,000` (`80.4%`), `guide:reactor = 384 / 400`, `crypto-index-slice = 174 / 260`, other guide cards `126` to `331 / 400`, `blood-guide-card = 208 / 400`.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v7) | `90` | `82.22%` / `82.22%` | `30.77%` / `51.28%` | `33.33%` `[17.78%, 48.89%]` | `50.00%` `[33.33%, 66.67%]` | `40.00%` / `46.67%` | `2,854` | `1,852.1 s` |

* **Targeted reductions:** `[SYN_EXPECTED]` fell `5` to `3` (`-40.0%`). `[SYN_IDENT]` fell `5` to `2` (`-60.0%`). `Unknown identifier 'reactor'` fell `10` to `6` (`-40.0%`). `[MOD_UNRESOLVED]` fell `6` to `5`, `[IR_BAD_METHOD]` hit `0`, and `pqc_opacity` `pass@repair` rose `40.00%` to `46.67%` (`+6.67 pp`).
* **Net comparison:** Combined `pass@repair` settled at `50.00%` (`-2.22 pp` vs Run 13 `52.22%`, within `3`-seed noise; `1.11 pp` below `14B` `constrained_rust` `51.11%`). Verifier `pass@repair` rose `+1.11 pp` (`81.11%` to `82.22%`).
* **Run 14 exact diagnostic counts:** `70` `[IR_UNKNOWN_IDENT]` (top: `11` `Unit`, `6` `unimplemented`, `6` `reactor`, `3` `ring`, `3` `_dirty`, `12` unqualified `CryptoSuite::*` variants), `8` `[IR_UNKNOWN_FN]`, `6` `[IR_CALL_ARITY]`, `5` `[MOD_UNRESOLVED]`, `5` `[MOD_NOT_FOUND]`, `4` `[IR_UNKNOWN_TYPE]`, `4` `[IR_BAD_TRY]`, `3` `[SYN_EXPECTED]`, `3` `[IR_BOOL_TO_INT]`, `2` `[SYN_IDENT]`, `2` `[SN_MEM_02]`, `1` `[SYN_EXPR]`, `1` `[IR_MATCH_EXHAUSTIVE]`, `1` `[GEN_UNRESOLVED_TYPE]`.

## 19. Run 15: Compact Positive `stdlib-index` (`1,205` BPE, `14B` GBNF v7)

Run 15 compacted `STDLIB_INDEX_PREFIX` in `crates/srx-sn/src/guide.rs` by removing duplicate effect/builtin lists, dropping `cas:`, removing the remaining `NEVER` clauses, and merging rule keys into dense prose (`syntax`, `contracts`, `imports`). `LLAMA_GBNF` v7, `is_effect_symbol`, `pkg.rs`, and `crates/sn-xtask/src/g2.rs` stayed unchanged. All `90` trials ran on `llama-server 1.2.0` (`build 13368`) with `over_budget_turns = 0`.

* **Exact `14B` BPE budget (via `llama-server /tokenize`):** `stdlib-index = 1,205 / 2,000` (`60.3%`, `-403` tokens vs Run 14 `1,608`). `avg_prompt_tokens_turn1 = 1,585.7`. `max_prompt_tokens = 2,260` (`-594` vs Run 14 `2,854`).

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v7) | `90` | `83.33%` / `83.33%` | `30.77%` / `46.15%` | `33.33%` `[20.00%, 48.89%]` | `45.56%` `[31.11%, 60.00%]` | `53.33%` / `53.33%` | `2,260` | `1,912.5 s` |

* **Measured gains:** Verifier `pass@repair` rose to `83.33%` (`+1.11 pp` vs Run 14 `82.22%`, `+2.22 pp` vs Run 13 `81.11%`). `pqc_opacity` jumped to **`53.33%` / `53.33%`** (`+13.33 pp` `pass@1` and `+6.66 pp` `pass@repair` vs Run 14). `[IR_UNKNOWN_IDENT]` fell `70` to `55` (`-21.4%`; `Unit` `11` to `4`, `unimplemented` `6` to `0`). `[IR_UNKNOWN_FN]` fell `8` to `3` (`-62.5%`). `[IR_CALL_ARITY]` fell `6` to `1` (`-83.3%`). `[SYN_IDENT]` fell `2` to `1`, and `[IR_BOOL_TO_INT]` hit `0`.
* **Net comparison and root cause:** Combined `pass@repair` dropped to `45.56%` (`-4.44 pp` vs Run 14 `50.00%`, `-6.66 pp` vs Run 13 `52.22%`, `-5.55 pp` vs `14B` `constrained_rust` `51.11%`). Merging separate named YAML keys (`borrows_rule`, `state_rule`, `contracts_rule`, `imports_rule`) into dense prose reduced per-rule adherence: `[MOD_NOT_FOUND]` rose `5` to `13`, `[SN_MEM_02]` rose `2` to `5`, `[SYN_EXPECTED]` rose `3` to `7`, and `staticmut` (`8`), `requires` (`3`), `ensures` (`2`), and `result` (`2`) appeared in `{ body }`.
* **Run 15 exact diagnostic counts:** `55` `[IR_UNKNOWN_IDENT]` (top: `8` `staticmut`, `7` `reactor`, `6` `CryptoError::UnsupportedSuite`, `4` `Unit`, `4` `SpscRing16`, `3` `requires`, `3` `i`, `3` `PqcEnvelopeHeader::MIN_SIZE`), `13` `[MOD_NOT_FOUND]`, `7` `[SYN_EXPECTED]`, `5` `[SN_MEM_02]`, `5` `[MOD_UNRESOLVED]`, `5` `[IR_UNKNOWN_TYPE]`, `4` `[IR_BAD_TRY]`, `4` `[GEN_UNRESOLVED_TYPE]`, `3` `[IR_UNKNOWN_FN]`, `2` `[SN_MEM_01]`, `1` each of `[SYN_IDENT]`, `[SYN_EXPR]`, `[SN_IR_03]`, `[SN_CONTRACT_FALLBACK_TYPE]`, `[IR_CALL_ARITY]`, `[GEN_CONST_ARG]`.

## 20. Run 16: Compact Named Positive YAML Rules (`1,314` BPE, `14B` GBNF v7)

Run 16 split the Run 15 prose back into `15` short, individual named positive-only YAML rule keys in `crates/srx-sn/src/guide.rs`, added a `staticmut`/`static` hint in `suggest_unknown_ident_hint`, and added `--backend llama-server` `/tokenize` support for `--count-bpe-only` in `crates/sn-xtask/src/g2.rs`. All `90` trials ran on `llama-server 1.2.0` (`build 13368`) with `over_budget_turns = 0`.

* **Exact `14B` BPE budgets (`12/12` pass via `sn-xtask g2 --backend llama-server --count-bpe-only`):** `stdlib-index = 1,314 / 2,000` (`65.7%`, `-294` tokens vs Run 14 `1,608`), `crypto-index-slice = 174 / 260`, `guide:base = 157`, `guide:slice = 285`, `guide:lease = 331`, `guide:math = 282`, `guide:crypto = 307`, `guide:sys = 126`, `guide:entropy = 269`, `guide:reactor = 384`, `guide:spsc = 261`, `blood-guide-card = 208` (all `/ 400`). `avg_prompt_tokens_turn1 = 1,693.7`. `max_prompt_tokens = 2,457`.

| Model / Arm (Compiler, Backend) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `shulni_with_guide_pull` (`srx-sn`, GBNF v7) | `90` | `84.44%` / `84.44%` | `32.05%` / `44.87%` | `34.44%` `[17.78%, 51.11%]` | `45.56%` `[28.89%, 62.22%]` | `60.00%` / `60.00%` | `2,457` | `2,106.4 s` |

* **Measured gains over Run 15:** Restoring named YAML keys cut `[MOD_NOT_FOUND]` `13` to **`4`** (`-69.2%`, lowest across Runs 10–16), `[IR_UNKNOWN_TYPE]` `5` to **`2`** (`-60.0%`, lowest across Runs 10–16), `staticmut` `8` to `0`, `[GEN_UNRESOLVED_TYPE]` `4` to `0`, `[IR_BAD_TRY]` `4` to `0`, `[SN_MEM_01]` `2` to `0`, `[SN_IR_03]` `1` to `0`, and `[SN_MEM_02]` `5` to `3`. `verifier_pass_1` hit **`84.44%`** (highest recorded on `14B`), `pqc_opacity` rose to **`60.00%` / `60.00%`** (`+20.00 pp` `pass@1` vs Run 14), and combined `pass@1` rose `33.33%` to `34.44%`.
* **Dominant remaining bottleneck:** Combined `pass@repair` stayed at `45.56%` (`-4.44 pp` vs Run 14 `50.00%`, `-5.55 pp` vs `14B` `constrained_rust` `51.11%`). One cluster dominated `[IR_UNKNOWN_IDENT]`: `reactor` (`17`) plus `block_pools` (`5`) accounted for `22` of `57` errors (`38.6%`).
* **Run 16 exact diagnostic counts:** `57` `[IR_UNKNOWN_IDENT]` (top: `17` `reactor`, `6` `unimplemented`, `6` `Unit`, `5` `block_pools`, `3` `ring`, `3` `requires`, `2` `operation_count`, `2` `_`), `9` `[IR_UNKNOWN_FN]`, `6` `[SYN_EXPECTED]`, `6` `[MOD_UNRESOLVED]`, `5` `[IR_CALL_ARITY]`, `4` `[MOD_NOT_FOUND]`, `3` `[SYN_EXPR]`, `3` `[SN_MEM_02]`, `3` `[SN_CONTRACT_FALLBACK_TYPE]`, `3` `[IR_BAD_METHOD]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[SYN_IDENT]`, `1` `[GEN_UNKNOWN_INTERFACE]`.

## 21. Run 17: GBNF Token-Fusion Guards and Surface Diagnostics (`14B`, `7B`, and `edit-xyz`)

Run 17 measured commits `c762258`, `663894b`, `be9b5ec`, `1e791e0`, and `50ae9d9` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Those commits added surface-formatted `IrTy` diagnostics, expected call signatures, available field/export/variant lists, and closure/type-param/contract/control hints.
* They also added `let-name`, `assign-ident`, `use-item`, and `val-path` guards in `LLAMA_GBNF` to stop BPE token fusion and builtin imports.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `33.33%` / `57.69%` | `35.56%` `[20.00%, 51.11%]` | **`53.33%`** `[37.78%, 66.67%]` | **`60.00%` / `60.00%`** | `2,672` | `1,469.7 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `76.67%` | `66.67%` `[36.67%, 93.33%]` | **`76.67%`** `[53.33%, 96.67%]` | **`100.00%` / `100.00%`** | `2,675` | `368.2 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / `46.67%` | `30.00%` `[6.67%, 56.67%]` | `46.67%` `[23.33%, 70.00%]` | `33.33%` / `66.67%` | `2,167` | `428.5 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `29.49%` / `42.31%` | `32.22%` `[16.67%, 47.78%]` | `43.33%` `[25.56%, 61.11%]` | `20.00%` / `20.00%` | `2,579` | `706.1 s` |

* **Measured gains over Run 16 (`14B` `default`):** Combined `pass@repair` rose `45.56%` to **`53.33%`** (`+7.77 pp`, `+2.22 pp` above `14B` `constrained_rust` `51.11%`).
* `compiler_pass_repair` rose `44.87%` to **`57.69%`** (`+12.82 pp`, `+24.36 pp` single-turn repair lift). `pass@1` rose `34.44%` to `35.56%`.
* `[IR_UNKNOWN_IDENT]` fell `57` to **`21`** (`-63.2%`). `reactor` (`17`), `block_pools` (`5`), `ring` (`3`), `Unit` value (`6`), and `Unit` import (`4`) all dropped to **`0`**.
* `[SYN_EXPECTED]` fell `6` to `3`, `[MOD_UNRESOLVED]` fell `6` to `4`, `[IR_UNKNOWN_FN]` fell `9` to `8`, and `[IR_BAD_METHOD]` fell `3` to `2`.
* `[SYN_EXPR]` (`3`), `[SN_CONTRACT_FALLBACK_TYPE]` (`3`), `[GEN_UNKNOWN_INTERFACE]` (`1`), and `[SYN_IDENT]` (`1`) all dropped to `0`.
* **Run 17 exact diagnostic counts (`14B` `default`):** `21` `[IR_UNKNOWN_IDENT]` (top: `6` `unimplemented`, `3` `requires`, `2` `j`, `2` `e`), `8` `[IR_UNKNOWN_FN]`, `7` `[MOD_NOT_FOUND]`, `5` `[SN_MEM_02]`, `5` `[IR_CALL_ARITY]`, `4` `[MOD_UNRESOLVED]`, `3` `[SYN_EXPECTED]`, `3` `[IR_UNKNOWN_TYPE]`, `2` `[IR_BAD_TRY]`, `2` `[IR_BAD_METHOD]`, `1` `[GEN_CONST_ARG]`.
* **Observed GBNF edge case:** Blocking exact `Handle` inside `use-item` caused `1` degenerate `HandleU64Array16...` identifier loop on `14B` `default` and `1` on `14B` `edit-xyz`.

## 22. Run 18: GBNF `mod-path` Fix, `stmt-sep` Item Separation, and Sharpened Hints

Run 18 measured commits `5450be0` and `cc3639c` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `5450be0` used `use-item` across all `mod-path` segments, bounded identifier lengths, and sharpened `SN_MEM_02`, `SN_INV_01`, `IR_BAD_TRY`, and `IR_UNKNOWN_FN` hints.
* In an intermediate probe of `5450be0`, `14B` `default` dropped to `48.89%` (`7` trials hit `1024` tokens). Five `Expected LBrace, found At` errors appeared from token glue (`Handl` + `extern`).
* Commit `cc3639c` added `stmt-sep` to `use-def`, `const-def`, and `extern-fn-def`. It also restored `extern-attrs` and limited `val-ident` to `Unit` and `letmut`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | **`35.90%`** / `56.41%` | **`37.78%`** `[23.33%, 53.33%]` | `52.22%` `[36.67%, 65.56%]` | **`60.00%` / `60.00%`** | `2,467` | `1,196.5 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `76.67%` | `66.67%` `[36.67%, 93.33%]` | **`76.67%`** `[53.33%, 96.67%]` | **`100.00%` / `100.00%`** | `2,469` | `250.1 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `96.67%` | `30.00%` / `40.00%` | `30.00%` `[6.67%, 56.67%]` | `36.67%` `[13.33%, 63.33%]` | `33.33%` / `33.33%` | `2,105` | `226.8 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `29.49%` / `46.15%` | `32.22%` `[16.67%, 47.78%]` | **`46.67%`** `[28.89%, 64.44%]` | `20.00%` / `20.00%` | `2,518` | `403.9 s` |

* **Measured gains over Run 17:** `14B` `default` `pass@1` rose `35.56%` to **`37.78%`** (`+2.22 pp`, highest recorded). `compiler_pass_1` rose `33.33%` to **`35.90%`**.
* `7B` `default` `pass@repair` rose `43.33%` to **`46.67%`** (`+3.34 pp`). `T-30` moved from `0/3` to `3/3`.
* `14B` `default` wall time fell `1,469.7 s` to `1,196.5 s` (`-18.6%`). `14B` `edit-xyz` fell `368.2 s` to `250.1 s` (`-32.1%`). `7B` `default` fell `706.1 s` to `403.9 s` (`-42.8%`).
* Both `HandleU64` runaway loops and `Expected LBrace, found At` errors dropped to **`0`** on `14B` `default` and `14B` `edit-xyz`.
* `eval_tok = 1024` trials on `14B` `default` fell `4` to `3`. `[MOD_UNRESOLVED]` fell `4` to `1`, `[MOD_NOT_FOUND]` fell `7` to `5`, and `[GEN_CONST_ARG]` hit `0`.
* **Run 18 exact diagnostic counts (`14B` `default`):** `22` `[IR_UNKNOWN_IDENT]` (top: `6` `unimplemented`, `3` `requires`, `2` `j`, `2` `e`), `10` `[IR_UNKNOWN_FN]` (top: `2` `slice_get`, `2` `returnErr`), `7` `[SN_MEM_02]`, `7` `[IR_CALL_ARITY]`, `5` `[MOD_NOT_FOUND]`, `4` `[IR_BAD_TRY]`, `3` `[SYN_EXPECTED]`, `3` `[IR_UNKNOWN_TYPE]`, `3` `[IR_BAD_METHOD]`, `1` `[MOD_UNRESOLVED]`.

## 23. Run 19: Pure-Diagnostic Lift (`STDLIB_FN_SIGS` and Context-Aware `SN_MEM_02`)

Run 19 measured commit `370584e` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `370584e` left `LLAMA_GBNF`, `STDLIB_INDEX_PREFIX`, and all guide cards unchanged. Turn 1 outputs stayed identical to Run 18.
* It added `STDLIB_FN_SIGS` signature hints, context-aware `SN_MEM_02` hints, effect-identifier hints, `LeaseState::Stale` hints, `PqcEnvelopeHeader::*` hints, and `IR_UNKNOWN_TYPE` / `SN_NO_TRAP_VIOLATION` hints.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `35.90%` / **`61.54%`** | **`37.78%`** `[23.33%, 53.33%]` | **`56.67%`** `[40.00%, 71.11%]` | **`60.00%` / `60.00%`** | `2,452` | `1,302.7 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `76.67%` | `66.67%` `[36.67%, 93.33%]` | **`76.67%`** `[53.33%, 96.67%]` | **`100.00%` / `100.00%`** | `2,467` | `304.5 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / **`46.67%`** | `30.00%` `[6.67%, 56.67%]` | **`46.67%`** `[26.67%, 70.00%]` | `33.33%` / `66.67%` | `2,104` | `240.0 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `29.49%` / `43.59%` | `32.22%` `[16.67%, 47.78%]` | `44.44%` `[27.78%, 61.11%]` | `20.00%` / **`26.67%`** | `2,518` | `379.8 s` |

* **Measured gains over Run 18 (`14B` `default`):** Combined `pass@repair` rose `52.22%` to **`56.67%`** (`+4.45 pp`, `51 / 90` trials). This score beats `14B` `constrained_rust` (`51.11%`) by **`+5.56 pp`** and ties `raw_rust` (`56.67%`).
* `compiler_pass_repair` rose `56.41%` to **`61.54%`** (`+5.13 pp`, **`+25.64 pp`** single-turn repair lift). `pass@1` held at `37.78%`.
* `[SN_MEM_02]` fell `7` to **`2`** (`-71.4%`). Tasks `T-06`, `T-09`, and `T-29` each reached `3/3`.
* `[IR_UNKNOWN_FN]` fell `10` to `8`, `[IR_CALL_ARITY]` fell `7` to `6`, `[MOD_NOT_FOUND]` fell `5` to `4`, and `[IR_UNKNOWN_TYPE]` fell `3` to `2`.
* **`14B` `edit-xyz`:** `shulni_minimal` rose `36.67%` to **`46.67%`** (`+10.00 pp`, `pqc_opacity` `33.33%` to `66.67%`). `shulni_with_guide_pull` held **`76.67%`** (`100%` verifier and `100%` `pqc_opacity`).
* **`7B` `default`:** `pqc_opacity` `pass@repair` rose `20.00%` to **`26.67%`** (`+6.67 pp`). Wall time fell to `379.8 s`.
* **Run 19 exact diagnostic counts (`14B` `default`):** `23` `[IR_UNKNOWN_IDENT]` (top: `6` `unimplemented`, `3` `requires`, `2` `j`, `2` `e`, `2` `continue`), `8` `[IR_UNKNOWN_FN]`, `6` `[IR_CALL_ARITY]`, `5` `[IR_BAD_TRY]`, `4` `[MOD_NOT_FOUND]`, `3` `[SYN_EXPECTED]`, `3` `[IR_BAD_METHOD]`, `2` `[SN_MEM_02]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[MOD_UNRESOLVED]`, `1` `[GEN_CONST_ARG]`.

## 24. Run 20: Wave 14 Diagnostic and Static-Checker Refinements

Run 20 measured commit `555f373` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `555f373` left `LLAMA_GBNF`, `STDLIB_INDEX_PREFIX`, and all guide cards unchanged. Turn 1 scores stayed identical to Run 19.
* It added inline qualified stdlib call and identifier hints, top-level `use` hints, and free-constructor hints for six stdlib structs.
* It refined pure-body `SN_MEM_02` hints to show exact `'! {eff}'` to `'! {}'` edits when only yielding effects exist.
* It suppressed spurious `SN_NO_TRAP_VIOLATION` errors on undeclared callees and added hints for `SN_INV_01` returns, `SN_IR_02` recursion, and unknown identifiers.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `35.90%` / **`61.54%`** | **`37.78%`** `[23.33%, 53.33%]` | **`56.67%`** `[40.00%, 71.11%]` | **`60.00%` / `60.00%`** | `2,452` | `1,266.5 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `76.67%` | `66.67%` `[36.67%, 93.33%]` | **`76.67%`** `[53.33%, 96.67%]` | **`100.00%` / `100.00%`** | `2,469` | `245.3 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / `36.67%` | `30.00%` `[6.67%, 56.67%]` | `36.67%` `[16.67%, 60.00%]` | `33.33%` / `33.33%` | `2,105` | `193.8 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `29.49%` / `42.31%` | `32.22%` `[16.67%, 47.78%]` | `43.33%` `[26.67%, 61.11%]` | `20.00%` / `20.00%` | `2,518` | `339.3 s` |

* **Measured parity and noise reductions (`14B` `default`):** Combined `pass@repair` held **`56.67%`** (`51 / 90` trials). This score beats `14B` `constrained_rust` (`51.11%`) by **`+5.56 pp`** and ties `raw_rust` (`56.67%`).
* Total diagnostics on `14B` `default` fell `58` to **`54`** (`-6.9%`). `[IR_CALL_ARITY]` fell `6` to **`3`** (`-50.0%`). `[GEN_CONST_ARG]` hit `0`. `[IR_BAD_TRY]` fell `5` to `4`. `[IR_UNKNOWN_IDENT]` fell `23` to `22`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held **`76.67%`** (`100%` verifier and `100%` `pqc_opacity`). `shulni_minimal` returned to `36.67%` (`-10.00 pp` vs Run 19, equal to Run 18).
* **`7B` `default`:** `[SN_NO_TRAP_VIOLATION]` fell `5` to **`2`** (`-60.0%`) with zero bogus errors on undeclared callees in `T-24` and `T-25`. `[SN_INV_01]` fell `1` to `0` on `T-24_44`. `pass@repair` shifted `44.44%` to `43.33%` (`-1` trial on `T-23_43`).
* Wall times dropped across all suites: `14B` `default` fell `1,302.7 s` to `1,266.5 s`, `14B` `edit-xyz` total fell `544.5 s` to `439.1 s`, and `7B` `default` fell `379.8 s` to `339.3 s`.
* **Run 20 exact diagnostic counts (`14B` `default`):** `22` `[IR_UNKNOWN_IDENT]` (top: `6` `unimplemented`, `3` `requires`, `2` `span`, `2` `e`), `9` `[IR_UNKNOWN_FN]`, `5` `[MOD_NOT_FOUND]`, `4` `[IR_BAD_TRY]`, `3` `[SYN_EXPECTED]`, `3` `[IR_CALL_ARITY]`, `3` `[IR_BAD_METHOD]`, `2` `[SN_MEM_02]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[MOD_UNRESOLVED]`.

## 25. Run 21: Wave 15 Pull-Only Guide Cards (`base`, `slice`, `crypto`)

Run 21 measured commit `ca46252` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `ca46252` left `LLAMA_GBNF`, `STDLIB_INDEX_PREFIX`, `CRYPTO_INDEX_LINES`, `guide:reactor`, and `guide:spsc` unchanged.
* It enriched `guide:base` (contracts, direct indexing, pure lease helper), `guide:slice` (`FrameArena256`, `trap_add_u64`, `SRX_ABI_VERSION`), and `guide:crypto` (`PqcSign` and `Entropy` extern seams).
* It also added a `Bool::True` / `Bool::False` diagnostic hint in `suggest_unknown_ident_hint`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 251 / 400`, `guide:slice = 336 / 400`, `guide:crypto = 369 / 400`, `guide:reactor = 384 / 400`, `guide:spsc = 261 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | **`86.67%` / `86.67%`** | **`44.87%` / `65.38%`** | **`45.56%`** `[30.00%, 61.11%]` | **`61.11%`** `[45.56%, 75.56%]` | **`60.00%` / `60.00%`** | `2,480` | `1,353.6 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `96.67%` / `96.67%` | **`70.00%`** / `73.33%` | `66.67%` `[36.67%, 93.33%]` | `70.00%` `[43.33%, 93.33%]` | **`100.00%` / `100.00%`** | `2,469` | `369.9 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `96.67%` | `30.00%` / `36.67%` | `30.00%` `[6.67%, 56.67%]` | `36.67%` `[16.67%, 60.00%]` | `33.33%` / `33.33%` | `2,105` | `315.6 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `82.22%` / `82.22%` | **`37.18%` / `55.13%`** | **`38.89%`** `[23.33%, 54.44%]` | **`53.33%`** `[36.67%, 70.00%]` | **`53.33%` / `53.33%`** | `2,447` | `415.7 s` |

* **Record `14B` `default` results:** Combined `pass@repair` reached **`61.11%`** (`55 / 90`, **`+4.44 pp`** vs Run 20 `56.67%`). This score beats `14B` `raw_rust` (`56.67%`) by **`+4.44 pp`** and `14B` `constrained_rust` (`51.11%`) by **`+10.00 pp`**.
* `14B` `default` `pass@1` jumped `37.78%` to **`45.56%`** (`+7.78 pp`). `compiler_pass_1` jumped `35.90%` to **`44.87%`** (`+8.97 pp`). `verifier_pass_repair` hit **`86.67%`** (`+3.34 pp`).
* Task wins on `14B` `default`: `T-05` `0/3` to `2/3` (`pass@1`), `T-17` `1/3` to `3/3` (`pass@1`), `T-18` `2/3` to `3/3`, `T-20` `2/3` to `3/3`, `T-12` `0/3` to `1/3`. `[MOD_NOT_FOUND]` fell `5` to `1` (`-80.0%`), `[SN_MEM_02]` fell `2` to `1`, and `unimplemented` fell `6` to `0`.
* **Record `7B` `default` results:** Combined `pass@repair` jumped `43.33%` to **`53.33%`** (`48 / 90`, **`+10.00 pp`**), beating `14B` `constrained_rust` (`51.11%`) by **`+2.22 pp`**. `pass@1` rose `32.22%` to **`38.89%`** (`+6.67 pp`). `pqc_opacity` jumped `20.00%` to **`53.33%`** (`+33.33 pp`). `max_prompt_tokens` fell `2,518` to `2,447`.
* Task wins on `7B` `default`: `T-05` `0/3` to `3/3`, `T-12` `2/3` to `3/3` (`pass@1`), `T-23` `0/3` to `3/3` (`pass@1`), `T-24` `0/3` to `2/3` (`pass@1`).
* **Two follow-up regressions to fix in Wave 16:** On `14B` `edit-xyz`, `E-01` to `E-09` held identical (`compiler_pass_1` rose `66.67%` to `70.00%`, `pqc_opacity` held `100.00%`), while `E-10` dropped `2/3` to `0/3` (`E-10_42` passed compiler at Turn 1 with `vr = false`; `E-10_43` truncated at `1024`; `E-10_44` hit `SYN_IDENT`). On `7B` `default`, `T-24_43` and `T-25` (`3/3`) called `sig_verify` and `rand_u64` from `guide:crypto` without declaring the `extern fn`.
* **Run 21 exact diagnostic counts (`14B` `default`):** `25` `[IR_UNKNOWN_IDENT]` (top: `7` `requires`, `4` `ensures`, `2` `span`, `2` `result`, `2` `e`, `2` `PqcEnvelopeHeader::MIN_SIZE`), `22` `[IR_UNKNOWN_FN]`, `20` `[SN_INV_01]` (mostly `sig_verify` taking non-secret params on `T-24`), `7` `[IR_CALL_ARITY]`, `4` `[IR_BAD_METHOD]`, `3` `[MOD_UNRESOLVED]`, `3` `[IR_BAD_TRY]`, `2` `[SYN_EXPECTED]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[SN_NO_TRAP_VIOLATION]`, `1` `[SN_MEM_02]`, `1` `[SN_MEM_01]`, `1` `[MOD_NOT_FOUND]`.

## 26. Run 22: Wave 16 Crypto, Base, and Slice Cards with Diagnostic Hints

Run 22 measured commit `494d24f` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `494d24f` left `LLAMA_GBNF`, `STDLIB_INDEX_PREFIX` (`1,314 / 2,000`), `CRYPTO_INDEX_LINES` (`174 / 260`), `guide:reactor` (`384 / 400`), and `guide:spsc` (`261 / 400`) unchanged.
* It updated `guide:base` (single-line contract syntax), `guide:slice` (`-11` tokens), and `guide:crypto` (`@allow_secret extern fn sig_verify`, `@trusted_extern @no_trap extern fn rand_u64`, `Secret::new`).
* It added `SN_INV_01` non-secret parameter hints, `SN_MEM_01` `&mut T` hints, `Secret::new`/`sig_verify`/`rand_u64` hints, and `suggest_stdlib_item_typo_hint` in `pkg.rs`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 250 / 400`, `guide:slice = 325 / 400`, `guide:crypto = 387 / 400`, `guide:reactor = 384 / 400`, `guide:spsc = 261 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `84.44%` / `85.56%` | `35.90%` / `58.97%` | `36.67%` `[22.22%, 52.22%]` | `56.67%` `[42.22%, 71.11%]` | `53.33%` / `53.33%` | `2,332` | `1,224.8 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `70.00%` | `66.67%` `[36.67%, 93.33%]` | `70.00%` `[43.33%, 93.33%]` | **`100.00%` / `100.00%`** | `2,465` | `339.6 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `96.67%` | `30.00%` / **`40.00%`** | `30.00%` `[6.67%, 56.67%]` | **`40.00%`** `[20.00%, 63.33%]` | `33.33%` / `33.33%` | `2,104` | `260.9 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `84.44%` / `84.44%` | **`39.74%` / `55.13%`** | **`42.22%`** `[26.67%, 58.89%]` | **`55.56%`** `[38.89%, 71.11%]` | **`80.00%` / `80.00%`** | `2,361` | `417.8 s` |

* **Record `7B` `default` results:** Combined `pass@repair` reached **`55.56%`** (`50 / 90`, `+2.23 pp` vs Run 21 `53.33%`). This score beats `14B` `constrained_rust` (`51.11%`) by **`+4.45 pp`**.
* `7B` `pass@1` rose `38.89%` to **`42.22%`** (`+3.33 pp`). `pqc_opacity` jumped `53.33%` to **`80.00%`** (`12 / 15`; `T-22` to `T-25` passed `3/3` at Turn 1). `max_prompt_tokens` fell `2,447` to `2,361`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held `70.00%` (`100.00%` verifier, `100.00%` `pqc_opacity`, `E-10` remained `0/3`). `shulni_minimal` rose `36.67%` to **`40.00%`** (`+3.33 pp`).
* **`14B` `default` wins:** `[IR_UNKNOWN_FN]` dropped `22` to **`0`** (`-100.0%`). `T-12` rose `1/3` to `3/3`. `T-14` rose `0/3` to `1/3`. `max_prompt_tokens` fell `2,480` to `2,332`. Wall time fell `1,353.6 s` to `1,224.8 s`.
* **`14B` `default` regression root causes:** Combined `pass@repair` slipped `61.11%` to `56.67%` (`51 / 90`, tying `raw_rust` `56.67%` and beating `constrained_rust` by `+5.56 pp`). Three isolated causes drove the dip:
  1. Dropping `arena_read_byte` from `guide:base` pushed `[IR_CALL_ARITY]` from `7` to `20` (`14` on 2-argument `arena_read_byte` calls).
  2. Tightening `guide:slice` pushed `[IR_UNKNOWN_TYPE]` from `2` to `9` (`T-18` fell `3/3` to `0/3` on missing `use sn_base::slice::SliceError`; `4` `FrameArena256`; `2` `SlabPool16`).
  3. On `T-23` (`0/3`) and `T-24` (`0/3`), `14B` omitted `@allow_secret` on `extern fn` declarations and returned `Secret<T>` from non-secret functions (`13` `[SN_INV_01]`).
* **Run 22 exact diagnostic counts (`14B` `default`):** `20` `[IR_CALL_ARITY]` (`14` `arena_read_byte`), `19` `[IR_UNKNOWN_IDENT]` (`4` `result`, `4` `requires`, `4` `ensures`, `2` `span`, `2` `e`, `1` `let`, `1` `continue`, `1` `SPSC_RING_16_CAP`), `13` `[SN_INV_01]`, `9` `[IR_UNKNOWN_TYPE]` (`4` `FrameArena256`, `3` `SliceError`, `2` `SlabPool16`), `4` `[SN_MEM_02]`, `4` `[IR_BAD_TRY]`, `3` `[IR_BAD_METHOD]`, `2` `[SYN_EXPECTED]`, `2` `[SN_NO_TRAP_EXTERN_TRUST]`, `2` `[IR_BOOL_TO_INT]`, `1` `[SN_MEM_01]`, `1` `[MOD_UNRESOLVED]`, `1` `[CONTRACT_NOT_BOOL]`, `0` `[IR_UNKNOWN_FN]`.
* **Run 22 exact diagnostic counts (`7B` `default`):** `16` `[SN_MEM_01]`, `16` `[IR_UNKNOWN_FN]`, `10` `[CONTRACT_NOT_BOOL]`, `9` `[SN_MEM_02]`, `9` `[IR_BAD_TRY]`, `7` `[IR_UNKNOWN_IDENT]`, `6` `[SN_CONTRACT_FALLBACK_TYPE]`, `5` `[MOD_NOT_FOUND]`, `3` `[SYN_IDENT]`, `3` `[MOD_UNRESOLVED]`, `3` `[CONTRACT_UNBOUND_IDENT]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[SYN_EXPR]`, `1` `[SYN_EXPECTED]`, `1` `[GEN_UNRESOLVED_TYPE]`.

## 27. Follow-Up Actions

* Restore the 3-argument `arena_read_byte(&arena, s, i)` example in `guide:base` to remove `14` `[IR_CALL_ARITY]` errors.
* Add an explicit `use sn_base::slice::{FrameArena256, ArenaSlice, SliceError, ...};` import line in `guide:slice` to recover `T-18` (`0/3` to `3/3`) and cut `7` `[IR_UNKNOWN_TYPE]` errors.
* Keep `guide:crypto` `@allow_secret extern fn` and non-secret `Bool`/`U64` wrapper return examples explicit for `14B` `T-23` and `T-24`.
* Recover `14B` `edit-xyz` `E-10` by showing `ArenaSlice` free functions and builtin `ct_eq(a, b)` without a `use` import.
* Run the physical Raspberry Pi Zero 2 W (`512 MiB` RAM) `G14` probe under `t-v01-hw-probes`.

## 27. Run 22: Wave 16 Guide and Verifier Follow-Ups

Run 22 measured the uncommitted Wave 16 follow-ups on base commit `067289c`. The run used `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.

* The follow-ups set `guide:crypto` `sig_verify` to `Secret<Bytes>` parameters.
* They removed math and ABI noise from `guide:slice`.
* They accepted `StaleGeneration` in `cas_stale_reject`.
* They added `sig_verify`, `rand_u64`, and `trap_*_u32` hints.
* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 250 / 400`, `guide:slice = 308 / 400`, `guide:crypto = 393 / 400`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `84.44%` / `85.56%` | `42.31%` / **`67.95%`** | `40.00%` `[26.67%, 54.44%]` | **`62.22%`** `[46.67%, 76.67%]` | **`60.00%` / `60.00%`** | `2,407` | `1,542.1 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `70.00%` | `66.67%` `[36.67%, 93.33%]` | **`70.00%`** `[43.33%, 93.33%]` | **`100.00%` / `100.00%`** | `2,463` | `369.1 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / `40.00%` | `30.00%` `[6.67%, 56.67%]` | **`40.00%`** `[20.00%, 63.33%]` | `33.33%` / `33.33%` | `2,096` | `312.2 s` |
| `7B` `default` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `default`:** Combined `pass@repair` rose `61.11%` to **`62.22%`** (`56 / 90`, **`+1.11 pp`** vs Run 21). This score beats `14B` `constrained_rust` (`51.11%`) by **`+11.11 pp`** and `raw_rust` (`56.67%`) by **`+5.55 pp`**.
* Combined `pass@1` fell `45.56%` to `40.00%` (`-5.56 pp`). `compiler_pass_repair` rose `65.38%` to **`67.95%`**. `pqc_opacity` held `60.00%`.
* `T-25` reached `3/3`. `T-24` stayed `0/3` because the model declared `pqc_verify` without `@allow_secret`.
* Zero `trap_add_u32` or `trap_sub_u32` diagnostics appeared. Body-placed `requires` and `ensures` stayed at `4` plus `4` identifier errors.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held **`70.00%`**. `E-10` rose `0/3` to `1/3` (`E-10_43` passed repair). `shulni_minimal` rose `36.67%` to **`40.00%`**.
* **Run 22 exact diagnostic counts (`14B` `default`):** `18` `[IR_CALL_ARITY]`, `17` `[IR_UNKNOWN_IDENT]`, `13` `[SN_INV_01]`, `6` `[IR_UNKNOWN_TYPE]`, `4` `[SN_MEM_02]`, `2` `[SYN_EXPECTED]`, `2` `[IR_BAD_TRY]`, `2` `[IR_BAD_METHOD]`, `2` `[CONTRACT_NOT_BOOL]`, `1` `[SYN_ITEM]`, `1` `[SYN_EXPR]`, `1` `[SYN_ATTR]`.

## 28. Remaining Follow-Up Actions

* Repair `14B` `T-24` so models mark `pqc_verify` or `sig_verify` with `@allow_secret` and return a non-secret `Bool`.
* Restore `14B` `edit-xyz` `E-10` from `1/3` toward `3/3`. Seed `42` still hits `[IR_BAD_TRY]`. Seed `44` still truncates.
* Close the remaining `14B` `default` cluster (`[IR_CALL_ARITY]` `18`, body-placed `requires`/`ensures`).
* Remeasure `7B` after `qwen2.5-coder:7b` is present in local Ollama tags.
* Run the physical Raspberry Pi Zero 2 W (`512 MiB` RAM) `G14` probe under `t-v01-hw-probes`.
* Guide cards now show `arena_read_byte(&arena, s, i)`, explicit slice imports, `@allow_secret` `sig_verify`, and builtin `ct_eq(a, b)`.

## 29. Run 23: Agent-Loop Guide Card Follow-Ups

Run 23 measured the guide-card follow-ups on base commit `6725f41` plus the remaining-feature edits. The run used `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.

* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 351 / 400`, `guide:slice = 365 / 400`, `guide:crypto = 393 / 400`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `82.22%` / `82.22%` | `51.28%` / **`71.79%`** | `46.67%` `[32.22%, 62.22%]` | **`64.44%`** `[50.00%, 78.89%]` | **`60.00%` / `60.00%`** | `2,407` | `1,208.8 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `66.67%` / `66.67%` | `66.67%` `[36.67%, 93.33%]` | **`66.67%`** `[36.67%, 93.33%]` | **`100.00%` / `100.00%`** | `2,459` | `381.6 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / `40.00%` | `30.00%` `[6.67%, 56.67%]` | **`40.00%`** `[20.00%, 63.33%]` | `33.33%` / `33.33%` | `2,096` | `277.5 s` |
| `7B` `default` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `default`:** Combined `pass@repair` rose `62.22%` to **`64.44%`** (`58 / 90`, **`+2.22 pp`** vs Run 22). Combined `pass@1` rose `40.00%` to `46.67%`. `compiler_pass_repair` rose `67.95%` to **`71.79%`**. `pqc_opacity` held `60.00%`.
* `T-18` reached `3/3`. `T-24` stayed `0/3` because the model declared `pqc_verify` without `@allow_secret`.
* **Run 23 exact diagnostic counts (`14B` `default`):** `19` `[IR_UNKNOWN_IDENT]`, `15` `[SN_INV_01]`, `4` `[IR_CALL_ARITY]`, `2` `[SYN_EXPECTED]`, `2` `[IR_BAD_METHOD]`, `1` `[SYN_EXPR]`, `1` `[IR_BAD_TRY]`, `1` `[MOD_UNRESOLVED]`, `1` `[MOD_NOT_FOUND]`, `1` `[IR_UNKNOWN_FN]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` fell `70.00%` to **`66.67%`**. `E-10` fell `1/3` to `0/3`. Seed `42` still invents `ArenaSlice::new`. Seeds `43` and `44` still truncate. `shulni_minimal` held **`40.00%`**.

## 30. Run 24: `T-24`, `E-10`, and Repair-Budget Follow-Ups

Run 24 measured the `T-24` and `E-10` follow-ups on base commit `0cc2b7a`.
The run used `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The harness raised the completion budget from `512` to `1024` tokens.
Repair prompts now keep `2400` code characters and `1800` diagnostic characters.

* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,314 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:crypto = 394 / 400`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `83.33%` | `47.44%` / **`74.36%`** | `46.67%` `[32.22%, 62.22%]` | **`68.89%`** `[54.44%, 82.22%]` | **`60.00%` / `80.00%`** | `2,739` | `1,478.5 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `100.00%` / `100.00%` | `73.33%` / `73.33%` | `73.33%` `[46.67%, 96.67%]` | **`73.33%`** `[46.67%, 96.67%]` | **`100.00%` / `100.00%`** | `2,946` | `402.7 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `30.00%` / `40.00%` | `30.00%` `[6.67%, 56.67%]` | **`40.00%`** `[20.00%, 63.33%]` | `33.33%` / `50.00%` | `2,506` | `359.7 s` |
| `7B` `default` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `default`:** Combined `pass@repair` rose `64.44%` to **`68.89%`** (`62 / 90`, **`+4.45 pp`** vs Run 23). Combined `pass@1` held `46.67%`. `compiler_pass_repair` rose `71.79%` to **`74.36%`**. `pqc_opacity` `pass@repair` rose `60.00%` to **`80.00%`**.
* `T-24` stayed `0/3` at `pass@1` and rose `0/3` to `3/3` at `pass@repair`.
* `T-23` stayed `0/3` because the model still omitted `@allow_secret` on `kem_encap`.
* **Run 24 exact diagnostic counts (`14B` `default`):** `21` `[IR_UNKNOWN_IDENT]`, `6` `[SN_INV_01]`, `4` `[IR_CALL_ARITY]`, `2` `[SYN_EXPR]`, `2` `[IR_UNKNOWN_FN]`, `2` `[IR_BAD_METHOD]`, `1` `[SYN_EXPECTED]`, `1` `[MOD_UNRESOLVED]`, `1` `[MOD_NOT_FOUND]`, `1` `[IR_BAD_TRY]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` rose `66.67%` to **`73.33%`**. `E-10` rose `0/3` to `2/3`. Seeds `43` and `44` passed at Turn 1. Seed `42` still calls `sha256_digest`. `shulni_minimal` held **`40.00%`**.

## 31. Run 25: `T-23`, `T-24`, and `E-10` Follow-Ups

Run 25 measured the `T-23`, `T-24`, and `E-10` follow-ups on base commit `60576e1`.
The run used `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The compiler now lists `.sn` entropy helpers, omits Rust-only digest names, and shows `kem_encap` plus `CryptoError` on `guide:crypto`.

* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,277 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:crypto = 391 / 400`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `53.85%` / **`74.36%`** | `48.89%` `[35.56%, 63.33%]` | **`66.67%`** `[53.33%, 80.00%]` | **`53.33%` / `86.67%`** | `2,701` | `1,654.6 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `96.67%` / `96.67%` | `66.67%` / `76.67%` | `66.67%` `[40.00%, 93.33%]` | **`76.67%`** `[50.00%, 100.00%]` | **`100.00%` / `100.00%`** | `2,433` | `388.2 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `96.67%` | `40.00%` / `56.67%` | `40.00%` `[10.00%, 70.00%]` | **`53.33%`** `[26.67%, 80.00%]` | `50.00%` / `66.67%` | `2,425` | `455.5 s` |
| `7B` `default` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `default`:** Combined `pass@repair` fell `68.89%` to **`66.67%`** (`60 / 90`, **`-2.22 pp`** vs Run 24). Combined `pass@1` rose `46.67%` to **`48.89%`**. `compiler_pass_1` rose `47.44%` to **`53.85%`**. `compiler_pass_repair` held **`74.36%`**. `pqc_opacity` `pass@repair` rose `80.00%` to **`86.67%`**.
* `T-23` stayed `0/3` at `pass@1` and rose `0/3` to `3/3` at `pass@repair`.
* `T-24` stayed `0/3` at `pass@1`. `pass@repair` fell `3/3` to `2/3`. Seed `43` still omits `@allow_secret` on `pqc_verify`.
* **Run 25 exact diagnostic counts (`14B` `default`):** `22` `[IR_UNKNOWN_IDENT]`, `14` `[IR_CALL_ARITY]`, `3` `[SN_INV_01]`, `2` `[IR_UNKNOWN_FN]`, `1` `[SYN_EXPR]`, `1` `[MOD_UNRESOLVED]`, `1` `[MOD_NOT_FOUND]`, `1` `[IR_BAD_TRY]`, `1` `[IR_BAD_METHOD]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` rose `73.33%` to **`76.67%`**. `E-10` rose `2/3` to `3/3`. Seed `42` no longer calls `sha256_digest`. `shulni_minimal` rose `40.00%` to **`53.33%`**.

## 32. Run 26a: Inline `@allow_secret` Wrapper on `guide:crypto` and `7B` Remeasure

Run 26a measured commit `6115dc08` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `6115dc08` inlined `@allow_secret extern fn` and `@trusted_extern @no_trap extern fn` on `guide:crypto`.
* It added a non-secret `pub fn verify` wrapper returning `Bool ! {PqcSign}`.
* It updated the `SN_INV_01` extern diagnostic hint in `ir.rs` to show `'@allow_secret extern fn <name>(...)'`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,277 / 2,000`, `crypto-index-slice = 174 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:crypto = 389 / 400`, `guide:reactor = 384 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `82.22%` / `82.22%` | **`56.41%` / `75.64%`** | **`51.11%`** `[37.78%, 64.44%]` | **`67.78%`** `[53.33%, 81.11%]` | **`66.67%` / `93.33%`** | `2,703` | `2,320.7 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `96.67%` / `96.67%` | `66.67%` / `76.67%` | `66.67%` `[40.00%, 93.33%]` | **`76.67%`** `[50.00%, 100.00%]` | **`100.00%` / `100.00%`** | `2,439` | `937.0 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `40.00%` / **`56.67%`** | `40.00%` `[10.00%, 70.00%]` | **`56.67%`** `[30.00%, 83.33%]` | `50.00%` / **`83.33%`** | `2,439` | `475.5 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `83.33%` / `84.44%` | `38.46%` / **`60.26%`** | `40.00%` `[23.33%, 56.67%]` | **`56.67%`** `[40.00%, 72.22%]` | `60.00%` / `66.67%` | `3,291` | `880.8 s` |

* **`14B` `default` records:** Combined `pass@1` rose `48.89%` to **`51.11%`** (`+2.22 pp`). `pass@repair` rose `66.67%` to **`67.78%`** (`61 / 90`, `+11.11 pp` vs `raw_rust` `56.67%`).
* `compiler_pass_1` hit **`56.41%`** and `compiler_pass_repair` hit **`75.64%`**. `pqc_opacity` rose `53.33% / 86.67%` to **`66.67% / 93.33%`** (`14 / 15`).
* **`[SN_INV_01]` dropped `3` to `0` on `14B` `default`.** `T-23` rose `0/3` to `2/3` at Turn 1 (`3/3` repair). `T-24` rose `0/3` to `1/3` at Turn 1 (`3/3` repair).
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held **`76.67%`** (`E-10 = 3/3`, `pqc_opacity = 100.00%`). `shulni_minimal` rose `53.33%` to **`56.67%`** (`pqc_opacity = 83.33%`).
* **Record `7B` `default`:** Combined `pass@repair` rose `55.56%` to **`56.67%`** (`51 / 90`, tying `14B` `raw_rust`). `compiler_pass_repair` rose `55.13%` to **`60.26%`**. `T-23`, `T-24`, and `T-25` all passed `3/3` at Turn 1.
* **Run 26a exact diagnostic counts (`14B` `default`):** `26` `[IR_UNKNOWN_IDENT]`, `14` `[IR_CALL_ARITY]`, `6` `[IR_BOOL_TO_INT]`, `2` `[MOD_UNRESOLVED]`, `2` `[IR_UNKNOWN_FN]`, `1` `[SYN_EXPR]`, `1` `[MOD_NOT_FOUND]`, `1` `[IR_BAD_TRY]`, `1` `[IR_BAD_METHOD]`, `0` `[SN_INV_01]`.
* **Run 26a exact diagnostic counts (`7B` `default`):** `12` `[MOD_UNRESOLVED]`, `10` `[IR_UNKNOWN_FN]`, `9` `[CONTRACT_NOT_BOOL]`, `8` `[IR_UNKNOWN_TYPE]`, `7` `[SN_CONTRACT_FALLBACK_TYPE]`, `7` `[IR_CALL_ARITY]`, `5` `[IR_UNKNOWN_IDENT]`, `3` `[SYN_IDENT]`, `3` `[SN_MEM_02]`, `3` `[MOD_NOT_FOUND]`, `3` `[CONTRACT_UNBOUND_IDENT]`, `1` `[IR_BAD_TRY]`, `0` `[SN_MEM_01]`.

## 33. Run 26b: `T-23`, `T-24`, and `T-25` Follow-Ups

Run 26b measured the `T-23`, `T-24`, and `T-25` follow-ups on base commit `d43a858`.
The run used `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The compiler now lists `CryptoError` variants, shows verify and nonce wrappers on `guide:crypto`, and hints Entropy repairs.

* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,306 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:crypto = 397 / 400`, `guide:reactor = 384 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `82.22%` / `82.22%` | `51.28%` / **`74.36%`** | `48.89%` `[33.33%, 64.44%]` | **`68.89%`** `[53.33%, 82.22%]` | **`93.33%` / `100.00%`** | `2,728` | `1,695.7 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | `93.33%` / `93.33%` | `63.33%` / `73.33%` | `63.33%` `[33.33%, 90.00%]` | **`73.33%`** `[43.33%, 100.00%]` | **`100.00%` / `100.00%`** | `2,471` | `309.5 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `63.33%` | `46.67%` `[20.00%, 76.67%]` | **`63.33%`** `[40.00%, 83.33%]` | `83.33%` / `83.33%` | `2,456` | `294.9 s` |
| `7B` `default` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `default`:** Combined `pass@repair` rose `66.67%` to **`68.89%`** (`62 / 90`, **`+2.22 pp`** vs Run 25). Combined `pass@1` held `48.89%`. `compiler_pass_1` fell `53.85%` to **`51.28%`**. `compiler_pass_repair` held **`74.36%`**. `pqc_opacity` `pass@1` rose `53.33%` to **`93.33%`**. `pqc_opacity` `pass@repair` rose `86.67%` to **`100.00%`**.
* `T-23` rose `0/3` to `3/3` at `pass@1`.
* `T-24` rose `0/3` to `3/3` at `pass@1`.
* `T-25` held `3/3` at `pass@1`.
* `T-22` seed `42` still fails Turn 1 and recovers on repair.
* **Run 26b exact diagnostic counts (`14B` `default`):** `30` `[IR_UNKNOWN_IDENT]`, `16` `[IR_CALL_ARITY]`, `7` `[MOD_NOT_FOUND]`, `4` `[IR_UNKNOWN_FN]`, `2` `[IR_BAD_METHOD]`, `2` `[SN_MEM_01]`, `2` `[SYN_EXPECTED]`, `1` `[GEN_UNRESOLVED_TYPE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[IR_UNKNOWN_TYPE]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[SN_MEM_02]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` fell `76.67%` to **`73.33%`**. `E-03` and `E-08` stayed `0/3`. `E-10` fell `3/3` to `1/3` at `pass@1` and held `3/3` at `pass@repair`. `shulni_minimal` rose `53.33%` to **`63.33%`**.

## 34. Run 27: Reactor Guide Card and Return/Yield-IO Diagnostic Hints

Run 27 measured commit `94180326` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `94180326` built on `a58461ad` and `3e3dde3f`. It updated `guide:reactor` with `invariants` and a top-level `extern fn yield_io() -> Unit ! {Io}`.
* It added `suggest_unknown_ident_hint("return")` and `suggest_stdlib_item_typo_hint("sn_sys::reactor", "yield_io")`.
* It reverted negation phrasing on `guide:crypto` and unimported `arena_write_byte` prose on `guide:slice`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,306 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:crypto = 397 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `52.56%` / `71.79%` | `48.89%` `[33.33%, 64.44%]` | `64.44%` `[50.00%, 77.78%]` | **`93.33%` / `100.00%`** | `2,574` | `2,101.8 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`80.00%` / `90.00%`** | **`80.00%`** `[56.67%, 100.00%]` | **`90.00%`** `[73.33%, 100.00%]` | **`100.00%` / `100.00%`** | `2,278` | `432.1 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `60.00%` | `46.67%` `[20.00%, 76.67%]` | `60.00%` `[36.67%, 83.33%]` | `83.33%` / `83.33%` | `2,469` | `564.9 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `80.00%` / `81.11%` | `35.90%` / `51.28%` | `34.44%` `[18.89%, 51.11%]` | `48.89%` `[33.33%, 64.44%]` | `53.33%` / **`73.33%`** | `2,826` | `1,724.5 s` |

* **Record `14B` `edit-xyz`:** `shulni_with_guide_pull` jumped `73.33%` to **`90.00%`** (`27 / 30`, `+16.67 pp` vs Run 26b, `+13.33 pp` above prior record `76.67%`).
* `14B` `edit-xyz` `pass@1` jumped `63.33%` to **`80.00%`**. `E-03` rose `0/3` to **`3/3`** at Turn 1. `E-08` rose `0/3` to `1/3`. `E-09` reached `2/3`. `E-10` held `3/3`. `verifier` and `pqc_opacity` hit `100.00%`.
* **`14B` `default`:** `pqc_opacity` held **`93.33% / 100.00%`** (`15 / 15`) with **`0` `[SN_INV_01]`** and **`0` `[SN_MEM_01]`**. `[IR_CALL_ARITY]` fell `16` to **`10`** (`0` `arena_read_byte`).
* `14B` `default` `pass@repair` shifted `68.89%` to `64.44%` (`58 / 90`, `+7.77 pp` above `raw_rust`), driven by `T-29` (`1/3`) and `T-30` (`1/3`, two 2048-token truncations).
* **`7B` `default`:** `pqc_opacity` rose `66.67%` to **`73.33%`** (`11 / 12` positive PQC tasks passed). `[MOD_UNRESOLVED]` fell `12` to **`5`** (`0` `Secret`/`Bytes` imports). `[IR_CALL_ARITY]` fell `7` to **`1`**. `[CONTRACT_NOT_BOOL]` fell `9` to **`3`**.
* `7B` `default` `pass@repair` shifted `56.67%` to `48.89%` (`44 / 90`) on `a58461ad`'s expanded `STDLIB_INDEX_PREFIX` (`+29` tokens).
* **Run 27 exact diagnostic counts (`14B` `default`):** `38` `[IR_UNKNOWN_IDENT]` (`10` `requires`, `6` `ensures`, `4` `mut_span`, `4` `SliceError::InvalidData`, `3` `other_span`, `2` `let`, `2` `i`, `1` `sum`, `1` `return`, `1` `break`, `1` `_`, `1` `U8`, `1` `SliceError::InvalidChecksum`), `10` `[IR_CALL_ARITY]` (`7` `arena_write_byte`, `3` `slab_acquire`), `5` `[MOD_NOT_FOUND]`, `4` `[SN_MEM_02]`, `4` `[IR_UNKNOWN_FN]`, `3` `[IR_BAD_METHOD]`, `2` `[SYN_EXPECTED]`, `2` `[IR_UNKNOWN_TYPE]`, `1` `[SN_IR_02]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[GEN_UNRESOLVED_TYPE]`, `0` `[SN_INV_01]`, `0` `[SN_MEM_01]`.
* **Run 27 exact diagnostic counts (`7B` `default`):** `20` `[IR_UNKNOWN_FN]`, `14` `[IR_UNKNOWN_IDENT]`, `8` `[IR_BAD_TRY]`, `7` `[SN_MEM_02]`, `7` `[IR_UNKNOWN_TYPE]`, `7` `[CONTRACT_UNBOUND_IDENT]`, `5` `[MOD_UNRESOLVED]`, `3` `[SN_MEM_04]`, `3` `[SN_CONTRACT_FALLBACK_TYPE]`, `3` `[CONTRACT_NOT_BOOL]`, `2` `[SYN_IDENT]`, `2` `[SYN_EXPR]`, `2` `[SYN_EXPECTED]`, `1` `[SYN_FORBIDDEN_KW]`, `1` `[SN_IR_02]`, `1` `[IR_CALL_ARITY]`, `1` `[IR_BOOL_TO_INT]`, `1` `[GEN_UNRESOLVED_TYPE]`.

## 35. Run 28: LockGuard, Static-Mut, and `IR_INT_NARROW` Hints on Checked Int Semantics

Run 28 measured commit `4ee11278` on `llama-server` with `--grammar-sn` and `max_repair_turns = 1`.

* Commit `4ee11278` added hints for `LockGuard::new`, `mutSome`/`mutOk`/`mutErr`, and `staticmut*` calls in `guide.rs`.
* It added `sn_base` typo hints for `lock`, `LockGuard`, and `unlock`.
* It updated `IR_INT_NARROW` to suggest `as_<target>_wrap(x)` and `try_<target>(x)`.
* It compacted `guide:math` from `443` to `334` BPE tokens to fix the G15 overflow from `90d04ac5`.
* Commit `df62b25d` raised `HTTP_TIMEOUT_SECS` from `180` to `600` in `sn-xtask g2` to stop `os error 35` read timeouts under load.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Max Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `default` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `50.00%` / `66.67%` | `47.78%` `[32.22%, 63.33%]` | `62.22%` `[46.67%, 76.67%]` | **`93.33%` / `100.00%`** | `2,952` | `2,206.9 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `93.33%`** | **`83.33%`** `[60.00%, 100.00%]` | **`93.33%`** `[80.00%, 100.00%]` | **`100.00%` / `100.00%`** | `2,312` | `276.8 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `56.67%` | `46.67%` `[20.00%, 76.67%]` | `56.67%` `[30.00%, 83.33%]` | `83.33%` / **`100.00%`** | `2,708` | `345.1 s` |
| `7B` `default` `shulni_with_guide_pull` | `90` | `82.22%` / `83.33%` | `37.18%` / **`64.10%`** | `37.78%` `[22.22%, 53.33%]` | **`60.00%`** `[44.44%, 74.44%]` | `53.33%` / **`80.00%`** | `2,865` | `849.5 s` |

* **Record `7B` `default`:** Combined `pass@repair` jumped `48.89%` to **`60.00%`** (`54 / 90`, `+11.11 pp` vs Run 27). This beats the `14B` `raw_rust` baseline (`56.67%`) by `+3.33 pp`.
* `7B` `compiler_pass_repair` rose `51.28%` to **`64.10%`**. `pqc_opacity` rose `73.33%` to **`80.00%`** (`12 / 15`). `T-22` to `T-25` all passed `3/3` at repair. Total `7B` diagnostics fell `88` to **`50`** (`-43.2%`) with `0` `[IR_INT_NARROW]` and `0` `[IR_BAD_TRY]`.
* **Record `14B` `edit-xyz`:** `shulni_with_guide_pull` jumped `90.00%` to **`93.33%`** (`28 / 30`, `+3.33 pp` vs Run 27, `+20.00 pp` vs Run 26b).
* `14B` `edit-xyz` `pass@1` rose `80.00%` to **`83.33%`**. `E-01` to `E-07` and `E-09` passed `3/3` at Turn 1. `E-10` passed `3/3` at repair. Only `E-08` failed on two seeds (`yield_io` import and EOF truncation).
* `14B` `edit-xyz` `shulni_minimal` held `100.00%` `pqc_opacity` at repair (`56.67%` combined).
* **`14B` `default`:** Total diagnostics fell `76` to **`42`** (`-44.7%` vs Run 27). `[IR_UNKNOWN_IDENT]` fell `38` to **`16`**. `[IR_CALL_ARITY]` fell `10` to **`4`**. `pqc_opacity` held **`93.33% / 100.00%`** (`0` `[SN_INV_01]`, `0` `[SN_MEM_01]`, `0` `[MOD_UNRESOLVED]`).
* `14B` `default` `pass@repair` shifted `64.44%` to `62.22%` (`56 / 90`, `+5.55 pp` above `raw_rust`). `T-26` hit `0/3` (two 2,048-token truncations and one `LEX_INT_RANGE`). `T-29` rose `1/3` to `2/3`. `T-30` held `1/3`. `T-27` passed `3/3` at Turn 1. `T-28` passed `3/3` at repair.
* **Run 28 exact diagnostic counts (`14B` `default`):** `16` `[IR_UNKNOWN_IDENT]` (`4` `requires`, `4` `_`, `2` `return`, `2` `SliceError::InvalidData`, `1` `ensures`, `1` `len` pattern, `1` `len`, `1` `TrapKind::InvalidHandle`), `6` `[MOD_NOT_FOUND]` (`2` `Handle::invalid`, `2` `E::InvalidOperation`, `1` `U32::from_zeroed_const`, `1` `Fixed::Passing`), `4` `[SN_MEM_02]`, `4` `[IR_CALL_ARITY]` (`3` `slab_acquire`, `1` `arena_write_byte`), `3` `[SYN_EXPECTED]`, `2` `[IR_UNKNOWN_FN]` (`1` `returnOk`, `1` `reactor_complete_io`), `2` `[IR_INT_NARROW]`, `1` `[SYN_EXPR]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[LEX_INT_RANGE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[GEN_UNRESOLVED_TYPE]`, `0` `[SN_INV_01]`, `0` `[SN_MEM_01]`, `0` `[MOD_UNRESOLVED]`.
* **Run 28 exact diagnostic counts (`7B` `default`):** `12` `[IR_UNKNOWN_FN]`, `8` `[IR_UNKNOWN_IDENT]`, `7` `[IR_UNKNOWN_TYPE]`, `5` `[SN_MEM_01]`, `5` `[SN_CONTRACT_FALLBACK_TYPE]`, `3` `[SN_MEM_02]`, `3` `[MOD_UNRESOLVED]`, `2` `[SYN_IDENT]`, `2` `[IR_CALL_ARITY]`, `1` `[SN_MEM_04]`, `1` `[SN_IR_02]`, `1` `[CONTRACT_NOT_BOOL]`, `0` `[IR_INT_NARROW]`, `0` `[IR_BAD_TRY]`.

## 36. Run 29: Wildcard, Primitive-Path, and `slab_acquire` Hints (Tuning Split)

Run 29 evaluated ONLY tuning tasks (`T-01`–`T-30`) and `edit-xyz` (`E-01`–`E-10`). It did not run held-out tasks (`H-01`–`H-10`).

* Commit `cde121a7` added hints for `_`, primitive `T::*`, single-letter `E::*` paths, and `min`/`max` in `guide.rs`.
* It added a 1-arg `slab_acquire` example to `guide:base` and trimmed `summary`/`invariants` to fit `400` BPE tokens.
* All three suites ran against one release binary built from `7b46211a` plus the `guide.rs` change (`cde121a7`).
* Tuning harness digest: `9066f78060165e9da7defc9ac2d89377337e9a7818033b0a49153e4cea98ab89`. `edit-xyz` digest: `b9ed10c536bb5bebbe37562de23a0f7a34823363c090b566663fb6f7a65e319b`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 379 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Total Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `tuning` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `48.72%` / `62.82%` | `46.67%` `[32.22%, 61.11%]` | `57.78%` `[42.22%, 72.22%]` | **`93.33%` / `100.00%`** | `307,311` | `1,862.1 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `93.33%`** | **`83.33%`** `[60.00%, 100.00%]` | **`93.33%`** `[80.00%, 100.00%]` | **`100.00%` / `100.00%`** | `71,200` | `245.6 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `56.67%` | `46.67%` `[20.00%, 76.67%]` | `56.67%` `[30.00%, 83.33%]` | `83.33%` / **`100.00%`** | `82,615` | `289.7 s` |
| `7B` `tuning` `shulni_with_guide_pull` | `90` | `78.89%` / `78.89%` | `37.18%` / `62.82%` | `37.78%` `[22.22%, 53.33%]` | `58.89%` `[43.33%, 74.44%]` | **`60.00%` / `80.00%`** | `301,358` | `545.5 s` |

* **`14B` `edit-xyz`:** Matched the all-time record at **`93.33%`** (`28 / 30`, `pass@1 = 83.33%`, `pqc_opacity = 100.00%`). Only `E-08` failed on seeds `43` and `44`.
* **`7B` `tuning`:** `pass@1` held `37.78%`. `pqc_opacity` `pass@1` rose `53.33%` to **`60.00%`**. `pass@repair` shifted `60.00%` to `58.89%` (`53 / 90`) because `IR_INT_RANGE` caught `T-28` seed `44` (`65535` on `U8`).
* **`14B` `tuning`:** `T-01`–`T-10` and `T-19`–`T-30` matched Run 28 trial for trial. `[IR_CALL_ARITY]` fell `4` to **`2`** (`slab_acquire` 2-arg fell `3` to `1`).
* Only `guide:base` tasks (`T-11`–`T-18`) shifted (`56` to `52` passes, `62.22%` to `57.78%`). Adding `SlabPool16` to `guide:base` diluted contract placement on `T-11`–`T-13` and `T-18`.
* **Run 29 exact diagnostic counts (`14B` `tuning`):** `18` `[IR_UNKNOWN_IDENT]` (`6` `requires`, `4` `_`, `3` `ensures`, `1` `len` pattern, `1` `return`, `1` `result`, `1` `len`, `1` `TrapKind::InvalidHandle`), `6` `[SN_MEM_02]`, `6` `[MOD_NOT_FOUND]` (`2` `Handle::invalid`, `1` `U32::from_zeroed_const`, `1` `Fixed::Passing`, `1` `Fix::Add`, `1` `E::new`), `5` `[IR_UNKNOWN_FN]`, `4` `[SYN_EXPECTED]`, `3` `[IR_INT_NARROW]`, `2` `[IR_CALL_ARITY]` (`1` `arena_write_byte`, `1` `slab_acquire`), `2` `[GEN_UNRESOLVED_TYPE]`, `1` `[SYN_NEST_DEPTH]`, `1` `[SYN_EXPR]`, `1` `[LEX_INT_RANGE]`, `1` `[IR_UNKNOWN_TYPE]`.
* **Run 29 exact diagnostic counts (`7B` `tuning`):** `10` `[IR_UNKNOWN_IDENT]`, `9` `[IR_UNKNOWN_FN]`, `6` `[IR_UNKNOWN_TYPE]`, `5` `[SN_MEM_01]`, `5` `[SN_CONTRACT_FALLBACK_TYPE]`, `4` `[CONTRACT_NOT_BOOL]`, `3` `[SN_MEM_02]`, `3` `[MOD_UNRESOLVED]`, `3` `[CONTRACT_UNBOUND_IDENT]`, `2` `[SYN_IDENT]`, `2` `[IR_CALL_ARITY]`, `1` `[IR_INT_RANGE]`, `1` `[GEN_UNRESOLVED_TYPE]`.

## 37. Run 30: Clean `guide:base` Restore and `FnMut`/`return`/Primitive Hints (Tuning Split)

Run 30 evaluated ONLY tuning tasks (`T-01`–`T-30`) and `edit-xyz` (`E-01`–`E-10`). It did not run held-out tasks (`H-01`–`H-10`).

* Commit `59ba858f` restored `guide:base` to its Run 28 form (`351 / 400` BPE) and dropped `SlabPool16` and `slab_acquire` from that card.
* It kept `LeaseError::StaleGeneration` and all Wave 21 diagnostic hints.
* It added zero-prompt-cost hints for `FnMut*`/`FnOnce*`/`FnPtr`, `"return"` calls, and bare primitive type names in value positions.
* All three suites ran against one release binary built from `913ef4c4` plus the `guide.rs` change (`59ba858f`).
* Tuning harness digest: `cd90efc749f46e284fd2406dbf4ca5b2d25b5b2f65777e40b6320019fee253f7`. `edit-xyz` digest: `a07f4774b81644a0e6f1b19d7ebb1064f743284696545e61513110d0af4e3df5`.
* **Exact `7B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Total Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `tuning` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `48.72%` / `65.38%` | `46.67%` `[31.11%, 62.22%]` | `61.11%` `[45.56%, 75.56%]` | **`93.33%` / `100.00%`** | `301,021` | `1,981.5 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `93.33%`** | **`83.33%`** `[60.00%, 100.00%]` | **`93.33%`** `[80.00%, 100.00%]` | **`100.00%` / `100.00%`** | `71,026` | `236.2 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `56.67%` | `46.67%` `[20.00%, 76.67%]` | `56.67%` `[30.00%, 83.33%]` | `83.33%` / **`100.00%`** | `83,554` | `318.2 s` |
| `7B` `tuning` `shulni_with_guide_pull` | `90` | `82.22%` / `82.22%` | `37.18%` / **`64.10%`** | `37.78%` `[22.22%, 53.33%]` | **`60.00%`** `[44.44%, 74.44%]` | **`60.00%` / `80.00%`** | `301,428` | `532.5 s` |

* **Record `7B` `tuning`:** `pass@repair` returned to **`60.00%`** (`54 / 90`, tying Run 28). **`pqc_opacity` reached `60.00% / 80.00%`**, and `[MOD_UNRESOLVED]` fell to an all-time low of **`2`**.
* **Record `14B` `edit-xyz`:** Held **`93.33%`** (`28 / 30`, `pass@1 = 83.33%`, `pqc_opacity = 100.00%`, `71,026` tokens) for three consecutive runs.
* **`14B` `tuning` recovered:** `pass@repair` rose `57.78%` to **`61.11%`** (`55 / 90`, `+3.33 pp` vs Run 29). Total diagnostics fell `50` to **`43`**. Trials matched Run 28 on `89 / 90` cases (only `T-18` seed `42` failed with `Fix::Add`).
* **Run 30 exact diagnostic counts (`14B` `tuning`):** `16` `[IR_UNKNOWN_IDENT]` (`4` `requires`, `4` `_`, `2` `return`, `2` `SliceError::InvalidData`, `1` `len` pattern, `1` `len`, `1` `ensures`, `1` `TrapKind::InvalidHandle`), `7` `[MOD_NOT_FOUND]` (`2` `Handle::invalid`, `2` `E::InvalidOperation`, `1` `U32::from_zeroed_const`, `1` `Fixed::Passing`, `1` `Fix::Add`), `4` `[SN_MEM_02]`, `4` `[IR_CALL_ARITY]` (`3` `slab_acquire`, `1` `arena_write_byte`), `3` `[SYN_EXPECTED]`, `2` `[IR_UNKNOWN_FN]`, `2` `[IR_INT_NARROW]`, `1` `[SYN_EXPR]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[LEX_INT_RANGE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[GEN_UNRESOLVED_TYPE]`.
* **Run 30 exact diagnostic counts (`7B` `tuning`):** `13` `[IR_UNKNOWN_FN]`, `8` `[IR_UNKNOWN_IDENT]`, `7` `[IR_UNKNOWN_TYPE]`, `5` `[SN_MEM_01]`, `5` `[SN_CONTRACT_FALLBACK_TYPE]`, `2` `[SYN_IDENT]`, `2` `[SN_MEM_02]`, `2` `[MOD_UNRESOLVED]`, `2` `[IR_CALL_ARITY]`, `1` `[SN_MEM_04]`, `1` `[SN_IR_02]`, `1` `[MOD_NOT_FOUND]`, `1` `[IR_INT_RANGE]`, `1` `[CONTRACT_UNBOUND_IDENT]`, `1` `[CONTRACT_NOT_BOOL]`.

## 38. Run 31: Wildcard, `Handle`, `yield_io`, and Arity Repair Hints

Run 31 measured commit `16707ba2` on `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The run evaluated only tuning tasks (`T-01`–`T-30`) and `edit-xyz` (`E-01`–`E-10`).
It did not run held-out tasks (`H-01`–`H-10`).
The remeasure used the tree after origin added aggregate type-mismatch and narrowing checks.

* The compiler hints cover `_` reads, `Handle` values, `yield_io` declarations, Bool-to-int repairs, `slab_acquire` arity, and `*` dereference.
* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* Tuning harness digest: `499a7714d884d439cff4b9140d73f9883589208f733377c6ac0c7605fba99149`. `edit-xyz` digest: `1ed070795f52fb4ed2550ffb6b93c4aa08ef6b55af41fc474ce017e99271e6c6`.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Total Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `tuning` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `42.31%` / `56.41%` | `43.33%` `[27.78%, 58.89%]` | `54.44%` `[38.89%, 68.89%]` | **`93.33%` / `100.00%`** | `310,353` | `1,833.9 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `90.00%`** | **`83.33%`** `[60.00%, 100.00%]` | **`90.00%`** `[76.67%, 100.00%]` | **`100.00%` / `100.00%`** | `71,009` | `214.6 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `53.33%` | `46.67%` `[20.00%, 76.67%]` | `53.33%` `[23.33%, 83.33%]` | `83.33%` / **`100.00%`** | `82,962` | `284.4 s` |
| `7B` `tuning` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `tuning`:** Combined `pass@repair` fell `61.11%` to **`54.44%`** (`49 / 90`) vs Run 30. Combined `pass@1` fell `46.67%` to **`43.33%`**. `compiler_pass_1` fell `48.72%` to **`42.31%`**. `compiler_pass_repair` fell `65.38%` to **`56.41%`**. `pqc_opacity` held **`93.33% / 100.00%`**. `T-18` fell to `0/3` at `pass@repair`.
* `guide:base` tasks (`T-11`–`T-18`) scored `12 / 24` at `pass@repair`. `T-07`, `T-08`, `T-10`, `T-14`, `T-15`, `T-18`, and `T-26` stayed `0/3` at `pass@repair`.
* **Run 31 exact diagnostic counts (`14B` `tuning`):** `16` `[IR_UNKNOWN_IDENT]` (`4` `requires`, `4` `_`, `2` `SliceError::InvalidData`, `1` `return`, `1` `ensures`, `1` `len` pattern, `1` `len`, `1` `continue`, `1` `TrapKind::InvalidHandle`), `13` `[MOD_NOT_FOUND]` (`4` `Fix::Add`, `2` `Fixed::arena_write_byte`, `2` `Fixed::arena_read_byte`, `2` `E::InvalidOperation`, `1` `U32::from_zeroed_const`, `1` `Handle::invalid`, `1` `Fixed::arena_new`), `7` `[IR_TYPE_MISMATCH]`, `3` `[IR_CALL_ARITY]` (`3` `slab_acquire`), `3` `[SN_MEM_02]`, `3` `[SYN_EXPECTED]`, `2` `[IR_UNKNOWN_FN]` (`1` `returnOk`, `1` `reactor_complete_io`), `2` `[MOD_UNRESOLVED]` (`1` `wrap_add_u32_wrap_u`, `1` `try_u32`), `1` `[SYN_EXPR]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[LEX_INT_RANGE]`, `1` `[IR_INT_NARROW]`, `1` `[IR_BOOL_TO_INT]`, `1` `[IR_BAD_TRY]`, `1` `[GEN_UNRESOLVED_TYPE]`, `0` `[SN_INV_01]`, `0` `[SN_MEM_01]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` fell `93.33%` to **`90.00%`**. `E-03` held `3/3` at `pass@1`. `E-08` stayed `0/3` at `pass@1` and held `1/3` at `pass@repair`. `E-10` held `1/3` at `pass@1` and fell to `2/3` at `pass@repair` (`IR_TYPE_MISMATCH` on seed `43`). `shulni_minimal` fell `56.67%` to **`53.33%`**.

## 39. Run 32: `Fix::Add`, `Fixed`, Arena Arity, and Type-Mismatch Hints

Run 32 measured the repair-hint tree on `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The remesure used commit `cc32bbec` plus the repair hints.
Origin later moved to `c1b846e2` without `G2` harness or `srx-sn` check changes.
The harness digest stayed unchanged after that rebase.
The run evaluated only tuning tasks (`T-01`–`T-30`) and `edit-xyz` (`E-01`–`E-10`).
It did not run held-out tasks (`H-01`–`H-10`).

* The compiler hints cover `Fix::Add`, `Fixed::arena_*`, other `Fixed::` paths, `arena_read_byte` / `arena_write_byte` arity, and `IR_TYPE_MISMATCH` repairs.
* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* Tuning harness digest: `78671cfbb56fec32f6acc0f31952ae1def6ec3c04ed6547fbfad814252c10f90`. `edit-xyz` digest: `11cf7971f3f03448f7bfdab908edd35696c918c094c461d050ed6ad70fda5f31`.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Total Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `tuning` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `42.31%` / `56.41%` | `43.33%` `[27.78%, 58.89%]` | `54.44%` `[38.89%, 68.89%]` | **`93.33%` / `100.00%`** | `310,302` | `1,742.7 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `90.00%`** | **`83.33%`** `[60.00%, 100.00%]` | **`90.00%`** `[76.67%, 100.00%]` | **`100.00%` / `100.00%`** | `71,009` | `234.4 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `53.33%` | `46.67%` `[20.00%, 76.67%]` | `53.33%` `[23.33%, 83.33%]` | `83.33%` / **`100.00%`** | `82,956` | `312.1 s` |
| `7B` `tuning` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `tuning`:** Combined `pass@repair` held **`54.44%`** (`49 / 90`) vs Run 31. Combined `pass@1` held **`43.33%`**. `compiler_pass_1` held **`42.31%`**. `compiler_pass_repair` held **`56.41%`**. `pqc_opacity` held **`93.33% / 100.00%`**. `T-18` stayed `0/3` at `pass@repair`.
* `guide:base` tasks (`T-11`–`T-18`) scored `12 / 24` at `pass@repair`. `T-07`, `T-08`, `T-10`, `T-14`, `T-15`, `T-18`, and `T-26` stayed `0/3` at `pass@repair`.
* **Run 32 exact diagnostic counts (`14B` `tuning`):** `16` `[IR_UNKNOWN_IDENT]` (`4` `requires`, `4` `_`, `2` `SliceError::InvalidData`, `1` `return`, `1` `ensures`, `1` `len` pattern, `1` `len`, `1` `continue`, `1` `TrapKind::InvalidHandle`), `9` `[IR_TYPE_MISMATCH]`, `8` `[MOD_NOT_FOUND]` (`3` `Fix::Add`, `2` `E::InvalidOperation`, `1` `U32::from_zeroed_const`, `1` `Handle::invalid`, `1` `Fixed::Pass`), `7` `[IR_INT_NARROW]`, `6` `[SN_MEM_02]`, `4` `[IR_CALL_ARITY]` (`3` `slab_acquire`, `1` `arena_reset`), `2` `[IR_UNKNOWN_FN]` (`1` `returnOk`, `1` `reactor_complete_io`), `2` `[SYN_EXPECTED]`, `2` `[SYN_EXPR]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[MOD_UNRESOLVED]` (`handle_new`), `1` `[LEX_INT_RANGE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[IR_BAD_TRY]`, `1` `[GEN_UNRESOLVED_TYPE]`, `0` `[SN_INV_01]`, `0` `[SN_MEM_01]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held **`90.00%`**. `E-03` held `3/3` at `pass@1`. `E-08` stayed `0/3` at `pass@1` and held `1/3` at `pass@repair`. `E-10` held `1/3` at `pass@1` and `2/3` at `pass@repair` (`IR_TYPE_MISMATCH` on seed `43`). `shulni_minimal` held **`53.33%`**.

## 40. Run 33: Handle, Ref, `arena_reset`, and `IR_INT_NARROW` Hints

Run 33 measured the repair-hint tree on `llama-server 1.2.0` (`build 13368`) with `--grammar-sn` and `max_repair_turns = 1`.
The remesure used commit `5b75f396` plus the repair hints.
Origin later moved to `e386ccae` without `G2` harness or `srx-sn` check changes.
The harness digest stayed unchanged after that rebase.
The run evaluated only tuning tasks (`T-01`–`T-30`) and `edit-xyz` (`E-01`–`E-10`).
It did not run held-out tasks (`H-01`–`H-10`).

* The compiler hints cover `Handle` and `Ref` `IR_TYPE_MISMATCH` repairs, `arena_reset` arity, and `IR_INT_NARROW` repairs.
* Local Ollama has `qwen2.5-coder:14b` only. The `7B` model is absent, so this run leaves `7B` unmeasured.
* Tuning harness digest: `78671cfbb56fec32f6acc0f31952ae1def6ec3c04ed6547fbfad814252c10f90`. `edit-xyz` digest: `11cf7971f3f03448f7bfdab908edd35696c918c094c461d050ed6ad70fda5f31`.
* **Exact `14B` BPE budgets (`12/12` pass):** `stdlib-index = 1,340 / 2,000`, `crypto-index-slice = 160 / 260`, `guide:base = 351 / 400`, `guide:slice = 372 / 400`, `guide:lease = 331 / 400`, `guide:math = 334 / 400`, `guide:crypto = 397 / 400`, `guide:sys = 126 / 400`, `guide:entropy = 269 / 400`, `guide:reactor = 392 / 400`, `guide:spsc = 261 / 400`, `blood-guide-card = 208 / 400`. All runs had `over_budget_turns = 0`.

| Model / Suite / Arm (`srx-sn`, `--grammar-sn`) | Trials | Verifier `pass@1` / `repair` | Compiler `pass@1` / `repair` | Combined `pass@1` (95% CI) | Combined `pass@repair` (95% CI) | `pqc_opacity` `pass@1` / `repair` | Total Tokens | Wall Time |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `14B` `tuning` `shulni_with_guide_pull` | `90` | `81.11%` / `81.11%` | `42.31%` / `55.13%` | `43.33%` `[27.78%, 58.89%]` | `53.33%` `[38.89%, 67.78%]` | **`93.33%` / `100.00%`** | `310,215` | `1,899.8 s` |
| `14B` `edit-xyz` `shulni_with_guide_pull` | `30` | **`100.00%` / `100.00%`** | **`83.33%` / `90.00%`** | **`83.33%`** `[60.00%, 100.00%]` | **`90.00%`** `[76.67%, 100.00%]` | **`100.00%` / `100.00%`** | `70,996` | `224.7 s` |
| `14B` `edit-xyz` `shulni_minimal` | `30` | `100.00%` / `100.00%` | `46.67%` / `53.33%` | `46.67%` `[20.00%, 76.67%]` | `53.33%` `[23.33%, 83.33%]` | `83.33%` / **`100.00%`** | `82,873` | `300.9 s` |
| `7B` `tuning` `shulni_with_guide_pull` | `0` | unmeasured | unmeasured | unmeasured | unmeasured | unmeasured | n/a | n/a |

* **`14B` `tuning`:** Combined `pass@repair` fell `54.44%` to **`53.33%`** (`48 / 90`) vs Run 32. Combined `pass@1` held **`43.33%`**. `compiler_pass_1` held **`42.31%`**. `compiler_pass_repair` fell `56.41%` to **`55.13%`**. `pqc_opacity` held **`93.33% / 100.00%`**. `T-28` fell from `3/3` to `2/3` at `pass@repair`.
* `guide:base` tasks (`T-11`–`T-18`) scored `12 / 24` at `pass@repair`. `T-07`, `T-08`, `T-10`, `T-14`, `T-15`, `T-18`, and `T-26` stayed `0/3` at `pass@repair`.
* **Run 33 exact diagnostic counts (`14B` `tuning`):** `15` `[IR_UNKNOWN_IDENT]` (`4` `requires`, `4` `_`, `2` `SliceError::InvalidData`, `1` `return`, `1` `ensures`, `1` `len` pattern, `1` `len`, `1` `TrapKind::InvalidHandle`), `9` `[MOD_NOT_FOUND]` (`3` `Fix::Add`, `2` `Handle::invalid`, `2` `E::InvalidOperation`, `1` `U32::from_zeroed_const`, `1` `Fixed::Pass`), `7` `[IR_INT_NARROW]`, `7` `[IR_TYPE_MISMATCH]`, `6` `[SN_MEM_02]`, `4` `[IR_CALL_ARITY]` (`3` `slab_acquire`, `1` `arena_reset`), `3` `[MOD_UNRESOLVED]` (`1` `wrap_add_u32_wrap_u`, `1` `try_u32`, `1` `U64`), `2` `[IR_UNKNOWN_FN]` (`1` `returnOk`, `1` `reactor_complete_io`), `2` `[SYN_EXPECTED]`, `2` `[SYN_EXPR]`, `1` `[SN_CONTRACT_FALLBACK_TYPE]`, `1` `[LEX_INT_RANGE]`, `1` `[IR_BOOL_TO_INT]`, `1` `[IR_BAD_TRY]`, `1` `[GEN_UNRESOLVED_TYPE]`, `0` `[SN_INV_01]`, `0` `[SN_MEM_01]`.
* **`14B` `edit-xyz`:** `shulni_with_guide_pull` held **`90.00%`**. `E-03` held `3/3` at `pass@1`. `E-08` stayed `0/3` at `pass@1` and held `1/3` at `pass@repair`. `E-10` held `1/3` at `pass@1` and `2/3` at `pass@repair` (`IR_TYPE_MISMATCH` on seed `43`). `shulni_minimal` held **`53.33%`**.

## 41. Remaining Follow-Up Actions

* Run the `#334` frozen `G2` cohort (`max_repair_turns = 0`, all five arms when `blood` is installed, tuning and held-out split).
* Reduce 2,048-token truncations on `14B` `tuning` `T-07`, `T-26` (`0/3`), and `T-30` (`1/3` at `pass@repair`).
* Reduce body-placed contracts (`4` `requires`, `1` `ensures`), wildcard `_` uses (`4`), and `slab_acquire` 2-arg calls (`3`) on `14B` `tuning`.
* Reduce `IR_TYPE_MISMATCH` (`7`), `IR_INT_NARROW` (`7`), `Fix::Add` (`3`), `Handle::invalid` (`2`), and `Fixed::Pass` (`1`) on `14B` `tuning`.
* Prevent `sn_sys::reactor::yield_io` import and EOF truncation on `14B` `edit-xyz` `E-08` (`1/3`).
* Repair `IR_TYPE_MISMATCH` on `14B` `edit-xyz` `E-10` seed `43`.
* Remeasure `7B` after `qwen2.5-coder:7b` is local.
* Run the physical Raspberry Pi Zero 2 W (`512 MiB` RAM) `G14` probe under `t-v02-hw-probes`.

## 42. Frozen Harness: Measurement Pending

Record the first digest after #340 and #341 land. Do not record a digest from an earlier compiler.
Use the default suite, five arms, seeds 42–44, `llama-server`, Shulni GBNF, and zero repair turns.

```sh
cargo build -p srx-sn
cargo xtask g2 --backend llama-server --grammar-sn --max-repair-turns 0 \
  --srx-sn target/debug/srx-sn --digest-only
```

The digest covers the three task manifests, `eval.yaml`, the runner, prompt templates, both GBNF inputs, index, guide cards, and run settings.
The default suite adds [ten held-out tasks](../llm/heldout_tasks.yaml) across six categories.
It keeps the 30 tuning tasks unchanged. Do not use held-out outcomes to tune the harness.

Run 26a (`6dc3aaf5`) includes a `7B` measurement. Run 26b leaves `7B` unmeasured.
Neither run used this frozen suite or fresh matched data for all five arms.

The `26552129` digest is `fd9afcce01f56a0c555f684ed4fb24d9da8a47f419925367695902d37c55edc2`.
Local Ollama has `qwen2.5-coder:14b` and no `7B` model.
The frozen cohort did not start.
Do not combine the old and new cohorts.
The gate outcome and the stop-loss decision remain **unmeasured**.
