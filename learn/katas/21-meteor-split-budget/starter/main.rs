pub fn can_split(tier: u8, active: usize, max_meteors: usize) -> usize {
    let _ = (tier, active, max_meteors);
    2
}

#[test]
fn caps_meteor_splits_by_tier_and_budget() {
    assert_eq!(can_split(3, 10, 40), 2);
    assert_eq!(can_split(2, 38, 40), 2);
    assert_eq!(can_split(2, 39, 40), 0);
    assert_eq!(can_split(1, 5, 40), 0);
}
