pub fn pump_target(stage: u8, pop_stage: u8) -> (u8, bool) {
    if pop_stage == 0 {
        return (0, false);
    }
    let next = stage.saturating_add(1);
    if next >= pop_stage {
        (0, true)
    } else {
        (next, false)
    }
}

#[test]
fn inflates_and_pops_target_fail_closed() {
    assert_eq!(pump_target(0, 3), (1, false));
    assert_eq!(pump_target(1, 3), (2, false));
    assert_eq!(pump_target(2, 3), (0, true));
    assert_eq!(pump_target(5, 3), (0, true));
    assert_eq!(pump_target(1, 0), (0, false));
}
