/// Returns true when a defense ring has zero remaining segments and `total_segments > 0`.
pub fn should_regen_ring(alive_segments: u32, total_segments: u32) -> bool {
    let _ = (alive_segments, total_segments);
    // TODO: Return total_segments > 0 && alive_segments == 0.
    false
}

fn main() {}

#[cfg(test)]
mod tests {
    use super::should_regen_ring;

    #[test]
    fn regenerates_only_when_ring_is_fully_destroyed() {
        assert!(!should_regen_ring(0, 0));
        assert!(should_regen_ring(0, 12));
        assert!(!should_regen_ring(1, 12));
        assert!(!should_regen_ring(12, 12));
    }
}
