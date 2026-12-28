pub fn burn_fuel(fuel: u32, rate: u32, ticks: u32) -> (u32, bool) {
    if fuel == 0 || rate == 0 || ticks == 0 {
        return (fuel, false);
    }
    let cost = rate.saturating_mul(ticks);
    (fuel.saturating_sub(cost), true)
}

#[test]
fn burns_fuel_saturating_and_reports_thrust() {
    assert_eq!(burn_fuel(100, 5, 4), (80, true));
    assert_eq!(burn_fuel(10, 5, 4), (0, true));
    assert_eq!(burn_fuel(0, 5, 4), (0, false));
    assert_eq!(burn_fuel(50, 0, 4), (50, false));
    assert_eq!(burn_fuel(50, 5, 0), (50, false));
}
