pub fn apply_edit_cas<'a>(
    current_hash: u64,
    expected_hash: u64,
    new_body: &'a str,
) -> Option<&'a str> {
    if current_hash == expected_hash {
        Some(new_body)
    } else {
        None
    }
}

#[test]
fn rejects_stale_function_lease_and_applies_matching_patch() {
    assert_eq!(apply_edit_cas(0x11, 0x11, "fn ok() {}"), Some("fn ok() {}"));
    assert_eq!(apply_edit_cas(0x11, 0x22, "fn stale() {}"), None);
}
