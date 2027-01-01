---
name: report
description: "Report Shulni readiness, or draft, redact, and file a bug or feature issue."
disable-model-invocation: true
---

Arguments: `<argument>` (`status`, or `bug` or `feature` with a short description; optional `--offline-out <dir>`).

**Status report (`status` or no arguments, read-only):**

1. Run `cargo xtask docs check`, `plan check`, `agents check`, `gates check`, and `changelog check`.
2. Read `VERSION`, `plan/README.md`, `DEFERRED.md`, and `.srx/gates.yaml`.
3. Report pass and fail counts, open blockers, and exact file paths.
   Do not claim `unmeasured` benchmarks or pending gates as complete.

**Issue report (`bug` or `feature`):**

1. Route security defects to `SECURITY.md`. Do not open a public issue for them.
2. Create a draft: `cargo xtask flow report prepare <bug|feature> --surface <surface> --crate <sn-crate>`.
   Run `cargo xtask flow report schema <bug|feature>` for the allowed surfaces and field limits.
3. Replace each `TODO:` field with verified facts.
   Do not include tokens, private keys, raw prompts, or private emails.
4. Run `cargo xtask flow report validate --file <draft.json> --dry-run --json`.
5. Run a cold-context review for clarity, reproduction facts, and residual private data.
   Run `validate` again after each draft edit.
6. Show the title, body, redaction count, and `body_sha256`. Wait for explicit confirmation.
7. File the report: `cargo xtask flow report file --file <draft.json> --confirm-body-sha256 <64-hex> --target-repo Tantrh/shulni`.
   When `gh` is unavailable, add `--offline-out <dir>`.
8. Delete the draft. Report the issue URL or the offline path.

<!-- srx:door:generated -->
