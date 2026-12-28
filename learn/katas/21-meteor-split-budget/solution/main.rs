pub fn can_split(tier: u8, active: usize, max_meteors: usize) -> usize {
    if tier > 1 && active.checked_add(2).is_some_and(|n| n <= max_meteors) {
        2
    } else {
        0
    }
}

#[test]
fn caps_meteor_splits_by_tier_and_budget() {
    assert_eq!(can_split(3, 10, 40), 2);
    assert_eq!(can_split(2, 38, 40), 2);
    assert_eq!(can_split(2, 39, 40), 0);
    assert_eq!(can_split(1, 5, 40), 0);
}
