//! Deterministic pure-Rust fuzz-smoke harness for `sn-reg` bundle parsing and path validation.

use sn_reg::bundle::{self, BundleFile};
use sn_reg::sha256::sha256_hex;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

#[test]
fn sn_reg_deterministic_fuzz_smoke_500_inputs() -> Result<(), String> {
    let mut rng = Rng(0x2E60_B00D_1E55_0007);
    let sample = b"pub fn ok() -> U32 ! {} { 1 }\n".to_vec();
    let (valid_bytes, valid_hash) = bundle::encode_bundle(
        "demo",
        "0.1.0",
        "abc",
        "def",
        true,
        1,
        vec![BundleFile {
            rel_path: "src/lib.sn".to_owned(),
            sha256: sha256_hex(&sample),
            bytes: sample,
        }],
    )?;
    assert!(bundle::parse_and_verify_bundle(&valid_bytes, &valid_hash).is_ok());

    let bad_paths = [
        "",
        "/",
        "/etc/passwd",
        "..",
        "../secret.sn",
        "src/../../evil.sn",
        "src\\lib.sn",
        "C:/foo.sn",
        "src//lib.sn",
        "src/./lib.sn",
        "src/a\0b.sn",
        "src/a\nb.sn",
    ];
    for p in bad_paths {
        assert!(
            bundle::validate_safe_rel_path(p).is_err(),
            "expected unsafe path rejection for {p:?}"
        );
    }

    for i in 0..500usize {
        let mut buf = valid_bytes.clone();
        if i % 3 == 0 && !buf.is_empty() {
            let cut = usize::try_from(rng.next()).unwrap_or(0) % buf.len();
            buf.truncate(cut);
        } else {
            let flips = (rng.next() % 5) + 1;
            for _ in 0..flips {
                if !buf.is_empty() {
                    let idx = usize::try_from(rng.next()).unwrap_or(0) % buf.len();
                    buf[idx] ^= (rng.next() & 0xFF) as u8;
                }
            }
        }
        let digest = sha256_hex(&buf);
        let _ = bundle::parse_and_verify_bundle(&buf, &digest);
        // Must always reject when checked against original hash unless unchanged.
        if buf != valid_bytes {
            assert!(bundle::parse_and_verify_bundle(&buf, &valid_hash).is_err());
        }
    }
    Ok(())
}
