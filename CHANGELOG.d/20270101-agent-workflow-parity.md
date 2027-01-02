### Added

* Add the `/recast` door for clean-room upstream studies and bundle verification.
* Add the `/promote` door that audits landed commits and advances the Sharbh submodule pin.
* Add `cargo xtask hook pre-push` to block deletion and non-fast-forward pushes of `main`.

### Changed

* Extend the `/brainstorm`, `/map`, `/hyperplan`, `/report`, `/scout`, and `/ship` doors to the full Sharbh workflow.

### Fixed

* Keep the `srx-flow` exit code in `cargo xtask flow` so that `/fix` can detect a private security report.
