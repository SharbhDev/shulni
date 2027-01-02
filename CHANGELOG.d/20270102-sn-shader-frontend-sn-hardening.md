### Fixed

- Reject empty `struct Uniforms`, duplicate uniform fields or parameters, leading-zero loop bounds, nested `for` loops, induction variable mutation, and direct calls to `fragment` in the Phase-2 `.sn` frontend.
- Scrub untrusted identifiers in Phase-2 `.sn` frontend diagnostics with `scrub_terminal_text` so `K-INV-12` secrets do not leak.
