/// Advance fuel level by one tick clamped to `0..=100`.
/// Subtracts `burn`, and when `over_depot` is true adds `refill` after burn.
pub fn step_fuel_level(fuel: u32, burn: u32, over_depot: bool, refill: u32) -> u32 {
    let cur = fuel.min(100).saturating_sub(burn);
    let next = if over_depot {
        cur.saturating_add(refill)
    } else {
        cur
    };
    next.min(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_fuel_drain_and_depot_refill() {
        assert_eq!(step_fuel_level(80, 15, false, 30), 65);
        assert_eq!(step_fuel_level(10, 25, false, 30), 0);
        assert_eq!(step_fuel_level(60, 10, true, 30), 80);
        assert_eq!(step_fuel_level(95, 5, true, 40), 100);
        assert_eq!(step_fuel_level(150, 0, false, 0), 100);
    }
}
