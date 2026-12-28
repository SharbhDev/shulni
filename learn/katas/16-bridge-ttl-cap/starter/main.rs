pub fn bridge_active(elapsed_ms: u32, ttl_ms: u32, max_ttl_ms: u32) -> bool {
    let _ = (elapsed_ms, ttl_ms, max_ttl_ms);
    true
}

#[test]
fn enforces_molten_bridge_ttl_bounds() {
    assert!(bridge_active(500, 2_200, 5_000));
    assert!(!bridge_active(2_200, 2_200, 5_000));
    assert!(!bridge_active(0, 0, 5_000));
    assert!(!bridge_active(100, 6_000, 5_000));
}
