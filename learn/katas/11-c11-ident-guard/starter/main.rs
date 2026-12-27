pub fn valid_c11_ident(name: &str) -> bool {
    !name.is_empty()
}

#[test]
fn rejects_invalid_or_reserved_c11_identifiers() {
    assert!(valid_c11_ident("sn_main_0"));
    assert!(!valid_c11_ident(""));
    assert!(!valid_c11_ident("9bad"));
    assert!(!valid_c11_ident("bad-name"));
    assert!(!valid_c11_ident("return"));
}
