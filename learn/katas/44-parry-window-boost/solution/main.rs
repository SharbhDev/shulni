/// Returns boosted parry counter speed inside the active window, clamped to `max_speed`.
pub fn parry_counter_speed(
    base_speed: u32,
    delta_ms: u32,
    window_ms: u32,
    max_speed: u32,
) -> Option<u32> {
    if window_ms == 0 || delta_ms > window_ms {
        return None;
    }
    Some((base_speed.saturating_mul(3) / 2).min(max_speed))
}

#[cfg(test)]
mod tests {
    use super::parry_counter_speed;

    #[test]
    fn boosts_parry_speed_inside_window_fail_closed() {
        assert_eq!(parry_counter_speed(100, 10, 0, 200), None);
        assert_eq!(parry_counter_speed(100, 120, 100, 200), None);
        assert_eq!(parry_counter_speed(100, 100, 100, 200), Some(150));
        assert_eq!(parry_counter_speed(140, 40, 100, 180), Some(180));
        assert_eq!(parry_counter_speed(u32::MAX, 0, 10, 500), Some(500));
    }
}

fn main() {}
