pub fn valid_c11_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(name, "int" | "return" | "void")
}

#[test]
fn rejects_invalid_or_reserved_c11_identifiers() {
    assert!(valid_c11_ident("sn_main_0"));
    assert!(!valid_c11_ident(""));
    assert!(!valid_c11_ident("9bad"));
    assert!(!valid_c11_ident("bad-name"));
    assert!(!valid_c11_ident("return"));
}
