#![no_main]

use libfuzzer_sys::fuzz_target;
use sn_reg::bundle;
use sn_reg::sha256::sha256_hex;

fuzz_target!(|data: &[u8]| {
    let digest = sha256_hex(data);
    let _ = bundle::parse_and_verify_bundle(data, &digest);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = bundle::validate_safe_rel_path(text);
    }
});
