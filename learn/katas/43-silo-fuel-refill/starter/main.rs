/// Adds `gain` fuel from a destroyed silo and caps the result at `cap` using saturating arithmetic.
pub fn refill_fuel_from_silo(fuel: u32, gain: u32, cap: u32) -> u32 {
    let _ = (fuel, gain, cap);
    // TODO: Return fuel.saturating_add(gain).min(cap).
    fuel
}

fn main() {}

#[cfg(test)]
mod tests {
    use super::refill_fuel_from_silo;

    #[test]
    fn caps_fuel_silo_refill_at_tank_limit() {
        assert_eq!(refill_fuel_from_silo(50, 24, 100), 74);
        assert_eq!(refill_fuel_from_silo(85, 24, 100), 100);
        assert_eq!(refill_fuel_from_silo(120, 10, 100), 100);
        assert_eq!(refill_fuel_from_silo(u32::MAX, 10, u32::MAX), u32::MAX);
    }
}
