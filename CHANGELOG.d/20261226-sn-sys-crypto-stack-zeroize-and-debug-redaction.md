### Security

- Zeroize SHA-256, SHA-512, Keccak, ML-DSA-65, entropy, and DTN stack scratch buffers in `sn-sys` to prevent residual secret exposure.
- Redact `ConditionedEntropy` pool state and `SnOpticalQrAssembler` payload storage from `Debug` output in `sn-sys`.
