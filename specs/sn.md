# Normative Specification: Shulni Compiler, SSA IR, and Edit-CAS Protocol (`srx-sn`)

* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)
* **Date:** 2026-12-21
* **Version:** `0.0.1`
* **Status:** Normative (Track B Excluded — Wave 0)
* **Standard:** ASD-STE100 Issue 9
* **Owned Crates:** `srx-sn` (excluded Track B)
* **Frozen ADRs:** [ADR-0001: Backend Tier 1 ISO C11 Floor](../adr/0001-stage1-c11.md) | [ADR-0011: Polyglot Emission](../adr/0011-c23-cpp23-polyglot-backend.md) | [Sharbh ADR-0009](https://github.com/SharbhDev/sharbh/blob/main/adr/0009-shulini.md)
* **Cross-References:** [Specs Index](./README.md) | [Core Principles](https://github.com/SharbhDev/sharbh/blob/main/principles/README.md) | [P-11 Language](https://github.com/SharbhDev/sharbh/blob/main/principles/language.md) | [Two-Track Design](../design/shulni.md) | [ADR Index](../adr/README.md) | [Workspace Rules](https://github.com/SharbhDev/sharbh/blob/main/AGENTS.md) | [llguidance Dossier](https://github.com/SharbhDev/sharbh/blob/main/dossiers/llguidance/README.md)

This document defines the Wave 0 contract for `srx-sn`, the Shulni bootstrap compiler. It covers the manifest, grammar, typed SSA IR, `edit-CAS`, CLI, and decisions `OQ-1` to `OQ-4`.

Backend Tier 1 keeps strict ISO C11 as its floor. [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) requires polyglot output in `C11 ∩ C23 ∩ C++23`.

---

## 1. Crate Boundaries and Manifest Contract (`crates/srx-sn`)

`crates/srx-sn` sits inside `[workspace].members` in root [Cargo.toml](../Cargo.toml). Workspace members share `.workspace = true` metadata where configured.

<!-- srx:sync:start:compiler_license -->
`srx-sn` inherits `Apache-2.0` from the workspace with `license.workspace = true`.
<!-- srx:sync:end:compiler_license -->

* **Manifest (`crates/srx-sn/Cargo.toml`):** Set literal fields and lints matching `crates/sn-xtask/Cargo.toml`:
  * `name = "srx-sn"`
  * `version = "0.0.1"` (matches `VERSION`; verified by `sn-xtask`)
  * `edition = "2024"`
  * `rust-version = "1.92.0"`
  * Zero external runtime crates in Wave 0 (pure Rust `std`).
  * `[lints.rust]`: `unsafe_code = "forbid"`.
  * `[lints.clippy]`: `unwrap_used = "deny"`, `expect_used = "deny"`, `await_holding_lock = "deny"`.
* **Exact Wave 0 file layout:**
  * `crates/srx-sn/src/lib.rs` — public library entry and error types.
  * `crates/srx-sn/src/main.rs` — CLI dispatcher (`fmt`, `check`, `emit-c11`, `cas-index`, `cas-patch`).
  * `crates/srx-sn/src/frontend.rs` — lexer, parser, AST types, and canonical `.sn` formatter.
  * `crates/srx-sn/src/ir.rs` — typed SSA IR, region and effect inference, public seam checks, and SCC memoization.
  * `crates/srx-sn/src/c11.rs` — strict ISO C11 emitter, hoisted state machines, source maps, and `<crate>/abi/<crate>.h` writer.
  * `crates/srx-sn/src/cas.rs` — `target/sn-cache/` sidecar store, `@fn:k` lease check, and JSONL diagnostic encoder.
  * `crates/srx-sn/tests/conformance.rs` — differential conformance and sanitizer test suite.

```mermaid
flowchart LR
    Src["Canonical .sn Source"] --> FE["frontend.rs (Lex, Parse, Fmt)"]
    FE --> IR["ir.rs (Typed SSA IR, Effects, Regions)"]
    IR --> CAS["cas.rs (target/sn-cache YAML + JSONL)"]
    IR --> C11["c11.rs (Strict ISO C11 Emitter)"]
    C11 --> Tmp["target/sn/crate/*.c (gitignored)"]
    C11 --> Abi["crate/abi/crate.h (tracked ModuleSeam)"]
    C11 --> Map["Source Maps (file, line, col, fn, body_hash)"]
```

---

## 2. Wave 0 `.sn` Grammar Subset and Canonical Formatter (`src/frontend.rs`)

Wave 0 implements a minimal expression-oriented grammar with zero macros, zero lossy implicit conversions, and zero lifetime annotations.

```text
module        := item*
item          := use_decl | const_decl | struct_decl | enum_decl | interface_decl | impl_decl | extern_decl | fn_decl
use_decl      := "pub"? "use" IDENT ("::" IDENT)+ ("as" IDENT)? ";"?
path_ident    := IDENT ("::" IDENT)*
expr_path     := IDENT ("::" ("<" type ("," type)* ","? ">" | IDENT))*
type_params   := "<" IDENT (":" path_ident)? ("," IDENT (":" path_ident)?)* ","? ">"
const_decl    := "pub"? "const" IDENT ":" type "=" expr ";"?
struct_decl   := "pub"? "struct" IDENT type_params? "{" (IDENT ":" type ("," IDENT ":" type)* ","?)? "}"
enum_decl     := "pub"? "enum" IDENT type_params? "{" (IDENT ("(" type ")")? ("," ...)* ","?)? "}"
interface_decl := "pub"? "interface" IDENT "{" ("fn" IDENT "(" params? ")" ("->" type)? effect_row? ";"?)* "}"
impl_decl     := "impl" path_ident "for" type "{" fn_decl* "}"
extern_decl   := extern_attr* "extern" "fn" IDENT "(" params? ")" ("->" type)? effect_row? ";"?
extern_attr   := "@" ("allow_secret" | "trusted_extern")
fn_decl       := fn_attr* "pub"? "fn" IDENT type_params? "(" params? ")" ("->" type)? effect_row? contract* block
fn_attr       := "@" ("crypto_leaf" | "no_trap")
effect_row    := "!" "{" (EFFECT ("," EFFECT)* ","?)? "}"
contract      := "requires" contract_expr ("else" contract_fallback_expr)?
               | "ensures" contract_expr
contract_expr := pure scalar, bool, comparison, field, and fixed-index expr (no calls, loops, if, match, borrow, ?, or float)
contract_fallback_expr := pure error-return expr; parenthesize if, match, loop, or struct literals
type          := "&" "mut"? type | "[" type ";" INT "]" | path_ident ("<" type ("," type)* ","? ">")?
block         := "{" stmt* "}"
stmt          := "let" IDENT (":" type)? "=" expr ";"?
               | IDENT ("." IDENT)* "[" expr "]" ASSIGN_OP expr ";"?
               | IDENT ("." IDENT)* ASSIGN_OP expr ";"?
               | "while" expr block
               | "for" IDENT "in" expr ".." expr block
               | "return" expr? ";"?
               | "break" ";"?
               | "continue" ";"?
               | expr ";"?
expr          := binop | unop | postfix | primary
postfix       := primary ("?" | "." IDENT ("(" args? ")")? | "[" expr "]")*
primary       := if_expr | loop_expr | match_expr | call_expr | array_lit | struct_lit
               | INT | STRING | BOOL | path_ident | "(" expr ")"
array_lit     := "[" (expr ";" INT | (expr ("," expr)* ","?)?) "]"
if_expr       := "if" expr block ("else" (if_expr | block))?
loop_expr     := "loop" block
match_expr    := "match" expr "{" (pattern "=>" expr ("," pattern "=>" expr)* ","?)? "}"
pattern       := "_" | BOOL | INT | path_ident ("(" IDENT ")")?
```

`t-v02-generics` closes `SN-DEF-001` with monomorphized generic `struct`/`enum`/`fn` lowering, turbofish `::<T>` syntax, and zero-vtable closed static `interface`/`impl` dispatch (`mono.rs`). For each file or merged package build that uses generics or interfaces, `mono.rs` reports deeply nested instantiation once with `GEN_MONO_DEPTH`. It also stops at the first of two limits, reports only that limit, and then creates no new instances: more than `4096` generic `struct`/`enum`/`fn` instances (`GEN_MONO_BUDGET`), or a generic instance or written builtin generic type with a mangled name longer than `1024` bytes (`GEN_MONO_TYPE_SIZE`). `sn.toml` manifests, deterministic multi-file module graphs, visibility checks, `::` paths, and `SHA-256` `sn.lock` lockfiles are implemented by `t-v02-modules` (`pkg-check`, `pkg-lock`, `pkg-emit-c11`). `guide.rs` `LLGUIDANCE_EBNF` mirrors this exact `frontend.rs` grammar (`SN-DEF-004` closed by `t-v01-ebnf-sync`; `Option<T>`, `Result<T, E>`, tagged enums, and `[T; N]` lowering implemented in `t-v01-real-types`).

* **Primitive types:** `Unit`, `Bool`, `U8`, `U16`, `U32`, `U64`, `I8`, `I16`, `I32`, `I64`, `F32`, `F64`, `Str`, `Bytes`.
* **Float operand rules:** `F32` and `F64` operands are valid for `+`, `-`, `*`, `/`, unary `-`, and comparisons. `%`, `&`, `|`, `^`, `<<`, `>>`, `~`, `!`, `&&`, `||`, `%=`, `&=`, `|=`, `^=`, `<<=`, and `>>=` reject float operands (`IR_FLOAT_OP`). An `if` condition, a `while` condition, and a `match` scrutinee reject float values (`IR_FLOAT_COND`). Integer-to-float conversion follows the Integer Semantics section below. A float value fails with `IR_FLOAT_TO_INT` when it flows into a type with an integer representation: an integer type, `Bool`, a unit-only enum, `Handle<T>`, `Secret<T>`, or `LockGuard`. The sinks are a `let` annotation, an assignment, a return or tail value, a call argument, a struct field, a `Some`, `Ok`, `Err`, or tagged variant payload, an array literal or repeat element, an `if` or `match` result, a `?` error payload, an array index, a `for` range bound, and a `const` initializer. The C11 emitter refuses each of these forms in a function body, and in a `const` initializer that a function body uses (`C11_FLOAT_OP`, `C11_FLOAT_COND`, `C11_FLOAT_TO_INT`). The wasm emitter refuses each float value that reaches an integer conversion (`WASM_FLOAT_TO_INT`) and a float `!` operand (`WASM_FLOAT_OP`).
* **Integer narrowing rules:** `check` tracks the value range of an integer value at the same sinks as `IR_FLOAT_TO_INT`. The Integer Semantics section below defines `IR_INT_RANGE`, `IR_INT_NARROW`, and `IR_INT_TO_FLOAT`. Both diagnostics are errors, and no backend wraps a narrowed value. An unannotated `let` of literal values has the type `U64`, or `I64` for a negative value. Both backends store it in that type. A `let` that the function does not change keeps its value range, so `let n = 7` fits `U8`. `Handle<T>` accessors return `U32`. The check skips a value whose type the IR only infers, such as another method call.
* **Name resolution rules:** `check` resolves every identifier, callee, and assignment target in a function body. An identifier is valid when it is a parameter, a local in scope, a `const`, an enum variant (bare or `Enum::Variant`), `None`, or a name that a `use` declaration binds. Other identifiers and assignment targets fail with `IR_UNKNOWN_IDENT`. A callee is valid when it is a function, an `extern fn`, a tagged enum variant, a builtin (`Some`, `Ok`, `Err`, `ct_eq`, `handle_new`, `Handle::new`), or a name that a `use` declaration binds. Other callees fail with `IR_UNKNOWN_FN`. A `let` binding is in scope after its initializer until the end of its block. A function cannot have the name `platform_trap`: its C symbol is the host trap hook, and `check` fails with `IR_RESERVED_NAME`.
* **Aggregate type rule:** An array, a struct, a tagged enum, `Option<T>`, and `Result<T, E>` convert only to the same type. An array type includes its length. `check` fails with `IR_TYPE_MISMATCH` when another type flows into a sink of `IR_FLOAT_TO_INT`, or when a compound assignment has an aggregate operand. A literal or a constructor (`[a, b]`, `Some(a)`, `Ok(a)`, `Err(a)`) has only the shape of its form. So each element and payload follows the conversion rules at its own sink. Add a type annotation to a `let` that takes its type from a leading `None`.
* **Bool conversion rule:** A `Bool` value fails with `IR_BOOL_TO_INT` when it flows into an integer type at a sink of `IR_FLOAT_TO_INT`, or when it is an operand of `+`, `-`, `*`, `/`, `%`, `<<`, `>>`, or of a compound assignment with one of these operators. Use `if` to select an integer value.
* **Effect identifiers:** `Io`, `Timer`, `Task`, `Alloc`, `BlockFfi`, `PqcKem`, `PqcSign`, `Entropy`.
* **Keywords forbidden in Wave 0:** `async`, `await`, `unsafe`, `macro`, `dyn`, `yield`, `goto`, `setjmp`.
* **Tree depth limit:** The parser rejects a tree deeper than `MAX_TREE_DEPTH = 512` levels with `SYN_NEST_DEPTH` (exit code `1`). Each expression node, statement, type node, and pair of parentheses adds one level; function-body statements, contracts, constants, and all item-level types (signature, struct field, enum payload, impl target, interface, and constant types) start at level 1. For example, the statement `1 + 1 + 1` has depth 4. Each `else if` adds 2 levels (a statement and an `if` expression), so an else-if ladder in a function body accepts at most 255 `if` keywords (1 `if` and 254 `else if`).
* **Canonical formatter rules:**
  * Indent blocks with 4 ASCII spaces. Use LF line endings and one trailing newline.
  * Sort effect identifiers alphabetically inside `! { ... }`.
  * Sort repeatable `@ident` attributes alphabetically before `pub`, `extern`, or `fn`.
  * Sort `extern` declarations after `pub` declarations and before private functions.
  * Emit deterministic UTF-8 token hashes with `SHA-256` (zero external crates in Wave 0; `BLAKE3` may replace it behind a feature flag after Wave 1).

### Integer Semantics (Normative)

This section is the single normative source for integer overflow, narrowing, sign change, and integer-to-float conversion. `principles/determinism.md` (`SN-P04`), `check`, `Backend Tier 1`, and `Backend Tier 2` follow it. A program never wraps an integer silently.

* **Value model:** `U8`, `U16`, `U32`, and `U64` hold the unsigned values `0` to `2^N - 1`. `I8`, `I16`, `I32`, and `I64` hold the two's-complement values `-2^(N-1)` to `2^(N-1) - 1`. `N` is the declared width.
* **Operation width:** `+`, `-`, `*`, `/`, and `%` compute in one integer type `W`. The compound forms `+=`, `-=`, `*=`, `/=`, and `%=` compute the same way, with the place as the left operand. A literal-only operand takes the type of the other operand. Two typed operands of one signedness compute in the wider type. Two typed operands of mixed signedness compute in the first of `I16`, `I32`, and `I64` that holds every value of both types. `U64` with a signed operand has no such type: the `U64` operand fails with `IR_INT_NARROW`. Two literal-only operands compute in `U64`, or in `I64` when one operand is negative.
* **`for` variable type:** The variable of `for i in a..b` has the type of its bounds. A literal-only bound takes the type of the other bound. Two typed bounds combine as in **Operation width**. With two literal-only bounds, `i` is a literal-only operand and takes the type of the other operand. So `i + x` on a `U8` `x` is a `U8` add that traps on overflow. Each value of `i` must be in range for that type, or `check` fails with `IR_INT_RANGE`. A body that assigns such an `i` gives it the type `U64`, or `I64` when a bound is negative.
* **`if` and `match` result type:** Each arm value has its type in the arm scope, which holds the block `let` names and the `match` binding. Typed integer arms combine as typed operands do in **Operation width**. A literal-only arm takes the type of the typed arms, so it must be in range. A nested `if` or `match` with only literal values is literal-only. When all arms are literal-only, the type is `U64`, or `I64` when one arm is negative.
* **Bit operation width:** `&`, `|`, `^`, `<<`, `>>`, and `~` give a result of one integer type, and each backend discards the bits above its width. A literal-only operand of `&`, `|`, `^`, `&=`, `|=`, or `^=` takes the type of the other operand. It must be in range, as in arithmetic, or `check` fails with `IR_INT_RANGE`, for example `x | 256` on a `U8` or `x & 255` on an `I8`. `~` flips the bits of the width, so `~k` fits when `k` fits: `~5` is `250` as a `U8` and `-6` as an `I8`. Two typed operands of `|` or `^` combine as in **Operation width**. An unsigned `&` of two typed operands has the left type; other typed pairs of `&` combine as in **Operation width**. `<<`, `>>`, and `~` have the type of their left or only operand. `>>` on a signed left operand is arithmetic: it copies the sign bit, so `x >> n` is `x / 2^n` rounded down. `>>` on an unsigned left operand is logical: it fills with zeros. A later `+`, `-`, or `*` traps at that type.
* **Overflow traps (`BinOpTrap`):** `+`, `-`, `*`, and the compound forms `+=`, `-=`, and `*=` trap when the exact result is outside `W`. The fault kinds are `AddOverflow`, `SubUnderflow`, and `MulOverflow` (`SnFaultKind` `1..=3`). Unary `-` on a signed operand traps on `MIN` (`SubUnderflow`). Unary `-` on an unsigned operand fails with `IR_INT_NARROW`. `/`, `%`, `/=`, and `%=` trap on a zero divisor and on `MIN / -1` or `MIN % -1` of `W`. `/=` also traps when the place cannot hold the quotient. `<<` and `>>` trap when the shift count is not less than the width.
* **Explicit modular arithmetic (`BinOpWrap`):** `wrap_add(a, b)`, `wrap_sub(a, b)`, and `wrap_mul(a, b)` compute modulo `2^N` at the width `W` of their operands. They never trap. Hash and mix code uses these builtins.
* **Lossless implicit conversion:** An integer value converts implicitly to a target integer type when the target holds every value of the source type: a wider type of the same signedness, or a signed type wider than an unsigned source. The sinks are the sinks of `IR_FLOAT_TO_INT` (a `let` annotation, an assignment, a return value, a call argument, a struct field, a payload, an array element, an `if` or `match` result, a `for` bound, and a `const` initializer).
* **Lossy implicit conversion is an error:** A typed value whose type the target cannot hold fails with `IR_INT_NARROW`. This covers narrowing (`U64` into `U8`) and sign change (`I32` into `U32`, `U32` into `I32`). A literal-only value outside the target range fails with `IR_INT_RANGE`, for example `let s: U8 = 300`. A mask with a non-negative operand (`x & 255`), a remainder or a quotient by a positive literal, and a right shift by a literal reduce the value range. These forms narrow a value without a diagnostic. An operator with one declared operand and one operand of unknown range, such as `w | ~3`, keeps at least the type of the declared operand. An operator or an unannotated `let` can read an `if` or `match` value. That value keeps the declared types of its arms, so `(if c { w } else { w }) | 1` computes in the type of `w`. An array index accepts every integer type.
* **Explicit conversion builtins:** `as_<t>_wrap(x)` converts `x` to the integer type `<t>` modulo `2^N`. `try_<t>(x)` returns `Some(v)` when `<t>` holds `x` and `None` otherwise. `<t>` is one of `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`, and `i64`. The builtins need no `use` declaration. A user function or `extern fn` with the same name replaces the builtin.
* **Integer-to-float conversion:** An integer converts implicitly to `F32` only when its value range lies inside `-2^24` to `2^24`, and to `F64` only when its range lies inside `-2^53` to `2^53`. Other implicit conversions fail with `IR_INT_TO_FLOAT`. `as_f32(x)` and `as_f64(x)` convert explicitly and round to nearest. A float value never converts implicitly to an integer (`IR_FLOAT_TO_INT`).
* **`@no_trap` functions:** An integer `+`, `-`, `*`, compound assignment, or unary `-` in a `@no_trap` function fails with `SN_NO_TRAP_VIOLATION` unless `check` proves that the result fits `W`. The proof uses literal bounds, masks, remainders, guards in `if`, `while`, `&&`, and `||` conditions, and `requires ... else` contracts. Use `wrap_*` for modular arithmetic.
* **Trap equivalence:** A trap is observable behaviour, but its fault kind is not. Two versions of a function that both trap on an input are equivalent on that input. A trap on one side only is a difference. This rule includes a failed `ensures` under `--contracts=trap`. A contract cannot name a trap kind, so no contract narrows this rule. A sanitizer report or a crash is not a trap. `cargo xtask sn-diff` applies this rule.
* **Contract proof:** An `ensures` claim speaks about each execution that returns. A trapping input does not return. In the default mode, `sn-verify` does not report `proved` for a reachable path that always traps; it reports `unknown`. A trap on only some inputs does not block `proved`. With `--strict-no-trap`, each `@no_trap` function must be proved. Each function with an `ensures` claim must also be free of integer overflow. The overflow proof uses the `@no_trap` proof forms and the verifier intervals, which include plain `requires` clauses. It covers each callee and the plain `requires` clauses of each call. A gap is an `OBL_OVERFLOW` obligation with the status `unknown`.
* **Backend lowering:** `Backend Tier 1` computes each trapping operation in 64-bit form through `srx_sn_tadd_u`, `srx_sn_tsub_u`, `srx_sn_tmul_u`, `srx_sn_tadd_s`, `srx_sn_tsub_s`, `srx_sn_tmul_s`, and `srx_sn_tneg_s`. These helpers compare the exact result with the bounds of `W` and never execute signed C overflow. Runtime helpers have the prefix `srx_sn_`, so they do not collide with the symbol `sn_<name>` of a user function. `Backend Tier 2` calls one shared checked helper for each operation and width, and the helper executes `unreachable` on overflow. A signed `>>` calls `srx_sn_sar_u64` in `Backend Tier 1`, which shifts only unsigned C values, and uses `i64.shr_s` in `Backend Tier 2`. When the range prover shows that a site cannot overflow, both backends emit the plain operation.

---

## 3. Typed SSA IR and Static Invariants (`src/ir.rs`)

`ir.rs` lowers parsed AST items into one typed SSA IR shared across static checks, `cas.rs`, and `c11.rs`.

| IR Type | Fields / Contract |
| :--- | :--- |
| `ModuleIr` | `module_path`, `source_hash`, `extern_attrs_hash`, `types`, `externs`, `functions`, `dep_edges`, `no_trap_fns`, `requires_guard_fns`, `trap_sites_checked` |
| `FnIr` | `id`, `name`, `origin_module`, `attrs`, `visibility`, `params`, `ret_ty`, `declared_effects`, `inferred_effects`, `contracts`, `blocks`, `frame_layout`, `body_hash`, `sig_hash` |
| `BlockId` / `ValueId` | Typed `u32` indices (never raw pointers) |
| `Ty` | Nominal scalar, struct, enum, array, slice-offset, `Result`, `Option`, or affine `Secret(KeyKind)` |
| `EffectSet` | Sorted `u16` bitset matching the 8 declared Wave 0 effect identifiers |
| `Instr` | `Const`, `Copy`, `BinOpWrap`, `BinOpTrap`, `Call`, `CallEffect`, `AllocArena`, `FieldGet`, `FieldSet`, `Tag`, `CtEq`, `Ret` |
| `Terminator` | `Jump`, `Branch`, `Switch`, `Yield`, `Trap`, `Return` |
| `RegionId` | Lexical arena slot ID (`FrameArena`, `CallerArena`, or `HeapPool` under `! {Alloc}`) |
| `FrameLayout` | `frame_bytes`, `align`, `subframe_unions[]`, `live_offsets[]` |

### Static Invariants (`SN-IR-01` through `SN-IR-05`)

* **`SN-IR-01` (Public Seam Completeness):** Every `pub fn` declares explicit parameter types, return type, and effect row. Private functions infer local arena lifetimes and intra-module effect rows.
* **`SN-IR-02` (No Effect Recursion — `G11`):** Reject direct and mutual recursion across any function with a non-empty effect row or `Yield` terminator. Reject unannotated indirect calls. Lower closures and trait dispatch through monomorphization or closed-enum defunctionalization. The `rp2350` profile also rejects pure recursion with `MCU_REC`, because the static stack budget has no bound for it (`specs/memory.md` §5).
* **`SN-IR-03` (Suspension Safety — `G12`):** Reject mutable borrows or lock guards held across any `CallEffect` or `Yield` terminator. Lower uninterruptible C calls only behind `BlockFfi`.
* **`SN-IR-04` (Typed-Secret Opacity — `SN-INV-01`, `G17.6`):** Treat `Secret<T>` as an affine `u64` `(index, generation)` handle. Reject `Clone`, `Display`, `Debug`, `Serialize`, indexing, slicing, `Eq -> Bool`, untagged `extern` escapes, and plaintext storage inside `FrameLayout`.
* **`SN-IR-05` (Bounded Incremental Check — `G1`):** Group same-module call graphs into Tarjan strongly connected components (SCCs). Memoize per-SCC `(sig_hash, inferred_effect_hash, inferred_frame_bytes)` so warm `Tier 0` checks stay at `p99 <= 100 ms` on `10k LOC` modules with zero SMT solver.
* **Linear `O(AST)` `@no_trap` Lint:** Reject trapping division, remainder, unmasked shifts, unchecked indexing, `?` mismatches, and non-`@no_trap` callees in `@no_trap` functions. Require `else <err>` on `@no_trap` `requires` clauses. Require `@trusted_extern` on `extern fn` callees inside `@no_trap` functions. Reject an integer `+`, `-`, `*`, compound assignment, or unary `-` that the range prover cannot show in range. Allow `wrap_add`, `wrap_sub`, `wrap_mul`, masked shifts, unsigned mask/modulo local bindings, and `sn_base::math::trap_*` helpers.
* **Canonical Fault Discriminants (`crates/srx-sn/src/fault.rs`):** Define `u8` `SnFaultKind` (`1..=11`). Map `1..=7` to `sn_base::math::TrapKind` (`AddOverflow`..`Bounds`). Use `8..=11` for `RequiresFailed`, `EnsuresFailed`, `InvalidState`, and `TryUnwrap`.

---

## 4. Backend Tier 1 Lowering and `ModuleSeam` Contract (`src/c11.rs`)

`c11.rs` (`sn-emit-core`) is the Backend Tier 1 emitter. Backend Tier 2 targets `wasm32`.

* **Strict ISO C11 floor (`G9`):** Use `-std=c11 -pedantic-errors -Werror` on GCC and Clang. Use `/std:c11 /W4 /WX /permissive- /fp:strict` on MSVC. Do not emit GNU extensions, `setjmp`, or `longjmp`.
* **Polyglot output:** Emit Stage 1 `.c` files and ABI headers that compile as strict ISO C11, C23, and C++23. Follow [ADR-0011](../adr/0011-c23-cpp23-polyglot-backend.md) for dialect guards and ABI rules. See [`G9`](../.srx/gates.yaml) and the [toolchain manifest](../.srx/c11-toolchains.yaml) for verification.
* **Undefined-behavior prevention:** Lower integer `+`, `-`, `*`, and unary `-` to 64-bit checked helpers that trap outside the declared width (see Integer Semantics). Lower `wrap_*` builtins to unsigned modular arithmetic. Use `memcpy` for type punning. Zero-initialize all locals. Avoid strict-aliasing casts. Pass `-ffp-contract=off` (`/fp:strict` on MSVC) for any FP module that needs cross-OS bit identity.
* **Hoisted single-shot state machines:** Lower functions with `Yield` terminators into `struct Frame_<fn>` structs. Store live arena slices as `(arena_id, offset, len)` tuples (never raw pointers across yields). Overlap disjoint sibling call sub-frames inside C11 `union` members to bound `RP2350` static SRAM. Chunk `switch` dispatch within ISO C11 §5.2.4.1 limits (`<= 1023` cases, `<= 127` block nesting).
* **No crypto in `Backend Tier 1` C11 (`G9`, `G17.3`):** Reject functions that access raw `Secret<T>` bytes, `subtle`, `zeroize`, `HostOsSlab`, or `McuStaticVault` internals. Emit only opaque `uint64_t` handle forwarding into external `-fno-lto` `.a` archives.
* **Artifact separation:**
  * Ephemeral `.c` and `.map.yaml` files go strictly under gitignored `target/sn/<crate>/`.
  * Tracked C-ABI seam headers go under `<crate>/abi/<crate>.h`.
* **`ModuleSeam` header rules (`G16`):**
  * Emit `#define SRX_ABI_VERSION 1u`. Fail closed on version mismatch.
  * Emit fixed-width `<stdint.h>` POD structs only (no Rust layout assumptions).
  * Emit `SRX_STATIC_ASSERT` checks for `sizeof` and `offsetof`. Match them with Rust `size_of` and `offset_of!` tests.
  * Use `extern "C"` guards for C ABI declarations under C++23.
  * Emit deterministic source maps `(file, line, col, fn_path, body_hash)` for trap demangling in `srx doctor` and `.srxcap`.
* **Executable `requires ... else <err>` Guards:** Emit `requires ... else <err>` checks at function entry in source order. Run them even under `--contracts=erase`. Skip `ensures` on fallback return. Run them before yielding `Frame_<fn>` dispatch.
* **Zero-Trap-Site Helper Omission:** Emit `srx_sn_trap`, `sn_platform_trap`, `<stdlib.h>`, and `<string.h>` only when a translation unit needs them.
* **Opt-In Multi-TU Platform Trap Sink (`G7`):** Default to `--trap-sink=inline` on host and `--trap-sink=platform` on `--profile rp2350`. Pack `(mod_tag_24 << 8) | fault_kind` and `(fn_tag_24 << 8) | local_idx` (`48`-bit namespace, max `255` sites per function in platform mode). Reject overflow with `C11_TRAP_SITE_LIMIT`. Emit `sn_trap_runtime.c` with `--emit-trap-shim`. Write `.map.yaml` `schema_version: 2` with per-site entries. Ship the freestanding `RP2350` `.noinit` shim in `probes/rp2350/sn_trap_rp2350.c`.

---

## 5. Harness-Side `edit-CAS` Sidecars and JSONL Diagnostics (`src/cas.rs`)

Canonical plain-text `.sn` files in Git stay authoritative. Regenerable lease sidecars live under gitignored `target/sn-cache/leases/<epoch>_<path_hash16>.yaml` (`N = 8` retained epochs). Optional derived IR cache files live under `target/sn-cache/ir/`.

* **Contracts in `Check Tier 0`:** `requires` and `ensures` accept pure `contract_expr` predicates only.
  * `result` binds only inside `ensures` on non-`Unit` functions.
  * Parameters or module constants named `result` fail with `CONTRACT_SHADOW_RESULT` when `ensures` exists.
  * Parameters read in `ensures` cannot mutate in the body (`CONTRACT_MUTATED_PARAM`).
  * Contracts on `@crypto_leaf` or touching `Secret<T>` / `ct_eq` fail with `SN_INV_01`.
  * `contract_hash` folds into `sig_hash` and stays outside `body_hash`.
* **Sidecar schema (`target/sn-cache/leases/<epoch>_<path_hash16>.yaml`):**

```yaml
schema_version: 3
hash_alg: "sha256"
prompt_epoch: 7
file_path: "src/ui.sn"
file_hash: "hex64_sha256"
extern_attrs_hash: "hex64_sha256"
functions:
  - handle: "@fn:3"
    name: "render_bar"
    span: { start_line: 38, end_line: 52, start_byte: 840, end_byte: 1210 }
    body_hash: "hex64"
    sig_hash: "hex64"
    contract_hash: "hex64"
    dep_env_hash: "hex64"
    inferred_effect_hash: "hex64"
    inferred_frame_bytes: 128
```

* **Comment-edit semantics:** Span-free canonical AST serialization preserves `body_hash` across comment or whitespace edits. Those edits still change `file_hash` and invalidate active leases.
* **Atomicity, locking, and cap:** Serialize `apply_batch_patch` with `std::fs::File::lock()` on `<cache_dir>/.lock`. Merge same-file splices in descending byte order and reject overlapping spans. Write sibling temp files and commit with atomic `rename`. Enforce a recursive `<= 50 MiB` cap (`ir/` evicted before `leases/`). Fail closed with exit code `2` on missing, evicted, or `schema_version != 3` leases.
* **Contract and extern locking (`--lock-contracts`):** Verify `extern_attrs_hash`, `contract_hash`, `inferred_effect_hash`, and `sig_hash` in memory under file lock. On drift, exit `2`, write `K-INV-12`-redacted `cas::format_diagnostic_jsonl` lines (`"h"`, `contract_change` or `capability_change`) to `stdout`, and write summary text to `stderr`.
* **Handle numbering:** Leases use the canonical source-order `@fn:k` numbering in §6.
* **Epoch-scoped lease check:** The harness maps `(prompt_epoch, "@fn:k")` to the full 5-tuple `(prompt_epoch, "@fn:k", expect_body_hash, expect_sig_hash, file_hash)`. Any mismatch fails closed with exit code `2` and emits a refreshed handle.
* **Atomic `K <= 4` batch rule:** Signature, effect, or frame changes require a signature-only planning slice (`K <= 4` functions). Apply all body edits atomically; roll back all files if any edit fails. Reject batches with `K > 4` and ask for a split refactor.

### Hash-Free JSONL Diagnostic Format (Wire Exception per `AGENTS.md` §3)

Raw hashes never enter LLM-visible JSONL lines (prevents hash hallucination on `7B`–`14B` models):

```json
{"ep":7,"h":"@fn:3","op":"err","code":"EFF_LEAK","loc":"src/ui.sn:42:5","fn":"render_bar","msg":"callee log_warn requires !{Io}","fix_kind":"signature_widening","auto_fixable":false,"requires_human_approval":true,"delta":"- pub fn render_bar(v: View) -> Frame ! {}\n+ pub fn render_bar(v: View) -> Frame ! {Io}","check_ms":14}
```

* **`fix_kind` values:** `mechanical`, `signature_widening`, `capability_change`, `contract_change`, `stale_handle`, `split_required`, `pqc_unsafe`.
* **Safety rule:** Any `pqc_unsafe`, `capability_change`, `contract_change`, or `signature_widening` suggestion sets `auto_fixable: false` and `requires_human_approval: true`.
* **Bounded diagnostic capping:** JSONL output caps at `8` diagnostics (`--max-diagnostics <n>`) and `4,096` bytes (`4 KiB`) by default. Pass `--no-diag-cap` or `--max-diagnostics 0` to disable count capping. When output exceeds either limit, `srx-sn` appends an `"op":"truncated"` sentinel record with `omitted`, `total`, `max_diagnostics`, `max_bytes`, and `note`.

---

## 6. CLI Contract (`src/main.rs`) and `cargo xtask sn`

### `srx-sn` Subcommands and Exit Codes

| Subcommand | Contract |
| :--- | :--- |
| `srx-sn fmt [--check] <path...>` | Formats `.sn` files canonically. `--check` exits `1` on diff without writes. |
| `srx-sn fix [--dry-run] [--json] <path...>` | Applies only `FixKind::Mechanical` edits atomically. Rejects signature, capability, contract, and secret edits. |
| `srx-sn check [--json] [--profile host\|rp2350] [--max-diagnostics <n>] [--no-diag-cap] <path...>` | Runs `frontend` and `ir` checks (`SN-IR-01`..`05`). `--json` emits hash-free JSONL diagnostics with `@fn:k` handles. |
| `srx-sn emit-c11 --out-dir <dir> --abi-dir <dir> [--profile host\|rp2350] [--contracts erase\|trap] [--trap-sink inline\|platform] [--emit-trap-shim] <path...>` | Emits ephemeral `.c`/`.map.yaml` v2 into `--out-dir` and `<crate>.h` into `--abi-dir`. Defaults to `--contracts=erase`; `--trap-sink` defaults to `platform` on `rp2350`. |
| `srx-sn emit-wasm --out-dir <dir> [--profile host\|rp2350] [--contracts erase\|trap] [--preset sbc-tight\|desktop-cli] <path...>` | Emits linear-memory `wasm32` `.wasm`, `WASI 0.3` `.wit`, and `.wasm.map.yaml` into `--out-dir` (`Backend Tier 2`). |
| `srx-sn pkg-check [--json] [--locked] [--profile host\|rp2350] [--max-diagnostics <n>] [--no-diag-cap] <sn.toml>` | Loads package graph, checks visibility and cycles, and validates IR under target profile. |
| `srx-sn pkg-lock [--check] <sn.toml>` | Writes or verifies deterministic `SHA-256` `sn.lock`. |
| `srx-sn pkg-emit-c11 [--locked] [--profile host\|rp2350] [--trap-sink inline\|platform] [--emit-trap-shim] --out-dir <dir> --abi-dir <dir> <sn.toml>` | Checks package, rejects `mod_tag_24` collisions, and emits strict ISO C11 plus `ModuleSeam` header. |
| `srx-sn pkg-emit-wasm --out-dir <dir> [--locked] [--profile host\|rp2350] [--contracts erase\|trap] [--preset sbc-tight\|desktop-cli] <sn.toml>` | Checks a package (with optional `sn.lock` verification) and emits `Backend Tier 2` `.wasm`/`.wit` artifacts. |
| `srx-sn cas-index [--profile host\|rp2350] --cache-dir <dir> --epoch <n> <path...>` | Rebuilds v3 lease sidecars under `--cache-dir/leases/`. |
| `srx-sn cas-patch --cache-dir <dir> --epoch <n> (--handle <@fn:k> --patch-file <path> \| --batch-manifest <json>) [--lock-contracts] [--emit-candidate <path>] [--json] [--max-diagnostics <n>] [--no-diag-cap]` | Verifies lease and optional contract lock before atomic `K <= 4` swap under file lock. `--emit-candidate` writes merged output without target edits. |
| `srx-sn map-trap (--map <path> <--symbol <sym> \| --line <n>> \| --map-dir <dir> --fault <hex> --site <hex>)` | Maps a C11 trap symbol, line, or fault/site pair to `.sn` coordinates and scrubs secrets. |
| `srx-sn stdlib-index [--max-tokens <n>]` | Prints the compact `sn-base`/`sn-sys` stdlib index and enforces the `<= 2,000`-token budget (`G15`). |
| `srx-sn guide <topic>` | Prints a pull-only YAML guide card (`<= 400` tokens) with a runnable example; exits `3` with fuzzy hint on unknown topic. |
| `srx-sn grammar-ebnf [--gbnf]` | Prints the `llguidance` Lark EBNF grammar (or `llama.cpp` GBNF with `--gbnf`) with zero forbidden keywords (`G2`). |
| `srx-sn graph [--json] <path> \| index\|export\|import --check [--depot-dir <dir>] [--format sn\|git] [--out-dir <dir>]` | Emits call-graph JSON or manages the `.srx-depot/graph-v1.shard` `BLAKE3` semantic graph (`ADR-0013`). |
| `srx-sn budget [--json] [--profile host\|rp2350] [--max-frame-bytes <n>] [--max-sram-bytes <n>] <path...>` | Emits advisory static SRAM and token estimates including `24 KiB` `CryptoArena`. |
| `srx-sn fix-plan [--json] <path>` | Emits typed non-destructive repair plan JSON. |
| `srx-sn repo-map [--json] [--seed <path>] [--max-tokens <n>] <path...>` | Builds a deterministic integer-ranked symbol map bounded by `--max-tokens`. |
| `srx-sn mcp [--cache-dir <dir>]` | Runs the zero-dependency `stdio` JSON-RPC 2.0 MCP server with `K-INV-12` secret redaction and plain-English approval summaries. |

| Exit Code | Meaning |
| :--- | :--- |
| `0` | Pass. |
| `1` | Syntax, type, effect, or contract check error. |
| `2` | Stale `edit-CAS` handle, `K > 4` rejection, or `--lock-contracts` drift. |
| `3` | CLI usage, internal, or I/O error. This includes invalid `SRX_SN_BACKEND` values and unavailable `SRX_SN_BACKEND=sn`. |

**Planned, non-normative ([ADR-0009](../adr/0009-oracle-retirement.md), Proposed):** After oracle retirement, the proposal assigns `4` and `SRX_ERR_ORACLE_RETIRED` to requests for the retired Rust backend.

### Canonical `@fn:k` Handle Numbering

`srx-sn` assigns exactly one `@fn:k` numbering for each `.sn` file. `fn_handles_from_source`, `check --json`, `cas-index`, `cas-patch`, the MCP `shulni_cas_index` and `shulni_cas_patch` tools, and the worker overlay check all use it.

* **Source order:** `k` is the zero-based index of the top-level `fn` declaration in source order, before monomorphization. Methods inside `impl` blocks and synthesized `dispatch__*` functions do not receive a handle.
* **Generic functions:** All monomorphized instances of a generic function map to the handle of their one generic source declaration. The lease span covers that source declaration, so a patch edits every instance together.
* **Lease hashes:** A non-generic lease copies the hashes of its single IR function. A generic lease hashes the sorted per-instance hashes. An uninstantiated generic lease hashes its source text, signature, and contract text.
* **Contract lock:** `--lock-contracts` compares leases by handle. It also rejects any change to `impl` or dispatch IR functions as sibling drift. A patch that adds a new instantiation changes the generic lease, so the lock rejects it as sibling drift and keeps the protocol fail-closed.
* **Package scope:** Package (`pkg-*`) handles index the merged module. Those handles do not address single-file `edit-CAS` leases.

### Standalone `sn-asset-gen` CLI and Exit Codes

`crates/sn-asset-gen` runs offline before compilation. It reads `sn.assets.toml` and writes plain `.sn` modules into `src/gen/` per [rfc-sn-asset-gen.md](../design/rfc-sn-asset-gen.md).

| Command | Contract |
| :--- | :--- |
| `sn-asset-gen <manifest-path>` | Validates `sn.assets.toml` and lowers `raw_bytes` and `csv` assets atomically into `src/gen/*.sn`. |
| `sn-asset-gen --check <manifest-path>` | Regenerates outputs in memory, compares bytes on disk, and reports orphan `.sn` files in `src/gen/`. |

| Exit Code | Meaning |
| :--- | :--- |
| `0` | Pass or up-to-date. |
| `1` | Stale, missing, or orphan output under `--check`. |
| `2` | CLI argument error (different from `srx-sn` stale `edit-CAS`). |
| `3` | Validation, security, cap, or I/O error. |

### Compiler and Workspace Tools

Shulni owns `crates/sn-xtask` under [ADR-0005](../adr/0005-trinity-authority.md). The crate does not depend on `srx-sn`.

* Run `cargo check --manifest-path crates/srx-sn/Cargo.toml` to check the Rust bootstrap compiler.
* Run `cargo test --manifest-path crates/srx-sn/Cargo.toml` to test the compiler and run conformance tests for the host.
* Run `cargo deny --config deny.toml --manifest-path crates/srx-sn/Cargo.toml check licenses bans sources` for dependency policy checks.
* Use `cargo xtask compiler` for bootstrap tasks and `cargo xtask bench` for probes. See `crates/sn-xtask/src/main.rs` for command options.

---

## 7. Resolved Wave 0 Decisions (`OQ-1` through `OQ-4`)

### `OQ-1` (Closed): `Backend Tier 1` ISO C11 Toolchain Manifest and Matrix

Define pinned compiler metadata in `.srx/c11-toolchains.yaml` (`schema_version: 1`, per-target `cc`, `version_min`, `flags`, `objdump`, and `sha256` checked via `sha256_file`):

| Target | Pinned Compiler | Flags | Sanitizers / Stack Analysis |
| :--- | :--- | :--- | :--- |
| `aarch64-apple-darwin` | Apple Clang `>= 17.0` or LLVM Clang `>= 19.0` | `-std=c11 -pedantic-errors -Werror -ffp-contract=off` | UBSan, ASan, TSan; `llvm-objdump` |
| `x86_64/aarch64-unknown-linux` | Clang `>= 19.0` and GCC `>= 14.0` | `-std=c11 -pedantic-errors -Werror -ffp-contract=off` | UBSan, ASan, TSan; MSan on Linux Clang only; `objdump` |
| `x86_64-pc-windows-msvc` | MSVC `>= 19.40` (and optional Clang-CL) | `/std:c11 /W4 /WX /permissive- /fp:strict` | No MSan/TSan on MSVC; `dumpbin` / `llvm-objdump` |
| `RP2350` (`thumbv8m.main` / `riscv32imac`) | `arm-none-eabi-gcc >= 14.2` / `riscv32-unknown-elf-gcc >= 14.2` | `-std=c11 -pedantic-errors -Werror -ffreestanding -fstack-usage` | Post-link `.su`/`.stack_sizes` `<= 256 KiB` SRAM; permissive `newlib-nano` subset |

* Note: Host developer machines lacking `arm-none-eabi-gcc`, `riscv32-unknown-elf-gcc`, or `cargo-deny` run host-only checks locally and run full cross-target matrices in CI.

### `OQ-2` (Closed): KMS `DRM_FORMAT_C8` Plane Selection

`srx-sbc` selects the SBC swapchain dynamically at startup via `drmModeGetPlane`:

1. Probe primary/overlay plane formats for `DRM_FORMAT_C8` **and** `GAMMA_LUT` / palette property support.
2. When both exist, allocate double-buffered `8-bit` indexed `DRM_FORMAT_C8` (`3.96 MiB` at `1080p`) with 14 pre-computed 256-entry LUTs.
3. Otherwise, fall back automatically to vblank-locked double-buffered `RGB565` (`7.91 MiB` at `1080p`) with dirty-rect row coalescing and scroll-copy / KMS-pan fast path.

### `OQ-3` (Closed in `2a974dc`): Wing Spelling Standardization

`brand/ICONOGRAPHY.md:33` now spells the wing `Shulini` (matching `design/shulini.md`, `adr/0009-shulini.md`, and `.srx/ste-glossary.toml`).

### `OQ-4` (Closed): `llguidance` License, Version, and Feature Gate

Verified in [llguidance Dossier](https://github.com/SharbhDev/sharbh/blob/main/dossiers/llguidance/README.md): `guidance-ai/llguidance` `v1.11.0` carries SPDX **`MIT`** and verdict **`Foundation`**. It stays strictly optional and feature-gated (`srx-llm --features local-infer`). Root [Cargo.toml](https://github.com/SharbhDev/sharbh/blob/main/Cargo.toml) defers adding `llguidance` until the Wave 0 `G2` optional-mask arm executes with MSRV `1.92.0+` and `p95 <= 50 ms` latency verification.

---

## 8. Verification Matrix (`V-SN-01` through `V-SN-10`)

| ID | Gate | Command / Check | Pass Threshold |
| :--- | :---: | :--- | :--- |
| `V-SN-01` | Track A | `cargo test --workspace` | Exit `0`, zero Track B dependency |
| `V-SN-02` | `G9` | `cargo deny --config deny.toml --manifest-path crates/srx-sn/Cargo.toml check licenses bans sources` | Exit `0`, zero `cbindgen`, zero `z3-sys` |
| `V-SN-03` | `G1` | `srx-sn check` on `10k LOC` fixture | Warm `p99 <= 100 ms`, zero SMT solver |
| `V-SN-04` | `G9` | `cargo test -p srx-sn --test conformance` | Zero sanitizer hits, zero GNU extensions, zero `setjmp`, zero erased `zeroize` in pre-strip `objdump` |
| `V-SN-05` | `G11` | `ir` recursion and indirect-call tests | Zero effect recursion, zero unannotated indirect calls |
| `V-SN-06` | `G12` | `ir` yield-borrow tests | Zero locks or mutable borrows held across `Yield` |
| `V-SN-07` | `G15` | `cas-patch` race and eviction tests | `100%` stale handles exit `2`; atomic `K <= 4` rollback; `K > 4` rejected; `<= 50 MiB` cap rebuilds cleanly |
| `V-SN-08` | `G16` | `emit-c11` ABI header test | `#define SRX_ABI_VERSION 1u`, `_Static_assert` matches Rust `size_of`/`offset_of!` |
| `V-SN-09` | `G17.6` | `SN-INV-01` negative compile tests | Rejects `Clone`, `Debug`, `Eq`, indexing, and plaintext `FrameLayout` on `Secret<T>` |
| `V-SN-10` | `OQ-1` | Compare compiler digests with `.srx/c11-toolchains.yaml` on pinned runners. | Match each pinned digest. |

---

## 9. Pure Core Standard Library (`crates/sn-base`)

`crates/sn-base` implements the zero-alloc `#![no_std]` core stdlib shared across host and MCU targets (`#![forbid(unsafe_code)]`, zero external crates).

* `src/slice.rs`: `ArenaSlice` (`16 B`, matching `srx_slice_t`) and `FrameArena<N>` bump allocator with cursor reset.
* `src/lease.rs`: ABA-safe `BufLease` `(index, generation)` handles and `SlabPool<SLOTS>` with bounded `Draining` quarantine (`G12`).
* `src/math.rs`: `SRX_ABI_VERSION = 1` and deterministic checked/wrapping 64-bit arithmetic (`TrapKind`).
* `src/crypto.rs`: `SN-INV-01` affine `Secret<T>` handle, `PqcSuiteMeta` (`24 B`, `ADR-0010`), OID/label/share validators, `encode_compsig_m_prime`, suite/profile guards (`Aes256GcmSivHostOnly` banned on `RP2350`), and the `10`-verb `PqcEngine` trait (`keygen`, `kem_encap`, `kem_decap`, `sign`, `verify`, `seal`, `open`, `wrap`, `unwrap`, `ct_eq`; `seal` omits caller-supplied nonces).
* `stdlib/sn-base/` (`sn.toml`, `sn.lock`, `src/{math,slice,lease,crypto,inline_buf,inline_str,lib}.sn`): native `.sn` stdlib package mirroring the non-CT `math`, `FrameArena256`/`ArenaSlice` (`16 B`), `SlabPool16` (`Handle<U64>`), `InlineBuf<T, N>`/`InlineStr<N>` (`CapacityError`, `SN-MEM-04`, `RP2350` `> 256 B` warning and `> 4096 B` error), and `PqcSuiteMeta`/`PqcEnvelopeHeader` (`24 B`) policy surface with zero `! {Alloc}` and strict ISO C11 UBSan parity (`t-v02-sn-stdlib`, closes `SN-DEF-005`). Full `sn_base` checks under `HostOsSlab`; `PQC_PROFILE` (`G17.4`) rejects `Aes256GcmSivHostOnly` on `McuStaticVault`, while `math`, `slice`, and `lease` pass `McuStaticVault` cleanly.

---

## 10. System Runtime Primitives (`crates/sn-sys`)

`crates/sn-sys` implements pure `#![no_std]`, zero-alloc OS and hardware primitives (`#![forbid(unsafe_code)]`, depends only on `sn-base`).

* `src/digest.rs`: FIPS 180-4 `Sha512`, RFC 2104 `hmac_sha256`, RFC 5869 `hkdf_sha256_extract`/`hkdf_sha256_expand`, and `compsig_prehash_m_prime` reusing `entropy::Sha256`.
* `src/entropy.rs`: SP 800-90B-aligned (non-validated) `RCT`/`APT` health monitor, `PCN 28` `RP2350` stepping warm-up, power-loss reseed enforcement, and forward-secret FIPS 180-4 SHA-256 conditioning.
* `src/reactor.rs`: per-core tickless `CoreReactor` (`PERIODIC_IDLE_TIMERS = 0`, `SQPOLL_ENABLED = false`), stuck-drain FD escalation, and partitioned `Net`/`Fs`/`Db` `BlockFfiPools` (`G12`).
* `src/spsc.rs`: bounded FIFO `SpscRing<T, CAP>` for `RP2350` dual-core messaging (`G11`).
* `stdlib/sn-sys/` (`sn.toml`, `sn.lock`, `src/{spsc,entropy,reactor,lib}.sn`): native `.sn` stdlib package depending on `sn_base`, mirroring `SpscRing16`, `EntropyHealth` (`PCN 28`, `RCT`/`APT`, power-loss reseed), `BlockFfiPools` (`Net`/`Fs`/`Db`), and `CoreReactor16` (`PERIODIC_IDLE_TIMERS = 0`, `SQPOLL_ENABLED = false`, stuck-drain escalation) with zero `! {Alloc}` and strict ISO C11 UBSan parity (`t-v02-sn-stdlib`, closes `SN-DEF-005`). Full `sn_sys` checks under `HostOsSlab`, while `spsc` and `reactor` pass `McuStaticVault` cleanly.

---

## 11. Wave 4 Stage 2 Pipeline and `G15` Index Sync

* `wave4/stage2/parser.sn`, `abi/parser.h`, and `parser_driver.c` verify delimiter balance, sorted effect rows, and `SN-INV-01` secret-op guards under strict ISO C11 UBSan.
* `wave4/stage2/checker.sn`, `abi/checker.h`, and `checker_driver.c` verify `SN-IR-01` public seams, `SN-IR-02` direct and mutual effect recursion (`G11`), `EFF_LEAK` effect subsets, `SN-IR-04` secret opacity (`SN-INV-01`, `G17.6`), forbidden keywords, and `Backend Tier 1` C11 crypto bans under strict ISO C11 UBSan.
* `wave4/stage2/emitter.sn`, `abi/emitter.h`, and `emitter_driver.c` verify struct layouts, disjoint sub-frame union overlapping, ISO C11 §5.2.4.1 limits (`<= 1023` cases, `<= 127` nesting), `@crypto_leaf` and `Secret<T>` field bans, and byte-identical `ModuleSeam` header prefixes for all five Stage 2 modules under strict ISO C11 UBSan.
* `wave4/stage2/cas.sn`, `abi/cas.h`, and `srx_sn_stage2.c` verify `G15` `edit-CAS` lease checks, `K <= 4` batch guards, the `50 MiB` cache cap, and `FixKind` safety policies, and link all five Stage 2 object files (`lexer.o`, `parser.o`, `checker.o`, `emitter.o`, `cas.o`) into one UBSan-clean executable.
* `crates/srx-sn/tests/conformance.rs` routes all C11 compile, link, and symbol checks through `C11Toolchain` (`SRX_SN_CC` override) across `ubuntu-latest` (Clang and GCC), `macos-latest` (Clang), and `windows-latest` (MSVC `/std:c11 /W4 /WX /permissive- /fp:strict /Brepro`) for `G8` and `G9` parity.
* `crates/srx-sn/src/guide.rs` syncs the `G15` stdlib index with live `sn-base` and `sn-sys` APIs while keeping `sn-base-crypto` within `260` tokens and the full index within `2,000` tokens.
* `srx-sn` supports bitwise operators (`&`, `|`, `^`, `<<`, `>>`, `~`) with shift traps (`>= 64`), `else if` chains, and binary-operator `SN-INV-01` checks.
* `srx-sn` exposes `graph`, `budget`, and `fix-plan` JSON commands with `K-INV-12` secret scrubbing and `256 KiB` `RP2350` SRAM checks.
* `srx-sn` supports `while`, `return`, `continue`, and local assignment statements, and rejects `Secret<T>` reassignment under `SN-INV-01`.
* `wave4/stage2/srx_sn_stage2.c` provides one unified CLI with `--self-test`, `--lex`, `--parse`, `--check`, `--verify-header`, `--cas-check`, and `--all` flags over all five linked Stage 2 objects.
* `srx-sn` splits `>>` in nested generic types, supports compound assignments (`+=` through `>>=`), and supports mutable struct field paths with `SN-INV-01` checks.
* Stage 2 `lexer.sn` adds `lex_punct_step3` for full bitwise and compound operator parity (`45` tokens), and `checker.sn` uses native bitwise operations with zero ABI drift.
* `srx-sn` supports radix (`0x`, `0b`, `0o`) and underscore integer literals, `for` range loops, and Stage 2 `TokDotDot` lexer parity (`46` tokens).

---

## 12. Planned Differential Verification and `[T1:SHULNI]` Diagnostics

**Planned, non-normative ([ADR-0008](../adr/0008-testing.md), Proposed).** These bullets describe the proposed differential test contract, not current CLI requirements.

`crates/sn-xtask/src/sn_diff.rs` provides differential verification. The proposal compares Shulni SSA IR results with strict ISO C11 output.

* **Target and compiler tags:** Every run records target triple and compiler version.
* **OS-gated `ASAN`:** Pass `ASAN_OPTIONS=detect_leaks=0` on targets without leak detection. Omit `ASAN` on `MSVC`.
* **Timeout bound:** Cap each differential test case at `10 s`.
* **`[T1:SHULNI]` reproducer:** On mismatch or timeout, emit one diagnostic block under `20` lines naming `[T1:SHULNI]`, fixture path, target triple, compiler tag, expected versus observed output, and replay command.
* **Preserved boundaries:** Keep `hook pre-tool`, `.srx/gates.yaml` (`18` primary and `7` PQC gates), and the `30` G2 tasks unchanged.

The G2 benchmark reads [bench/llm/tasks.yaml](../bench/llm/tasks.yaml). This ledger holds the `30` protected benchmark tasks.
The [release plan](../plan/README.md) counts development tasks separately. Its count does not apply to G2.

---

## 13. Content-Addressed Semantic Graph and Proof Certificates (`ADR-0013`)

`RFC-H4` ([design/graph.md](../design/graph.md)) adds pure-Rust semantic graph storage and proof-carrying depot bundles with zero external crates:

* **`GraphShardV1` (`.srx-depot/graph-v1.shard`):** Stores a flat sorted canonical shard with magic header `SRX-GRAPH-V1`, `schema_ver = 1`, `root_blake3`, and up to `16,384` `GraphNodeV1` records (`16 MiB` max). Reads and writes enforce `O_NOFOLLOW` and atomic mode `0600`.
* **`GraphNodeV1`:** Holds `node_blake3`, `kind` (`Module | Fn | Type | Contract | Proof | Decision`), `name`, optional `source_path`, `ir_bytes`, `effect_row`, `contract_digests`, optional `proof_receipt_blake3`, and `parent_nodes`.
* **Generated views (`srx-sn graph export|import --check`):** Projects byte-deterministic `.sn` and Git views. Git exports preserve each `Module` `source_path` layout and fall back to `<module>.sn`. Imports reject drift, BiDi controls, and Unicode Tag characters (`SN-ASSURE-01`).
* **`ProofCertificateV1` (`.srx-depot/proofs/`):** Packages canonical TOML records (`schema_ver = 1`) holding `artifact_blake3_hex`, `graph_root_blake3_hex`, mandatory `check_tier0_passed = true`, `effect_row`, all six `SN-ASSURE-01..06` receipts, optional async `cvc5_witness_blake3_hex`, and scrubbed `summary`.
* **Interop seams:** `worker.rs` exposes `graph_summary` inside `lsp_query`, `sn-lsp` exposes `sn-lsp.graphSummary`, and `sn-bridge` exports `PROOF_WIT_CONTRACT_V2` (`"sharbh:core@2.0.0"`) and `ProofBundleRef`.
