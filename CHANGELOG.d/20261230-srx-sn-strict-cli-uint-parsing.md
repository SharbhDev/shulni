### Fixed

* `srx-sn`: reject leading-zero and signed unsigned integer CLI flag values without reflecting raw inputs across `--epoch`, `--line`, `--func-index`, `--wasm-offset`, `--max-diagnostics`, `--max-frame-bytes`, `--max-sram-bytes`, `--max-tokens`, and worker numeric flags, and require at least one input path for `cas-index`.
