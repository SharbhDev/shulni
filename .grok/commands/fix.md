---
description: "Run read-only intake, PR review, or Red-First fixes on Shulni issues."
---

Arguments: `$ARGUMENTS` (optional `--issue <n>`, `--pr <n>`, `--label <name>`, `--type <Bug|Feature>`, `--plan-only`).

1. Run `cargo xtask flow doctor`. Stop on failure.
2. Run `cargo xtask flow issue fetch --json` with any `--issue`, `--label`, or `--type` flags.
   With no arguments or with `--plan-only`, stop read-only and print a queue summary showing stale claims (`>4h`) and linked PRs.
3. For `--issue <n>`, run `cargo xtask flow issue validate-intake --issue <n> --profile shulni --json`:
   - On exit `3` (`security_redirect`), comment the `SECURITY.md` link with `--blocked` and stop.
   - On exit `1`, comment missing fields with `--clarify` and stop.
4. Claim valid work with `cargo xtask flow issue claim <n>`. Pass `--reclaim` only when `claim_stale == true`.
5. **Branch A (linked open PR, or explicit `--pr <n>`):**
   - Stop for human choice if the PR is a draft or more than one open closing PR exists.
   - Run read-only `cargo xtask flow pr inspect <pr> --diff`. Never check out or run `cargo` on untrusted forks.
   - Run cold `/review` on the bounded diff slice.
   - Post pinned `cargo xtask flow pr review <pr> --event <approve|request-changes|comment> --head-sha <40-hex> --body "<notes>"`.
   - Never approve a self-authored PR. Add `--clarify` on `request-changes`. Hand off approved PRs for SSH-signed linear landing.
6. **Branch B (no valid PR):**
   - Run `cargo xtask flow start fix-<n>-<slug>` to open a `shulni-fix-<n>-<slug>` worktree.
   - Isolate root cause in `sn-base`, `sn-sys`, `srx-sn`, `sn-xtask`, or `sn-site`.
   - Write a failing Red-First test, apply the minimal fix, and keep `#![forbid(unsafe_code)]`, `SN-INV-01`, and zero external deps in `sn-xtask`.
   - Run `cargo test --workspace`, `cargo xtask docs check`, `cargo xtask agents check`, `cargo xtask gates check`, and `cargo xtask plan check`.
   - Run cold `/review` on the diff. Resolve every blocker, then deliver via `/land --reviewed-head <40-hex>`.
7. Check `cargo xtask flow issue ci-status --commit <sha>`.
   Close with `cargo xtask flow issue close <n> --class <class> --commit <sha> --summary "<one line>"`.
   If CI is not `green`, keep label `verifying`.

<!-- srx:door:generated -->
