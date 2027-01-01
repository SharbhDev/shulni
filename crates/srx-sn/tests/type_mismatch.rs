//! Regression tests for `IR_TYPE_MISMATCH`: an aggregate type converts only to
//! the same type. The backends drop or miscompile every other form.

use srx_sn::check_source;

const PRELUDE: &str = "\
pub struct P { x: U8 }
pub struct Q { x: U64 }
pub struct H { a: [U8; 2] }
pub struct Box<T> { v: T }
pub enum E { A(U64), B }
pub enum C { R, G }
";

fn codes(name: &str, items: &str) -> Vec<String> {
    check_source(&format!("{name}.sn"), &format!("{PRELUDE}{items}\n"))
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn a_mismatched_aggregate_is_rejected_at_each_sink() {
    let cases = [
        (
            "let_elem",
            "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: [U64; 2] = a  x[0] }",
        ),
        (
            "let_len",
            "pub fn f(a: [U8; 2]) -> U8 ! {} { let x: [U8; 3] = a  x[0] }",
        ),
        (
            "let_struct",
            "pub fn f(a: P) -> U64 ! {} { let x: Q = a  x.x }",
        ),
        (
            "let_opt",
            "pub fn f(a: Option<U8>) -> Option<U64> ! {} { let x: Option<U64> = a  x }",
        ),
        (
            "let_res",
            "pub fn f(a: Result<U8, U8>) -> Result<U64, U8> ! {} { let x: Result<U64, U8> = a  x }",
        ),
        ("let_enum", "pub fn f(a: P) -> E ! {} { let x: E = a  x }"),
        (
            "let_generic",
            "pub fn f(a: Box<U8>) -> U64 ! {} { let x: Box<U64> = a  x.v }",
        ),
        (
            "scalar_from_array",
            "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: U64 = a  x }",
        ),
        (
            "array_from_scalar",
            "pub fn f(a: U8) -> U8 ! {} { let x: [U8; 2] = a  x[0] }",
        ),
        (
            "literal_short",
            "pub fn f() -> U8 ! {} { let x: [U8; 3] = [1, 2]  x[0] }",
        ),
        (
            "literal_long",
            "pub fn f() -> U8 ! {} { let x: [U8; 1] = [1, 2]  x[0] }",
        ),
        (
            "repeat_length",
            "pub fn f() -> U8 ! {} { let x: [U8; 3] = [1; 2]  x[0] }",
        ),
        (
            "array_literal_to_scalar",
            "pub fn f() -> U64 ! {} { let x: U64 = [1, 2]  x }",
        ),
        (
            "struct_literal",
            "pub fn f() -> U64 ! {} { let x: Q = P { x: 1 }  x.x }",
        ),
        (
            "some_to_scalar",
            "pub fn f(a: U8) -> U64 ! {} { let x: U64 = Some(a)  x }",
        ),
        (
            "some_to_result",
            "pub fn f(a: U8) -> Result<U8, U8> ! {} { Some(a) }",
        ),
        ("variant_to_struct", "pub fn f() -> P ! {} { E::A(1) }"),
        (
            "some_payload_let",
            "pub fn f(a: [U8; 2]) -> Option<[U64; 2]> ! {} { let x: Option<[U64; 2]> = Some(a)  x }",
        ),
        (
            "some_payload",
            "pub fn f(a: [U8; 2]) -> Option<[U64; 2]> ! {} { Some(a) }",
        ),
        (
            "assign",
            "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: [U64; 2] = [0, 0]  x = a  x[0] }",
        ),
        (
            "assign_inferred",
            "pub fn f(a: [U8; 2]) -> U64 ! {} { let x = [0, 0]  x = a  x[0] }",
        ),
        (
            "assign_struct",
            "pub fn f(a: P) -> U64 ! {} { let x = Q { x: 0 }  x = a  x.x }",
        ),
        (
            "assign_field",
            "pub fn f(a: [U64; 2]) -> U8 ! {} { let h = H { a: [0, 0] }  h.a = a  h.a[0] }",
        ),
        (
            "assign_index",
            "pub fn f(a: P) -> U64 ! {} { let m = [Q { x: 0 }]  m[0] = a  m[0].x }",
        ),
        (
            "compound_assign",
            "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: U64 = 0  x += a  x }",
        ),
        (
            "struct_field",
            "pub fn f(a: [U64; 2]) -> U8 ! {} { let h = H { a: a }  h.a[0] }",
        ),
        (
            "array_element",
            "pub fn f(a: [U64; 2]) -> U8 ! {} { let t: [[U8; 2]; 1] = [a]  t[0][0] }",
        ),
        (
            "array_repeat",
            "pub fn f(a: [U64; 2]) -> U8 ! {} { let t: [[U8; 2]; 2] = [a; 2]  t[0][0] }",
        ),
        (
            "mixed_elements",
            "pub fn f(a: [U8; 2], b: [U64; 2]) -> U8 ! {} { let t = [a, b]  t[0][0] }",
        ),
        (
            "call_argument",
            "fn g(a: [U8; 2]) -> U8 ! {} { a[0] }\npub fn f(a: [U64; 2]) -> U8 ! {} { g(a) }",
        ),
        (
            "call_result",
            "fn g() -> [U8; 2] ! {} { [1, 2] }\npub fn f() -> U64 ! {} { let x: [U64; 2] = g()  x[0] }",
        ),
        (
            "return",
            "pub fn f(a: [U8; 2]) -> [U64; 2] ! {} { return a }",
        ),
        ("tail", "pub fn f(a: [U8; 2]) -> [U64; 2] ! {} { a }"),
        (
            "tail_option",
            "pub fn f(a: Option<U8>) -> Option<U64> ! {} { a }",
        ),
        (
            "if_arm",
            "pub fn f(a: [U8; 2], c: Bool) -> U64 ! {} { let x: [U64; 2] = if c { a } else { [0, 0] }  x[0] }",
        ),
        (
            "if_mixed",
            "pub fn f(a: [U8; 2], b: [U64; 2], c: Bool) -> U64 ! {} { let x = if c { b } else { a }  x[0] }",
        ),
        (
            "match_arm",
            "pub fn f(a: [U8; 2], c: Bool) -> [U64; 2] ! {} { match c { _ => a, } }",
        ),
        (
            "match_binding",
            "pub fn f(o: Option<[U8; 2]>) -> [U64; 2] ! {} { match o { Some(v) => v, None => [0, 0], } }",
        ),
        (
            "try_payload",
            "pub fn f(a: Option<[U8; 2]>) -> Option<U64> ! {} { let x: [U64; 2] = a?  Some(x[0]) }",
        ),
        (
            "try_error",
            "pub fn f(a: Result<U8, [U8; 2]>) -> Result<U8, [U64; 2]> ! {} { let v = a?  Ok(v) }",
        ),
        (
            "const_length",
            "pub const K: [U8; 3] = [1, 2]\npub fn f() -> U8 ! {} { K[0] }",
        ),
        (
            "const_read",
            "pub const K: [U8; 2] = [1, 2]\npub fn f() -> U64 ! {} { let x: [U64; 2] = K  x[0] }",
        ),
    ];
    let accepted: Vec<String> = cases
        .iter()
        .map(|(name, items)| (name, codes(name, items)))
        .filter(|(_, found)| !found.iter().any(|c| c == "IR_TYPE_MISMATCH"))
        .map(|(name, found)| format!("{name}: {found:?}"))
        .collect();
    assert!(accepted.is_empty(), "{accepted:#?}");
}

#[test]
fn a_matching_aggregate_stays_accepted() {
    let cases = [
        (
            "same",
            "pub fn f(a: [U8; 2]) -> U8 ! {} { let x: [U8; 2] = a  let y = x  y[0] }",
        ),
        (
            "literal_elements",
            "pub fn f(b: U8) -> U64 ! {} { let x: [U64; 2] = [b, b]  x[0] }",
        ),
        (
            "some_widens",
            "pub fn f(b: U8) -> Option<U64> ! {} { Some(b) }",
        ),
        (
            "some_array_widens",
            "pub fn f(b: U8) -> Option<[U64; 2]> ! {} { Some([b, b]) }",
        ),
        (
            "if_literals",
            "pub fn f(c: Bool) -> [U8; 2] ! {} { let x: [U8; 2] = if c { [1, 2] } else { [3, 4] }  x }",
        ),
        (
            "if_struct_none",
            "pub fn f(p: P, c: Bool) -> U8 ! {} { let o = if c { Some(p) } else { None }  match o { Some(v) => v.x, None => 0, } }",
        ),
        (
            "ok_err",
            "pub fn f(b: U8, c: Bool) -> U8 ! {} { let r = if c { Ok(b) } else { Err(b) }  match r { Ok(v) => v, Err(e) => e, } }",
        ),
        (
            "err_struct",
            "pub fn f(p: P, c: Bool) -> U8 ! {} { let r: Result<U8, P> = if c { Ok(1) } else { Err(p) }  match r { Ok(v) => v, Err(e) => e.x, } }",
        ),
        (
            "generic",
            "pub fn f(a: U8) -> U8 ! {} { let b: Box<U8> = Box { v: a }  let c = b  c.v }",
        ),
        (
            "generic_argument",
            "fn g(b: Box<U64>) -> U64 ! {} { b.v }\npub fn f() -> U64 ! {} { g(Box { v: 1 }) }",
        ),
        (
            "tagged_enum",
            "pub fn f(b: U64, c: Bool) -> U64 ! {} { let e: E = if c { E::A(b) } else { E::B }  let g = e  match g { E::A(v) => v, E::B => 0, } }",
        ),
        (
            "unit_enum",
            "pub fn f() -> U32 ! {} { let x = C::R  let y: C = x  match y { C::R => 1, C::G => 2, } }",
        ),
        (
            "handle_array",
            "pub fn f() -> Bool ! {Alloc} { let h: Handle<P> = handle_new(0, 1)  let a: [Handle<P>; 2] = [h, h]  a[0].is_valid() }",
        ),
        (
            "handle_new_array",
            "pub fn f() -> Bool ! {} { let a: [Handle<P>; 2] = [handle_new(0, 1), handle_new(1, 1)]  a[0].is_valid() }",
        ),
        (
            "nested",
            "pub fn f(a: [U8; 2]) -> U8 ! {} { let t: [[U8; 2]; 2] = [a, [1, 2]]  t[1][0] }",
        ),
        (
            "field",
            "pub fn f(a: [U8; 2]) -> U8 ! {} { let h = H { a: a }  let x: [U8; 2] = h.a  x[0] }",
        ),
        (
            "borrow",
            "fn g(a: &[U8; 2]) -> U8 ! {} { a[0] }\npub fn f(a: [U8; 2]) -> U8 ! {} { g(&a) }",
        ),
        (
            "call_result",
            "fn g() -> [U8; 2] ! {} { [1, 2] }\npub fn f() -> U8 ! {} { let x: [U8; 2] = g()  x[0] }",
        ),
        (
            "try_same_error",
            "pub fn f(a: Result<U8, [U8; 2]>) -> Result<U8, [U8; 2]> ! {} { let v = a?  Ok(v) }",
        ),
        (
            "const_array",
            "pub const K: [U8; 2] = [1, 2]\npub fn f() -> U8 ! {} { let x: [U8; 2] = K  x[0] }",
        ),
        (
            "literal_let",
            "pub fn f() -> U64 ! {} { let x = [0, 0]  let y: [U64; 2] = x  y[0] }",
        ),
    ];
    let rejected: Vec<String> = cases
        .iter()
        .map(|(name, items)| (name, codes(name, items)))
        .filter(|(_, found)| !found.is_empty())
        .map(|(name, found)| format!("{name}: {found:?}"))
        .collect();
    assert!(rejected.is_empty(), "{rejected:#?}");
}

/// The IR type inference gives `let o = None` the type `U64`. Both backends use
/// that type and drop a later `Option` value.
#[test]
fn a_binding_typed_by_none_needs_an_annotation() {
    let body = |let_o: &str| {
        format!(
            "pub fn f(q: Option<P>) -> U8 ! {{}} {{ {let_o}  o = q  match o {{ Some(v) => v.x, None => 0, }} }}"
        )
    };
    let found = codes("guessed", &body("let o = None"));
    assert!(found.iter().any(|c| c == "IR_TYPE_MISMATCH"), "{found:?}");
    let annotated = codes("annotated", &body("let o: Option<P> = None"));
    assert_eq!(annotated, Vec::<String>::new());
}

#[test]
fn type_mismatch_hints_separate_aggregate_and_scalar_targets() {
    let aggregate = check_source(
        "agg.sn",
        &format!("{PRELUDE}pub fn f(a: P) -> U64 ! {{}} {{ let x: Q = a  x.x }}\n"),
    )
    .err()
    .unwrap_or_default()
    .into_iter()
    .map(|d| d.message)
    .collect::<Vec<_>>()
    .join("\n");
    assert!(
        aggregate.contains("Hint: build the target value field by field"),
        "{aggregate}"
    );

    let scalar = check_source(
        "scalar.sn",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let x: U64 = a  x }\n",
    )
    .err()
    .unwrap_or_default()
    .into_iter()
    .map(|d| d.message)
    .collect::<Vec<_>>()
    .join("\n");
    assert!(
        scalar.contains("Hint: do not assign an aggregate value to a scalar type"),
        "{scalar}"
    );

    let handle = check_source(
        "handle.sn",
        "pub fn f(a: [U8; 2]) -> U64 ! {} { let h: Handle<U64> = a  0 }\n",
    )
    .err()
    .unwrap_or_default()
    .into_iter()
    .map(|d| d.message)
    .collect::<Vec<_>>()
    .join("\n");
    assert!(
        handle.contains("Hint: pass a Handle<T> parameter or keep the Handle<T>"),
        "{handle}"
    );

    let borrow = check_source(
        "borrow.sn",
        &format!(
            "{PRELUDE}fn take(r: &mut P) -> U8 ! {{}} {{ r.x }}\npub fn f(h: Handle<U64>) -> U8 ! {{}} {{ take(h) }}\n"
        ),
    )
    .err()
    .unwrap_or_default()
    .into_iter()
    .map(|d| d.message)
    .collect::<Vec<_>>()
    .join("\n");
    assert!(
        borrow.contains("Hint: pass the matching '&mut T' parameter"),
        "{borrow}"
    );
}
