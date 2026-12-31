/// Check whether a rescue helicopter touchdown is safe.
/// Returns `true` when `altitude <= 0`, `max_vx >= 0`, `max_vy >= 0`,
/// `vx.saturating_abs() <= max_vx`, and `vy.saturating_abs() <= max_vy`.
pub fn is_safe_touchdown(altitude: i32, vx: i32, vy: i32, max_vx: i32, max_vy: i32) -> bool {
    if altitude > 0 || max_vx < 0 || max_vy < 0 {
        return false;
    }
    vx.saturating_abs() <= max_vx && vy.saturating_abs() <= max_vy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_safe_heli_touchdown_velocity() {
        assert!(is_safe_touchdown(0, 2, -3, 3, 4));
        assert!(is_safe_touchdown(-1, -3, 4, 3, 4));
        assert!(!is_safe_touchdown(1, 0, 0, 3, 4));
        assert!(!is_safe_touchdown(0, 4, 0, 3, 4));
        assert!(!is_safe_touchdown(0, 0, -5, 3, 4));
        assert!(!is_safe_touchdown(0, 0, 0, -1, 4));
    }
}
