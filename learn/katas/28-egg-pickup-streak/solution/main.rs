pub fn egg_pickup_points(streak: u32) -> u32 {
    match streak {
        0 => 0,
        1 => 250,
        2 => 500,
        3 => 750,
        _ => 1_000,
    }
}

#[test]
fn scores_egg_pickup_streak_with_cap() {
    assert_eq!(egg_pickup_points(0), 0);
    assert_eq!(egg_pickup_points(1), 250);
    assert_eq!(egg_pickup_points(2), 500);
    assert_eq!(egg_pickup_points(3), 750);
    assert_eq!(egg_pickup_points(4), 1_000);
    assert_eq!(egg_pickup_points(12), 1_000);
}
