/// Check whether the spy can extract at the basement garage.
/// Returns `true` when `floor == 0`, `required > 0`, and `collected >= required`.
pub fn can_extract_garage(floor: i32, collected: u32, required: u32) -> bool {
    floor == 0 && required > 0 && collected >= required
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_red_door_intel_extraction_ready() {
        assert!(can_extract_garage(0, 4, 4));
        assert!(can_extract_garage(0, 5, 4));
        assert!(!can_extract_garage(1, 4, 4));
        assert!(!can_extract_garage(0, 3, 4));
        assert!(!can_extract_garage(0, 2, 0));
    }
}
