//! `G15` compact stdlib index and `G2` `llguidance` Lark EBNF exporter (`specs/sn.md` §6).

/// Hard token budget for the `G15` `sn-base`/`sn-sys` LLM stdlib index.
pub const MAX_STDLIB_INDEX_TOKENS: usize = 2000;

/// Hard token budget for the `sn-base::crypto` summary (`design/shulni.md` §4).
pub const MAX_CRYPTO_INDEX_TOKENS: usize = 260;

/// Hard token budget for each pull-only `srx-sn guide <topic>` card (`G15`).
pub const MAX_GUIDE_CARD_TOKENS: usize = 400;

/// Supported pull-only `srx-sn guide <topic>` topics.
pub const GUIDE_TOPICS: [&str; 9] = [
    "base", "slice", "lease", "math", "crypto", "sys", "entropy", "reactor", "spsc",
];

/// Wave 0 effects declared by `frontend::Effect`.
pub const REQUIRED_EFFECTS: [&str; 8] = [
    "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer",
];

/// Keywords prohibited in Shulni (`.sn`) source and grammars.
pub const FORBIDDEN_KEYWORDS: [&str; 8] = [
    "async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp",
];

const CRYPTO_INDEX_LINES: &[&str] = &[
    "sn-base-crypto:",
    "  suite: [X25519MlKem768, XWing, MlDsa65Ed25519Sha512, SlhDsaVerifyOnly, XChaCha20Poly1305, Aes256GcmSivHostOnly]",
    "  guard: \"SN-INV-01 Secret<T> affine; bans Aes256GcmSivHostOnly on RP2350\"",
    "  verbs: [keygen, kem_encap, kem_decap, sign, verify, seal, open, wrap, unwrap, ct_eq]",
    "  note: \"seal omits nonce; Backend Tier 1 C11 rejects @crypto_leaf\"",
];

const STDLIB_INDEX_PREFIX: &str = "\
schema_version: 1
lang: shulni
ext: .sn
primitives: [Unit, Bool, U8, U16, U32, U64, I8, I16, I32, I64, F32, F64, Str, Bytes, ArenaSlice, Option<T>, Result<T, E>, Handle<T>, LockGuard, \"[T; N]\", Secret<T>]
effects:
  non_yielding: [Alloc, Entropy, PqcKem, PqcSign]
  yielding: [BlockFfi, Io, Task, Timer]
rules:
  pure_fn: \"pub fn add(x: U32, y: U32) -> U32 ! {} { x + y }\"
  effect_fn: \"@no_trap pub fn read_id(fd: U32) -> U32 ! {Io} requires fd > 0 else 0 ensures result >= 0 { fd }\"
  effect_rule: \"Use ! {} when pure or list only declared effects inside ! {...} before { body }\"
  borrows_rule: \"Keep &T and &mut T on pure (! {}) fns; yielding fns take values or Handle<T> (SN-MEM-02)\"
  state_rule: \"Pass mutable state as fn params (e.g. r: &mut SpscRing16) or local let bindings; declare every variable\"
  bindings_rule: \"All let bindings are mutable by default: let x: U64 = 0\"
  unit_rule: \"Use empty body or bare return for -> Unit; return Result<U32, E> with Ok(0) for status\"
  contracts_rule: \"Put requires/ensures after ! {...} before { body } using pure expressions without calls; bind result only in ensures\"
  extern_rule: \"Declare bodyless extern fn; Secret<T> params or returns require @allow_secret immediately before extern fn\"
  imports_rule: \"Standalone .sn files need no use; builtins (primitives, FrameArena, SlabPool, ct_eq) and effects need no use; import exact sn_base::* or sn_sys::* item paths one per line (e.g. use sn_base::math::trap_add_u64)\"
  methods_rule: \"Use free fns or match; only Handle<T> has .index(), .generation(), and .is_valid()\"
  no_trap_rule: \"Mark @no_trap only when every callee is @no_trap\"
  int_rule: \"+ - * trap on overflow; use wrap_add/sub/mul for modular math, try_<int> or as_<int>_wrap to narrow\"
  types_rule: \"Declare small local struct/enum helpers when no listed stdlib item matches\"
  forbidden: [async, await, unsafe, macro, dyn, yield, goto, setjmp]
  secrets: \"SN-INV-01: Secret<T> bans Clone, Debug, Eq, indexing; use ct_eq and zeroize; Secret wrappers return Bool or U64; Backend Tier 1 C11 rejects @crypto_leaf\"
helpers:
  sn-base:
    - \"stdlib/sn-base\"
    - \"slice: ArenaSlice, FrameArena256, SliceError(OutOfMemory|WrongArena|OutOfBounds|SizeOverflow), arr_get, slice_get, arena_new, arena_alloc_zeroed, arena_read_byte, arena_write_byte, arena_reset\"
    - \"lease: SlabPool16, LeaseError(SlabExhausted|StaleGeneration|InvalidSlot|NotLive|NotDraining), LeaseState(Free|Live|Draining), slab_new, slab_acquire, slab_begin_drain, slab_complete_drain, slab_release_live\"
    - \"math: SRX_ABI_VERSION, U64_MAX, U32_MAX, TrapKind(AddOverflow|SubUnderflow|MulOverflow|DivByZero|DivOverflow), trap_add_u64, trap_sub_u64, trap_mul_u64, trap_div_u64, trap_rem_u64, wrap_add_u64, wrap_sub_u64, wrap_mul_u64\"
    - \"crypto: CryptoSuite, TargetProfile(Host|McuRp2350), CryptoError(InvalidDomainTag|BufferTooSmall|VerificationFailed|EntropyFault|VaultExhausted|McuSuiteForbidden|DowngradeRejected|InvalidHandle|InvalidEnvelopeVersion), PqcEnvelopeHeader, validate_suite_for_profile, ct_eq_bytes\"
  sn-sys:
    - \"stdlib/sn-sys\"
    - \"entropy: EntropyHealth, SiliconStepping, entropy_new, entropy_is_ready\"
    - \"digest: Rust host module; .sn keeps existing hash fields\"
    - \"sha3: Rust host module; .sn keeps existing hash fields\"
    - \"reactor: CoreReactor16, BlockFfiPools, IdleWaitMode(WfiWfeTickless|EpollKqueueIocpWait), BlockPoolKind(Net|Fs|Db), ReactorError, PERIODIC_IDLE_TIMERS=0, SQPOLL_ENABLED=false\"
    - \"spsc: SpscRing16, RingError(RingFull), SPSC_RING_16_CAP, spsc_new, spsc_push, spsc_pop, spsc_len, spsc_is_empty, spsc_is_full\"
    - \"tier1_excluded: aead, dtn, ed25519, mldsa65, mlkem768, slhdsa, vault (McuStaticVault), x25519 (external -fno-lto)\"
";

const LLGUIDANCE_EBNF: &str = r#"// Shulni (.sn) Wave 0-4 Lark EBNF grammar for llguidance (G2).
// Synced 1:1 with crates/srx-sn/src/frontend.rs (includes modules, generics, and interfaces).
start: item*

item: use_def | const_def | struct_def | enum_def | interface_def | impl_def | extern_fn_def | fn_def
fn_attr: "@" ("crypto_leaf" | "no_trap")
extern_attr: "@" ("allow_secret" | "trusted_extern" | "no_trap")
vis: "pub"

use_def: vis? "use" mod_path ("as" IDENT)? ";"?
mod_path: IDENT ("::" IDENT)+
path_ident: IDENT ("::" IDENT)*
expr_path: IDENT ("::" ("<" type_list ">" | IDENT))*

type_params: "<" type_param ("," type_param)* ","? ">"
type_param: "const"? IDENT (":" path_ident)?

const_def: vis? "const" IDENT ":" type_expr "=" expr ";"?

struct_def: vis? "struct" IDENT type_params? "{" field_list? "}"
field_list: field ("," field)* ","?
field: IDENT ":" type_expr

enum_def: vis? "enum" IDENT type_params? "{" variant_list? "}"
variant_list: variant ("," variant)* ","?
variant: IDENT ("(" type_expr ")")?

interface_def: vis? "interface" IDENT "{" interface_method* "}"
interface_method: "fn" IDENT "(" param_list? ")" ("->" type_expr)? effect_clause? ";"?
impl_def: "impl" path_ident "for" type_expr "{" fn_def* "}"

extern_fn_def: extern_attr* "extern" "fn" IDENT "(" param_list? ")" ("->" type_expr)? effect_clause? ";"?
fn_def: fn_attr* vis? "fn" IDENT type_params? "(" param_list? ")" ("->" type_expr)? effect_clause? contract* block

param_list: param ("," param)* ","?
param: IDENT ":" type_expr

effect_clause: "!" "{" effect_list? "}"
effect_list: EFFECT ("," EFFECT)* ","?
EFFECT: "Alloc" | "BlockFfi" | "Entropy" | "Io" | "PqcKem" | "PqcSign" | "Task" | "Timer"

contract: "requires" contract_expr ("else" contract_fallback_expr)?
        | "ensures" contract_expr
contract_expr: c_logic_or
c_logic_or: c_logic_and ("||" c_logic_and)*
c_logic_and: c_equality ("&&" c_equality)*
c_equality: c_comparison (("==" | "!=") c_comparison)*
c_comparison: c_bit_or (("<" | "<=" | ">" | ">=") c_bit_or)*
c_bit_or: c_bit_xor ("|" c_bit_xor)*
c_bit_xor: c_bit_and ("^" c_bit_and)*
c_bit_and: c_shift ("&" c_shift)*
c_shift: c_additive (("<<" | ">>") c_additive)*
c_additive: c_multiplicative (("+" | "-") c_multiplicative)*
c_multiplicative: c_unary (("*" | "/" | "%") c_unary)*
c_unary: ("-" | "!" | "~") c_unary | c_postfix
c_postfix: c_primary (field_suffix | c_index_suffix)*
c_index_suffix: "[" contract_expr "]"
c_primary: INT | STRING | "true" | "false" | path_ident | "(" contract_expr ")"

contract_fallback_expr: cf_logic_or
cf_logic_or: cf_logic_and ("||" cf_logic_and)*
cf_logic_and: cf_equality ("&&" cf_equality)*
cf_equality: cf_comparison (("==" | "!=") cf_comparison)*
cf_comparison: cf_bit_or (("<" | "<=" | ">" | ">=") cf_bit_or)*
cf_bit_or: cf_bit_xor ("|" cf_bit_xor)*
cf_bit_xor: cf_bit_and ("^" cf_bit_and)*
cf_bit_and: cf_shift ("&" cf_shift)*
cf_shift: cf_additive (("<<" | ">>") cf_additive)*
cf_additive: cf_multiplicative (("+" | "-") cf_multiplicative)*
cf_multiplicative: cf_unary (("*" | "/" | "%") cf_unary)*
cf_unary: ("-" | "!" | "~") cf_unary | cf_postfix
cf_postfix: cf_primary (field_suffix | cf_index_suffix)*
cf_index_suffix: "[" contract_fallback_expr "]"
cf_primary: INT | STRING | "true" | "false" | call_expr | array_lit | path_ident | "(" expr ")"

type_expr: "&" "mut"? type_expr
         | "[" type_expr ";" (INT | IDENT) "]"
         | path_ident ("<" type_list ">")?
type_arg: type_expr | INT
type_list: type_arg ("," type_arg)* ","?

block: "{" stmt* "}"
stmt: let_stmt | index_assign_stmt | assign_stmt | while_stmt | for_stmt | return_stmt | break_stmt | continue_stmt | expr_stmt
let_stmt: "let" IDENT (":" type_expr)? "=" expr ";"?
index_assign_stmt: IDENT ("." IDENT)* "[" expr "]" ASSIGN_OP expr ";"?
assign_stmt: IDENT ("." IDENT)* ASSIGN_OP expr ";"?
ASSIGN_OP: "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>="
while_stmt: "while" expr block
for_stmt: "for" IDENT "in" expr ".." expr block
return_stmt: "return" expr? ";"?
break_stmt: "break" ";"?
continue_stmt: "continue" ";"?
expr_stmt: expr ";"?

expr: logic_or
logic_or: logic_and ("||" logic_and)*
logic_and: equality ("&&" equality)*
equality: comparison (("==" | "!=") comparison)*
comparison: bit_or (("<" | "<=" | ">" | ">=") bit_or)*
bit_or: bit_xor ("|" bit_xor)*
bit_xor: bit_and ("^" bit_and)*
bit_and: shift ("&" shift)*
shift: additive (("<<" | ">>") additive)*
additive: multiplicative (("+" | "-") multiplicative)*
multiplicative: unary (("*" | "/" | "%") unary)*
unary: ("-" | "!" | "~" | "&" "mut"?) unary | postfix

postfix: primary (try_suffix | method_suffix | field_suffix | index_suffix)*
try_suffix: "?"
method_suffix: "." IDENT "(" arg_list? ")"
field_suffix: "." IDENT
index_suffix: "[" expr "]"

primary: if_expr
       | loop_expr
       | match_expr
       | call_expr
       | array_lit
       | struct_lit
       | INT
       | STRING
       | BOOL
       | path_ident
       | "(" expr ")"

call_expr: expr_path "(" arg_list? ")"
array_lit: "[" (expr ";" (INT | IDENT) | arg_list?) "]"
arg_list: expr ("," expr)* ","?

if_expr: "if" expr block ("else" (if_expr | block))?
loop_expr: "loop" block
match_expr: "match" expr "{" match_arm_list? "}"
match_arm_list: match_arm ("," match_arm)* ","?
match_arm: pattern "=>" expr
pattern: "_" | BOOL | INT | path_ident ("(" IDENT ")")?
struct_lit: expr_path "{" field_init_list? "}"
field_init_list: field_init ("," field_init)* ","?
field_init: IDENT ":" expr

BOOL: "true" | "false"
IDENT: /[A-Za-z_][A-Za-z0-9_]*/
INT: /0[xX][0-9A-Fa-f_]+|0[bB][01_]+|0[oO][0-7_]+|[0-9][0-9_]*/
STRING: /"([^"\\]|\\.)*"/
COMMENT: /\/\/[^\n]*/

%import common.WS
%ignore WS
%ignore COMMENT
"#;

/// Conservative BPE-safe token estimator returning `max(subword_tokens, bytes.div_ceil(4))`.
pub fn estimate_token_count(text: &str) -> usize {
    let mut subwords = 0usize;
    let mut in_word = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if !in_word {
                subwords += 1;
                in_word = true;
            }
        } else {
            in_word = false;
            if !ch.is_whitespace() {
                subwords += 1;
            }
        }
    }
    let byte_est = text.len().div_ceil(4);
    subwords.max(byte_est)
}

/// Renders the deterministic, compact `G15` `sn-base`/`sn-sys` stdlib index YAML.
pub fn render_stdlib_index() -> String {
    let mut out = String::from(STDLIB_INDEX_PREFIX);
    out.push_str(&render_crypto_index());
    out
}

/// Renders the compact `sn-base::crypto` summary capped at [`MAX_CRYPTO_INDEX_TOKENS`].
pub fn render_crypto_index() -> String {
    let mut out = CRYPTO_INDEX_LINES.join("\n");
    out.push('\n');
    out
}

/// Validates schema header, effect coverage, `SN-INV-01` presence, and token budget.
pub fn validate_stdlib_index(text: &str, max_tokens: usize) -> Result<usize, String> {
    if !text.contains("schema_version: 1") {
        return Err("Stdlib index missing 'schema_version: 1'.".to_owned());
    }
    if !text.contains("SN-INV-01") {
        return Err("Stdlib index missing 'SN-INV-01' secret-opacity rule.".to_owned());
    }
    for eff in REQUIRED_EFFECTS {
        if !text.contains(eff) {
            return Err(format!("Stdlib index missing effect '{eff}'."));
        }
    }
    let tokens = estimate_token_count(text);
    if tokens > max_tokens {
        return Err(format!(
            "Stdlib index exceeds token budget: estimated {tokens} > max {max_tokens}."
        ));
    }
    Ok(tokens)
}

/// Returns the deterministic `llguidance`-compatible Lark EBNF grammar for Shulni (`.sn`).
pub fn render_llguidance_ebnf() -> &'static str {
    LLGUIDANCE_EBNF
}

const LLAMA_GBNF: &str = r#"# Shulni (.sn) Wave 0-4 GBNF grammar for llama.cpp / llama-server (G2).
# Synced with crates/srx-sn/src/frontend.rs and LLGUIDANCE_EBNF.
# Enforces explicit ! { ... } effects, single-path use, no `let mut`, and no tuples.
root ::= "```sn\n" ws item+ ws "```" "\n"?

ws ::= [ \t\r\n]{0,32}
ws1 ::= [ \t\r\n]{1,32}
hws ::= [ \t]{0,16}
hws1 ::= [ \t]{1,16}
stmt-sep ::= hws (";" ws | "\n" ws)

item ::= (use-def | const-def | struct-def | enum-def | interface-def | impl-def | extern-fn-def | fn-def) ws
fn-attrs ::= ("@crypto_leaf" ws ("@no_trap" ws)? | "@no_trap" ws ("@crypto_leaf" ws)?)?
extern-attrs ::= ("@allow_secret" ws)? ("@trusted_extern" ws)? ("@no_trap" ws)?
vis ::= "pub" ws1

use-def ::= vis? "use" ws1 mod-path (ws1 "as" ws1 ident)? stmt-sep
mod-path ::= use-item "::" use-item ("::" use-item)? ("::" use-item)? ("::" use-item)?
use-item ::= "U" ("n" ("i" ([A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-hj-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-mo-z0-9_] [A-Za-z0-9_]{0,40} | "") | "H" ("a" ("n" ("d" ("l" ([A-Za-df-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-km-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-ce-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-mo-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Zb-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-GI-TV-Za-z_] [A-Za-z0-9_]{0,47}
path-ident ::= ident ("::" ident)*
val-ident ::= "U" ("n" ("i" ([A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-hj-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-mo-z0-9_] [A-Za-z0-9_]{0,40} | "") | "l" ("e" ("t" ("m" ("u" ([A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-tv-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-ln-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-df-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-TV-Za-km-z_] [A-Za-z0-9_]{0,47}
val-path ::= val-ident ("::" ident)? ("::" ident)? ("::" ident)? ("::" ident)?
expr-path ::= val-ident ("::" ("<" ws type-list ws ">" | ident))? ("::" ("<" ws type-list ws ">" | ident))? ("::" ("<" ws type-list ws ">" | ident))?

type-params ::= "<" ws type-param (ws "," ws type-param)* (ws ",")? ws ">"
type-param ::= ("const" hws1)? type-ident (hws ":" hws type-path)?

const-def ::= vis? "const" ws1 ident ws ":" ws type-expr ws "=" ws expr stmt-sep

struct-def ::= vis? "struct" hws1 type-ident hws type-params? ws "{" ws field-list? ws "}"
field-list ::= field (ws "," ws field)* (ws ",")?
field ::= ident ws ":" ws type-expr

enum-def ::= vis? "enum" hws1 type-ident hws type-params? ws "{" ws variant-list? ws "}"
variant-list ::= variant (ws "," ws variant)* (ws ",")?
variant ::= ident (ws "(" ws type-expr ws ")")?

interface-def ::= vis? "interface" hws1 type-ident ws "{" ws (interface-method ws)* ws "}"
interface-method ::= "fn" ws1 ident ws "(" ws param-list? ws ")" (ws "->" ws type-expr)? (ws effect-clause)? ws ";"?
impl-def ::= "impl" hws1 type-path hws1 "for" hws1 type-expr ws "{" ws (fn-def ws)* ws "}"

extern-fn-def ::= extern-attrs "extern" ws1 "fn" ws1 ident ws "(" ws param-list? ws ")" (ws "->" ws type-expr)? (ws effect-clause)? stmt-sep
fn-def ::= fn-attrs vis? "fn" ws1 ident ws type-params? ws "(" ws param-list? ws ")" (ws "->" ws type-expr)? ws effect-clause (ws contract)* ws block

param-list ::= param (ws "," ws param)* (ws ",")?
param ::= ident ws ":" ws type-expr

effect-clause ::= "!" ws "{" ws effect-list? ws "}"
effect-list ::= effect (ws "," ws effect)* (ws ",")?
effect ::= "Alloc" | "BlockFfi" | "Entropy" | "Io" | "PqcKem" | "PqcSign" | "Task" | "Timer"

contract ::= "requires" ws1 contract-expr (ws1 "else" ws1 contract-fallback-expr)? | "ensures" ws1 contract-expr
contract-expr ::= c-logic-or
c-logic-or ::= c-logic-and (ws "||" ws c-logic-and)*
c-logic-and ::= c-equality (ws "&&" ws c-equality)*
c-equality ::= c-comparison (ws ("==" | "!=") ws c-comparison)*
c-comparison ::= c-bit-or (ws ("<=" | ">=" | "<" | ">") ws c-bit-or)*
c-bit-or ::= c-bit-xor (ws "|" ws c-bit-xor)*
c-bit-xor ::= c-bit-and (ws "^" ws c-bit-and)*
c-bit-and ::= c-shift (ws "&" ws c-shift)*
c-shift ::= c-additive (ws ("<<" | ">>") ws c-additive)*
c-additive ::= c-multiplicative (ws ("+" | "-") ws c-multiplicative)*
c-multiplicative ::= c-unary (ws ("*" | "/" | "%") ws c-unary)*
c-unary ::= ("-" | "!" | "~") ws c-unary | c-postfix
c-postfix ::= c-primary (ws (field-suffix | c-index-suffix))*
c-index-suffix ::= "[" ws contract-expr ws "]"
c-primary ::= int | string | bool | path-ident | "(" ws contract-expr ws ")"

contract-fallback-expr ::= cf-logic-or
cf-logic-or ::= cf-logic-and (ws "||" ws cf-logic-and)*
cf-logic-and ::= cf-equality (ws "&&" ws cf-equality)*
cf-equality ::= cf-comparison (ws ("==" | "!=") ws cf-comparison)*
cf-comparison ::= cf-bit-or (ws ("<=" | ">=" | "<" | ">") ws cf-bit-or)*
cf-bit-or ::= cf-bit-xor (ws "|" ws cf-bit-xor)*
cf-bit-xor ::= cf-bit-and (ws "^" ws cf-bit-and)*
cf-bit-and ::= cf-shift (ws "&" ws cf-shift)*
cf-shift ::= cf-additive (ws ("<<" | ">>") ws cf-additive)*
cf-additive ::= cf-multiplicative (ws ("+" | "-") ws cf-multiplicative)*
cf-multiplicative ::= cf-unary (ws ("*" | "/" | "%") ws cf-unary)*
cf-unary ::= ("-" | "!" | "~") ws cf-unary | cf-postfix
cf-postfix ::= cf-primary (ws (field-suffix | cf-index-suffix))*
cf-index-suffix ::= "[" ws contract-fallback-expr ws "]"
cf-primary ::= int | string | bool | call-expr | array-lit | path-ident | "(" ws expr ws ")"

type-expr ::= "&" hws ("mut" hws1)? type-expr | "[" ws type-expr ws ";" ws (int | type-ident | ident) ws "]" | type-path (hws "<" ws type-list ws ">")?
type-arg ::= type-expr | int
type-list ::= type-arg (ws "," ws type-arg)* (ws ",")?

block ::= "{" ws (stmt (stmt-sep stmt)* (hws ";")?)? ws "}"
stmt ::= let-stmt | index-assign-stmt | assign-stmt | while-stmt | for-stmt | return-stmt | break-stmt | continue-stmt | expr-stmt
let-stmt ::= "let" hws1 let-name (hws ":" hws type-expr)? hws "=" ws expr
let-name ::= "m" ("u" ([A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-tv-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-ln-z_] [A-Za-z0-9_]{0,47}
assign-ident ::= "l" ("e" ("t" ("m" ("u" ([A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-tv-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-ln-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-su-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-df-z0-9_] [A-Za-z0-9_]{0,40} | "") | [A-Za-km-z_] [A-Za-z0-9_]{0,47}
index-assign-stmt ::= assign-ident ("." ident)* hws "[" ws expr ws "]" hws assign-op ws expr
assign-stmt ::= assign-ident ("." ident)* hws assign-op ws expr
assign-op ::= "<<=" | ">>=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "="
while-stmt ::= "while" ws1 ns-expr ws block
for-stmt ::= "for" ws1 ident ws1 "in" ws1 ns-expr ws ".." ws ns-expr ws block
return-stmt ::= "return" (hws1 expr)?
break-stmt ::= "break"
continue-stmt ::= "continue"
expr-stmt ::= expr

expr ::= logic-or
logic-or ::= logic-and (ws "||" ws logic-and)*
logic-and ::= equality (ws "&&" ws equality)*
equality ::= comparison (ws ("==" | "!=") ws comparison)*
comparison ::= bit-or (ws ("<=" | ">=" | "<" | ">") ws bit-or)*
bit-or ::= bit-xor (ws "|" ws bit-xor)*
bit-xor ::= bit-and (ws "^" ws bit-and)*
bit-and ::= shift (ws "&" ws shift)*
shift ::= additive (ws ("<<" | ">>") ws additive)*
additive ::= multiplicative (ws ("+" | "-") ws multiplicative)*
multiplicative ::= unary (ws ("*" | "/" | "%") ws unary)*
unary ::= ("-" | "!" | "~" | "&" ws ("mut" ws1)?) ws unary | postfix

postfix ::= primary (ws (try-suffix | method-suffix | field-suffix | index-suffix))*
try-suffix ::= "?"
method-suffix ::= "." ("index" | "generation" | "is_valid") ws "(" ws ")"
field-suffix ::= "." ident
index-suffix ::= "[" ws expr ws "]"

primary ::= if-expr | loop-expr | match-expr | call-expr | array-lit | struct-lit | int | string | bool | val-path | "(" ws expr ws ")"

ns-expr ::= ns-logic-or
ns-logic-or ::= ns-logic-and (ws "||" ws ns-logic-and)*
ns-logic-and ::= ns-equality (ws "&&" ws ns-equality)*
ns-equality ::= ns-comparison (ws ("==" | "!=") ws ns-comparison)*
ns-comparison ::= ns-bit-or (ws ("<=" | ">=" | "<" | ">") ws ns-bit-or)*
ns-bit-or ::= ns-bit-xor (ws "|" ws ns-bit-xor)*
ns-bit-xor ::= ns-bit-and (ws "^" ws ns-bit-and)*
ns-bit-and ::= ns-shift (ws "&" ws ns-shift)*
ns-shift ::= ns-additive (ws ("<<" | ">>") ws ns-additive)*
ns-additive ::= ns-multiplicative (ws ("+" | "-") ws ns-multiplicative)*
ns-multiplicative ::= ns-unary (ws ("*" | "/" | "%") ws ns-unary)*
ns-unary ::= ("-" | "!" | "~" | "&" ws ("mut" ws1)?) ws ns-unary | ns-postfix
ns-postfix ::= ns-primary (ws (try-suffix | method-suffix | field-suffix | index-suffix))*
ns-primary ::= call-expr | array-lit | int | string | bool | val-path | "(" ws expr ws ")"

call-expr ::= expr-path ws "(" ws arg-list? ws ")"
array-lit ::= "[" ws (expr ws ";" ws (int | ident) | arg-list?) ws "]"
arg-list ::= expr (ws "," ws expr)* (ws ",")?

if-expr ::= "if" ws1 ns-expr ws block (ws "else" ws (if-expr | block))?
loop-expr ::= "loop" ws block
match-expr ::= "match" ws1 ns-expr ws "{" ws match-arm-list? ws "}"
match-arm-list ::= match-arm (ws "," ws match-arm)* (ws ",")?
match-arm ::= pattern ws "=>" ws expr
pattern ::= "_" | bool | int | path-ident (ws "(" ws ident ws ")")?
struct-path ::= (ident "::")* type-ident ("::" "<" ws type-list ws ">")?
struct-lit ::= struct-path ws "{" ws field-init-list? ws "}"
field-init-list ::= field-init (ws "," ws field-init)* (ws ",")?
field-init ::= ident ws ":" ws expr

bool ::= "true" | "false"
type-ident ::= [A-Z] [A-Za-z0-9_]{0,47}
type-path ::= type-ident
ident ::= [A-Za-z_] [A-Za-z0-9_]{0,47}
int ::= "0" [xX] [0-9A-Fa-f_]+ | "0" [bB] [01_]+ | "0" [oO] [0-7_]+ | [0-9] [0-9_]*
string ::= "\"" ([^"\\\n] | "\\" [^])* "\""
"#;

/// Returns the deterministic `llama.cpp`/`llama-server` GBNF grammar for fenced Shulni (`.sn`).
pub fn render_llama_gbnf() -> &'static str {
    LLAMA_GBNF
}

/// Validates GBNF entry rule, balanced delimiters, all 8 effects, and zero forbidden keywords.
pub fn validate_gbnf_grammar(gbnf: &str) -> Result<usize, String> {
    if !gbnf.lines().any(|l| l.starts_with("root ::=")) {
        return Err("GBNF grammar missing 'root ::=' entry rule.".to_owned());
    }
    for eff in REQUIRED_EFFECTS {
        if !gbnf.contains(&format!("\"{eff}\"")) {
            return Err(format!("GBNF grammar missing effect '{eff}'."));
        }
    }
    for kw in FORBIDDEN_KEYWORDS {
        if gbnf.contains(&format!("\"{kw}\"")) {
            return Err(format!("GBNF grammar contains forbidden keyword '{kw}'."));
        }
    }
    let mut rule_count = 0usize;
    let mut paren_depth = 0i32;
    for (idx, raw) in gbnf.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.contains("::=") {
            rule_count += 1;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        let mut in_quote = false;
        let mut in_class = false;
        while i < chars.len() {
            let ch = chars[i];
            if in_quote {
                if ch == '\\' {
                    i += 1;
                } else if ch == '"' {
                    in_quote = false;
                }
            } else if in_class {
                if ch == '\\' {
                    i += 1;
                } else if ch == ']' {
                    in_class = false;
                }
            } else {
                match ch {
                    '"' => in_quote = true,
                    '[' => in_class = true,
                    '(' => paren_depth += 1,
                    ')' => paren_depth -= 1,
                    _ => {}
                }
                if paren_depth < 0 {
                    return Err(format!(
                        "GBNF grammar has unmatched ')' on line {}.",
                        idx + 1
                    ));
                }
            }
            i += 1;
        }
        if in_quote || in_class {
            return Err(format!(
                "GBNF grammar has unclosed quote or class on line {}.",
                idx + 1
            ));
        }
    }
    if paren_depth != 0 {
        return Err("GBNF grammar has unbalanced parentheses.".to_owned());
    }
    Ok(rule_count)
}

/// Validates entry rule, balanced delimiters, defined references, core tokens, and zero forbidden keywords.
pub fn validate_ebnf_grammar(ebnf: &str) -> Result<usize, String> {
    if !ebnf.lines().any(|l| l.starts_with("start:")) {
        return Err("EBNF grammar missing 'start:' entry rule.".to_owned());
    }

    let mut defined_rules = std::collections::BTreeSet::new();
    let mut referenced_rules = std::collections::BTreeSet::new();
    let mut rule_count = 0usize;
    let mut paren_depth = 0i32;
    let mut bracket_depth = 0i32;
    let mut brace_depth = 0i32;

    for (line_idx, raw_line) in ebnf.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('%') {
            continue;
        }
        let rhs = if let Some((lhs, rest)) = line.split_once(':') {
            let name = lhs.trim();
            if !name.is_empty()
                && !name.starts_with('|')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                defined_rules.insert(name.to_owned());
                rule_count += 1;
                rest
            } else {
                line
            }
        } else {
            line
        };

        let chars: Vec<char> = rhs.chars().collect();
        let mut i = 0usize;
        let mut in_quote = false;
        let mut in_regex = false;
        while i < chars.len() {
            let ch = chars[i];
            if in_quote {
                if ch == '\\' {
                    i += 2;
                    continue;
                }
                if ch == '"' {
                    in_quote = false;
                }
                i += 1;
                continue;
            }
            if in_regex {
                if ch == '\\' {
                    i += 2;
                    continue;
                }
                if ch == '/' {
                    in_regex = false;
                }
                i += 1;
                continue;
            }
            if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                break;
            }
            if ch.is_ascii_alphabetic() || ch == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                referenced_rules.insert(ident);
                continue;
            }
            match ch {
                '"' => in_quote = true,
                '/' => in_regex = true,
                '(' => paren_depth += 1,
                ')' => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        return Err(format!("Unmatched ')' at line {line_no}."));
                    }
                }
                '[' => bracket_depth += 1,
                ']' => {
                    bracket_depth -= 1;
                    if bracket_depth < 0 {
                        return Err(format!("Unmatched ']' at line {line_no}."));
                    }
                }
                '{' => brace_depth += 1,
                '}' => {
                    brace_depth -= 1;
                    if brace_depth < 0 {
                        return Err(format!("Unmatched '}}' at line {line_no}."));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if in_quote {
            return Err(format!("Unclosed quote at line {line_no}."));
        }
        if in_regex {
            return Err(format!("Unclosed regex at line {line_no}."));
        }
    }

    if paren_depth != 0 || bracket_depth != 0 || brace_depth != 0 {
        return Err("Unbalanced delimiter in EBNF grammar.".to_owned());
    }

    if defined_rules.contains("FLOAT") {
        return Err("EBNF grammar defines unsupported 'FLOAT' terminal.".to_owned());
    }
    if !defined_rules.contains("contract_fallback_expr") {
        return Err("EBNF grammar missing 'contract_fallback_expr' rule.".to_owned());
    }

    for r in &referenced_rules {
        if !defined_rules.contains(r) {
            return Err(format!(
                "EBNF grammar references undefined rule or terminal '{r}'."
            ));
        }
    }

    for required in [
        "\"pub\"",
        "\"use\"",
        "\"as\"",
        "\"::\"",
        "\"const\"",
        "\"struct\"",
        "\"enum\"",
        "\"interface\"",
        "\"impl\"",
        "\"for\"",
        "\"extern\"",
        "\"fn\"",
        "\"let\"",
        "\"if\"",
        "\"else\"",
        "\"while\"",
        "\"for\"",
        "\"in\"",
        "\"..\"",
        "\"loop\"",
        "\"break\"",
        "\"continue\"",
        "\"match\"",
        "\"return\"",
        "\"requires\"",
        "\"ensures\"",
        "\"@\"",
        "\"allow_secret\"",
        "\"crypto_leaf\"",
        "\"no_trap\"",
        "\"trusted_extern\"",
        "\"?\"",
        "\";\"",
        "\"->\"",
        "\"=>\"",
        "\"||\"",
        "\"&&\"",
        "\"==\"",
        "\"!=\"",
        "\"<=\"",
        "\">=\"",
        "\"<<\"",
        "\">>\"",
        "\"~\"",
        "\"mut\"",
        "\"+=\"",
        "\"-=\"",
        "\"*=\"",
        "\"/=\"",
        "\"%=\"",
        "\"&=\"",
        "\"|=\"",
        "\"^=\"",
        "\"<<=\"",
        "\">>=\"",
    ] {
        if !ebnf.contains(required) {
            return Err(format!("EBNF grammar missing required token {required}."));
        }
    }
    for eff in REQUIRED_EFFECTS {
        let needle = format!("\"{eff}\"");
        if !ebnf.contains(&needle) {
            return Err(format!("EBNF grammar missing effect {needle}."));
        }
    }

    let words: Vec<&str> = ebnf
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    for bad in FORBIDDEN_KEYWORDS {
        if words.contains(&bad) {
            return Err(format!("EBNF grammar contains forbidden keyword '{bad}'."));
        }
    }

    Ok(rule_count)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() {
        return bc.len();
    }
    if bc.is_empty() {
        return ac.len();
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut curr: Vec<usize> = vec![0; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let del = prev[j + 1] + 1;
            let ins = curr[j] + 1;
            let sub = prev[j] + cost;
            curr[j + 1] = del.min(ins).min(sub);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bc.len()]
}

const MAX_GUIDE_SUGGEST_QUERY_BYTES: usize = 64;
const MAX_GUIDE_ERR_TOPIC_CHARS: usize = 64;

fn sanitize_topic_for_error(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control() && !crate::backend_common::is_bidi_or_invisible(c))
        .take(MAX_GUIDE_ERR_TOPIC_CHARS)
        .collect()
}

/// Suggests the closest supported guide topic for a misspelled or prefixed query.
pub fn suggest_guide_topic(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_GUIDE_SUGGEST_QUERY_BYTES {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("sn-base::")
        .or_else(|| lower.strip_prefix("sn_base::"))
        .or_else(|| lower.strip_prefix("sn-sys::"))
        .or_else(|| lower.strip_prefix("sn_sys::"))
        .or_else(|| lower.strip_prefix("sn-"))
        .or_else(|| lower.strip_prefix("sn_"))
        .unwrap_or(&lower);
    if stripped.is_empty() {
        return None;
    }
    if let Some(&pref) = GUIDE_TOPICS.iter().find(|t| t.starts_with(stripped)) {
        return Some(pref);
    }
    let stripped_chars = stripped.chars().count();
    let mut best: Option<(&'static str, usize)> = None;
    for &topic in &GUIDE_TOPICS {
        if stripped_chars.abs_diff(topic.len()) > 3 {
            continue;
        }
        let d = levenshtein(stripped, topic);
        if d <= 3 {
            match best {
                Some((_, prev_d)) if d >= prev_d => {}
                _ => best = Some((topic, d)),
            }
        }
    }
    best.map(|(t, _)| t)
}

/// Validates a pull-only guide card's required fields and token budget.
pub fn validate_guide_card(card: &str, max_tokens: usize) -> Result<usize, String> {
    if !card.contains("schema_version: 1") {
        return Err("Guide card missing 'schema_version: 1'.".to_owned());
    }
    if !card.contains("topic:") {
        return Err("Guide card missing 'topic:' field.".to_owned());
    }
    if !card.contains("example:") {
        return Err("Guide card missing 'example:' field.".to_owned());
    }
    let tokens = estimate_token_count(card);
    if tokens > max_tokens {
        return Err(format!(
            "Guide card exceeds token budget: estimated {tokens} > max {max_tokens}."
        ));
    }
    Ok(tokens)
}

/// Renders a pull-only YAML guide card (`<= 400` tokens) for `topic`.
pub fn render_guide_card(topic: &str) -> Result<String, String> {
    let key = topic.trim();
    let card = match key {
        "base" => {
            "\
schema_version: 1
topic: base
crate: sn-base
summary: \"Zero-Alloc core package (stdlib/sn-base, sn.lock, SRX_ABI_VERSION=1).\"
apis: [math, slice, lease, crypto, inline_buf, inline_str]
types: [InlineBuf<T, N>, InlineStr<N>, CapacityError]
invariants: \"No heap allocation, no exceptions, no hidden GC; Secret<T> banned inline (SN-MEM-04). Place requires/ensures on the fn header after ! {} before { body }; index [U8; N] directly (never slice_get/arr_get); return Err(LeaseError::StaleGeneration) from pure ! {} helpers. Call arena_read_byte with 3 args.\"
example: |
  use sn_base::math::TrapKind
  use sn_base::math::trap_add_u64
  use sn_base::slice::FrameArena256
  use sn_base::slice::ArenaSlice
  use sn_base::slice::SliceError
  use sn_base::slice::arena_read_byte
  pub fn demo() -> Result<U64, TrapKind> ! {} { trap_add_u64(40, 2) }
  pub fn get_byte(buf: [U8; 4], idx: U32) -> U8 ! {} requires idx < 4 else 0 ensures result <= 255 { buf[idx] }
  pub fn read_one(arena: &FrameArena256, s: ArenaSlice, i: U32) -> Result<U8, SliceError> ! {} { arena_read_byte(&arena, s, i) }
"
            .to_owned()
        }
        "slice" => {
            "\
schema_version: 1
topic: slice
crate: sn-base
summary: \"Bounded bump-arena slices (FrameArena256, ArenaSlice 16 B, SliceError).\"
apis: [\"arena_new(U32)->FrameArena256\", \"arena_alloc_zeroed(&mut FrameArena256, U32)->Result<ArenaSlice,SliceError>\", \"arena_validate_slice(&FrameArena256, ArenaSlice)->Result<U32,SliceError>\", \"arena_write_byte(&mut FrameArena256, ArenaSlice, U32, U8)->Result<U32,SliceError>\", \"arena_read_byte(&FrameArena256, ArenaSlice, U32)->Result<U8,SliceError>\", \"arena_remaining(&FrameArena256)->U32\", \"arena_reset(&mut FrameArena256)->Unit\"]
variants: \"SliceError(OutOfMemory|WrongArena|OutOfBounds|SizeOverflow)\"
invariants: \"Bounds-checked; allocate via arena_alloc_zeroed. Import each named item on its own line. Call free functions, never methods. Never call ArenaSlice::new.\"
example: |
  use sn_base::slice::FrameArena256
  use sn_base::slice::ArenaSlice
  use sn_base::slice::SliceError
  use sn_base::slice::arena_new
  use sn_base::slice::arena_read_byte
  pub fn demo() -> U32 ! {} { let a: FrameArena256 = arena_new(1); 0 }
  pub fn read_one(a: &FrameArena256, s: ArenaSlice, i: U32) -> Result<U8, SliceError> ! {} { arena_read_byte(a, s, i) }
"
            .to_owned()
        }
        "lease" => {
            "\
schema_version: 1
topic: lease
crate: sn-base
summary: \"Generational Stratum-3 slab pool (SlabPool16, Handle<U64>, LeaseState, LeaseError).\"
apis: [\"slab_new(U32)->SlabPool16\", \"slab_acquire(&mut SlabPool16)->Result<Handle<U64>,LeaseError>\", \"slab_begin_drain(&mut SlabPool16, Handle<U64>)->Result<U32,LeaseError>\", \"slab_complete_drain(&mut SlabPool16, Handle<U64>)->Result<U32,LeaseError>\", \"slab_release_live(&mut SlabPool16, Handle<U64>)->Result<U32,LeaseError>\", \"slab_state_of(&SlabPool16, Handle<U64>)->Result<LeaseState,LeaseError>\"]
variants: \"LeaseState(Free|Live|Draining); LeaseError(SlabExhausted|StaleGeneration|InvalidSlot|NotLive|NotDraining)\"
invariants: \"Use SlabPool16 (not SlabPool); stale generations return Err(LeaseError).\"
example: |
  use sn_base::lease::LeaseError
  use sn_base::lease::slab_new
  use sn_base::lease::slab_acquire
  pub fn demo() -> Result<Handle<U64>, LeaseError> ! {} { let p = slab_new(1); slab_acquire(&mut p) }
"
            .to_owned()
        }
        "math" => {
            let mut out = String::from(
                "\
schema_version: 1
topic: math
crate: sn-base
summary: \"Checked/wrapping math, TrapKind, SRX_ABI_VERSION.\"
apis: [SRX_ABI_VERSION, U64_MAX, U32_MAX, trap_add_u64, trap_sub_u64, trap_mul_u64, trap_div_u64, trap_rem_u64, wrap_add_u64, wrap_sub_u64, wrap_mul_u64, saturating_add_u32, saturating_sub_u32]
variants: \"TrapKind(AddOverflow|SubUnderflow|MulOverflow|DivByZero|DivOverflow)\"
invariants: \"+ - * trap on overflow; builtins (no use): wrap_* modular, as_<int>_wrap truncates, try_<int> -> Option, as_f32/as_f64 round; lossy int cast is IR_INT_NARROW.\"
",
            );
            out.push_str("int_builtins: [");
            out.push_str(&crate::backend_common::INT_BUILTIN_NAMES.join(", "));
            out.push_str(
                "]
example: |
  pub fn demo(x: U64) -> U32 ! {} { as_u32_wrap(wrap_mul(x, 3)) }
",
            );
            out
        }
        "crypto" => {
            let mut out = String::from(
                "\
schema_version: 1
topic: crypto
crate: sn-base
summary: \"PQC. Secret<T> and ct_eq stay builtins.\"
invariants: \"@allow_secret before Secret extern fn. Return Bool or U64.\"
",
            );
            for line in CRYPTO_INDEX_LINES {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str(
                "\
example: |
  use sn_base::crypto::CryptoError
  @allow_secret extern fn kem_encap(h: Secret<Bytes>) -> U64 ! {PqcKem}
  @allow_secret extern fn pqc_verify(pk: Secret<Bytes>, msg: U64, sig: Secret<Bytes>) -> Bool ! {PqcSign}
  pub fn verify(pk: Secret<Bytes>, msg: U64, sig: Secret<Bytes>) -> Bool ! {PqcSign} { pqc_verify(pk, msg, sig) }
  pub fn eq(a: Secret<Bytes>, b: Secret<Bytes>) -> Bool ! {} { ct_eq(a, b) }
  @trusted_extern @no_trap
  extern fn rand_u64() -> U64 ! {Entropy}
  pub fn nonce() -> U64 ! {Entropy} { rand_u64() }
",
            );
            out
        }
        "sys" => {
            "\
schema_version: 1
topic: sys
crate: sn-sys
summary: \"Zero-Alloc OS and hardware primitives (stdlib/sn-sys, depends on sn-base).\"
apis: [spsc, entropy, reactor]
invariants: \"spsc and reactor pass McuStaticVault; crypto leaves stay outside Tier 1 C11.\"
example: |
  use sn_sys::spsc::spsc_new
  use sn_sys::spsc::spsc_is_empty
  pub fn demo() -> Bool ! {} { let r = spsc_new(); spsc_is_empty(&r) }
"
            .to_owned()
        }
        "entropy" => {
            "\
schema_version: 1
topic: entropy
crate: sn-sys
summary: \"SP 800-90B-aligned RCT/APT monitor and RP2350 PCN 28 warm-up (EntropyHealth).\"
apis: [\"entropy_new(SiliconStepping)->EntropyHealth\", \"entropy_with_cutoffs(SiliconStepping, U32, U32)->Result<EntropyHealth,CryptoError>\", \"entropy_feed_raw_sample(&mut EntropyHealth, U8)->Result<U32,CryptoError>\", \"entropy_is_ready(&EntropyHealth)->Bool\", \"entropy_consume_budget(&mut EntropyHealth, U64)->Result<U32,CryptoError>\", \"entropy_notify_power_loss(&mut EntropyHealth)->Unit\", \"entropy_reset_and_reseed(&mut EntropyHealth)->Unit\"]
variants: \"SiliconStepping(HostOs|Rp2350A2|Rp2350A4)\"
example: |
  use sn_sys::entropy::SiliconStepping
  use sn_sys::entropy::entropy_new
  use sn_sys::entropy::entropy_is_ready
  pub fn demo() -> Bool ! {} { let e = entropy_new(SiliconStepping::HostOs); entropy_is_ready(&e) }
"
            .to_owned()
        }
        "reactor" => {
            "\
schema_version: 1
topic: reactor
crate: sn-sys
summary: \"Tickless CoreReactor16 and partitioned Net/Fs/Db BlockFfiPools (G12).\"
apis: [\"PERIODIC_IDLE_TIMERS:U32\", \"SQPOLL_ENABLED:Bool\", \"block_pools_new(U32,U32,U32)->BlockFfiPools\", \"block_pools_acquire(&mut P,BlockPoolKind)->Result<U32,ReactorError>\", \"block_pools_release(&mut P,BlockPoolKind)\", \"reactor_new(U32,IdleWaitMode)->CoreReactor16\", \"reactor_submit_io(&mut CoreReactor16, U32)->Result<Handle<U64>,ReactorError>\", \"reactor_cancel_io(&mut R,Handle<U64>,U64,U64)\", \"reactor_complete_io(&mut R,Handle<U64>)\", \"reactor_sweep_stuck_drains(&mut R,U64,&mut [U32;16])->U32\"]
invariants: \"extern fn top-level; @no_trap needs @trusted_extern; ! {Io} takes owned/Handle<T>; unlock(g) before yield_io().\"
variants: \"P=BlockFfiPools; R=CoreReactor16; IdleWaitMode(WfiWfeTickless|EpollKqueueIocpWait); BlockPoolKind(Net|Fs|Db)\"
example: |
  use sn_sys::reactor::IdleWaitMode
  use sn_sys::reactor::reactor_new
  extern fn yield_io() -> Unit ! {Io}
  pub fn demo() -> U32 ! {} { let _r = reactor_new(1, IdleWaitMode::WfiWfeTickless); 0 }
"
            .to_owned()
        }
        "spsc" => {
            "\
schema_version: 1
topic: spsc
crate: sn-sys
summary: \"Wait-free bounded FIFO SpscRing16 for RP2350 dual-core messaging (G11).\"
apis: [\"SPSC_RING_16_CAP: U32\", \"spsc_new()->SpscRing16\", \"spsc_push(&mut SpscRing16, U64)->Result<U32,RingError>\", \"spsc_pop(&mut SpscRing16)->Option<U64>\", \"spsc_len(&SpscRing16)->U32\", \"spsc_is_empty(&SpscRing16)->Bool\", \"spsc_is_full(&SpscRing16)->Bool\"]
variants: \"RingError(RingFull) (non-generic SpscRing16; always import any enum/type you name)\"
example: |
  use sn_sys::spsc::spsc_new
  use sn_sys::spsc::spsc_push
  use sn_sys::spsc::spsc_pop
  pub fn demo() -> Option<U64> ! {} { let r = spsc_new(); let _ = spsc_push(&mut r, 7); spsc_pop(&mut r) }
"
            .to_owned()
        }
        _ => {
            let valid = GUIDE_TOPICS.join(", ");
            let safe_key = sanitize_topic_for_error(key);
            return match suggest_guide_topic(key) {
                Some(hint) => Err(format!(
                    "Unknown guide topic '{safe_key}'. Did you mean '{hint}'? Valid topics: {valid}."
                )),
                None => Err(format!(
                    "Unknown guide topic '{safe_key}'. Valid topics: {valid}."
                )),
            };
        }
    };
    Ok(card)
}

/// Verified `pub` exports from `stdlib/sn-base` and `stdlib/sn-sys` for actionable diagnostic hints.
pub const STDLIB_IMPORT_HINTS: &[(&str, &str)] = &[
    // sn_base::math
    ("TrapKind", "sn_base::math::TrapKind"),
    ("SRX_ABI_VERSION", "sn_base::math::SRX_ABI_VERSION"),
    ("U64_MAX", "sn_base::math::U64_MAX"),
    ("U32_MAX", "sn_base::math::U32_MAX"),
    ("trap_add_u64", "sn_base::math::trap_add_u64"),
    ("trap_sub_u64", "sn_base::math::trap_sub_u64"),
    ("trap_mul_u64", "sn_base::math::trap_mul_u64"),
    ("trap_div_u64", "sn_base::math::trap_div_u64"),
    ("trap_rem_u64", "sn_base::math::trap_rem_u64"),
    ("wrap_add_u64", "sn_base::math::wrap_add_u64"),
    ("wrap_sub_u64", "sn_base::math::wrap_sub_u64"),
    ("wrap_mul_u64", "sn_base::math::wrap_mul_u64"),
    ("saturating_add_u32", "sn_base::math::saturating_add_u32"),
    ("saturating_sub_u32", "sn_base::math::saturating_sub_u32"),
    // sn_base::slice
    ("FrameArena256", "sn_base::slice::FrameArena256"),
    ("SliceError", "sn_base::slice::SliceError"),
    ("FRAME_ARENA_256_CAP", "sn_base::slice::FRAME_ARENA_256_CAP"),
    ("arena_new", "sn_base::slice::arena_new"),
    ("arena_remaining", "sn_base::slice::arena_remaining"),
    ("arena_reset", "sn_base::slice::arena_reset"),
    ("arena_alloc_zeroed", "sn_base::slice::arena_alloc_zeroed"),
    (
        "arena_validate_slice",
        "sn_base::slice::arena_validate_slice",
    ),
    ("arena_write_byte", "sn_base::slice::arena_write_byte"),
    ("arena_read_byte", "sn_base::slice::arena_read_byte"),
    // sn_base::lease
    ("SlabPool16", "sn_base::lease::SlabPool16"),
    ("LeaseState", "sn_base::lease::LeaseState"),
    ("LeaseError", "sn_base::lease::LeaseError"),
    ("SLAB_POOL_16_CAP", "sn_base::lease::SLAB_POOL_16_CAP"),
    ("slab_new", "sn_base::lease::slab_new"),
    ("slab_acquire", "sn_base::lease::slab_acquire"),
    ("slab_state_of", "sn_base::lease::slab_state_of"),
    ("slab_begin_drain", "sn_base::lease::slab_begin_drain"),
    ("slab_complete_drain", "sn_base::lease::slab_complete_drain"),
    ("slab_release_live", "sn_base::lease::slab_release_live"),
    // sn_base::crypto
    ("PqcSuiteMeta", "sn_base::crypto::PqcSuiteMeta"),
    ("PqcEnvelopeHeader", "sn_base::crypto::PqcEnvelopeHeader"),
    ("PqcVersionFloor", "sn_base::crypto::PqcVersionFloor"),
    ("CryptoSuite", "sn_base::crypto::CryptoSuite"),
    ("TargetProfile", "sn_base::crypto::TargetProfile"),
    ("CryptoError", "sn_base::crypto::CryptoError"),
    (
        "SRX_PQC_ABI_VERSION",
        "sn_base::crypto::SRX_PQC_ABI_VERSION",
    ),
    ("MLKEM768_EK_BYTES", "sn_base::crypto::MLKEM768_EK_BYTES"),
    ("MLKEM768_CT_BYTES", "sn_base::crypto::MLKEM768_CT_BYTES"),
    (
        "X25519MLKEM768_CLIENT_SHARE_BYTES",
        "sn_base::crypto::X25519MLKEM768_CLIENT_SHARE_BYTES",
    ),
    (
        "X25519MLKEM768_SERVER_SHARE_BYTES",
        "sn_base::crypto::X25519MLKEM768_SERVER_SHARE_BYTES",
    ),
    (
        "MCU_CRYPTO_ARENA_MAX_BYTES",
        "sn_base::crypto::MCU_CRYPTO_ARENA_MAX_BYTES",
    ),
    (
        "PQC_ENVELOPE_VERSION_V1",
        "sn_base::crypto::PQC_ENVELOPE_VERSION_V1",
    ),
    (
        "PQC_ENVELOPE_VERSION_V2",
        "sn_base::crypto::PQC_ENVELOPE_VERSION_V2",
    ),
    (
        "PQC_ENVELOPE_HEADER_BYTES",
        "sn_base::crypto::PQC_ENVELOPE_HEADER_BYTES",
    ),
    ("suite_metadata", "sn_base::crypto::suite_metadata"),
    ("suite_wire_id", "sn_base::crypto::suite_wire_id"),
    ("suite_from_wire_id", "sn_base::crypto::suite_from_wire_id"),
    (
        "validate_suite_for_profile",
        "sn_base::crypto::validate_suite_for_profile",
    ),
    (
        "validate_sign_suite",
        "sn_base::crypto::validate_sign_suite",
    ),
    (
        "validate_x25519_mlkem768_shares",
        "sn_base::crypto::validate_x25519_mlkem768_shares",
    ),
    (
        "envelope_header_new",
        "sn_base::crypto::envelope_header_new",
    ),
    (
        "envelope_header_validate",
        "sn_base::crypto::envelope_header_validate",
    ),
    // sn_base::inline_buf / inline_str
    ("InlineBuf", "sn_base::inline_buf::InlineBuf"),
    ("CapacityError", "sn_base::inline_buf::CapacityError"),
    ("InlineStr", "sn_base::inline_str::InlineStr"),
    // sn_sys::entropy
    ("EntropyHealth", "sn_sys::entropy::EntropyHealth"),
    ("SiliconStepping", "sn_sys::entropy::SiliconStepping"),
    (
        "STARTUP_HEALTH_SAMPLES",
        "sn_sys::entropy::STARTUP_HEALTH_SAMPLES",
    ),
    ("APT_WINDOW_SIZE", "sn_sys::entropy::APT_WINDOW_SIZE"),
    ("DEFAULT_RCT_CUTOFF", "sn_sys::entropy::DEFAULT_RCT_CUTOFF"),
    ("DEFAULT_APT_CUTOFF", "sn_sys::entropy::DEFAULT_APT_CUTOFF"),
    (
        "MAX_BYTES_PER_RESEED",
        "sn_sys::entropy::MAX_BYTES_PER_RESEED",
    ),
    (
        "stepping_startup_target",
        "sn_sys::entropy::stepping_startup_target",
    ),
    ("entropy_new", "sn_sys::entropy::entropy_new"),
    (
        "entropy_with_cutoffs",
        "sn_sys::entropy::entropy_with_cutoffs",
    ),
    ("entropy_is_ready", "sn_sys::entropy::entropy_is_ready"),
    (
        "entropy_feed_raw_sample",
        "sn_sys::entropy::entropy_feed_raw_sample",
    ),
    (
        "entropy_notify_power_loss",
        "sn_sys::entropy::entropy_notify_power_loss",
    ),
    (
        "entropy_reset_and_reseed",
        "sn_sys::entropy::entropy_reset_and_reseed",
    ),
    (
        "entropy_consume_budget",
        "sn_sys::entropy::entropy_consume_budget",
    ),
    // sn_sys::reactor
    ("BlockFfiPools", "sn_sys::reactor::BlockFfiPools"),
    ("CoreReactor16", "sn_sys::reactor::CoreReactor16"),
    ("IdleWaitMode", "sn_sys::reactor::IdleWaitMode"),
    ("BlockPoolKind", "sn_sys::reactor::BlockPoolKind"),
    ("ReactorError", "sn_sys::reactor::ReactorError"),
    (
        "PERIODIC_IDLE_TIMERS",
        "sn_sys::reactor::PERIODIC_IDLE_TIMERS",
    ),
    ("SQPOLL_ENABLED", "sn_sys::reactor::SQPOLL_ENABLED"),
    ("block_pools_new", "sn_sys::reactor::block_pools_new"),
    (
        "block_pools_acquire",
        "sn_sys::reactor::block_pools_acquire",
    ),
    (
        "block_pools_release",
        "sn_sys::reactor::block_pools_release",
    ),
    ("block_pools_active", "sn_sys::reactor::block_pools_active"),
    ("reactor_new", "sn_sys::reactor::reactor_new"),
    ("reactor_submit_io", "sn_sys::reactor::reactor_submit_io"),
    ("reactor_cancel_io", "sn_sys::reactor::reactor_cancel_io"),
    (
        "reactor_complete_io",
        "sn_sys::reactor::reactor_complete_io",
    ),
    (
        "reactor_escalated_count",
        "sn_sys::reactor::reactor_escalated_count",
    ),
    (
        "reactor_has_unreported_escalations",
        "sn_sys::reactor::reactor_has_unreported_escalations",
    ),
    (
        "reactor_sweep_stuck_drains_capped",
        "sn_sys::reactor::reactor_sweep_stuck_drains_capped",
    ),
    (
        "reactor_sweep_stuck_drains",
        "sn_sys::reactor::reactor_sweep_stuck_drains",
    ),
    (
        "reactor_complete_escalated_fd",
        "sn_sys::reactor::reactor_complete_escalated_fd",
    ),
    // sn_sys::spsc
    ("SpscRing16", "sn_sys::spsc::SpscRing16"),
    ("RingError", "sn_sys::spsc::RingError"),
    ("SPSC_RING_16_CAP", "sn_sys::spsc::SPSC_RING_16_CAP"),
    ("spsc_new", "sn_sys::spsc::spsc_new"),
    ("spsc_len", "sn_sys::spsc::spsc_len"),
    ("spsc_is_empty", "sn_sys::spsc::spsc_is_empty"),
    ("spsc_is_full", "sn_sys::spsc::spsc_is_full"),
    ("spsc_push", "sn_sys::spsc::spsc_push"),
    ("spsc_pop", "sn_sys::spsc::spsc_pop"),
];

/// Returns the canonical `use` path for a known `sn-base`/`sn-sys` item.
pub fn suggest_stdlib_import(item: &str) -> Option<&'static str> {
    STDLIB_IMPORT_HINTS
        .iter()
        .find(|(name, _)| *name == item)
        .map(|(_, path)| *path)
}

/// Maps common lowercase/Rust primitive type names to Shulni primitive types.
pub fn suggest_builtin_type(name: &str) -> Option<&'static str> {
    match name {
        "u8" => Some("U8"),
        "u16" => Some("U16"),
        "u32" => Some("U32"),
        "u64" | "usize" => Some("U64"),
        "i8" => Some("I8"),
        "i16" => Some("I16"),
        "i32" => Some("I32"),
        "i64" | "isize" => Some("I64"),
        "f32" => Some("F32"),
        "f64" => Some("F64"),
        "bool" => Some("Bool"),
        "str" | "String" => Some("Str"),
        _ => None,
    }
}

/// Reports whether `name` is a built-in Shulni type, constructor, or intrinsic.
pub fn is_builtin_symbol(name: &str) -> bool {
    matches!(
        name,
        "Unit"
            | "Bool"
            | "U8"
            | "U16"
            | "U32"
            | "U64"
            | "I8"
            | "I16"
            | "I32"
            | "I64"
            | "F32"
            | "F64"
            | "Str"
            | "Bytes"
            | "ArenaSlice"
            | "Option"
            | "Result"
            | "Handle"
            | "LockGuard"
            | "Secret"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
            | "ct_eq"
            | "zeroize"
            | "handle_new"
    )
}

/// Returns an actionable hint for an unknown value identifier.
pub fn suggest_unknown_ident_hint(name: &str) -> Option<String> {
    match name {
        "_" => Some(
            "Hint: '_' is a match pattern only; rewrite 'let _ = expr' as 'let unused = expr' and replace every '_' read with that name."
                .to_owned(),
        ),
        "Handle" => Some(
            "Hint: 'Handle' is a type, not a value; pass a Handle<T> parameter or keep the Handle<T> returned by 'slab_acquire' or 'reactor_submit_io'."
                .to_owned(),
        ),
        "Unit" => Some(
            "Hint: 'Unit' is a type, not a value; omit the trailing expression for '-> Unit' or return 'Result<U32, E>' with 'Ok(0)'."
                .to_owned(),
        ),
        "U8" | "U16" | "U32" | "U64" | "I8" | "I16" | "I32" | "I64" | "F32" | "F64" | "Bool" => {
            Some(format!(
                "Hint: '{name}' is a primitive type, not a value; use a typed literal (e.g. '0' or 'false') or variable."
            ))
        }
        "unimplemented" | "todo" => Some(
            "Hint: Shulni has no 'unimplemented' macro; return a concrete value or 'Err(...)'."
                .to_owned(),
        ),
        "result" => Some(
            "Hint: 'result' is bound only inside an 'ensures' contract clause, not inside the function body."
                .to_owned(),
        ),
        "requires" | "ensures" => Some(
            "Hint: 'requires'/'ensures' clauses go after '! { ... }' and before the function body '{ ... }'."
                .to_owned(),
        ),
        "staticmut" | "static" => Some(
            "Hint: Shulni has no 'static mut' globals; pass mutable state as a '&mut' fn parameter or declare a local 'let' binding."
                .to_owned(),
        ),
        "break" | "continue" => Some(
            "Hint: 'break'/'continue' are statements inside 'loop'/'while'/'for', not 'match' arm expressions; use a flag or 'if' inside the loop."
                .to_owned(),
        ),
        "return" => Some(
            "Hint: 'return' is a statement, not a 'match' arm expression; return the arm value directly or assign to a 'let' variable and return after 'match'."
                .to_owned(),
        ),
        "let" => Some(
            "Hint: 'let' is a statement, not an expression; Shulni has no 'if let' / 'while let' (use 'match')."
                .to_owned(),
        ),
        "extern" => Some(
            "Hint: declare 'extern fn' at top level, not inside a function body.".to_owned(),
        ),
        "for" | "while" => Some(
            "Hint: 'for'/'while' are statements, not expressions; write 'for i in 0..n { ... }' as a statement inside '{ ... }'."
                .to_owned(),
        ),
        "Bool::True" | "Bool::False" => Some(
            "Hint: Shulni booleans are lowercase literals 'true' and 'false', not 'Bool::True'/'Bool::False'."
                .to_owned(),
        ),
        _ => {
            if name.starts_with("letmut") && name.len() > 6 {
                return Some(
                    "Hint: declare mutable variables with 'let <name> = ...' (Shulni bindings are mutable by default; do not write 'let mut')."
                        .to_owned(),
                );
            }
            if name.starts_with("sn_base::") || name.starts_with("sn_sys::") {
                let tail = name.rsplit("::").next().unwrap_or(name);
                if let Some(path) = suggest_stdlib_import(tail) {
                    return Some(format!(
                        "Hint: move 'use {path}' to top level and reference '{tail}' unqualified."
                    ));
                }
                return Some(
                    "Hint: move 'use sn_base::...' / 'use sn_sys::...' declarations to top level before any 'fn'."
                        .to_owned(),
                );
            }
            let root = name.split("::").next().unwrap_or(name);
            if is_effect_symbol(root) {
                return Some(format!(
                    "Hint: '{root}' is an effect declared on fn signatures ('! {{{root}}}'), not a value or module; declare a bodyless 'extern fn' with '! {{{root}}}' and call it."
                ));
            }
            if name.starts_with("PqcEnvelopeHeader::") {
                return Some(
                    "Hint: 'PqcEnvelopeHeader' is a struct with no associated constants; import 'sn_base::crypto::PQC_ENVELOPE_HEADER_BYTES' or 'envelope_header_validate'."
                        .to_owned(),
                );
            }
            if name == "ArenaSlice::new" || name.starts_with("ArenaSlice::") {
                return Some(
                    "Hint: 'ArenaSlice' has no constructor; add 'use sn_base::slice::arena_alloc_zeroed' and call 'arena_alloc_zeroed(&mut arena, len)'."
                        .to_owned(),
                );
            }
            if let Some((enum_head, member)) = name.split_once("::") {
                let mut variants = Vec::new();
                let mut enum_path = None;
                for &(v, ename, path) in STDLIB_VARIANT_HINTS {
                    if ename == enum_head {
                        variants.push(v);
                        enum_path = Some(path);
                    }
                }
                if let Some(path) = enum_path
                    && !variants.contains(&member)
                {
                    let extra = if enum_head == "LeaseState" && member == "Stale" {
                        " For stale handles use 'LeaseError::StaleGeneration' via 'use sn_base::lease::LeaseError'."
                    } else if enum_head == "CryptoError" {
                        " Use 'CryptoError::VerificationFailed' for verify or encap failure."
                    } else {
                        ""
                    };
                    return Some(format!(
                        "Hint: '{enum_head}' (via 'use {path}') has no variant '{member}'. Available variants: {}.{}",
                        variants.join(", "),
                        extra
                    ));
                }
                if matches!(
                    enum_head,
                    "U8" | "U16"
                        | "U32"
                        | "U64"
                        | "I8"
                        | "I16"
                        | "I32"
                        | "I64"
                        | "F32"
                        | "F64"
                        | "Bool"
                ) {
                    return Some(format!(
                        "Hint: primitive '{enum_head}' has no associated constants or functions; use literals (e.g. '0'), 'U32_MAX'/'U64_MAX', 'as_<int>_wrap(x)', or 'try_<int>(x)'."
                    ));
                }
                if enum_head.len() == 1 && enum_head.bytes().all(|b| b.is_ascii_uppercase()) {
                    return Some(format!(
                        "Hint: '{enum_head}' has no associated items; declare a concrete local enum (e.g. 'enum MyError {{ ... }}') or pass a concrete value."
                    ));
                }
            }
            suggest_stdlib_import(root)
                .map(|path| format!("Hint: add 'use {path}'."))
                .or_else(|| suggest_stdlib_variant_hint(name))
                .or_else(|| suggest_rust_only_stdlib_hint(name).map(str::to_owned))
        }
    }
}

/// Unambiguous verified enum variants from `stdlib/sn-base` and `stdlib/sn-sys`.
pub const STDLIB_VARIANT_HINTS: &[(&str, &str, &str)] = &[
    // sn_sys::spsc::RingError
    ("RingFull", "RingError", "sn_sys::spsc::RingError"),
    // sn_base::slice::SliceError
    ("OutOfMemory", "SliceError", "sn_base::slice::SliceError"),
    ("WrongArena", "SliceError", "sn_base::slice::SliceError"),
    ("OutOfBounds", "SliceError", "sn_base::slice::SliceError"),
    ("SizeOverflow", "SliceError", "sn_base::slice::SliceError"),
    // sn_base::lease::LeaseState
    ("Free", "LeaseState", "sn_base::lease::LeaseState"),
    ("Live", "LeaseState", "sn_base::lease::LeaseState"),
    ("Draining", "LeaseState", "sn_base::lease::LeaseState"),
    // sn_base::math::TrapKind
    ("AddOverflow", "TrapKind", "sn_base::math::TrapKind"),
    ("SubUnderflow", "TrapKind", "sn_base::math::TrapKind"),
    ("MulOverflow", "TrapKind", "sn_base::math::TrapKind"),
    ("DivByZero", "TrapKind", "sn_base::math::TrapKind"),
    ("DivOverflow", "TrapKind", "sn_base::math::TrapKind"),
    // sn_base::crypto::CryptoSuite
    (
        "X25519MlKem768",
        "CryptoSuite",
        "sn_base::crypto::CryptoSuite",
    ),
    ("XWing", "CryptoSuite", "sn_base::crypto::CryptoSuite"),
    (
        "MlDsa65Ed25519Sha512",
        "CryptoSuite",
        "sn_base::crypto::CryptoSuite",
    ),
    (
        "SlhDsaVerifyOnly",
        "CryptoSuite",
        "sn_base::crypto::CryptoSuite",
    ),
    (
        "XChaCha20Poly1305",
        "CryptoSuite",
        "sn_base::crypto::CryptoSuite",
    ),
    (
        "Aes256GcmSivHostOnly",
        "CryptoSuite",
        "sn_base::crypto::CryptoSuite",
    ),
    // sn_base::crypto::TargetProfile
    ("Host", "TargetProfile", "sn_base::crypto::TargetProfile"),
    (
        "McuRp2350",
        "TargetProfile",
        "sn_base::crypto::TargetProfile",
    ),
    // sn_base::crypto::CryptoError
    (
        "InvalidDomainTag",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "BufferTooSmall",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "VerificationFailed",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "EntropyFault",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "VaultExhausted",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "McuSuiteForbidden",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "DowngradeRejected",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "InvalidHandle",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    (
        "InvalidEnvelopeVersion",
        "CryptoError",
        "sn_base::crypto::CryptoError",
    ),
    // sn_sys::reactor
    (
        "WfiWfeTickless",
        "IdleWaitMode",
        "sn_sys::reactor::IdleWaitMode",
    ),
    (
        "EpollKqueueIocpWait",
        "IdleWaitMode",
        "sn_sys::reactor::IdleWaitMode",
    ),
    ("Net", "BlockPoolKind", "sn_sys::reactor::BlockPoolKind"),
    ("Fs", "BlockPoolKind", "sn_sys::reactor::BlockPoolKind"),
    ("Db", "BlockPoolKind", "sn_sys::reactor::BlockPoolKind"),
    (
        "PoolExhausted",
        "ReactorError",
        "sn_sys::reactor::ReactorError",
    ),
    (
        "PoolUnderflow",
        "ReactorError",
        "sn_sys::reactor::ReactorError",
    ),
    // sn_sys::entropy::SiliconStepping
    (
        "HostOs",
        "SiliconStepping",
        "sn_sys::entropy::SiliconStepping",
    ),
    (
        "Rp2350A2",
        "SiliconStepping",
        "sn_sys::entropy::SiliconStepping",
    ),
    (
        "Rp2350A4",
        "SiliconStepping",
        "sn_sys::entropy::SiliconStepping",
    ),
];

/// Returns an actionable hint when an unambiguous stdlib enum variant is named directly.
pub fn suggest_stdlib_variant_hint(variant: &str) -> Option<String> {
    STDLIB_VARIANT_HINTS
        .iter()
        .find(|(v, _, _)| *v == variant)
        .map(|(v, enum_name, path)| {
            format!("Hint: '{v}' is a variant of '{enum_name}'; add 'use {path}' and write '{enum_name}::{v}'.")
        })
}

/// Returns `true` when `name` is one of Shulni's 8 built-in effect names.
pub fn is_effect_symbol(name: &str) -> bool {
    REQUIRED_EFFECTS.contains(&name)
}

/// Returns an actionable hint when a non-generic builtin or stdlib type receives `<...>`.
pub fn suggest_non_generic_type_hint(name: &str) -> Option<String> {
    let base = name.rsplit("__").next().unwrap_or(name);
    if matches!(
        base,
        "ArenaSlice"
            | "FrameArena"
            | "SlabPool"
            | "Bytes"
            | "LockGuard"
            | "Unit"
            | "Bool"
            | "Str"
            | "U8"
            | "U16"
            | "U32"
            | "U64"
            | "I8"
            | "I16"
            | "I32"
            | "I64"
            | "F32"
            | "F64"
            | "FrameArena256"
            | "SlabPool16"
            | "SpscRing16"
            | "CoreReactor16"
            | "BlockFfiPools"
            | "EntropyHealth"
            | "PqcEnvelopeHeader"
            | "PqcSuiteMeta"
            | "PqcVersionFloor"
            | "SliceError"
            | "LeaseError"
            | "LeaseState"
            | "TrapKind"
            | "CryptoSuite"
            | "TargetProfile"
            | "CryptoError"
            | "IdleWaitMode"
            | "BlockPoolKind"
            | "ReactorError"
            | "RingError"
            | "SiliconStepping"
    ) {
        Some(format!(
            "Hint: '{base}' is non-generic; write '{base}' without '<...>' type parameters."
        ))
    } else {
        None
    }
}

/// Returns a hint when a Rust-only `sn-base`/`sn-sys` helper is referenced from `.sn`.
pub fn suggest_rust_only_stdlib_hint(item: &str) -> Option<&'static str> {
    match item {
        "ct_eq_bytes" => Some(
            "Hint: 'ct_eq_bytes' is a Rust host helper; in .sn use builtin 'ct_eq(a, b)' without any 'use' import.",
        ),
        "arr_get" | "slice_get" => Some(
            "Hint: 'arr_get'/'slice_get' are Rust host helpers; in .sn index fixed arrays directly or use 'sn_base::slice::arena_read_byte'.",
        ),
        "ConditionedEntropy" | "Sha256" | "sha256_digest" => Some(
            "Hint: this item is a Rust host helper; in .sn use 'sn_sys::entropy::EntropyHealth' and 'entropy_new'. Keep existing hash fields; do not compute a digest.",
        ),
        "Sha512"
        | "sha512_digest"
        | "hmac_sha256"
        | "hkdf_sha256_extract"
        | "hkdf_sha256_expand"
        | "Sha3_256"
        | "Sha3_512"
        | "Shake128"
        | "Shake256"
        | "xwing_combine" => Some(
            "Hint: this item is a Rust host helper; .sn has no digest or sha3 module. Keep existing hash fields; do not compute a digest.",
        ),
        _ => None,
    }
}

/// Returns an actionable hint for an unknown named or generic type.
pub fn suggest_unknown_type_hint(name: &str) -> Option<String> {
    if let Some(path) = suggest_stdlib_import(name) {
        return Some(format!("Hint: add 'use {path}'."));
    }
    if let Some(prim) = suggest_builtin_type(name) {
        return Some(format!("Hint: use Shulni primitive '{prim}'."));
    }
    if is_effect_symbol(name) {
        return Some(format!(
            "Hint: '{name}' is an effect name for '! {{{name}}}', not a type."
        ));
    }
    if matches!(name, "Fn" | "FnMut" | "FnOnce")
        || name.starts_with("FnMut")
        || name.starts_with("FnOnce")
        || name.starts_with("FnPtr")
    {
        return Some(
            "Hint: Shulni bans closures and function pointers (SN-IR-02); call a concrete function directly or dispatch via 'match' on an enum."
                .to_owned(),
        );
    }
    if matches!(name, "T" | "E" | "K" | "V" | "U") {
        return Some(format!(
            "Hint: declare '<{name}>' on the fn/struct or use a concrete type (e.g. 'U32' or a local enum)."
        ));
    }
    None
}

/// Verified function signatures from `stdlib/sn-base` and `stdlib/sn-sys` for actionable hints.
pub const STDLIB_FN_SIGS: &[(&str, &str)] = &[
    // sn_base::math
    (
        "trap_add_u64",
        "trap_add_u64(U64, U64) -> Result<U64, TrapKind>",
    ),
    (
        "trap_sub_u64",
        "trap_sub_u64(U64, U64) -> Result<U64, TrapKind>",
    ),
    (
        "trap_mul_u64",
        "trap_mul_u64(U64, U64) -> Result<U64, TrapKind>",
    ),
    (
        "trap_div_u64",
        "trap_div_u64(U64, U64) -> Result<U64, TrapKind>",
    ),
    (
        "trap_rem_u64",
        "trap_rem_u64(U64, U64) -> Result<U64, TrapKind>",
    ),
    ("wrap_add_u64", "wrap_add_u64(U64, U64) -> U64"),
    ("wrap_sub_u64", "wrap_sub_u64(U64, U64) -> U64"),
    ("wrap_mul_u64", "wrap_mul_u64(U64, U64) -> U64"),
    ("saturating_add_u32", "saturating_add_u32(U32, U32) -> U32"),
    ("saturating_sub_u32", "saturating_sub_u32(U32, U32) -> U32"),
    // sn_base::slice
    ("arena_new", "arena_new(U32) -> FrameArena256"),
    ("arena_remaining", "arena_remaining(&FrameArena256) -> U32"),
    ("arena_reset", "arena_reset(&mut FrameArena256) -> Unit"),
    (
        "arena_alloc_zeroed",
        "arena_alloc_zeroed(&mut FrameArena256, U32) -> Result<ArenaSlice, SliceError>",
    ),
    (
        "arena_validate_slice",
        "arena_validate_slice(&FrameArena256, ArenaSlice) -> Result<U32, SliceError>",
    ),
    (
        "arena_write_byte",
        "arena_write_byte(&mut FrameArena256, ArenaSlice, U32, U8) -> Result<U32, SliceError>",
    ),
    (
        "arena_read_byte",
        "arena_read_byte(&FrameArena256, ArenaSlice, U32) -> Result<U8, SliceError>",
    ),
    // sn_base::lease
    ("slab_new", "slab_new(U32) -> SlabPool16"),
    (
        "slab_acquire",
        "slab_acquire(&mut SlabPool16) -> Result<Handle<U64>, LeaseError>",
    ),
    (
        "slab_state_of",
        "slab_state_of(&SlabPool16, Handle<U64>) -> Result<LeaseState, LeaseError>",
    ),
    (
        "slab_begin_drain",
        "slab_begin_drain(&mut SlabPool16, Handle<U64>) -> Result<U32, LeaseError>",
    ),
    (
        "slab_complete_drain",
        "slab_complete_drain(&mut SlabPool16, Handle<U64>) -> Result<U32, LeaseError>",
    ),
    (
        "slab_release_live",
        "slab_release_live(&mut SlabPool16, Handle<U64>) -> Result<U32, LeaseError>",
    ),
    // sn_base::crypto
    ("suite_metadata", "suite_metadata() -> PqcSuiteMeta"),
    ("suite_wire_id", "suite_wire_id(CryptoSuite) -> U16"),
    (
        "suite_from_wire_id",
        "suite_from_wire_id(U16) -> Result<CryptoSuite, CryptoError>",
    ),
    (
        "validate_suite_for_profile",
        "validate_suite_for_profile(CryptoSuite, TargetProfile) -> Result<U32, CryptoError>",
    ),
    (
        "validate_sign_suite",
        "validate_sign_suite(CryptoSuite, TargetProfile) -> Result<U32, CryptoError>",
    ),
    (
        "validate_x25519_mlkem768_shares",
        "validate_x25519_mlkem768_shares(U32, U32) -> Result<U32, CryptoError>",
    ),
    (
        "envelope_header_new",
        "envelope_header_new(CryptoSuite, U64, U32, U32) -> PqcEnvelopeHeader",
    ),
    (
        "envelope_header_validate",
        "envelope_header_validate(&PqcEnvelopeHeader, TargetProfile) -> Result<CryptoSuite, CryptoError>",
    ),
    // sn_sys::entropy
    (
        "stepping_startup_target",
        "stepping_startup_target(SiliconStepping) -> U32",
    ),
    (
        "entropy_new",
        "entropy_new(SiliconStepping) -> EntropyHealth",
    ),
    (
        "entropy_with_cutoffs",
        "entropy_with_cutoffs(SiliconStepping, U32, U32) -> Result<EntropyHealth, CryptoError>",
    ),
    (
        "entropy_is_ready",
        "entropy_is_ready(&EntropyHealth) -> Bool",
    ),
    (
        "entropy_feed_raw_sample",
        "entropy_feed_raw_sample(&mut EntropyHealth, U8) -> Result<U32, CryptoError>",
    ),
    (
        "entropy_notify_power_loss",
        "entropy_notify_power_loss(&mut EntropyHealth) -> Unit",
    ),
    (
        "entropy_reset_and_reseed",
        "entropy_reset_and_reseed(&mut EntropyHealth) -> Unit",
    ),
    (
        "entropy_consume_budget",
        "entropy_consume_budget(&mut EntropyHealth, U64) -> Result<U32, CryptoError>",
    ),
    // sn_sys::reactor
    (
        "block_pools_new",
        "block_pools_new(U32, U32, U32) -> BlockFfiPools",
    ),
    (
        "block_pools_acquire",
        "block_pools_acquire(&mut BlockFfiPools, BlockPoolKind) -> Result<U32, ReactorError>",
    ),
    (
        "block_pools_release",
        "block_pools_release(&mut BlockFfiPools, BlockPoolKind) -> Result<U32, ReactorError>",
    ),
    (
        "block_pools_active",
        "block_pools_active(&BlockFfiPools, BlockPoolKind) -> U32",
    ),
    (
        "reactor_new",
        "reactor_new(U32, IdleWaitMode) -> CoreReactor16",
    ),
    (
        "reactor_submit_io",
        "reactor_submit_io(&mut CoreReactor16, U32) -> Result<Handle<U64>, ReactorError>",
    ),
    (
        "reactor_cancel_io",
        "reactor_cancel_io(&mut CoreReactor16, Handle<U64>, U64, U64) -> Result<U32, ReactorError>",
    ),
    (
        "reactor_complete_io",
        "reactor_complete_io(&mut CoreReactor16, Handle<U64>) -> Result<U32, ReactorError>",
    ),
    (
        "reactor_escalated_count",
        "reactor_escalated_count(&CoreReactor16) -> U32",
    ),
    (
        "reactor_has_unreported_escalations",
        "reactor_has_unreported_escalations(&CoreReactor16) -> Bool",
    ),
    (
        "reactor_sweep_stuck_drains_capped",
        "reactor_sweep_stuck_drains_capped(&mut CoreReactor16, U64, &mut [U32; 16], U32) -> U32",
    ),
    (
        "reactor_sweep_stuck_drains",
        "reactor_sweep_stuck_drains(&mut CoreReactor16, U64, &mut [U32; 16]) -> U32",
    ),
    (
        "reactor_complete_escalated_fd",
        "reactor_complete_escalated_fd(&mut CoreReactor16, U32) -> U32",
    ),
    // sn_sys::spsc
    ("spsc_new", "spsc_new() -> SpscRing16"),
    ("spsc_len", "spsc_len(&SpscRing16) -> U32"),
    ("spsc_is_empty", "spsc_is_empty(&SpscRing16) -> Bool"),
    ("spsc_is_full", "spsc_is_full(&SpscRing16) -> Bool"),
    (
        "spsc_push",
        "spsc_push(&mut SpscRing16, U64) -> Result<U32, RingError>",
    ),
    ("spsc_pop", "spsc_pop(&mut SpscRing16) -> Option<U64>"),
];

/// Returns the verified signature string for a known `sn-base`/`sn-sys` function.
pub fn suggest_stdlib_fn_sig(item: &str) -> Option<&'static str> {
    STDLIB_FN_SIGS
        .iter()
        .find(|(name, _)| *name == item)
        .map(|(_, sig)| *sig)
}

/// Returns an actionable hint for a call to an unknown function or path.
pub fn suggest_unknown_fn_hint(callee: &str) -> Option<String> {
    if callee.starts_with("sn_base::") || callee.starts_with("sn_sys::") {
        let tail = callee.rsplit("::").next().unwrap_or(callee);
        if let Some(path) = suggest_stdlib_import(tail) {
            if let Some(sig) = suggest_stdlib_fn_sig(tail) {
                return Some(format!(
                    "Hint: Shulni does not support inline qualified stdlib calls; add 'use {path}' at top level and call '{tail}' (signature: {sig})."
                ));
            }
            return Some(format!(
                "Hint: Shulni does not support inline qualified stdlib calls; add 'use {path}' at top level and use '{tail}'."
            ));
        }
        return Some(
            "Hint: Shulni does not support inline qualified stdlib calls; import a valid item at top level with 'use sn_base::...' or 'use sn_sys::...' and call it unqualified."
                .to_owned(),
        );
    }
    if let Some(path) = suggest_stdlib_import(callee) {
        if let Some(sig) = suggest_stdlib_fn_sig(callee) {
            return Some(format!("Hint: add 'use {path}' (signature: {sig})."));
        }
        return Some(format!("Hint: add 'use {path}'."));
    }
    if let Some(hint) = suggest_rust_only_stdlib_hint(callee) {
        return Some(hint.to_owned());
    }
    match callee {
        "min" | "max" => Some(
            "Hint: Shulni has no builtin 'min'/'max'; write 'if a < b { a } else { b }' or define a local helper function."
                .to_owned(),
        ),
        "return" => Some(
            "Hint: 'return' is a statement, not a function call or 'match' arm expression; write 'return x' with a space, or return the value directly from a 'match' arm."
                .to_owned(),
        ),
        "Handle::invalid" => Some(
            "Hint: Shulni has no 'Handle::invalid'; pass a Handle<T> parameter or return Option<Handle<T>> / Result<Handle<T>, E>."
                .to_owned(),
        ),
        "Fix::Add" => Some(
            "Hint: Shulni has no 'Fix::Add'; add integers with '+' or call 'wrap_add_u64' after 'use sn_base::math::wrap_add_u64'."
                .to_owned(),
        ),
        "ArenaSlice::new" | "arena_slice" => Some(
            "Hint: allocate ArenaSlice via 'use sn_base::slice::arena_alloc_zeroed' and call 'arena_alloc_zeroed(&mut arena, len)', or accept 'ArenaSlice' as a parameter."
                .to_owned(),
        ),
        "Bytes::new" | "Bytes::from" => Some(
            "Hint: accept Bytes as a parameter or use a fixed array '[U8; N]'.".to_owned(),
        ),
        "SiliconStepping::default" => Some(
            "Hint: 'SiliconStepping' has no 'default'; add 'use sn_sys::entropy::SiliconStepping' and pass 'SiliconStepping::HostOs'."
                .to_owned(),
        ),
        "println" | "print" | "eprintln" => Some(
            "Hint: Shulni has no 'println'; return values or declare an 'extern fn' with '! {Io}'."
                .to_owned(),
        ),
        "yield_io" => Some(
            "Hint: declare '@trusted_extern @no_trap extern fn yield_io() -> Unit ! {Io}' at top level, then call 'yield_io()'."
                .to_owned(),
        ),
        "unimplemented" | "todo" => Some(
            "Hint: Shulni has no 'unimplemented'; return a concrete value or 'Err(...)'."
                .to_owned(),
        ),
        "requires" | "ensures" => Some(
            "Hint: 'requires'/'ensures' are contract clauses placed after '! { ... }' and before '{ body }', not function calls."
                .to_owned(),
        ),
        "use" => Some(
            "Hint: 'use' imports must appear at top level before any 'fn', not inside a function body."
                .to_owned(),
        ),
        "Secret::new" => Some(
            "Hint: Shulni has no 'Secret::new'; accept 'Secret<Bytes>' as a parameter or return it from an '@allow_secret extern fn'."
                .to_owned(),
        ),
        "LockGuard::new" => Some(
            "Hint: 'LockGuard' has no '::new' constructor; accept 'g: LockGuard' as a parameter or declare 'extern fn acquire_lock() -> LockGuard ! {}' at top level."
                .to_owned(),
        ),
        "mutSome" | "mutOk" | "mutErr" => Some(
            "Hint: Shulni bindings are mutable by default and have no 'if let'; write 'match opt { Some(v) => ..., None => ... }' without 'mut'."
                .to_owned(),
        ),
        "sig_verify" | "pqc_verify" => Some(format!(
            "Hint: '{callee}' is not a builtin; declare '@allow_secret extern fn {callee}(pk: Secret<Bytes>, msg: U64, sig: Secret<Bytes>) -> Bool ! {{PqcSign}}' at top level."
        )),
        "Bool" => Some(
            "Hint: 'Bool' is a type, not a function; return 'true' or 'false', or compare values with '=='."
                .to_owned(),
        ),
        "keygen" | "kem_encap" | "kem_decap" | "sign" | "verify" | "seal" | "open" | "wrap"
        | "unwrap" => Some(format!(
            "Hint: '{callee}' is a crypto-index verb, not an 'sn_base::crypto' export; declare an '@allow_secret extern fn' wrapper with the matching '! {{PqcKem}}' or '! {{PqcSign}}' effect."
        )),
        "rand_u64" => Some(
            "Hint: 'rand_u64' is not a builtin; declare '@trusted_extern @no_trap extern fn rand_u64() -> U64 ! {Entropy}' at top level."
                .to_owned(),
        ),
        "trap_add_u32" | "trap_sub_u32" | "trap_mul_u32" | "trap_div_u32" | "trap_rem_u32" => Some(
            format!(
                "Hint: '{callee}' is not a stdlib function; use 'trap_add_u64'/'trap_sub_u64' (U64) or 'saturating_add_u32'/'saturating_sub_u32' (U32)."
            ),
        ),
        _ => {
            if callee.starts_with("return")
                && callee.len() > 6
                && callee.as_bytes()[6].is_ascii_uppercase()
            {
                return Some(
                    "Hint: add a space after 'return' (e.g. 'return Err(...)' or 'return Ok(...)')."
                        .to_owned(),
                );
            }
            if callee.starts_with("staticmut") {
                return Some(
                    "Hint: Shulni has no 'static mut' globals; pass mutable state as a '&mut' fn parameter (e.g. 'r: &mut SpscRing16') or declare a local 'let' binding."
                        .to_owned(),
                );
            }
            if matches!(callee, "letSome" | "letOk" | "letErr") {
                return Some(
                    "Hint: Shulni has no 'if let' / 'while let'; use 'match' on Option/Result."
                        .to_owned(),
                );
            }
            if let Some((head, method)) = callee.split_once("::")
                && matches!(
                    head,
                    "U16"
                        | "U32"
                        | "U64"
                        | "I16"
                        | "I32"
                        | "I64"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "i16"
                        | "i32"
                        | "i64"
                )
                && matches!(
                    method,
                    "from_le_bytes" | "to_le_bytes" | "from_be_bytes" | "to_be_bytes"
                )
            {
                return Some(
                    "Hint: Shulni integers have no 'from_le_bytes'/'to_le_bytes' methods; pack or unpack bytes with bit shifts ('<<', '>>', '|', '& 0xff')."
                        .to_owned(),
                );
            }
            if let Some((head, method)) = callee.split_once("::")
                && matches!(head, "T" | "E" | "K" | "V" | "U")
                && method == "new"
            {
                return Some(format!(
                    "Hint: declare a concrete struct/enum instead of generic placeholder '{head}::{method}'."
                ));
            }
            if let Some((head, method)) = callee.split_once("::")
                && matches!(
                    head,
                    "U8" | "U16"
                        | "U32"
                        | "U64"
                        | "I8"
                        | "I16"
                        | "I32"
                        | "I64"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                )
                && matches!(method, "zero" | "default" | "one" | "min_value" | "max_value")
            {
                return Some(format!(
                    "Hint: Shulni integer primitives have no associated constructors like '{callee}'; use integer literals (e.g. '0', '1') or 'sn_base::math::U32_MAX'/'U64_MAX'."
                ));
            }
            if callee.starts_with("entropy::") {
                return Some(
                    "Hint: 'entropy' is not an imported module namespace; use 'sn_sys::entropy::entropy_new' or declare a bodyless 'extern fn' with '! {Entropy}'."
                        .to_owned(),
                );
            }
            if callee.starts_with("PqcEnvelopeHeader::") {
                return Some(
                    "Hint: 'PqcEnvelopeHeader' is a struct with no associated methods; use free functions like 'sn_base::crypto::envelope_header_validate' or 'envelope_header_new'."
                        .to_owned(),
                );
            }
            if callee.starts_with("FrameArena256::") {
                return Some(
                    "Hint: 'FrameArena256' has no associated methods; add 'use sn_base::slice::arena_new' and call 'arena_new(1)' (signature: arena_new(U32) -> FrameArena256)."
                        .to_owned(),
                );
            }
            if callee.starts_with("Fixed::arena_") {
                return Some(
                    "Hint: 'Fixed' is not a Shulni type; add 'use sn_base::slice::FrameArena256' and call 'arena_new', 'arena_read_byte', or 'arena_write_byte'."
                        .to_owned(),
                );
            }
            if callee.starts_with("Fixed::") {
                return Some(
                    "Hint: 'Fixed' is not a Shulni type; declare a local enum or import the matching stdlib type."
                        .to_owned(),
                );
            }
            if callee.starts_with("SlabPool16::") {
                return Some(
                    "Hint: 'SlabPool16' has no associated methods; add 'use sn_base::lease::slab_new' and call 'slab_new(1)' (signature: slab_new(U32) -> SlabPool16)."
                        .to_owned(),
                );
            }
            if callee.starts_with("SpscRing16::") {
                return Some(
                    "Hint: 'SpscRing16' has no associated methods; add 'use sn_sys::spsc::spsc_new' and call 'spsc_new()' (signature: spsc_new() -> SpscRing16)."
                        .to_owned(),
                );
            }
            if callee.starts_with("CoreReactor16::") {
                return Some(
                    "Hint: 'CoreReactor16' has no associated methods; add 'use sn_sys::reactor::reactor_new' and call 'reactor_new(cap, mode)' (signature: reactor_new(U32, IdleWaitMode) -> CoreReactor16)."
                        .to_owned(),
                );
            }
            if callee.starts_with("BlockFfiPools::") {
                return Some(
                    "Hint: 'BlockFfiPools' has no associated methods; add 'use sn_sys::reactor::block_pools_new' and call 'block_pools_new(n, f, d)' (signature: block_pools_new(U32, U32, U32) -> BlockFfiPools)."
                        .to_owned(),
                );
            }
            if callee.starts_with("EntropyHealth::") {
                return Some(
                    "Hint: 'EntropyHealth' has no associated methods; add 'use sn_sys::entropy::entropy_new' and call 'entropy_new(SiliconStepping::HostOs)' (signature: entropy_new(SiliconStepping) -> EntropyHealth)."
                        .to_owned(),
                );
            }
            let root = callee.split("::").next().unwrap_or(callee);
            if callee.contains("::") && is_effect_symbol(root) {
                return Some(format!(
                    "Hint: '{root}' is a Shulni effect declared on fn signatures (! {{{root}}}), not a module; declare a bodyless 'extern fn' with '! {{{root}}}' and call it."
                ));
            }
            if callee.contains("::")
                && matches!(
                    root,
                    "U8" | "U16"
                        | "U32"
                        | "U64"
                        | "I8"
                        | "I16"
                        | "I32"
                        | "I64"
                        | "F32"
                        | "F64"
                        | "Bool"
                )
            {
                return Some(format!(
                    "Hint: primitive '{root}' has no associated functions; use literals (e.g. '0'), 'U32_MAX'/'U64_MAX', 'as_<int>_wrap(x)', or 'try_<int>(x)'."
                ));
            }
            if callee.contains("::") && root.len() == 1 && root.bytes().all(|b| b.is_ascii_uppercase())
            {
                return Some(format!(
                    "Hint: '{root}' has no associated items; declare a concrete local enum (e.g. 'enum MyError {{ ... }}') or pass a concrete value."
                ));
            }
            suggest_stdlib_import(root).map(|path| format!("Hint: add 'use {path}'."))
        }
    }
}

/// Returns an actionable hint when a `use` statement targets a mistyped stdlib item.
pub fn suggest_stdlib_item_typo_hint(target_mod: &str, item: &str) -> Option<String> {
    match (target_mod, item) {
        (
            "sn_base::math",
            "trap_add_u32" | "trap_sub_u32" | "trap_mul_u32" | "trap_div_u32" | "trap_rem_u32",
        ) => Some(
            "Hint: 'sn_base::math' provides 64-bit trapping ops ('trap_add_u64', 'trap_sub_u64', ...) and 32-bit saturating ops ('saturating_add_u32', 'saturating_sub_u32')."
                .to_owned(),
        ),
        ("sn_base::math", "trap_eq_u32" | "trap_eq_u64") => Some(format!(
            "Hint: use '==' / '!=' for integer equality instead of '{item}'."
        )),
        ("sn_base::slice", "arena_slice" | "arena_len") => Some(format!(
            "Hint: use 'ArenaSlice' (type), 'arena_alloc_zeroed', or 'arena_remaining' instead of '{item}'."
        )),
        ("sn_sys::reactor", "yield_io") => Some(
            "Hint: 'yield_io' is not a stdlib export; keep or declare 'extern fn yield_io() -> Unit ! {Io}' at top level and omit every 'use' import of that name."
                .to_owned(),
        ),
        ("sn_base", "lock" | "LockGuard" | "unlock") => Some(
            "Hint: 'LockGuard' is a language builtin (no 'use' import); declare 'extern fn unlock(g: LockGuard) -> Unit ! {}' at top level."
                .to_owned(),
        ),
        _ => None,
    }
}

/// Returns an actionable hint when a `use` statement targets a stdlib module path instead of an item.
pub fn suggest_stdlib_module_hint(joined_path: &str) -> Option<&'static str> {
    match joined_path {
        "sn_base::math" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::math::trap_add_u64'), not a module path.",
        ),
        "sn_base::slice" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::slice::arena_alloc_zeroed'), not a module path.",
        ),
        "sn_base::lease" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::lease::slab_new'), not a module path.",
        ),
        "sn_base::crypto" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::crypto::CryptoError'), not a module path.",
        ),
        "sn_base::inline_buf" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::inline_buf::InlineBuf'), not a module path.",
        ),
        "sn_base::inline_str" => Some(
            "Hint: import an exact item (e.g. 'use sn_base::inline_str::InlineStr'), not a module path.",
        ),
        "sn_sys::spsc" => Some(
            "Hint: import an exact item (e.g. 'use sn_sys::spsc::spsc_new'), not a module path.",
        ),
        "sn_sys::entropy" => Some(
            "Hint: import an exact item (e.g. 'use sn_sys::entropy::entropy_new'), not a module path.",
        ),
        "sn_sys::reactor" => Some(
            "Hint: import an exact item (e.g. 'use sn_sys::reactor::reactor_new'), not a module path.",
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggest_guide_topic_bounds_oversized_queries_and_keeps_typos() {
        let huge = "a".repeat(100_000);
        assert_eq!(suggest_guide_topic(&huge), None);
        assert_eq!(suggest_guide_topic("cripto"), Some("crypto"));
        assert_eq!(suggest_guide_topic("sn-base::slc"), Some("slice"));
        assert_eq!(suggest_guide_topic("sn_sys::react"), Some("reactor"));
    }

    #[test]
    fn render_guide_card_sanitizes_and_bounds_unknown_topic_errors() {
        let dirty = format!("bad\x1b[31m\u{202E}\u{200B}\u{E0001}{}", "z".repeat(100));
        let err = match render_guide_card(&dirty) {
            Err(e) => e,
            Ok(_) => panic!("expected unknown topic error"),
        };
        assert!(!err.contains('\x1b'));
        assert!(!err.contains('\u{202E}'));
        assert!(!err.contains('\u{200B}'));
        assert!(!err.contains('\u{E0001}'));
        assert!(err.len() < 256, "error message should stay bounded: {err}");
    }

    #[test]
    fn effect_symbols_and_unknown_fn_hints_cover_run13_gaps() {
        assert!(is_effect_symbol("Entropy"));
        assert!(is_effect_symbol("PqcKem"));
        assert!(!is_effect_symbol("TrapKind"));

        let ent_hint = suggest_unknown_fn_hint("Entropy::next_u8").unwrap_or_default();
        assert!(ent_hint.contains("! {Entropy}"));

        let bytes_hint = suggest_unknown_fn_hint("Bytes::from").unwrap_or_default();
        assert!(bytes_hint.contains("[U8; N]"));

        let pqc_hint = suggest_unknown_fn_hint("pqc_verify").unwrap_or_default();
        assert!(pqc_hint.contains("@allow_secret extern fn pqc_verify"));

        let bool_hint = suggest_unknown_fn_hint("Bool").unwrap_or_default();
        assert!(bool_hint.contains("type, not a function"));

        let kem_hint = suggest_unknown_fn_hint("kem_encap").unwrap_or_default();
        assert!(kem_hint.contains("crypto-index verb"));

        let slice_hint = suggest_unknown_ident_hint("ArenaSlice::new").unwrap_or_default();
        assert!(slice_hint.contains("arena_alloc_zeroed"));

        let ret_hint = suggest_unknown_fn_hint("returnErr").unwrap_or_default();
        assert!(ret_hint.contains("space after 'return'"));

        let ret_ident_hint = suggest_unknown_ident_hint("return").unwrap_or_default();
        assert!(ret_ident_hint.contains("not a 'match' arm expression"));

        let yield_io_hint =
            suggest_stdlib_item_typo_hint("sn_sys::reactor", "yield_io").unwrap_or_default();
        assert!(yield_io_hint.contains("extern fn yield_io() -> Unit ! {Io}"));
        assert!(yield_io_hint.contains("omit every 'use' import"));

        let yield_io_fn_hint = suggest_unknown_fn_hint("yield_io").unwrap_or_default();
        assert!(yield_io_fn_hint.contains("extern fn yield_io() -> Unit ! {Io}"));

        let underscore_hint = suggest_unknown_ident_hint("_").unwrap_or_default();
        assert!(underscore_hint.contains("match pattern only"));

        let handle_ident_hint = suggest_unknown_ident_hint("Handle").unwrap_or_default();
        assert!(handle_ident_hint.contains("type, not a value"));

        let lock_new_hint = suggest_unknown_fn_hint("LockGuard::new").unwrap_or_default();
        assert!(lock_new_hint.contains("accept 'g: LockGuard'"));

        let mut_some_hint = suggest_unknown_fn_hint("mutSome").unwrap_or_default();
        assert!(mut_some_hint.contains("no 'if let'"));

        let static_fn_hint =
            suggest_unknown_fn_hint("staticmut_ring::SpscRing16").unwrap_or_default();
        assert!(static_fn_hint.contains("no 'static mut' globals"));

        let lock_mod_hint = suggest_stdlib_item_typo_hint("sn_base", "lock").unwrap_or_default();
        assert!(lock_mod_hint.contains("LockGuard"));
        assert!(lock_mod_hint.contains("extern fn unlock"));

        let static_hint = suggest_unknown_ident_hint("staticmut").unwrap_or_default();
        assert!(static_hint.contains("&mut"));

        let wild_hint = suggest_unknown_ident_hint("_").unwrap_or_default();
        assert!(wild_hint.contains("match pattern only"));

        let prim_ident_hint = suggest_unknown_ident_hint("U32::MAX").unwrap_or_default();
        assert!(prim_ident_hint.contains("primitive 'U32' has no associated"));

        let tparam_ident_hint =
            suggest_unknown_ident_hint("E::InvalidOperation").unwrap_or_default();
        assert!(tparam_ident_hint.contains("concrete local enum"));

        let prim_fn_hint = suggest_unknown_fn_hint("U32::from_zeroed_const").unwrap_or_default();
        assert!(prim_fn_hint.contains("primitive 'U32' has no associated functions"));

        let tparam_fn_hint = suggest_unknown_fn_hint("E::InvalidOperation").unwrap_or_default();
        assert!(tparam_fn_hint.contains("concrete local enum"));

        let minmax_hint = suggest_unknown_fn_hint("max").unwrap_or_default();
        assert!(minmax_hint.contains("no builtin 'min'/'max'"));

        let fix_add_hint = suggest_unknown_fn_hint("Fix::Add").unwrap_or_default();
        assert!(fix_add_hint.contains("no 'Fix::Add'"));
        assert!(fix_add_hint.contains("wrap_add_u64"));

        let fixed_arena_hint = suggest_unknown_fn_hint("Fixed::arena_new").unwrap_or_default();
        assert!(fixed_arena_hint.contains("'Fixed' is not a Shulni type"));
        assert!(fixed_arena_hint.contains("arena_new"));

        let fixed_pass_hint = suggest_unknown_fn_hint("Fixed::Pass").unwrap_or_default();
        assert!(fixed_pass_hint.contains("declare a local enum"));
        assert!(!fixed_pass_hint.contains("FrameArena256"));

        let base_card = render_guide_card("base").unwrap_or_default();
        assert!(base_card.contains("LeaseError::StaleGeneration"));
        assert!(!base_card.contains("slab_acquire"));

        let bare_prim_hint = suggest_unknown_ident_hint("U8").unwrap_or_default();
        assert!(bare_prim_hint.contains("primitive type, not a value"));

        let fn_mut_hint = suggest_unknown_type_hint("FnMutResult").unwrap_or_default();
        assert!(fn_mut_hint.contains("bans closures"));

        let ret_fn_hint = suggest_unknown_fn_hint("return").unwrap_or_default();
        assert!(ret_fn_hint.contains("not a function call"));

        let rules = validate_gbnf_grammar(render_llama_gbnf()).unwrap_or(0);
        assert!(rules >= 35);
    }
}
