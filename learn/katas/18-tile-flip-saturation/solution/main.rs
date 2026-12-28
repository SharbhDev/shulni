pub fn next_tile_state(cur: u8, target: u8, toggle: bool) -> u8 {
    if target == 0 {
        0
    } else if toggle && cur >= target {
        target - 1
    } else {
        cur.saturating_add(1).min(target)
    }
}

#[test]
fn saturates_tile_flip_to_target() {
    assert_eq!(next_tile_state(0, 2, false), 1);
    assert_eq!(next_tile_state(2, 2, false), 2);
    assert_eq!(next_tile_state(1, 1, true), 0);
    assert_eq!(next_tile_state(0, 0, true), 0);
}
