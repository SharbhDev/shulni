#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data) {
        if let Ok(ir) = srx_sn::check_source("fuzz.sn", src) {
            let sidecar = srx_sn::cas::build_sidecar(&ir, src, 1);
            let _ = srx_sn::cas::render_sidecar_yaml(&sidecar);
        }
        let _ = srx_sn::c11::parse_source_map_yaml(src);
        let _ = srx_sn::c11::scrub_source_map_for_diagnostics(src);
    }
});
