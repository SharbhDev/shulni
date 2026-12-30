# Supplemental `anomalyco/blood` `G0` and `G2` Evaluation Harness

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9
* **References:** [RFC Blood Matrix](../../design/rfc-blood-matrix.md) | [Blood Dossier](../../dossiers/blood/README.md) | [Protected `G2` Manifest](../llm/tasks.yaml)

This directory holds the supplemental `G0` hardware and `G2` local-LLM evaluation harness against [anomalyco/blood](https://github.com/anomalyco/blood). It does not modify protected files `.srx/gates.yaml`, `.srx/c11-toolchains.yaml`, `bench/llm/tasks.yaml`, or `brand/themes/shulni.toml`.

## 1. Pinned Upstream Reference (`Q4`)

* **Repository:** `https://github.com/anomalyco/blood`
* **Default branch:** `dev`
* **Pinned commit SHA:** `5b22354522fbf5e11ea254f064f26bdf06eeab5a`
* **Commit date:** `2026-12-23T10:59:35Z`
* **Commit subject:** `fix(bsqlite): reuse the WAL after complete PASSIVE and FULL checkpoints (#1984)`
* **License receipt:** `MIT` (zero Blood source code is vendored in this repository)

## 2. Files

* `eval.yaml`: References `T-01`–`T-30` by ID from `../llm/tasks.yaml`, maps legacy key `shulini_minimal`, and defines `5` evaluation arms.
* `main.blood`: Implements the `100,000`-round 3-handler wrapping `u64` workload matching `probes/blood/baseline.c` and `probes/blood/main.sn`.
* `crates/sn-xtask/src/bench.rs`: Provides pure-Rust `cargo xtask bench verify`, `bpe`, `fixtures`, `g0`, and `sram` subcommands with zero external dependencies.
* `RESULTS.md`: Records the live Apple M5 Max `G0`/`G1` receipt and threshold diagnoses.
* `G2_RESULTS.md`: Records the live `qwen2.5-coder:7b` `G2` receipt and exact BPE counts from `cargo xtask g2` (`crates/sn-xtask/src/g2.rs`).

## 3. Skip Rule and GPU Budget

* Missing Blood binaries, ARM64 hardware, `arm-none-eabi-gcc`, or local `tokenizers` assets exit `0` with `status: "unmeasured"`.
* Cap local GPU runs at `<= 12` GPU-hours per model on a `24 GB` GPU.
* Log exact compiler SHAs, flags, SoC/OS details, and toolchain digests with every complete run.
* Report `T-21`–`T-25` (`pqc_opacity`) separately from aggregate `pass@1`.

## 4. Commands

```bash
cargo xtask g2 --self-test
cargo xtask g2 --count-bpe-only --model qwen2.5-coder:7b --srx-sn target/release/srx-sn
cargo xtask bench verify --self-test --check-tasks bench/llm/tasks.yaml
cargo xtask bench bpe --self-test
cargo xtask bench fixtures --self-test
cargo xtask bench g0 --self-test
cargo xtask bench fixtures --loc 10000 --seed 42 --out target/sn/bench10k.sn
cargo xtask bench sram --self-test
```

For `G0` ARM64 timing, compile `probes/blood/baseline.c`, lowered `probes/blood/main.sn`, and `probes/blood/bench_driver.c` with `-std=c11 -O2`. Record Blood `-O3` (and `--lto=thin` separately) as reference timing only.

## 5. Frozen G2 Cohort

Use one compiler build and one harness configuration for both local models.
Put `rustc` and the pinned `blood` compiler on `PATH` before you start.
Run the commands below once per model against its local `llama-server` instance.
Use that server's model alias and endpoint. Change only the model, endpoint, and output path.

```sh
cargo xtask g2 --backend llama-server --grammar-sn --max-repair-turns 0 \
  --srx-sn "$SRX_SN" --digest-only
cargo xtask g2 --backend llama-server --grammar-sn --max-repair-turns 0 \
  --srx-sn "$SRX_SN" --model "$MODEL" --endpoint "$ENDPOINT" --out-json "$RECEIPT"
cargo xtask g2 --compare "$RECEIPT_7B" --candidate "$RECEIPT_14B"
```

The default selection includes all five arms, 30 tuning tasks, ten held-out tasks, and three seeds.
The digest excludes model and endpoint so the 7B and 14B receipts can share a harness.
Use `--compare "$BASE_RECEIPT"` on a new run to check the digest before inference.
Use `--allow-drift` only for exploratory comparison. It does not produce gate evidence.

Report `pass_1` first, with its task-clustered 95% interval and the split results.
`total_tokens` counts the prompt and completion tokens for every turn, including repair if enabled.
The receipt also gives task-clustered token intervals and paired Shulni-minus-constrained-Rust intervals.
Check that both Rust arms and Blood report compiler grading before you report a full cohort.
Verifier labels can test syntax markers rather than behavior. Review language-specific criteria before you interpret the gate.
