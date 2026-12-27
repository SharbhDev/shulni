pub fn zeroize_secret(buf: &mut [u8]) {
    for slot in buf.iter_mut() {
        *slot = 0;
    }
}

#[test]
fn wipes_secret_buffer_bytes_to_zero() {
    let mut secret = [0x42u8, 0x99, 0xde, 0xad, 0xbe, 0xef];
    zeroize_secret(&mut secret);
    assert!(secret.iter().all(|&b| b == 0));
}
