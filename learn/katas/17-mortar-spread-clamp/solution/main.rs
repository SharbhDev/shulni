pub fn mortar_volley_allowed(shells: u8, max_shells: u8, heat: u32, cost: u32, max_heat: u32) -> bool {
    (1..=max_shells).contains(&shells) && heat.checked_add(cost).is_some_and(|h| h <= max_heat)
}

#[test]
fn clamps_mortar_spread_and_heat() {
    assert!(mortar_volley_allowed(3, 3, 40, 30, 100));
    assert!(!mortar_volley_allowed(0, 3, 0, 10, 100));
    assert!(!mortar_volley_allowed(4, 3, 0, 10, 100));
    assert!(!mortar_volley_allowed(3, 3, 80, 30, 100));
    assert!(!mortar_volley_allowed(3, 3, u32::MAX, 1, u32::MAX));
}
