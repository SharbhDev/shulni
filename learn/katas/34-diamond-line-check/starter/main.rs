pub fn diamonds_aligned(d: [(usize, usize); 3]) -> bool {
    let _ = d;
    false
}

#[cfg(test)]
mod tests {
    use super::diamonds_aligned;

    #[test]
    fn checks_three_contiguous_diamonds_in_line() {
        assert!(diamonds_aligned([(2, 5), (4, 5), (3, 5)]));
        assert!(diamonds_aligned([(7, 1), (7, 3), (7, 2)]));
        assert!(!diamonds_aligned([(2, 5), (5, 5), (3, 5)]));
        assert!(!diamonds_aligned([(1, 1), (2, 2), (3, 3)]));
        assert!(!diamonds_aligned([(4, 4), (4, 4), (4, 5)]));
    }
}
