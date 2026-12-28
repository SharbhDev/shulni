# Shulni Fuzz and Miri Harnesses (`fuzz/`)

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Active Canon
* **Standard:** ASD-STE100 Issue 9

This excluded standalone package holds nine `cargo-fuzz` targets and six strict ISO `C11`/`C23` compiler fuzz harnesses.
Normal `cargo test --workspace` excludes this package so offline builds never fetch `libfuzzer-sys`.

## Rust Targets (`fuzz/Cargo.toml`)

| Target | Entry Point | Purpose |
| :--- | :--- | :--- |
| `lexer` | `fuzz_targets/lexer.rs` | Fuzzes `srx_sn::frontend::lex_token_count` for panics and hangs. |
| `parser` | `fuzz_targets/parser.rs` | Fuzzes `srx_sn::frontend::parse_module` and canonical formatter round-trips. |
| `ir_check` | `fuzz_targets/ir_check.rs` | Fuzzes `srx_sn::check_source` typed SSA IR lowering and static checks. |
| `cas_patch` | `fuzz_targets/cas_patch.rs` | Fuzzes `edit-CAS` sidecar YAML rendering, source-map parsing, and secret scrubbing. |
| `c11_emit` | `fuzz_targets/c11_emit.rs` | Fuzzes `srx_sn::c11::emit_c11` strict ISO C11 emission. |
| `wasm_emit` | `fuzz_targets/wasm_emit.rs` | Fuzzes `srx_sn::wasm::emit_wasm` linear-memory `wasm32` emission. |
| `lsp_json` | `fuzz_targets/lsp_json.rs` | Fuzzes `sn-lsp` JSON-RPC framing and request parsing. |
| `reg_bundle` | `fuzz_targets/reg_bundle.rs` | Fuzzes `sn-reg` bundle and manifest parsing. |
| `bridge_abi` | `fuzz_targets/bridge_abi.rs` | Fuzzes `sn-bridge` handle-batched FFI seam dispatch. |

## Strict ISO C11 / C23 Compiler Fuzz Harnesses (`fuzz/c11/`)

These harnesses link directly against emitted ISO C11 compiler artifacts (`wave4/stage2/*.sn` and `compiler/srx-sn`).
Every file compiles under `-std=c11 -pedantic-errors -Werror` with zero GNU extensions.

| Harness | Target Header | Checks |
| :--- | :--- | :--- |
| `fuzz_lexer.c` | `wave4/stage2/abi/lexer.h` | Byte classes, punctuation advance bounds, and polynomial hashing. |
| `fuzz_parser.c` | `wave4/stage2/abi/parser.h` | Delimiter state machine, monotonic effect masks, and secret op rules. |
| `fuzz_ir_check.c` | `wave4/stage2/abi/checker.h` | Effect subset reflexivity, keyword/crypto checks, and diagnostics. |
| `fuzz_cas_patch.c` | `wave4/stage2/abi/cas.h` | Lease verification, batch limit (`4`), and cache eviction bounds. |
| `fuzz_c11_emit.c` | `wave4/stage2/abi/emitter.h` | Type layout alignment, frame sizing, and ASCII identifier guards. |
| `fuzz_wasm_emit.c` | `compiler/srx-sn/abi/srx_sn_compiler.h` | Studio request bounds, `stage0` checks, and `guide` effect sets. |

Use `fuzz/c11/smoke_main.c` for deterministic offline UBSan checks.
Run the six harnesses with `libFuzzer` on Clang:

```sh
clang -std=c11 -pedantic-errors -Werror -fsanitize=fuzzer,address,undefined \
  -Itarget/fuzz-c11/abi target/fuzz-c11/lexer.c fuzz/c11/fuzz_lexer.c -o target/fuzz-c11/fuzz_lexer
```

Run the offline conformance smoke suite with stable Rust:

```sh
cargo test --manifest-path tests/compiler/Cargo.toml --test gates_conformance fuzz_c11_six_compiler_harnesses
```

## Run Commands

Run each target on nightly Rust with `cargo-fuzz`:

```sh
cargo +nightly fuzz run --fuzz-dir fuzz lexer -- -runs=10000000
cargo +nightly fuzz run --fuzz-dir fuzz parser -- -runs=10000000
cargo +nightly fuzz run --fuzz-dir fuzz ir_check -- -runs=10000000
cargo +nightly fuzz run --fuzz-dir fuzz cas_patch -- -runs=10000000
cargo +nightly fuzz run --fuzz-dir fuzz c11_emit -- -runs=10000000
```

Run offline deterministic tests on stable Rust:

```sh
cargo test --workspace
```

Run Miri checks on nightly Rust (matching `.github/workflows/miri.yml`):

```sh
MIRIFLAGS="-Zmiri-disable-isolation" cargo +nightly miri test -p sn-base --lib
MIRIFLAGS="-Zmiri-disable-isolation" cargo +nightly miri test -p sn-sys --lib
MIRIFLAGS="-Zmiri-disable-isolation" cargo +nightly miri test -p srx-sn --lib
```
