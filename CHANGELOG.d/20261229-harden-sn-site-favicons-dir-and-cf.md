### Fixed

* Harden `sn-site` repository favicon reads with `O_NOFOLLOW`, ancestor checks, and size caps before falling back to procedural assets.
* Upgrade `sn-site` `ensure_real_dir` to step-by-step nofollow directory creation and align `is_bidi_or_invisible` with the full Unicode `Cf` set.
