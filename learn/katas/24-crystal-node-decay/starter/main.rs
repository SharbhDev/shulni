pub fn damage_crystal(hp: u8, dmg: u8) -> (u8, bool) {
    let _ = dmg;
    (hp, false)
}

#[test]
fn decays_crystal_hp_and_flags_destruction_once() {
    assert_eq!(damage_crystal(3, 1), (2, false));
    assert_eq!(damage_crystal(2, 2), (0, true));
    assert_eq!(damage_crystal(1, 5), (0, true));
    assert_eq!(damage_crystal(0, 1), (0, false));
    assert_eq!(damage_crystal(3, 0), (3, false));
}
