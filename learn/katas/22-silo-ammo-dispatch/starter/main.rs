pub fn pick_silo(ammo: &[u16; 3], target_x: i32) -> Option<usize> {
    let _ = (ammo, target_x);
    None
}

#[test]
fn picks_nearest_loaded_silo_with_low_index_tiebreak() {
    assert_eq!(pick_silo(&[2, 2, 2], 0), Some(1));
    assert_eq!(pick_silo(&[2, 0, 2], 0), Some(0));
    assert_eq!(pick_silo(&[0, 1, 5], 5), Some(2));
    assert_eq!(pick_silo(&[0, 0, 0], -6), None);
}
