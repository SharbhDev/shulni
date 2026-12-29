#![no_main]

use libfuzzer_sys::fuzz_target;
use sn_lsp::{LspProfile, LspServer, json, transport};
use std::io::{BufReader, Cursor};

fuzz_target!(|data: &[u8]| {
    let mut reader = BufReader::new(Cursor::new(data));
    let _ = transport::read_message(&mut reader);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = json::parse_json(text);
        let mut server = LspServer::new(LspProfile::HostOsSlab);
        let _ = server.handle_message(text);
    }
});
