### Changed

* Extract canonical `pn_web::NX_COMPONENTS_CSS` into locked verbatim `assets/nx.<sha12>.css` across `sn-site` output (`1104b91ba98b`).
* Pin `pn-web` to `Tantrh/prangri@47c807a4` and enforce `EXPECTED_NX_CSS_SHA256` with a `12288` B gzip cap.
* Link `assets/nx.<sha12>.css` after `assets/themes.<sha12>.css` and remove duplicate widget normalizers from `base.css`.
