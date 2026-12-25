### Added

* Add multi-segment `use` paths (`a::b::c`) and block-bodied `let-if` desugaring in `wave4/selfhost/src/parse.sn` with zero new functions (`127/128` total).
* Add field-borrow validation and root-variable alias tracking (`&s.field`, `&mut s.field`) in `wave4/selfhost/src/check.sn`.
* Add Stage 2 samples `58`–`60` (`60` total) with Tier 1 C11+UBSan and Tier 2 WASM digest parity.
* Add `run_multi_kernel` and verbatim Stage 2 self-compilation plus strict C11+UBSan harnesses for `sn-sys/{spsc,entropy}.sn`, `sharbh-core/pty.sn`, and `prangri-core/{widgets,sbc}.sn` (`27` verbatim production files, `10/10` `prangri-core`).
