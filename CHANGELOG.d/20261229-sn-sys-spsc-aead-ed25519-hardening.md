### Security

* Add ChaCha20 block-counter wrap guards, zeroize AEAD tag and XChaCha20 nonce scratch buffers, and wipe Ed25519 `ExtendedPoint` intermediates in `sn-sys`.
