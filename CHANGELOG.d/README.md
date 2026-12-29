# Changelog Fragments (`CHANGELOG.d/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

Parallel workers do not edit `CHANGELOG.md` directly. Add one flat fragment file under `CHANGELOG.d/` for each change.

## File Name Rule

Name each fragment `YYYYMMDD-<slug>.md` using lowercase ASCII letters, digits, and hyphens.

## Fragment Format

```markdown
### Added

* Add one concise ASD-STE100 sentence that describes the change.
```

Allowed section headings are `### Added`, `### Changed`, `### Fixed`, `### Removed`, and `### Security`.

## Validation and Folding

* Run `cargo xtask changelog check` to validate fragment names, headings, and `CHANGELOG.md` alignment.
* Run `cargo xtask changelog fold` to move fragments into `CHANGELOG.md` under `## [Unreleased]` and remove folded files.
* Do not add merge conflict markers inside fragment files.
