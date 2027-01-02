/// Counts tumbler rings aligned at slot `0` on a 4-ring dial modulo 8.
pub fn aligned_ring_count(pos: [u8; 4]) -> usize {
    pos.iter().filter(|&&p| p % 8 == 0).count()
}

#[cfg(test)]
mod tests {
    use super::aligned_ring_count;

    #[test]
    fn counts_tumbler_rings_aligned_at_datum_zero() {
        assert_eq!(aligned_ring_count([1, 2, 3, 4]), 0);
        assert_eq!(aligned_ring_count([0, 8, 3, 16]), 3);
        assert_eq!(aligned_ring_count([0, 0, 0, 0]), 4);
    }
}

fn main() {}
