pub fn rescue_bonus(caught_air: bool, safe_landed: bool, intact_colonists: u32) -> u32 {
    (if caught_air { 500 } else { 0 })
        + (if safe_landed { 500 } else { 0 })
        + intact_colonists.min(10) * 100
}

#[test]
fn computes_colonist_rescue_bonus_with_cap() {
    assert_eq!(rescue_bonus(false, false, 0), 0);
    assert_eq!(rescue_bonus(true, false, 0), 500);
    assert_eq!(rescue_bonus(true, true, 4), 1400);
    assert_eq!(rescue_bonus(true, true, 25), 2000);
}
