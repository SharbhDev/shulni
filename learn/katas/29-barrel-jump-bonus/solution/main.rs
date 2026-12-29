//! Kata 29: Score Barrel Jump Combo (solution).

/// Return bonus points for consecutive barrel jumps: 0, 100, 300, 500, or 800 for 4+.
pub fn barrel_jump_bonus(streak: u32) -> u32 {
    match streak {
        0 => 0,
        1 => 100,
        2 => 300,
        3 => 500,
        _ => 800,
    }
}

#[test]
fn scores_barrel_jump_combo_with_cap() {
    assert_eq!(barrel_jump_bonus(0), 0);
    assert_eq!(barrel_jump_bonus(1), 100);
    assert_eq!(barrel_jump_bonus(2), 300);
    assert_eq!(barrel_jump_bonus(3), 500);
    assert_eq!(barrel_jump_bonus(4), 800);
    assert_eq!(barrel_jump_bonus(9), 800);
}
