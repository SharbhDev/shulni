/// Computes remaining beam bounces before hitting `max_bounces`, saturating at `0`.
pub fn bounce_budget_left(bounces: u32, max_bounces: u32) -> u32 {
    let _ = (bounces, max_bounces);
    0
}

#[cfg(test)]
mod tests {
    use super::bounce_budget_left;

    #[test]
    fn computes_remaining_beam_bounces_with_saturation() {
        assert_eq!(bounce_budget_left(0, 8), 8);
        assert_eq!(bounce_budget_left(3, 8), 5);
        assert_eq!(bounce_budget_left(12, 8), 0);
        assert_eq!(bounce_budget_left(u32::MAX, 4), 0);
    }
}

fn main() {}
