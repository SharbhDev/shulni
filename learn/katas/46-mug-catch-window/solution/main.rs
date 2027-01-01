/// Returns true when the player is on the mug's lane and within the catch interval.
pub fn catch_returning_mug(
    player_lane: usize,
    mug_lane: usize,
    mug_x: i32,
    catch_min_x: i32,
    catch_max_x: i32,
) -> bool {
    catch_min_x <= catch_max_x && player_lane == mug_lane && mug_x >= catch_min_x && mug_x <= catch_max_x
}

#[cfg(test)]
mod tests {
    use super::catch_returning_mug;

    #[test]
    fn catches_returning_mug_only_within_lane_and_radius() {
        assert!(!catch_returning_mug(1, 2, 70, 60, 80));
        assert!(!catch_returning_mug(1, 1, 70, 80, 60));
        assert!(!catch_returning_mug(1, 1, 59, 60, 80));
        assert!(catch_returning_mug(1, 1, 60, 60, 80));
        assert!(catch_returning_mug(1, 1, 80, 60, 80));
    }
}

fn main() {}
