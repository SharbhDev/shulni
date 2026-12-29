pub fn pump_target(stage: u8, pop_stage: u8) -> (u8, bool) {
    let _ = pop_stage;
    (stage, false)
}

#[test]
fn inflates_and_pops_target_fail_closed() {
    assert_eq!(pump_target(0, 3), (1, false));
    assert_eq!(pump_target(1, 3), (2, false));
    assert_eq!(pump_target(2, 3), (0, true));
    assert_eq!(pump_target(5, 3), (0, true));
    assert_eq!(pump_target(1, 0), (0, false));
}
