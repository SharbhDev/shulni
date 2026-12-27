pub fn accept_ed25519_key(key: &[u8]) -> bool {
    key.len() == 32 && key.iter().any(|&b| b != 0)
}

#[test]
fn rejects_all_zero_or_short_ed25519_public_keys() {
    let mut good = [0u8; 32];
    good[0] = 7;
    assert!(accept_ed25519_key(&good));
    assert!(!accept_ed25519_key(&[0u8; 32]));
    assert!(!accept_ed25519_key(&[1u8; 31]));
}
