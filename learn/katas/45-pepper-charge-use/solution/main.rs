/// Spends one pepper charge if available and reports whether a drone is stunned within range.
pub fn consume_pepper_charge(charges: u32, dist: u32, reach: u32) -> (u32, bool) {
    if charges == 0 {
        return (0, false);
    }
    (charges - 1, dist <= reach)
}

#[cfg(test)]
mod tests {
    use super::consume_pepper_charge;

    #[test]
    fn spends_pepper_charge_and_stuns_within_range() {
        assert_eq!(consume_pepper_charge(0, 1, 5), (0, false));
        assert_eq!(consume_pepper_charge(3, 4, 4), (2, true));
        assert_eq!(consume_pepper_charge(3, 5, 4), (2, false));
    }
}

fn main() {}
