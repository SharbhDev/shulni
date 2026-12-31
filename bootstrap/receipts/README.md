# Bootstrap Parity Receipts

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active
* **Standard:** ASD-STE100 Issue 9

The archive keeps verified G8 receipts by tested commit. The receipts do not close G8.

* [ec748a88](./ec748a88e3adbe4e44e3849f7c98381efcf841f2/) — [CI run 52971503708](https://github.com/Tantrh/shulni/actions/runs/52971503708) on Linux x64, Intel macOS, and Windows x64.
* [914a0715](./914a0715e0481488c98477502983a81caa47d076/) — [CI run 52559545766](https://github.com/Tantrh/shulni/actions/runs/52559545766) on Linux, macOS ARM64, and Windows.

Required CI now uses Linux x64, Intel macOS, and Windows x64.
The separate `ci-arm64` workflow records Apple Silicon parity when a runner is available.

## Archive a Release Receipt

1. Find the successful `ci.yml` run on `main` for the exact release commit.
2. Set `RUN_ID` to that run ID and `SHA` to the full release commit ID.
3. Download the `bootstrap-parity` bundle to a new directory named for `SHA`.
4. Check that `source.txt` lists the same commit and run.
5. Verify the receipts and add the archive link to this page. Commit the directory to `main`.

```sh
gh run download "$RUN_ID" --repo Tantrh/shulni --name bootstrap-parity --dir "bootstrap/receipts/$SHA"
grep -Fx "commit=$SHA" "bootstrap/receipts/$SHA/source.txt"
cargo xtask gates check-bootstrap-receipts "bootstrap/receipts/$SHA"
```
