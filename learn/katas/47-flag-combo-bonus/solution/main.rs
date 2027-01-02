/// Scores collected rally flags, doubling the total while the special flag is active.
pub fn flag_capture_points(flags_collected: u32, special_active: bool) -> u32 {
    if flags_collected == 0 {
        return 0;
    }
    let base = flags_collected.saturating_mul(100);
    if special_active {
        base.saturating_mul(2)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::flag_capture_points;

    #[test]
    fn scores_progressive_flag_capture_with_special_multiplier() {
        assert_eq!(flag_capture_points(0, false), 0);
        assert_eq!(flag_capture_points(0, true), 0);
        assert_eq!(flag_capture_points(3, false), 300);
        assert_eq!(flag_capture_points(3, true), 600);
        assert_eq!(flag_capture_points(u32::MAX, true), u32::MAX);
    }
}

fn main() {}
