pub fn apply_bunker_event(hp: u8, damage: u8, repair: u8, max_hp: u8) -> u8 {
    if hp == 0 {
        return 0;
    }
    hp.saturating_sub(damage).saturating_add(repair).min(max_hp)
}

#[test]
fn saturates_bunker_damage_and_repair() {
    assert_eq!(apply_bunker_event(2, 1, 0, 2), 1);
    assert_eq!(apply_bunker_event(1, 5, 0, 2), 0);
    assert_eq!(apply_bunker_event(1, 0, 3, 2), 2);
    assert_eq!(apply_bunker_event(0, 0, 1, 2), 0);
}
